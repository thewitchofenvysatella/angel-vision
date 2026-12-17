use crate::models::{AppSettings, ProcessStatus};
use std::process::Command;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GlobalHotkeyAction {
    ToggleCircularHuds, // Ctrl+Alt+H
    ToggleHudLock,      // Ctrl+Alt+L
    TriggerOcrScan,     // Ctrl+Alt+O
    StreamerPanic,      // Ctrl+Alt+P
    ToggleF12ReportOverlay, // F12
}

#[cfg(windows)]
mod imp {
    use super::ProcessStatus;
    use base64::{engine::general_purpose::STANDARD as B64, Engine as _};
    use std::collections::HashMap;
    use std::ffi::OsString;
    use std::os::windows::ffi::OsStringExt;
    use std::os::windows::process::CommandExt;
    use std::path::PathBuf;
    use std::process::Command;
    use std::sync::{Mutex, OnceLock};
    use windows_sys::Win32::Foundation::{CloseHandle, HWND, INVALID_HANDLE_VALUE, LPARAM, RECT};
    use windows_sys::Win32::Security::Cryptography::{
        CryptProtectData, CryptUnprotectData, CRYPT_INTEGER_BLOB, CRYPTPROTECT_UI_FORBIDDEN,
    };
    use windows_sys::Win32::System::Diagnostics::ToolHelp::{
        CreateToolhelp32Snapshot, Process32FirstW, Process32NextW, PROCESSENTRY32W, TH32CS_SNAPPROCESS,
    };
    use windows_sys::Win32::System::Threading::{
        GetCurrentProcess, GetCurrentProcessId, OpenProcess, SetPriorityClass, TerminateProcess,
        BELOW_NORMAL_PRIORITY_CLASS, NORMAL_PRIORITY_CLASS, PROCESS_TERMINATE,
    };
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        EnumWindows, GetWindowLongW, GetWindowRect, GetWindowTextW, GetWindowThreadProcessId,
        IsHungAppWindow, IsWindow, IsWindowVisible, SetLayeredWindowAttributes, SetWindowLongW,
        SetWindowPos, GWL_EXSTYLE, LWA_ALPHA, MB_ICONEXCLAMATION, MB_OK, SWP_FRAMECHANGED,
        SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOSIZE, SWP_NOZORDER, WS_EX_LAYERED, WS_EX_NOACTIVATE,
        WS_EX_TOOLWINDOW, WS_EX_TRANSPARENT,
    };

    #[link(name = "kernel32")]
    extern "system" {
        fn LocalFree(hmem: *mut core::ffi::c_void) -> *mut core::ffi::c_void;
    }

    #[link(name = "user32")]
    extern "system" {
        fn MessageBeep(u_type: u32) -> i32;
        fn SetWindowRgn(hwnd: HWND, hrgn: isize, b_redraw: i32) -> i32;
        fn GetAsyncKeyState(v_key: i32) -> i16;
    }

    #[link(name = "gdi32")]
    extern "system" {
        fn CreateEllipticRgn(x1: i32, y1: i32, x2: i32, y2: i32) -> isize;
        fn CreateRoundRectRgn(x1: i32, y1: i32, x2: i32, y2: i32, w: i32, h: i32) -> isize;
        fn DeleteObject(ho: isize) -> i32;
    }

    #[link(name = "dwmapi")]
    extern "system" {
        fn DwmSetWindowAttribute(
            hwnd: HWND,
            dw_attribute: u32,
            pv_attribute: *const core::ffi::c_void,
            cb_attribute: u32,
        ) -> i32;
    }

    struct HungSearch {
        target_pid: u32,
        found_window: bool,
        hung: bool,
    }

    unsafe extern "system" fn enum_wnd_cb(hwnd: HWND, lparam: LPARAM) -> i32 {
        let state = &mut *(lparam as *mut HungSearch);
        let mut pid: u32 = 0;
        GetWindowThreadProcessId(hwnd, &mut pid);
        if pid == state.target_pid && IsWindowVisible(hwnd) != 0 {
            state.found_window = true;
            if IsHungAppWindow(hwnd) != 0 {
                state.hung = true;
                return 0;
            }
        }
        1
    }

    fn utf16_z_to_string(slice: &[u16]) -> String {
        let len = slice.iter().position(|&c| c == 0).unwrap_or(slice.len());
        OsString::from_wide(&slice[..len]).to_string_lossy().to_string()
    }

    pub fn poll_vrchat_process() -> ProcessStatus {
        unsafe {
            let snap = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0);
            if snap == INVALID_HANDLE_VALUE || snap.is_null() {
                return ProcessStatus::default();
            }
            let mut entry: PROCESSENTRY32W = std::mem::zeroed();
            entry.dwSize = std::mem::size_of::<PROCESSENTRY32W>() as u32;
            let mut found_pid: Option<u32> = None;

            if Process32FirstW(snap, &mut entry) != 0 {
                loop {
                    let name = utf16_z_to_string(&entry.szExeFile);
                    if name.eq_ignore_ascii_case("VRChat.exe") {
                        found_pid = Some(entry.th32ProcessID);
                        break;
                    }
                    if Process32NextW(snap, &mut entry) == 0 {
                        break;
                    }
                }
            }
            CloseHandle(snap);

            let Some(pid) = found_pid else {
                return ProcessStatus::default();
            };

            let mut search = HungSearch {
                target_pid: pid,
                found_window: false,
                hung: false,
            };
            EnumWindows(Some(enum_wnd_cb), &mut search as *mut _ as isize);

            ProcessStatus {
                vrchat_running: true,
                vrchat_responding: !search.hung,
                vrchat_hung_seconds: 0,
                vrchat_pid: Some(pid),
            }
        }
    }

    pub fn set_self_below_normal(enable: bool) {
        unsafe {
            let class = if enable {
                BELOW_NORMAL_PRIORITY_CLASS
            } else {
                NORMAL_PRIORITY_CLASS
            };
            let _ = SetPriorityClass(GetCurrentProcess(), class);
        }
    }

    pub fn kill_pid(pid: u32) -> bool {
        unsafe {
            let h = OpenProcess(PROCESS_TERMINATE, 0, pid);
            if h.is_null() {
                return false;
            }
            let ok = TerminateProcess(h, 1) != 0;
            CloseHandle(h);
            ok
        }
    }

    pub fn play_alert_beep(urgent: bool) {
        unsafe {
            let _ = MessageBeep(if urgent { MB_ICONEXCLAMATION } else { MB_OK });
        }
    }

    /// Encrypts sensitive bytes using Windows DPAPI (`CryptProtectData`), returning `"dpapi:<b64>"`.
    pub fn dpapi_protect(plain: &[u8]) -> Option<String> {
        unsafe {
            let mut in_blob = CRYPT_INTEGER_BLOB {
                cbData: plain.len() as u32,
                pbData: plain.as_ptr() as *mut u8,
            };
            let mut out_blob = CRYPT_INTEGER_BLOB {
                cbData: 0,
                pbData: std::ptr::null_mut(),
            };
            let ok = CryptProtectData(
                &mut in_blob,
                std::ptr::null(),
                std::ptr::null_mut(),
                std::ptr::null_mut(),
                std::ptr::null_mut(),
                CRYPTPROTECT_UI_FORBIDDEN,
                &mut out_blob,
            );
            if ok == 0 || out_blob.pbData.is_null() {
                return None;
            }
            let slice = std::slice::from_raw_parts(out_blob.pbData, out_blob.cbData as usize);
            let encoded = format!("dpapi:{}", B64.encode(slice));
            let _ = LocalFree(out_blob.pbData as _);
            Some(encoded)
        }
    }

    pub fn dpapi_unprotect(stored: &str) -> Option<Vec<u8>> {
        let b64_part = stored.strip_prefix("dpapi:")?;
        let raw = B64.decode(b64_part).ok()?;
        unsafe {
            let mut in_blob = CRYPT_INTEGER_BLOB {
                cbData: raw.len() as u32,
                pbData: raw.as_ptr() as *mut u8,
            };
            let mut out_blob = CRYPT_INTEGER_BLOB {
                cbData: 0,
                pbData: std::ptr::null_mut(),
            };
            let ok = CryptUnprotectData(
                &mut in_blob,
                std::ptr::null_mut(),
                std::ptr::null_mut(),
                std::ptr::null_mut(),
                std::ptr::null_mut(),
                CRYPTPROTECT_UI_FORBIDDEN,
                &mut out_blob,
            );
            if ok == 0 || out_blob.pbData.is_null() {
                return None;
            }
            let bytes = std::slice::from_raw_parts(out_blob.pbData, out_blob.cbData as usize).to_vec();
            let _ = LocalFree(out_blob.pbData as _);
            Some(bytes)
        }
    }

    pub fn list_tts_voices() -> Vec<String> {
        let out = Command::new("powershell.exe")
            .creation_flags(0x08000000)
            .args([
                "-NoLogo",
                "-NoProfile",
                "-NonInteractive",
                "-Command",
                "Add-Type -AssemblyName System.Speech; $s = New-Object System.Speech.Synthesis.SpeechSynthesizer; $s.GetInstalledVoices() | Where-Object { $_.Enabled } | ForEach-Object { $_.VoiceInfo.Name }; $s.Dispose()",
            ])
            .output();
        let Ok(o) = out else {
            return Vec::new();
        };
        String::from_utf8_lossy(&o.stdout)
            .lines()
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty())
            .collect()
    }

    pub fn find_default_vrchat_exe() -> Option<String> {
        let candidates = [
            r"C:\Program Files (x86)\Steam\steamapps\common\VRChat\VRChat.exe",
            r"C:\Program Files\Steam\steamapps\common\VRChat\VRChat.exe",
        ];
        candidates
            .into_iter()
            .find(|p| PathBuf::from(p).exists())
            .map(|p| p.to_string())
    }

    #[derive(Clone, Copy, PartialEq, Eq)]
    struct HudStyleStamp {
        w: i32,
        h: i32,
        alpha: u8,
        click_through: bool,
        circular: bool,
    }

    struct HudFindCtx {
        self_pid: u32,
        target_title: String,
        found_hwnd: HWND,
    }

    unsafe extern "system" fn enum_self_hud_cb(hwnd: HWND, lparam: LPARAM) -> i32 {
        let ctx = &mut *(lparam as *mut HudFindCtx);
        let mut pid: u32 = 0;
        GetWindowThreadProcessId(hwnd, &mut pid);
        if pid != ctx.self_pid {
            return 1;
        }
        let mut buf = [0u16; 256];
        let len = GetWindowTextW(hwnd, buf.as_mut_ptr(), buf.len() as i32);
        if len > 0 {
            let title = OsString::from_wide(&buf[..len as usize]).to_string_lossy().to_string();
            if title == ctx.target_title {
                ctx.found_hwnd = hwnd;
                return 0;
            }
        }
        1
    }

    /// Applies true OS-level layered transparency (`WS_EX_LAYERED` + `LWA_ALPHA`),
    /// hardware-independent circular/rounded window clipping (`SetWindowRgn`),
    /// Windows 11 DWM border/shadow stripping, and optional click-through (`WS_EX_TRANSPARENT`)
    /// to a borderless HUD viewport owned by this process.
    pub fn sync_hud_window_transparency(
        window_title: &str,
        circular: bool,
        opacity: f32,
        click_through: bool,
    ) -> bool {
        if window_title.is_empty() {
            return false;
        }
        unsafe {
            static HWND_CACHE: OnceLock<Mutex<HashMap<String, isize>>> = OnceLock::new();
            let hwnd_cache = HWND_CACHE.get_or_init(|| Mutex::new(HashMap::new()));
            let mut hwnd: HWND = std::ptr::null_mut();
            if let Ok(guard) = hwnd_cache.lock() {
                if let Some(&raw) = guard.get(window_title) {
                    let cand = raw as HWND;
                    if !cand.is_null() && IsWindow(cand) != 0 {
                        let mut buf = [0u16; 256];
                        let len = GetWindowTextW(cand, buf.as_mut_ptr(), buf.len() as i32);
                        if len > 0 {
                            let cur_title = OsString::from_wide(&buf[..len as usize]).to_string_lossy().to_string();
                            if cur_title == window_title {
                                hwnd = cand;
                            }
                        }
                    }
                }
            }
            if hwnd.is_null() {
                let mut finder = HudFindCtx {
                    self_pid: GetCurrentProcessId(),
                    target_title: window_title.to_string(),
                    found_hwnd: std::ptr::null_mut(),
                };
                EnumWindows(Some(enum_self_hud_cb), &mut finder as *mut _ as isize);
                hwnd = finder.found_hwnd;
                if hwnd.is_null() {
                    return false;
                }
                if let Ok(mut guard) = hwnd_cache.lock() {
                    guard.insert(window_title.to_string(), hwnd as isize);
                }
            }

            let mut rc = RECT {
                left: 0,
                top: 0,
                right: 0,
                bottom: 0,
            };
            if GetWindowRect(hwnd, &mut rc) == 0 {
                return false;
            }
            let w = (rc.right - rc.left).max(1);
            let h = (rc.bottom - rc.top).max(1);
            let alpha = (opacity.clamp(0.15, 0.96) * 255.0).round() as u8;

            let stamp = HudStyleStamp {
                w,
                h,
                alpha,
                click_through,
                circular,
            };

            let cur_ex = GetWindowLongW(hwnd, GWL_EXSTYLE) as u32;
            let mut next_ex = (cur_ex | WS_EX_LAYERED | WS_EX_TOOLWINDOW)
                & !(WS_EX_TRANSPARENT | WS_EX_NOACTIVATE);
            if click_through {
                next_ex |= WS_EX_TRANSPARENT | WS_EX_NOACTIVATE;
            }
            let ex_changed = next_ex != cur_ex;

            static CACHE: OnceLock<Mutex<HashMap<isize, HudStyleStamp>>> = OnceLock::new();
            let cache = CACHE.get_or_init(|| Mutex::new(HashMap::new()));
            let key = hwnd as isize;
            let prev = cache.lock().ok().and_then(|g| g.get(&key).copied());
            if prev == Some(stamp) && !ex_changed {
                return true;
            }

            // 1. Strip Windows 10/11 DWM square drop shadow, rounded frame, and 1px gray outline (once per HWND)
            if prev.is_none() {
                const DWMWA_NCRENDERING_POLICY: u32 = 2;
                const DWMNCRP_DISABLED: u32 = 1;
                const DWMWA_WINDOW_CORNER_PREFERENCE: u32 = 33;
                const DWMWCP_DONOTROUND: u32 = 1;
                const DWMWA_BORDER_COLOR: u32 = 34;
                const DWMWA_COLOR_NONE: u32 = 0xFFFF_FFFE;
                let _ = DwmSetWindowAttribute(
                    hwnd,
                    DWMWA_NCRENDERING_POLICY,
                    &DWMNCRP_DISABLED as *const _ as *const core::ffi::c_void,
                    std::mem::size_of::<u32>() as u32,
                );
                let _ = DwmSetWindowAttribute(
                    hwnd,
                    DWMWA_WINDOW_CORNER_PREFERENCE,
                    &DWMWCP_DONOTROUND as *const _ as *const core::ffi::c_void,
                    std::mem::size_of::<u32>() as u32,
                );
                let _ = DwmSetWindowAttribute(
                    hwnd,
                    DWMWA_BORDER_COLOR,
                    &DWMWA_COLOR_NONE as *const _ as *const core::ffi::c_void,
                    std::mem::size_of::<u32>() as u32,
                );
            }

            // 2. Hard-clip window geometry when dimensions or circular mode change
            let geom_changed = prev.map_or(true, |p| p.w != w || p.h != h || p.circular != circular);
            if geom_changed {
                let rgn = if circular {
                    let d = w.min(h);
                    let ox = (w - d) / 2;
                    let oy = (h - d) / 2;
                    CreateEllipticRgn(ox, oy, ox + d + 1, oy + d + 1)
                } else {
                    CreateRoundRectRgn(0, 0, w + 1, h + 1, 24, 24)
                };
                if rgn != 0 {
                    if SetWindowRgn(hwnd, rgn, 1) == 0 {
                        let _ = DeleteObject(rgn);
                    }
                }
            }

            // 3. Apply WS_EX_LAYERED + WS_EX_TOOLWINDOW (+ WS_EX_NOACTIVATE | WS_EX_TRANSPARENT ONLY when locked)
            if ex_changed {
                let _ = SetWindowLongW(hwnd, GWL_EXSTYLE, next_ex as i32);
                let _ = SetWindowPos(
                    hwnd,
                    std::ptr::null_mut(),
                    0,
                    0,
                    0,
                    0,
                    SWP_NOMOVE | SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE | SWP_FRAMECHANGED,
                );
            }

            // 4. Update layered translucency alpha when alpha or extended style changes (no SWP_FRAMECHANGED churn)
            let alpha_changed = prev.map_or(true, |p| p.alpha != alpha) || ex_changed;
            if alpha_changed {
                let _ = SetLayeredWindowAttributes(hwnd, 0, alpha, LWA_ALPHA);
            }

            if let Ok(mut guard) = cache.lock() {
                if guard.len() > 32 {
                    guard.clear();
                }
                guard.insert(key, stamp);
            }
            true
        }
    }

    /// Lightweight read-only Windows global hotkey poller (zero hooks, zero DLL injection).
    /// Rising-edge debounced for: Ctrl+Alt+H (HUDs), Ctrl+Alt+L (Lock), Ctrl+Alt+O (OCR), Ctrl+Alt+P (Panic), and F12 (Radial Report).
    pub fn poll_global_hotkeys() -> Vec<super::GlobalHotkeyAction> {
        use super::GlobalHotkeyAction;
        static PREV: OnceLock<Mutex<[bool; 5]>> = OnceLock::new();
        let prev_lock = PREV.get_or_init(|| Mutex::new([false; 5]));
        let mut out = Vec::new();
        unsafe {
            let ctrl = (GetAsyncKeyState(0x11) as u16 & 0x8000) != 0; // VK_CONTROL
            let alt = (GetAsyncKeyState(0x12) as u16 & 0x8000) != 0;  // VK_MENU
            let combos = [
                (0x48, true, GlobalHotkeyAction::ToggleCircularHuds),     // H
                (0x4C, true, GlobalHotkeyAction::ToggleHudLock),          // L
                (0x4F, true, GlobalHotkeyAction::TriggerOcrScan),         // O
                (0x50, true, GlobalHotkeyAction::StreamerPanic),          // P
                (0x7B, false, GlobalHotkeyAction::ToggleF12ReportOverlay), // F12
            ];
            if let Ok(mut prev) = prev_lock.lock() {
                for (i, (vk, need_ctrl_alt, act)) in combos.iter().enumerate() {
                    let key_down = (GetAsyncKeyState(*vk) as u16 & 0x8000) != 0;
                    let down = if *need_ctrl_alt { ctrl && alt && key_down } else { key_down && !ctrl && !alt };
                    if down && !prev[i] {
                        out.push(*act);
                    }
                    prev[i] = down;
                }
            }
        }
        out
    }

    pub fn capture_vrchat_window_png_bytes() -> Result<(Vec<u8>, u32, u32), String> {
        use windows_sys::Win32::Graphics::Gdi::{
            BitBlt, CreateCompatibleBitmap, CreateCompatibleDC, DeleteDC,
            DeleteObject as DeleteGdiObj, GetDC, GetDIBits, ReleaseDC, SelectObject,
            BITMAPINFO, BITMAPINFOHEADER, BI_RGB, DIB_RGB_COLORS, SRCCOPY,
        };

        struct WinFind {
            pid: u32,
            rect: Option<RECT>,
        }
        unsafe extern "system" fn find_cb(hwnd: HWND, lparam: LPARAM) -> i32 {
            let st = &mut *(lparam as *mut WinFind);
            let mut pid: u32 = 0;
            GetWindowThreadProcessId(hwnd, &mut pid);
            if pid == st.pid && IsWindowVisible(hwnd) != 0 {
                let mut r: RECT = std::mem::zeroed();
                if GetWindowRect(hwnd, &mut r) != 0 {
                    let w = r.right - r.left;
                    let h = r.bottom - r.top;
                    if r.left > -20000 && r.top > -20000 && w >= 320 && h >= 200 {
                        st.rect = Some(r);
                        return 0;
                    }
                }
            }
            1
        }

        let ps = poll_vrchat_process();
        let pid = ps.vrchat_pid.ok_or_else(|| "VRChat.exe is not running".to_string())?;
        let mut wf = WinFind { pid, rect: None };
        unsafe {
            EnumWindows(Some(find_cb), &mut wf as *mut _ as isize);
        }
        let rect = wf
            .rect
            .ok_or_else(|| "No visible VRChat window found (minimized or hidden)".to_string())?;
        let w = (rect.right - rect.left).clamp(1, 7680);
        let h = (rect.bottom - rect.top).clamp(1, 4320);

        unsafe {
            let screen_dc = GetDC(std::ptr::null_mut());
            if screen_dc.is_null() {
                return Err("GetDC(desktop) failed".to_string());
            }
            let mem_dc = CreateCompatibleDC(screen_dc);
            if mem_dc.is_null() {
                ReleaseDC(std::ptr::null_mut(), screen_dc);
                return Err("CreateCompatibleDC failed".to_string());
            }
            let hbm = CreateCompatibleBitmap(screen_dc, w, h);
            if hbm.is_null() {
                DeleteDC(mem_dc);
                ReleaseDC(std::ptr::null_mut(), screen_dc);
                return Err("CreateCompatibleBitmap failed".to_string());
            }
            let old = SelectObject(mem_dc, hbm);
            let blt_ok = BitBlt(mem_dc, 0, 0, w, h, screen_dc, rect.left, rect.top, SRCCOPY);
            if blt_ok == 0 {
                SelectObject(mem_dc, old);
                DeleteGdiObj(hbm);
                DeleteDC(mem_dc);
                ReleaseDC(std::ptr::null_mut(), screen_dc);
                return Err("BitBlt VRChat capture failed".to_string());
            }

            let mut bmi: BITMAPINFO = std::mem::zeroed();
            bmi.bmiHeader = BITMAPINFOHEADER {
                biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: w,
                biHeight: -h, // top-down
                biPlanes: 1,
                biBitCount: 32,
                biCompression: BI_RGB,
                biSizeImage: 0,
                biXPelsPerMeter: 0,
                biYPelsPerMeter: 0,
                biClrUsed: 0,
                biClrImportant: 0,
            };
            let mut bgra = vec![0u8; (w as usize) * (h as usize) * 4];
            let got = GetDIBits(
                mem_dc,
                hbm,
                0,
                h as u32,
                bgra.as_mut_ptr() as *mut _,
                &mut bmi,
                DIB_RGB_COLORS,
            );
            SelectObject(mem_dc, old);
            DeleteGdiObj(hbm);
            DeleteDC(mem_dc);
            ReleaseDC(std::ptr::null_mut(), screen_dc);
            if got == 0 {
                return Err("GetDIBits failed".to_string());
            }

            // BGRA -> opaque RGBA
            for px in bgra.chunks_exact_mut(4) {
                px.swap(0, 2);
                px[3] = 255;
            }
            let raw_img = image::RgbaImage::from_raw(w as u32, h as u32, bgra)
                .ok_or_else(|| "Failed to construct RGBA buffer".to_string())?;
            let dyn_img = if w > 1280 {
                let nh = ((h as f32) * (1280.0 / w as f32)).round().max(1.0) as u32;
                image::DynamicImage::ImageRgba8(raw_img).resize(
                    1280,
                    nh,
                    image::imageops::FilterType::Triangle,
                )
            } else {
                image::DynamicImage::ImageRgba8(raw_img)
            };
            let (out_w, out_h) = (dyn_img.width(), dyn_img.height());
            let mut png_bytes = Vec::new();
            let mut cur = std::io::Cursor::new(&mut png_bytes);
            dyn_img
                .write_to(&mut cur, image::ImageFormat::Png)
                .map_err(|e| format!("PNG encode failed: {}", e))?;
            Ok((png_bytes, out_w, out_h))
        }
    }
}

#[cfg(not(windows))]
mod imp {
    use super::{GlobalHotkeyAction, ProcessStatus};
    pub fn poll_vrchat_process() -> ProcessStatus {
        ProcessStatus::default()
    }
    pub fn set_self_below_normal(_enable: bool) {}
    pub fn kill_pid(_pid: u32) -> bool {
        false
    }
    pub fn play_alert_beep(_urgent: bool) {}
    pub fn dpapi_protect(plain: &[u8]) -> Option<String> {
        use base64::{engine::general_purpose::STANDARD as B64, Engine as _};
        Some(format!("b64:{}", B64.encode(plain)))
    }
    pub fn dpapi_unprotect(stored: &str) -> Option<Vec<u8>> {
        use base64::{engine::general_purpose::STANDARD as B64, Engine as _};
        stored.strip_prefix("b64:").and_then(|s| B64.decode(s).ok())
    }
    pub fn list_tts_voices() -> Vec<String> {
        Vec::new()
    }
    pub fn find_default_vrchat_exe() -> Option<String> {
        None
    }
    pub fn sync_hud_window_transparency(
        _window_title: &str,
        _circular: bool,
        _opacity: f32,
        _click_through: bool,
    ) -> bool {
        false
    }
    pub fn poll_global_hotkeys() -> Vec<GlobalHotkeyAction> {
        Vec::new()
    }
    pub fn capture_vrchat_window_png_bytes() -> Result<(Vec<u8>, u32, u32), String> {
        Err("VRChat window capture is only supported on Windows.".to_string())
    }
}

pub use imp::{
    capture_vrchat_window_png_bytes, dpapi_protect, dpapi_unprotect, kill_pid, list_tts_voices,
    play_alert_beep, poll_global_hotkeys, poll_vrchat_process, set_self_below_normal,
    sync_hud_window_transparency,
};

pub fn build_vrchat_launch_command(
    world_id: &str,
    instance_id: Option<&str>,
    settings: &AppSettings,
) -> Result<(String, Vec<String>), String> {
    if !world_id.starts_with("wrld_") {
        return Err("Invalid VRChat world ID".to_string());
    }
    let clean_inst = instance_id
        .map(|s| {
            s.chars()
                .filter(|c| !c.is_whitespace() && !matches!(c, '"' | '\'' | '<' | '>' | '`'))
                .collect::<String>()
        })
        .unwrap_or_default();
    let target = if clean_inst.is_empty() {
        world_id.to_string()
    } else {
        format!("{}:{}", world_id, clean_inst)
    };
    let uri = format!("vrchat://launch?ref=angel-vision&id={}", target);

    let mut flags = Vec::new();
    if settings.launch_sdk_debug_logs {
        flags.push("--enable-sdk-log-levels".to_string());
    }
    if settings.launch_debug_gui {
        flags.push("--enable-debug-gui".to_string());
    }
    if settings.launch_udon_debug {
        flags.push("--enable-udon-debug-logging".to_string());
    }
    if let Some(fps) = settings.launch_fps {
        if (15..=240).contains(&fps) {
            flags.push(format!("--fps={}", fps));
        }
    }
    for tok in settings.launch_extra_args.split_whitespace() {
        let clean: String = tok
            .chars()
            .filter(|c| !matches!(c, '"' | '\'' | '`' | ';' | '|' | '&' | '>' | '<'))
            .collect();
        if !clean.is_empty() {
            flags.push(clean);
        }
    }
    Ok((uri, flags))
}

pub fn launch_vrchat_uri_with_args(
    world_id: &str,
    instance_id: Option<&str>,
    settings: &AppSettings,
) -> Result<(), String> {
    let (uri, flags) = build_vrchat_launch_command(world_id, instance_id, settings)?;
    if !flags.is_empty() {
        if let Some(exe) = imp::find_default_vrchat_exe() {
            let mut cmd = Command::new(exe);
            for flag in &flags {
                cmd.arg(flag);
            }
            cmd.arg(&uri);
            if cmd.spawn().is_ok() {
                return Ok(());
            }
        }
    }

    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x08000000;
        Command::new("cmd")
            .args(["/C", "start", "", &uri])
            .creation_flags(CREATE_NO_WINDOW)
            .spawn()
            .map(|_| ())
            .map_err(|e| e.to_string())
    }
    #[cfg(not(windows))]
    {
        Command::new("xdg-open")
            .arg(&uri)
            .spawn()
            .map(|_| ())
            .map_err(|e| e.to_string())
    }
}

pub fn launch_vrchat_uri(world_id: &str, instance_id: Option<&str>, sdk_debug_logs: bool) -> Result<(), String> {
    let mut cfg = AppSettings::default();
    cfg.launch_sdk_debug_logs = sdk_debug_logs;
    launch_vrchat_uri_with_args(world_id, instance_id, &cfg)
}

pub fn open_external_url(url: &str) {
    let trimmed = url.trim();
    if !(trimmed.starts_with("https://") || trimmed.starts_with("http://") || trimmed.starts_with("vrchat://")) {
        return;
    }
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        let _ = Command::new("cmd")
            .args(["/C", "start", "", trimmed])
            .creation_flags(0x08000000)
            .spawn();
    }
    #[cfg(not(windows))]
    {
        let _ = Command::new("xdg-open").arg(trimmed).spawn();
    }
}

/// Writes a PowerShell script with UTF-8 BOM to a short unique `%TEMP%` `.ps1` file
/// so `powershell -File ...` never overflows Windows' 32,767-char `CreateProcessW` limit.
pub fn write_powershell_temp_script(tag: &str, script: &str) -> std::io::Result<std::path::PathBuf> {
    static NEXT_SEQ: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);
    let seq = NEXT_SEQ.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let safe_tag: String = tag
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() || c == '_' || c == '-' { c } else { '_' })
        .collect();
    let path = std::env::temp_dir().join(format!(
        "vrc_sentinel_{}_{}_{}.ps1",
        safe_tag,
        std::process::id(),
        seq
    ));
    let mut payload = Vec::with_capacity(3 + script.len());
    payload.extend_from_slice(&[0xEF, 0xBB, 0xBF]);
    payload.extend_from_slice(script.as_bytes());
    std::fs::write(&path, payload)?;
    Ok(path)
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ParsedHotkey {
    pub modifiers: Vec<u16>,
    pub key_vk: u16,
    pub canonical: String,
}

/// Parses a human-readable hotkey combo string (e.g. `"F9"`, `"Ctrl+Alt+F9"`, `"Shift+Numpad1"`, `"Insert"`)
/// into Windows virtual-key (`VK_*`) codes for Voicemod / Soundboard global keybind simulation.
pub fn parse_hotkey_combo(combo: &str) -> Result<ParsedHotkey, String> {
    let cleaned = combo.trim();
    if cleaned.is_empty() {
        return Err("Enter a hotkey (e.g. F9, Ctrl+Alt+F9, Numpad1)".to_string());
    }
    let mut has_ctrl = false;
    let mut has_alt = false;
    let mut has_shift = false;
    let mut has_win = false;
    let mut key_vk: Option<u16> = None;
    let mut key_name: Option<String> = None;

    for raw_tok in cleaned.split(['+', ' ']).map(|s| s.trim().trim_matches(|c| c == '[' || c == ']')).filter(|s| !s.is_empty()) {
        let low = raw_tok.to_ascii_lowercase();
        match low.as_str() {
            "ctrl" | "control" | "lctrl" => has_ctrl = true,
            "alt" | "menu" | "lalt" => has_alt = true,
            "shift" | "lshift" => has_shift = true,
            "win" | "super" | "meta" | "lwin" => has_win = true,
            _ => {
                if key_vk.is_some() {
                    return Err(format!("Multiple main keys in '{}' (use one non-modifier key)", combo));
                }
                let (vk, canon) = match low.as_str() {
                    "f1" => (0x70, "F1".to_string()),
                    "f2" => (0x71, "F2".to_string()),
                    "f3" => (0x72, "F3".to_string()),
                    "f4" => (0x73, "F4".to_string()),
                    "f5" => (0x74, "F5".to_string()),
                    "f6" => (0x75, "F6".to_string()),
                    "f7" => (0x76, "F7".to_string()),
                    "f8" => (0x77, "F8".to_string()),
                    "f9" => (0x78, "F9".to_string()),
                    "f10" => (0x79, "F10".to_string()),
                    "f11" => (0x7A, "F11".to_string()),
                    "f12" => (0x7B, "F12".to_string()),
                    "f13" => (0x7C, "F13".to_string()),
                    "f14" => (0x7D, "F14".to_string()),
                    "f15" => (0x7E, "F15".to_string()),
                    "f16" => (0x7F, "F16".to_string()),
                    "f17" => (0x80, "F17".to_string()),
                    "f18" => (0x81, "F18".to_string()),
                    "f19" => (0x82, "F19".to_string()),
                    "f20" => (0x83, "F20".to_string()),
                    "f21" => (0x84, "F21".to_string()),
                    "f22" => (0x85, "F22".to_string()),
                    "f23" => (0x86, "F23".to_string()),
                    "f24" => (0x87, "F24".to_string()),
                    "numpad0" | "num0" => (0x60, "Numpad0".to_string()),
                    "numpad1" | "num1" => (0x61, "Numpad1".to_string()),
                    "numpad2" | "num2" => (0x62, "Numpad2".to_string()),
                    "numpad3" | "num3" => (0x63, "Numpad3".to_string()),
                    "numpad4" | "num4" => (0x64, "Numpad4".to_string()),
                    "numpad5" | "num5" => (0x65, "Numpad5".to_string()),
                    "numpad6" | "num6" => (0x66, "Numpad6".to_string()),
                    "numpad7" | "num7" => (0x67, "Numpad7".to_string()),
                    "numpad8" | "num8" => (0x68, "Numpad8".to_string()),
                    "numpad9" | "num9" => (0x69, "Numpad9".to_string()),
                    "num*" | "multiply" | "numpad*" => (0x6A, "Numpad*".to_string()),
                    "num+" | "add" => (0x6B, "Numpad+".to_string()),
                    "num-" | "subtract" | "numpad-" => (0x6D, "Numpad-".to_string()),
                    "num/" | "divide" | "numpad/" => (0x6F, "Numpad/".to_string()),
                    "ins" | "insert" => (0x2D, "Insert".to_string()),
                    "del" | "delete" => (0x2E, "Delete".to_string()),
                    "home" => (0x24, "Home".to_string()),
                    "end" => (0x23, "End".to_string()),
                    "pgup" | "pageup" => (0x21, "PageUp".to_string()),
                    "pgdn" | "pagedown" => (0x22, "PageDown".to_string()),
                    "pause" | "break" => (0x13, "Pause".to_string()),
                    "scroll" | "scrolllock" => (0x91, "ScrollLock".to_string()),
                    "prtsc" | "printscreen" => (0x2C, "PrintScreen".to_string()),
                    "space" | "spacebar" => (0x20, "Space".to_string()),
                    "tab" => (0x09, "Tab".to_string()),
                    "enter" | "return" => (0x0D, "Enter".to_string()),
                    "esc" | "escape" => (0x1B, "Esc".to_string()),
                    "backspace" | "back" => (0x08, "Backspace".to_string()),
                    "up" => (0x26, "Up".to_string()),
                    "down" => (0x28, "Down".to_string()),
                    "left" => (0x25, "Left".to_string()),
                    "right" => (0x27, "Right".to_string()),
                    "-" | "minus" => (0xBD, "-".to_string()),
                    "=" | "plus" | "equals" => (0xBB, "=".to_string()),
                    "[" | "lbracket" => (0xDB, "[".to_string()),
                    "]" | "rbracket" => (0xDD, "]".to_string()),
                    ";" | "semicolon" => (0xBA, ";".to_string()),
                    "'" | "quote" => (0xDE, "'".to_string()),
                    "," | "comma" => (0xBC, ",".to_string()),
                    "." | "period" => (0xBE, ".".to_string()),
                    "/" | "slash" => (0xBF, "/".to_string()),
                    "\\" | "backslash" => (0xDC, "\\".to_string()),
                    "`" | "tilde" | "grave" | "backtick" => (0xC0, "`".to_string()),
                    other if other.len() == 1 => {
                        let ch = other.as_bytes()[0];
                        match ch {
                            b'a'..=b'z' => (ch.to_ascii_uppercase() as u16, (ch.to_ascii_uppercase() as char).to_string()),
                            b'0'..=b'9' => (ch as u16, (ch as char).to_string()),
                            _ => return Err(format!("Unsupported key '{}' in '{}'", raw_tok, combo)),
                        }
                    }
                    _ => return Err(format!("Unknown key '{}' in '{}'", raw_tok, combo)),
                };
                key_vk = Some(vk);
                key_name = Some(canon);
            }
        }
    }

    let vk = key_vk.ok_or_else(|| format!("No main key specified in '{}'", combo))?;
    let mut modifiers = Vec::new();
    let mut parts = Vec::new();
    if has_ctrl {
        modifiers.push(0x11); // VK_CONTROL
        parts.push("Ctrl".to_string());
    }
    if has_alt {
        modifiers.push(0x12); // VK_MENU
        parts.push("Alt".to_string());
    }
    if has_shift {
        modifiers.push(0x10); // VK_SHIFT
        parts.push("Shift".to_string());
    }
    if has_win {
        modifiers.push(0x5B); // VK_LWIN
        parts.push("Win".to_string());
    }
    parts.push(key_name.unwrap_or_default());

    Ok(ParsedHotkey {
        modifiers,
        key_vk: vk,
        canonical: parts.join("+"),
    })
}

/// Simulates a hardware-scancode + virtual-key hotkey press (held ~50ms on a background thread)
/// via Win32 `SendInput` so external apps like Voicemod / Soundpad trigger soundboard SFX even while VRChat has focus.
pub fn simulate_hotkey_press(combo: &str) -> Result<String, String> {
    let parsed = parse_hotkey_combo(combo)?;
    let canon = parsed.canonical.clone();

    #[cfg(windows)]
    {
        std::thread::spawn(move || {
            use windows_sys::Win32::UI::Input::KeyboardAndMouse::{
                MapVirtualKeyW, SendInput, INPUT, INPUT_0, INPUT_KEYBOARD, KEYBDINPUT,
                KEYEVENTF_EXTENDEDKEY, KEYEVENTF_KEYUP, MAPVK_VK_TO_VSC,
            };

            fn make_kbd_input(vk: u16, up: bool) -> INPUT {
                let scan = unsafe { MapVirtualKeyW(vk as u32, MAPVK_VK_TO_VSC) } as u16;
                let extended = matches!(
                    vk,
                    0x21 | 0x22 | 0x23 | 0x24 | 0x25 | 0x26 | 0x27 | 0x28 | 0x2C | 0x2D | 0x2E
                        | 0x5B | 0x5C | 0x6F | 0xA3 | 0xA5
                );
                let mut flags = 0u32;
                if extended {
                    flags |= KEYEVENTF_EXTENDEDKEY;
                }
                if up {
                    flags |= KEYEVENTF_KEYUP;
                }
                INPUT {
                    r#type: INPUT_KEYBOARD,
                    Anonymous: INPUT_0 {
                        ki: KEYBDINPUT {
                            wVk: vk,
                            wScan: scan,
                            dwFlags: flags,
                            time: 0,
                            dwExtraInfo: 0,
                        },
                    },
                }
            }

            let mut down_seq: Vec<INPUT> = parsed
                .modifiers
                .iter()
                .map(|&m| make_kbd_input(m, false))
                .collect();
            down_seq.push(make_kbd_input(parsed.key_vk, false));

            let mut up_seq: Vec<INPUT> = vec![make_kbd_input(parsed.key_vk, true)];
            for &m in parsed.modifiers.iter().rev() {
                up_seq.push(make_kbd_input(m, true));
            }

            unsafe {
                let sz = std::mem::size_of::<INPUT>() as i32;
                let _ = SendInput(down_seq.len() as u32, down_seq.as_ptr(), sz);
            }
            // Brief hold ensures Voicemod / Soundpad low-level keyboard & audio hooks register the chord
            std::thread::sleep(std::time::Duration::from_millis(50));
            unsafe {
                let sz = std::mem::size_of::<INPUT>() as i32;
                let _ = SendInput(up_seq.len() as u32, up_seq.as_ptr(), sz);
            }
        });
        Ok(canon)
    }

    #[cfg(not(windows))]
    {
        let _ = parsed;
        Err("Voicemod hotkey SendInput simulation is only supported on Windows.".to_string())
    }
}

/// Assigns a spawned child process into a Windows Job Object configured with
/// `JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE` so the OS automatically terminates it
/// (and any grandchildren like `whisper-cli.exe`) if Angel Vision exits or crashes.
pub fn attach_child_to_kill_job(child: &std::process::Child) -> bool {
    #[cfg(windows)]
    {
        use std::os::windows::io::AsRawHandle;
        use std::sync::OnceLock;
        use windows_sys::Win32::Foundation::HANDLE;
        use windows_sys::Win32::System::JobObjects::{
            AssignProcessToJobObject, CreateJobObjectW, JobObjectExtendedLimitInformation,
            SetInformationJobObject, JOBOBJECT_EXTENDED_LIMIT_INFORMATION,
            JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE,
        };

        struct JobHolder(isize);
        static KILL_JOB: OnceLock<Option<JobHolder>> = OnceLock::new();

        let holder = KILL_JOB.get_or_init(|| unsafe {
            let job = CreateJobObjectW(std::ptr::null(), std::ptr::null());
            if job.is_null() {
                return None;
            }
            let mut info: JOBOBJECT_EXTENDED_LIMIT_INFORMATION = std::mem::zeroed();
            info.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
            let ok = SetInformationJobObject(
                job,
                JobObjectExtendedLimitInformation,
                &info as *const _ as *const _,
                std::mem::size_of::<JOBOBJECT_EXTENDED_LIMIT_INFORMATION>() as u32,
            );
            if ok == 0 {
                return None;
            }
            Some(JobHolder(job as isize))
        });

        if let Some(h) = holder {
            let child_h = child.as_raw_handle() as HANDLE;
            let ok = unsafe { AssignProcessToJobObject(h.0 as HANDLE, child_h) };
            return ok != 0;
        }
        false
    }
    #[cfg(not(windows))]
    {
        let _ = child;
        false
    }
}

/// Force-kills a spawned worker process and any subprocesses it launched (`whisper-cli.exe`, etc.).
pub fn kill_process_tree(pid: u32) {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        let _ = Command::new("taskkill")
            .args(["/PID", &pid.to_string(), "/T", "/F"])
            .stdin(std::process::Stdio::null())
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .creation_flags(CREATE_NO_WINDOW)
            .status();
    }
    #[cfg(not(windows))]
    {
        let _ = pid;
    }
}

/// Process-lifetime handle guard preventing duplicate simultaneous desktop launches
/// from contending over SQLite locks and VRChat rate limits.
pub struct SingleInstanceGuard {
    #[cfg(windows)]
    handle: windows_sys::Win32::Foundation::HANDLE,
}

#[cfg(windows)]
impl Drop for SingleInstanceGuard {
    fn drop(&mut self) {
        if !self.handle.is_null() {
            unsafe {
                windows_sys::Win32::Foundation::CloseHandle(self.handle);
            }
        }
    }
}

/// Acquires a named OS single-instance mutex; if another instance is already running,
/// brings its main window to the foreground and returns `None`.
pub fn acquire_single_instance(mutex_name: &str) -> Option<SingleInstanceGuard> {
    #[cfg(windows)]
    {
        use std::ffi::OsString;
        use std::os::windows::ffi::{OsStrExt, OsStringExt};
        use windows_sys::Win32::Foundation::{
            CloseHandle, GetLastError, ERROR_ALREADY_EXISTS, HWND, LPARAM,
        };
        use windows_sys::Win32::System::Threading::{CreateMutexW, GetCurrentProcessId};
        use windows_sys::Win32::UI::WindowsAndMessaging::{
            EnumWindows, GetWindowTextW, GetWindowThreadProcessId, IsWindowVisible,
            SetForegroundWindow, ShowWindow, SW_RESTORE,
        };

        let wide: Vec<u16> = std::ffi::OsStr::new(mutex_name)
            .encode_wide()
            .chain(std::iter::once(0))
            .collect();
        unsafe {
            let h = CreateMutexW(std::ptr::null(), 0, wide.as_ptr());
            if h.is_null() {
                return Some(SingleInstanceGuard {
                    handle: std::ptr::null_mut(),
                });
            }
            if GetLastError() == ERROR_ALREADY_EXISTS {
                let _ = CloseHandle(h);
                struct FocusCtx {
                    self_pid: u32,
                }
                unsafe extern "system" fn focus_existing_cb(hwnd: HWND, lparam: LPARAM) -> i32 {
                    let ctx = &*(lparam as *const FocusCtx);
                    let mut pid = 0u32;
                    GetWindowThreadProcessId(hwnd, &mut pid);
                    if pid == ctx.self_pid || IsWindowVisible(hwnd) == 0 {
                        return 1;
                    }
                    let mut buf = [0u16; 128];
                    let len = GetWindowTextW(hwnd, buf.as_mut_ptr(), buf.len() as i32);
                    if len > 0 {
                        let t = OsString::from_wide(&buf[..len as usize]).to_string_lossy().to_string();
                        if t == "Angel Vision" {
                            let _ = ShowWindow(hwnd, SW_RESTORE);
                            let _ = SetForegroundWindow(hwnd);
                            return 0;
                        }
                    }
                    1
                }
                let ctx = FocusCtx {
                    self_pid: GetCurrentProcessId(),
                };
                EnumWindows(Some(focus_existing_cb), &ctx as *const _ as isize);
                return None;
            }
            Some(SingleInstanceGuard { handle: h })
        }
    }
    #[cfg(not(windows))]
    {
        let _ = mutex_name;
        Some(SingleInstanceGuard {})
    }
}
