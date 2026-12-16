use crate::models::LivePlayer;
use serde::Deserialize;
use std::collections::HashSet;
use std::path::PathBuf;
use std::io::{BufRead, BufReader, Write};
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::{
    atomic::{AtomicBool, Ordering},
    Arc, Mutex,
};
use std::thread;

#[derive(Debug, Clone, Deserialize)]
pub struct OcrTextLine {
    pub text: String,
    #[serde(default)]
    pub x: i32,
    #[serde(default)]
    pub y: i32,
    #[serde(default)]
    pub w: i32,
    #[serde(default)]
    pub h: i32,
    #[serde(default)]
    pub pass: String,
}

#[derive(Debug, Clone)]
pub struct ExtractedOcrMessage {
    pub display_name: String,
    pub user_id: Option<String>,
    pub user_key: String,
    pub message: String,
    pub pass: String,
}

#[derive(Debug, Clone)]
pub enum OcrEvent {
    Status(String),
    ScanResult {
        mode: String,
        lines: Vec<OcrTextLine>,
        skipped_reason: Option<String>,
    },
}

struct OcrWorkerHandle {
    stop_flag: Arc<AtomicBool>,
    child: Arc<Mutex<Option<Child>>>,
    stdin: Arc<Mutex<Option<ChildStdin>>>,
    script_path: PathBuf,
}

impl OcrWorkerHandle {
    fn send_cmd(&self, cmd: &str) -> bool {
        if let Ok(mut guard) = self.stdin.lock() {
            if let Some(ref mut inp) = *guard {
                if writeln!(inp, "{}", cmd).is_ok() {
                    let _ = inp.flush();
                    return true;
                }
            }
        }
        false
    }

    fn stop(&self) {
        self.stop_flag.store(true, Ordering::Relaxed);
        let _ = self.send_cmd("QUIT");
        if let Ok(mut guard) = self.stdin.lock() {
            let _ = guard.take();
        }
        if let Ok(mut guard) = self.child.lock() {
            if let Some(mut ch) = guard.take() {
                crate::win32::kill_process_tree(ch.id());
                let _ = ch.kill();
                let _ = ch.wait();
            }
        }
        let _ = std::fs::remove_file(&self.script_path);
    }
}

impl Drop for OcrWorkerHandle {
    fn drop(&mut self) {
        self.stop();
    }
}

pub struct OcrHub {
    tx: Sender<OcrEvent>,
    rx: Receiver<OcrEvent>,
    worker: Option<OcrWorkerHandle>,
    scan_in_flight: Arc<AtomicBool>,
    last_scan_started: Option<std::time::Instant>,
    last_mode_requested: String,
}

impl OcrHub {
    pub fn new() -> Self {
        let (tx, rx) = mpsc::channel();
        Self {
            tx,
            rx,
            worker: None,
            scan_in_flight: Arc::new(AtomicBool::new(false)),
            last_scan_started: None,
            last_mode_requested: "vrct_bubble".to_string(),
        }
    }

    pub fn is_running(&self) -> bool {
        self.worker.is_some()
    }

    pub fn start(&mut self) {
        if self.worker.is_some() {
            return;
        }
        self.scan_in_flight.store(false, Ordering::Relaxed);
        if let Some(h) = spawn_ocr_worker(self.tx.clone(), self.scan_in_flight.clone()) {
            self.worker = Some(h);
            let _ = self.tx.send(OcrEvent::Status(
                "Windows WinRT OCR worker started (BelowNormal CPU)".to_string(),
            ));
        } else {
            let _ = self.tx.send(OcrEvent::Status(
                "Windows WinRT OCR worker unavailable on this host".to_string(),
            ));
        }
    }

    pub fn stop(&mut self) {
        if let Some(h) = self.worker.take() {
            h.stop();
            self.scan_in_flight.store(false, Ordering::Relaxed);
            let _ = self.tx.send(OcrEvent::Status("Chat OCR stopped".to_string()));
        }
    }

    pub fn request_scan(&mut self, mode: &str, region: &str, zoom: f32) -> bool {
        self.request_scan_ex(mode, region, zoom, false)
    }

    pub fn request_scan_force(&mut self, mode: &str, region: &str, zoom: f32) -> bool {
        self.request_scan_ex(mode, region, zoom, true)
    }

    fn request_scan_ex(&mut self, mode: &str, region: &str, zoom: f32, force: bool) -> bool {
        let Some(ref h) = self.worker else {
            return false;
        };
        if self.scan_in_flight.load(Ordering::SeqCst) {
            let timed_out = self
                .last_scan_started
                .map(|t| t.elapsed().as_secs() >= 12)
                .unwrap_or(false);
            if timed_out {
                self.scan_in_flight.store(false, Ordering::SeqCst);
            } else {
                return false;
            }
        }
        if self.scan_in_flight.swap(true, Ordering::SeqCst) {
            return false;
        }
        self.last_scan_started = Some(std::time::Instant::now());
        self.last_mode_requested = mode.to_string();
        let safe_region = match region {
            "center" | "upper_horizon" | "wide_horizon" | "left_horizon" | "right_horizon" => {
                region
            }
            _ => "upper_horizon",
        };
        let safe_zoom = zoom.clamp(1.5, 4.5);
        let mut cmd = match mode {
            "short_range" => "SCAN".to_string(),
            "long_range" => format!("SCAN_LONG {} {:.2}", safe_region, safe_zoom),
            _ => "SCAN_VRCT".to_string(),
        };
        if force {
            cmd.push_str(" FORCE");
        }
        if !h.send_cmd(&cmd) {
            self.scan_in_flight.store(false, Ordering::Relaxed);
            self.stop();
            return false;
        }
        true
    }

    pub fn poll_events(&self) -> Vec<OcrEvent> {
        self.rx.try_iter().collect()
    }
}

/// Filters out common VRChat UI chrome, FPS counters, clocks, and short OCR artifacts.
pub fn is_ui_noise(raw: &str) -> bool {
    let t = raw.trim();
    if t.len() < 3 {
        return true;
    }
    let alpha_cnt = t.chars().filter(|c| c.is_alphanumeric()).count();
    if alpha_cnt < 2 {
        return true;
    }
    let low = t.to_ascii_lowercase();
    const EXACT_NOISE: &[&str] = &[
        "launch pad",
        "quick menu",
        "settings",
        "worlds",
        "avatars",
        "social",
        "safety",
        "camera",
        "emojis",
        "stickers",
        "expressions",
        "audio",
        "notifications",
        "respawn",
        "go home",
        "wings",
        "here",
        "mute",
        "unmute",
        "invite",
        "join",
        "friends",
        "online",
        "offline",
        "active",
        "busy",
        "join me",
        "ask me",
        "trusted user",
        "known user",
        "new user",
        "visitor",
        "vrchat",
        "vrc+",
    ];
    if EXACT_NOISE.iter().any(|n| low == *n) {
        return true;
    }
    if low.starts_with("fps:") || low.starts_with("ping:") || low.ends_with(" fps") || low.ends_with(" ms") {
        return true;
    }
    // Pure clock like "12:34" or "12:34 PM"
    let stripped: String = low.chars().filter(|c| !c.is_whitespace()).collect();
    if stripped.len() <= 7
        && stripped.contains(':')
        && stripped
            .chars()
            .all(|c| c.is_ascii_digit() || c == ':' || c == 'a' || c == 'p' || c == 'm')
    {
        return true;
    }
    false
}

/// Deduplicates OCR lines across multi-pass (1x / mid_2x / tele_3x) scans.
pub fn dedupe_ocr_lines(lines: Vec<OcrTextLine>) -> Vec<OcrTextLine> {
    let mut out: Vec<OcrTextLine> = Vec::new();
    let mut seen: HashSet<String> = HashSet::new();
    for mut line in lines {
        let cleaned = line.text.split_whitespace().collect::<Vec<_>>().join(" ");
        if is_ui_noise(&cleaned) {
            continue;
        }
        let key = cleaned.to_ascii_lowercase();
        if seen.contains(&key) {
            continue;
        }
        // Skip substring duplicates when a longer reading already captured this exact phrase
        if out.iter().any(|existing| {
            let ex_low = existing.text.to_ascii_lowercase();
            ex_low.contains(&key) && (existing.y - line.y).abs() < 48
        }) {
            continue;
        }
        seen.insert(key);
        line.text = cleaned;
        out.push(line);
    }
    out
}

/// Finds indices of clean OCR lines that match live player nametags.
fn match_nametag_lines<'a>(
    clean_lines: &[OcrTextLine],
    players: &'a [LivePlayer],
) -> Vec<(usize, &'a LivePlayer)> {
    let mut nametag_hits: Vec<(usize, &'a LivePlayer)> = Vec::new();
    for (idx, line) in clean_lines.iter().enumerate() {
        let low = line.text.trim().to_ascii_lowercase();
        if low.len() < 3 {
            continue;
        }
        if let Some(p) = players.iter().find(|p| {
            let dn = p.display_name.trim().to_ascii_lowercase();
            !dn.is_empty() && (low == dn || (dn.len() >= 4 && low.contains(&dn) && low.len() <= dn.len() + 6))
        }) {
            nametag_hits.push((idx, p));
        }
    }
    nametag_hits
}

/// Returns keys of live players whose nametag appears in the current OCR frame (nearby / in view).
pub fn extract_visible_nametag_keys(lines: &[OcrTextLine], players: &[LivePlayer]) -> Vec<String> {
    if lines.is_empty() || players.is_empty() {
        return Vec::new();
    }
    let clean_lines = dedupe_ocr_lines(lines.to_vec());
    let hits = match_nametag_lines(&clean_lines, players);
    let mut seen = HashSet::new();
    let mut keys = Vec::new();
    for (_, p) in hits {
        if seen.insert(p.key.clone()) {
            keys.push(p.key.clone());
        }
    }
    keys
}

/// Attributes extracted OCR chat lines to a live player when a player's display name appears
/// directly above a chat bubble or as a prefix (`Name: message`), otherwise labels as OCR Chatbox.
pub fn attribute_ocr_lines_to_players(
    lines: &[OcrTextLine],
    players: &[LivePlayer],
) -> Vec<ExtractedOcrMessage> {
    if lines.is_empty() {
        return Vec::new();
    }
    let clean_lines = dedupe_ocr_lines(lines.to_vec());
    if clean_lines.is_empty() {
        return Vec::new();
    }

    let nametag_hits = match_nametag_lines(&clean_lines, players);
    let nametag_indices: HashSet<usize> = nametag_hits.iter().map(|(idx, _)| *idx).collect();

    let mut messages = Vec::new();
    for (idx, line) in clean_lines.iter().enumerate() {
        if nametag_indices.contains(&idx) {
            continue;
        }

        // Check inline "PlayerName: message" prefix first
        let mut matched_player: Option<&LivePlayer> = None;
        let mut msg_body = line.text.clone();
        if let Some((prefix, rest)) = line.text.split_once(':') {
            let pref_low = prefix.trim().to_ascii_lowercase();
            let rest_trim = rest.trim();
            if pref_low.len() >= 3 && rest_trim.len() >= 2 {
                if let Some(p) = players
                    .iter()
                    .find(|p| p.display_name.trim().to_ascii_lowercase() == pref_low)
                {
                    matched_player = Some(p);
                    msg_body = rest_trim.to_string();
                }
            }
        }

        // Otherwise check nearest spatially adjacent nametag above/near this chat bubble
        if matched_player.is_none() {
            let mut best_dist = i32::MAX;
            for (tag_idx, p) in &nametag_hits {
                let tag_line = &clean_lines[*tag_idx];
                let dx = (tag_line.x - line.x).abs();
                let dy = (line.y - tag_line.y).abs();
                if dx <= 280 && dy <= 160 {
                    let d = dx + dy * 2;
                    if d < best_dist {
                        best_dist = d;
                        matched_player = Some(*p);
                    }
                }
            }
        }

        if is_ui_noise(&msg_body) {
            continue;
        }

        if let Some(p) = matched_player {
            messages.push(ExtractedOcrMessage {
                display_name: p.display_name.clone(),
                user_id: p.user_id.clone(),
                user_key: p.key.clone(),
                message: msg_body,
                pass: line.pass.clone(),
            });
        } else {
            messages.push(ExtractedOcrMessage {
                display_name: "VRChat Chatbox (OCR)".to_string(),
                user_id: None,
                user_key: "ocr_chatbox".to_string(),
                message: msg_body,
                pass: line.pass.clone(),
            });
        }
    }

    messages
}

#[derive(Debug, Deserialize)]
struct WorkerOcrResponse {
    #[serde(default)]
    ok: bool,
    #[serde(default)]
    mode: String,
    #[serde(default)]
    skipped: Option<String>,
    #[serde(default)]
    error: Option<String>,
    #[serde(default)]
    lines: Vec<OcrTextLine>,
}

fn spawn_ocr_worker(
    tx: Sender<OcrEvent>,
    in_flight: Arc<AtomicBool>,
) -> Option<OcrWorkerHandle> {
    #[cfg(not(windows))]
    {
        let _ = (tx, in_flight);
        return None;
    }

    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;

        let script = build_windows_ocr_worker_script();
        let script_path = match crate::win32::write_powershell_temp_script("ocr_worker", &script) {
            Ok(p) => p,
            Err(e) => {
                let _ = tx.send(OcrEvent::Status(format!("OCR script temp write failed: {}", e)));
                return None;
            }
        };

        let mut child = match Command::new("powershell")
            .args([
                "-NoProfile",
                "-NonInteractive",
                "-ExecutionPolicy",
                "Bypass",
                "-File",
            ])
            .arg(&script_path)
            .env("SENTINEL_HOST_PID", std::process::id().to_string())
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .creation_flags(CREATE_NO_WINDOW)
            .spawn()
        {
            Ok(c) => c,
            Err(e) => {
                let _ = std::fs::remove_file(&script_path);
                let _ = tx.send(OcrEvent::Status(format!("OCR worker spawn failed: {}", e)));
                return None;
            }
        };
        let _ = crate::win32::attach_child_to_kill_job(&child);

        let stdin = child.stdin.take()?;
        let stdout = child.stdout.take()?;
        let stderr = child.stderr.take();
        let child_arc = Arc::new(Mutex::new(Some(child)));
        let stdin_arc = Arc::new(Mutex::new(Some(stdin)));
        let stop_flag = Arc::new(AtomicBool::new(false));
        let stop_clone = stop_flag.clone();

        if let Some(err_stream) = stderr {
            let err_tx = tx.clone();
            let err_stop = stop_flag.clone();
            let err_in_flight = in_flight.clone();
            let _ = thread::Builder::new()
                .name("vrc-chat-ocr-err".to_string())
                .spawn(move || {
                    let reader = BufReader::new(err_stream);
                    for line in reader.lines().flatten() {
                        if err_stop.load(Ordering::Relaxed) {
                            break;
                        }
                        let t = line.trim();
                        if !t.is_empty() && !t.starts_with('#') {
                            err_in_flight.store(false, Ordering::Relaxed);
                            let _ = err_tx.send(OcrEvent::Status(format!("OCR worker stderr: {}", t)));
                        }
                    }
                });
        }

        thread::Builder::new()
            .name("vrc-chat-ocr".to_string())
            .spawn(move || {
                let reader = BufReader::new(stdout);
                for line in reader.lines().flatten() {
                    if stop_clone.load(Ordering::Relaxed) {
                        break;
                    }
                    let trimmed = line.trim();
                    if trimmed.is_empty() {
                        continue;
                    }
                    if trimmed == "READY" {
                        let _ = tx.send(OcrEvent::Status(
                            "Windows WinRT OCR Ready (Short / Long / VRCT Bubble)".to_string(),
                        ));
                        continue;
                    }
                    if let Some(rest) = trimmed.strip_prefix("ERR|") {
                        in_flight.store(false, Ordering::Relaxed);
                        let _ = tx.send(OcrEvent::Status(format!("OCR Error: {}", rest)));
                        continue;
                    }
                    if trimmed.starts_with('{') {
                        in_flight.store(false, Ordering::Relaxed);
                        if let Ok(parsed) = serde_json::from_str::<WorkerOcrResponse>(trimmed) {
                            if let Some(err) = parsed.error {
                                let _ = tx.send(OcrEvent::Status(format!("OCR: {}", err)));
                            } else {
                                let _ = tx.send(OcrEvent::ScanResult {
                                    mode: if parsed.mode.is_empty() {
                                        "vrct_bubble".to_string()
                                    } else {
                                        parsed.mode
                                    },
                                    lines: if parsed.ok { parsed.lines } else { Vec::new() },
                                    skipped_reason: parsed.skipped,
                                });
                            }
                        }
                    }
                }
                in_flight.store(false, Ordering::Relaxed);
            })
            .ok()?;

        Some(OcrWorkerHandle {
            stop_flag,
            child: child_arc,
            stdin: stdin_arc,
            script_path,
        })
    }
}

#[cfg(windows)]
fn build_windows_ocr_worker_script() -> String {
    // Persistent Windows WinRT OCR worker (ports VRC Sentinel's VrcBubbleFinder + 1x/2x/3x horizon scope).
    r#"
$ErrorActionPreference = 'SilentlyContinue'
[Console]::OutputEncoding = [System.Text.Encoding]::UTF8
try { [System.Diagnostics.Process]::GetCurrentProcess().PriorityClass = 'BelowNormal' } catch {}

Add-Type -AssemblyName System.Drawing
Add-Type -AssemblyName System.Runtime.WindowsRuntime
$null = [Windows.Media.Ocr.OcrEngine, Windows.Foundation, ContentType=WindowsRuntime]
$null = [Windows.Graphics.Imaging.BitmapDecoder, Windows.Foundation, ContentType=WindowsRuntime]
$null = [Windows.Graphics.Imaging.SoftwareBitmap, Windows.Foundation, ContentType=WindowsRuntime]
$null = [Windows.Storage.Streams.InMemoryRandomAccessStream, Windows.Foundation, ContentType=WindowsRuntime]
$null = [Windows.Storage.Streams.DataWriter, Windows.Foundation, ContentType=WindowsRuntime]

Add-Type -TypeDefinition @"
using System;
using System.Collections.Generic;
using System.Drawing;
using System.Drawing.Imaging;
using System.Runtime.InteropServices;

public class VrcWinCapture {
    [StructLayout(LayoutKind.Sequential)] public struct RECT { public int Left, Top, Right, Bottom; }
    [StructLayout(LayoutKind.Sequential)] public struct POINT { public int X, Y; }
    [DllImport("user32.dll")] public static extern bool GetWindowRect(IntPtr hWnd, out RECT lpRect);
    [DllImport("user32.dll")] public static extern bool IsIconic(IntPtr hWnd);
    [DllImport("user32.dll")] public static extern IntPtr WindowFromPoint(POINT pt);
    [DllImport("user32.dll")] public static extern uint GetWindowThreadProcessId(IntPtr hWnd, out uint lpdwProcessId);
    [DllImport("user32.dll")] public static extern IntPtr GetAncestor(IntPtr hWnd, uint gaFlags);

    public static readonly uint SentinelPid = InitSentinelPid();
    private static uint InitSentinelPid() {
        uint p = 0;
        uint.TryParse(Environment.GetEnvironmentVariable("SENTINEL_HOST_PID") ?? "0", out p);
        return p;
    }

    public static bool IsWindowExposed(IntPtr targetHwnd, uint targetPid, RECT r) {
        int rw = Math.Max(1, r.Right - r.Left);
        int rh = Math.Max(1, r.Bottom - r.Top);
        double[,] pts = new double[,] {
            { 0.50, 0.42 },
            { 0.35, 0.35 },
            { 0.65, 0.35 },
            { 0.35, 0.58 },
            { 0.65, 0.58 }
        };
        for (int i = 0; i < 5; i++) {
            int px = r.Left + (int)(rw * pts[i, 0]);
            int py = r.Top + (int)(rh * pts[i, 1]);
            POINT pt = new POINT { X = px, Y = py };
            IntPtr hit = WindowFromPoint(pt);
            if (hit == IntPtr.Zero) continue;
            IntPtr root = GetAncestor(hit, 2);
            if (root == targetHwnd || hit == targetHwnd) return true;
            uint hitPid = 0;
            GetWindowThreadProcessId(root != IntPtr.Zero ? root : hit, out hitPid);
            if (hitPid == targetPid || (SentinelPid != 0 && hitPid == SentinelPid)) return true;
        }
        return false;
    }

    public static int[] ComputeFingerprint(Bitmap bmp) {
        const int gxN = 16;
        const int gyN = 10;
        int[] fp = new int[gxN * gyN];
        int idx = 0;
        for (int gy = 0; gy < gyN; gy++) {
            int y = (int)((gy + 0.5) * bmp.Height / (double)gyN);
            if (y >= bmp.Height) y = bmp.Height - 1;
            for (int gx = 0; gx < gxN; gx++) {
                int x = (int)((gx + 0.5) * bmp.Width / (double)gxN);
                if (x >= bmp.Width) x = bmp.Width - 1;
                Color c = bmp.GetPixel(x, y);
                fp[idx++] = (c.R * 3 + c.G * 6 + c.B) / 10;
            }
        }
        return fp;
    }

    public static bool HasChanged(int[] a, int[] b) {
        if (a == null || b == null || a.Length != b.Length) return true;
        int diff = 0;
        for (int i = 0; i < a.Length; i++) {
            if (Math.Abs(a[i] - b[i]) >= 6) diff++;
        }
        return diff >= 1;
    }
}

public class VrcBubbleFinder {
    public static Rectangle[] DetectBubbles(Bitmap bmp, int maxBubbles) {
        int w = bmp.Width;
        int h = bmp.Height;
        int yStart = (int)(h * 0.05);
        int yEnd = (int)(h * 0.85);
        int cell = 14;
        int cols = Math.Max(1, w / cell);
        int rows = Math.Max(1, (yEnd - yStart) / cell);

        var rect = new Rectangle(0, 0, w, h);
        var bd = bmp.LockBits(rect, ImageLockMode.ReadOnly, PixelFormat.Format32bppArgb);
        bool[,] grid = new bool[rows, cols];
        try {
            int stride = bd.Stride;
            byte[] buf = new byte[stride * h];
            Marshal.Copy(bd.Scan0, buf, 0, buf.Length);
            for (int r = 0; r < rows; r++) {
                int py0 = yStart + r * cell;
                int py1 = Math.Min(yEnd, py0 + cell);
                for (int c = 0; c < cols; c++) {
                    int px0 = c * cell;
                    int px1 = Math.Min(w, px0 + cell);
                    int darkCnt = 0, brightCnt = 0, samples = 0;
                    for (int y = py0; y < py1; y += 2) {
                        int rowOff = y * stride;
                        for (int x = px0; x < px1; x += 2) {
                            int off = rowOff + x * 4;
                            byte b = buf[off], g = buf[off + 1], rv = buf[off + 2];
                            samples++;
                            if (rv <= 80 && g <= 88 && b <= 102) darkCnt++;
                            else if ((rv * 3 + g * 6 + b) / 10 >= 168) brightCnt++;
                        }
                    }
                    if (samples > 0 && darkCnt * 100 >= samples * 48 && brightCnt >= 1) {
                        grid[r, c] = true;
                    }
                }
            }
        } finally {
            bmp.UnlockBits(bd);
        }

        bool[,] visited = new bool[rows, cols];
        var boxes = new List<Rectangle>();
        int[] dr = { -1, 1, 0, 0 };
        int[] dc = { 0, 0, -1, 1 };
        for (int r = 0; r < rows; r++) {
            for (int c = 0; c < cols; c++) {
                if (!grid[r, c] || visited[r, c]) continue;
                int minR = r, maxR = r, minC = c, maxC = c, count = 0;
                var q = new Queue<int>();
                q.Enqueue(r * cols + c);
                visited[r, c] = true;
                while (q.Count > 0) {
                    int cur = q.Dequeue();
                    int cr = cur / cols, cc = cur % cols;
                    count++;
                    if (cr < minR) minR = cr; if (cr > maxR) maxR = cr;
                    if (cc < minC) minC = cc; if (cc > maxC) maxC = cc;
                    for (int k = 0; k < 4; k++) {
                        int nr = cr + dr[k], nc = cc + dc[k];
                        if (nr >= 0 && nr < rows && nc >= 0 && nc < cols && grid[nr, nc] && !visited[nr, nc]) {
                            visited[nr, nc] = true;
                            q.Enqueue(nr * cols + nc);
                        }
                    }
                }
                int bw = (maxC - minC + 1) * cell;
                int bh = (maxR - minR + 1) * cell;
                if (count >= 4 && bw >= 64 && bh >= 22 && bw <= (int)(w * 0.65) && bh <= (int)(h * 0.35)) {
                    int x = Math.Max(0, minC * cell - 24);
                    int y = Math.Max(0, yStart + minR * cell - 42);
                    int rw = Math.Min(w - x, bw + 48);
                    int rh = Math.Min(h - y, bh + 54);
                    boxes.Add(new Rectangle(x, y, rw, rh));
                }
            }
        }
        boxes.Sort((a, b) => (b.Width * b.Height).CompareTo(a.Width * a.Height));
        if (boxes.Count > maxBubbles) boxes.RemoveRange(maxBubbles, boxes.Count - maxBubbles);
        return boxes.ToArray();
    }

    public static Bitmap EnhanceForOcr(Bitmap src, double scale) {
        int nw = Math.Max(32, (int)(src.Width * scale));
        int nh = Math.Max(24, (int)(src.Height * scale));
        var dst = new Bitmap(nw, nh, PixelFormat.Format32bppArgb);
        using (var g = Graphics.FromImage(dst)) {
            g.InterpolationMode = System.Drawing.Drawing2D.InterpolationMode.HighQualityBicubic;
            g.DrawImage(src, 0, 0, nw, nh);
        }
        var rect = new Rectangle(0, 0, nw, nh);
        var bd = dst.LockBits(rect, ImageLockMode.ReadWrite, PixelFormat.Format32bppArgb);
        try {
            int bytes = Math.Abs(bd.Stride) * nh;
            byte[] buf = new byte[bytes];
            Marshal.Copy(bd.Scan0, buf, 0, bytes);
            for (int i = 0; i < buf.Length; i += 4) {
                int luma = (buf[i + 2] * 3 + buf[i + 1] * 6 + buf[i]) / 10;
                // Smoothly invert bright-on-dark translucent VRChat chatbox text to crisp black-on-white
                int scaled = (int)((255 - luma) * 1.45 - 42.0);
                byte v = (byte)(scaled < 0 ? 0 : (scaled > 255 ? 255 : scaled));
                buf[i] = v; buf[i + 1] = v; buf[i + 2] = v; buf[i + 3] = 255;
            }
            Marshal.Copy(buf, 0, bd.Scan0, bytes);
        } finally {
            dst.UnlockBits(bd);
        }
        return dst;
    }
}
"@ -ReferencedAssemblies System.Drawing

$asTaskGeneric = ([System.WindowsRuntimeSystemExtensions].GetMethods() | Where-Object {
    $_.Name -eq 'AsTask' -and $_.GetParameters().Count -eq 1 -and $_.GetParameters()[0].ParameterType.Name -eq 'IAsyncOperation`1'
})[0]

function Await-WinRT($op, $resultType) {
    $method = $asTaskGeneric.MakeGenericMethod($resultType)
    $task = $method.Invoke($null, @($op))
    $task.Wait()
    return $task.Result
}

$ocrEngine = $null
try {
    $enLang = New-Object Windows.Globalization.Language('en-US')
    if ([Windows.Media.Ocr.OcrEngine]::IsLanguageSupported($enLang)) {
        $ocrEngine = [Windows.Media.Ocr.OcrEngine]::TryCreateFromLanguage($enLang)
    }
} catch {}
if ($null -eq $ocrEngine) {
    $ocrEngine = [Windows.Media.Ocr.OcrEngine]::TryCreateFromUserProfileLanguages()
}
if ($null -eq $ocrEngine) {
    [Console]::Out.WriteLine('ERR|No Windows WinRT OCR language pack installed')
    [Console]::Out.Flush()
    exit 1
}

function Invoke-OcrBitmap([System.Drawing.Bitmap]$bmp, [string]$passName, [int]$offX, [int]$offY, [double]$invScale) {
    $ms = New-Object System.IO.MemoryStream
    $bmp.Save($ms, [System.Drawing.Imaging.ImageFormat]::Png)
    $bytes = $ms.ToArray()
    $ms.Dispose()
    $ras = New-Object Windows.Storage.Streams.InMemoryRandomAccessStream
    $dw = New-Object Windows.Storage.Streams.DataWriter($ras)
    $dw.WriteBytes($bytes)
    $null = $dw.StoreAsync().AsTask().Result
    $dw.DetachStream() | Out-Null
    $dw.Dispose()
    $ras.Seek(0)
    $dec = Await-WinRT ([Windows.Graphics.Imaging.BitmapDecoder]::CreateAsync($ras)) ([Windows.Graphics.Imaging.BitmapDecoder])
    $sb = Await-WinRT ($dec.GetSoftwareBitmapAsync()) ([Windows.Graphics.Imaging.SoftwareBitmap])
    $res = Await-WinRT ($ocrEngine.RecognizeAsync($sb)) ([Windows.Media.Ocr.OcrResult])
    $sb.Dispose()
    $ras.Dispose()
    $out = @()
    foreach ($ln in $res.Lines) {
        $txt = $ln.Text.Trim()
        if ($txt.Length -ge 2) {
            $minX = 99999; $minY = 99999; $maxX = 0; $maxY = 0
            foreach ($w in $ln.Words) {
                $r = $w.BoundingRect
                if ($r.X -lt $minX) { $minX = $r.X }
                if ($r.Y -lt $minY) { $minY = $r.Y }
                if (($r.X + $r.Width) -gt $maxX) { $maxX = $r.X + $r.Width }
                if (($r.Y + $r.Height) -gt $maxY) { $maxY = $r.Y + $r.Height }
            }
            $out += [pscustomobject]@{
                text = $txt
                x = [int]($offX + $minX * $invScale)
                y = [int]($offY + $minY * $invScale)
                w = [int](($maxX - $minX) * $invScale)
                h = [int](($maxY - $minY) * $invScale)
                pass = $passName
            }
        }
    }
    return $out
}

function Capture-VrcWindow {
    $proc = Get-Process -Name 'VRChat' -ErrorAction SilentlyContinue | Where-Object { $_.MainWindowHandle -ne 0 } | Select-Object -First 1
    if ($null -eq $proc) { return @{ err = 'VRChat window not open' } }
    $hwnd = $proc.MainWindowHandle
    if ([VrcWinCapture]::IsIconic($hwnd)) { return @{ skip = 'minimized' } }
    $rect = New-Object VrcWinCapture+RECT
    if (-not [VrcWinCapture]::GetWindowRect($hwnd, [ref]$rect)) { return @{ err = 'GetWindowRect failed' } }
    $w = $rect.Right - $rect.Left
    $h = $rect.Bottom - $rect.Top
    if ($w -lt 320 -or $h -lt 200) { return @{ skip = 'too_small' } }
    if (-not [VrcWinCapture]::IsWindowExposed($hwnd, [uint32]$proc.Id, $rect)) {
        return @{ skip = 'occluded_privacy_guard' }
    }
    $bmp = New-Object System.Drawing.Bitmap($w, $h, [System.Drawing.Imaging.PixelFormat]::Format32bppArgb)
    $g = [System.Drawing.Graphics]::FromImage($bmp)
    $g.CopyFromScreen($rect.Left, $rect.Top, 0, 0, (New-Object System.Drawing.Size($w, $h)), [System.Drawing.CopyPixelOperation]::SourceCopy)
    $g.Dispose()
    return @{ bmp = $bmp; w = $w; h = $h }
}

$script:lastFp = $null
[Console]::Out.WriteLine('READY')
[Console]::Out.Flush()

while ($true) {
    $cmdLine = [Console]::In.ReadLine()
    if ($null -eq $cmdLine) { break }
    $cmdLine = $cmdLine.Trim()
    if ($cmdLine -eq '' -or $cmdLine -eq 'QUIT') { break }

    try {
        $parts = $cmdLine.Split(' ')
        $verb = $parts[0]
        $isForce = $parts -contains 'FORCE'
        if ($isForce) { $script:lastFp = $null }
        $cap = Capture-VrcWindow
        if ($cap.err) {
            $errText = [string]$cap.err
            $skipCode = if ($errText -like '*not open*') { 'vrchat_not_running' } else { $null }
            if ($skipCode) {
                [Console]::Out.WriteLine((@{ ok = $true; mode = $verb; skipped = $skipCode; lines = @() } | ConvertTo-Json -Compress))
            } else {
                [Console]::Out.WriteLine((@{ ok = $false; mode = $verb; error = $errText; lines = @() } | ConvertTo-Json -Compress))
            }
            [Console]::Out.Flush()
            continue
        }
        if ($cap.skip) {
            [Console]::Out.WriteLine((@{ ok = $true; mode = $verb; skipped = $cap.skip; lines = @() } | ConvertTo-Json -Compress))
            [Console]::Out.Flush()
            continue
        }

        $bmp = $cap.bmp
        $w = $cap.w; $h = $cap.h
        $fp = [VrcWinCapture]::ComputeFingerprint($bmp)
        if (-not $isForce -and -not [VrcWinCapture]::HasChanged($script:lastFp, $fp)) {
            $bmp.Dispose()
            [Console]::Out.WriteLine((@{ ok = $true; mode = $verb; skipped = 'unchanged_frame'; lines = @() } | ConvertTo-Json -Compress))
            [Console]::Out.Flush()
            continue
        }
        $script:lastFp = $fp

        $allLines = @()
        if ($verb -eq 'SCAN_VRCT') {
            $bubbles = [VrcBubbleFinder]::DetectBubbles($bmp, 4)
            foreach ($b in $bubbles) {
                $crop = $bmp.Clone($b, $bmp.PixelFormat)
                $enh = [VrcBubbleFinder]::EnhanceForOcr($crop, 2.5)
                $allLines += Invoke-OcrBitmap $enh 'vrct_bubble' $b.X $b.Y 0.4
                $enh.Dispose()
                $crop.Dispose()
            }
            # Always also run center-upper 1x + inverted 1.6x pass so colored/translucent bubbles never starve
            $rx = [int]($w * 0.10); $ry = [int]($h * 0.08); $rw = [int]($w * 0.80); $rh = [int]($h * 0.72)
            $crop1 = $bmp.Clone((New-Object System.Drawing.Rectangle($rx, $ry, $rw, $rh)), $bmp.PixelFormat)
            $allLines += Invoke-OcrBitmap $crop1 'short_range' $rx $ry 1.0
            $crop1.Dispose()

            $ex = [int]($w * 0.14); $ey = [int]($h * 0.12); $ew = [int]($w * 0.72); $eh = [int]($h * 0.56)
            $cropE = $bmp.Clone((New-Object System.Drawing.Rectangle($ex, $ey, $ew, $eh)), $bmp.PixelFormat)
            $enhC = [VrcBubbleFinder]::EnhanceForOcr($cropE, 1.6)
            $allLines += Invoke-OcrBitmap $enhC 'vrct_enh' $ex $ey 0.625
            $enhC.Dispose()
            $cropE.Dispose()
        } elseif ($verb -eq 'SCAN') {
            $rx = [int]($w * 0.08); $ry = [int]($h * 0.06); $rw = [int]($w * 0.84); $rh = [int]($h * 0.78)
            $crop = $bmp.Clone((New-Object System.Drawing.Rectangle($rx, $ry, $rw, $rh)), $bmp.PixelFormat)
            $allLines += Invoke-OcrBitmap $crop 'short_range' $rx $ry 1.0
            $crop.Dispose()

            $ex = [int]($w * 0.14); $ey = [int]($h * 0.12); $ew = [int]($w * 0.72); $eh = [int]($h * 0.58)
            $cropE = $bmp.Clone((New-Object System.Drawing.Rectangle($ex, $ey, $ew, $eh)), $bmp.PixelFormat)
            $enhC = [VrcBubbleFinder]::EnhanceForOcr($cropE, 1.8)
            $allLines += Invoke-OcrBitmap $enhC 'short_enh' $ex $ey 0.555
            $enhC.Dispose()
            $cropE.Dispose()
        } elseif ($verb -eq 'SCAN_LONG') {
            $region = if ($parts.Length -ge 2) { $parts[1] } else { 'upper_horizon' }
            $zoom = 3.0
            if ($parts.Length -ge 3) { [void][double]::TryParse($parts[2], [ref]$zoom) }
            if ($zoom -lt 1.5) { $zoom = 1.5 }; if ($zoom -gt 4.5) { $zoom = 4.5 }

            # Pass 1: 1x short-range overview
            $r1 = New-Object System.Drawing.Rectangle([int]($w * 0.10), [int]($h * 0.08), [int]($w * 0.80), [int]($h * 0.72))
            $c1 = $bmp.Clone($r1, $bmp.PixelFormat)
            $allLines += Invoke-OcrBitmap $c1 'short_1x' $r1.X $r1.Y 1.0
            $c1.Dispose()

            # Pass 2: Mid-range 2x horizon band
            $r2 = New-Object System.Drawing.Rectangle([int]($w * 0.18), [int]($h * 0.14), [int]($w * 0.64), [int]($h * 0.48))
            $c2 = $bmp.Clone($r2, $bmp.PixelFormat)
            $e2 = [VrcBubbleFinder]::EnhanceForOcr($c2, 2.0)
            $allLines += Invoke-OcrBitmap $e2 'mid_2x' $r2.X $r2.Y 0.5
            $e2.Dispose(); $c2.Dispose()

            # Pass 3: Telephoto long-range zoomable horizon scope
            $fx = 0.25; $fy = 0.15; $fw = 0.50; $fh = 0.36
            switch ($region) {
                'center'        { $fx = 0.28; $fy = 0.26; $fw = 0.44; $fh = 0.36 }
                'upper_horizon' { $fx = 0.22; $fy = 0.12; $fw = 0.56; $fh = 0.34 }
                'wide_horizon'  { $fx = 0.08; $fy = 0.18; $fw = 0.84; $fh = 0.32 }
                'left_horizon'  { $fx = 0.05; $fy = 0.16; $fw = 0.48; $fh = 0.36 }
                'right_horizon' { $fx = 0.47; $fy = 0.16; $fw = 0.48; $fh = 0.36 }
            }
            $r3 = New-Object System.Drawing.Rectangle([int]($w * $fx), [int]($h * $fy), [int]($w * $fw), [int]($h * $fh))
            $c3 = $bmp.Clone($r3, $bmp.PixelFormat)
            $e3 = [VrcBubbleFinder]::EnhanceForOcr($c3, $zoom)
            $allLines += Invoke-OcrBitmap $e3 ('tele_' + [math]::Round($zoom, 1) + 'x') $r3.X $r3.Y (1.0 / $zoom)
            $e3.Dispose(); $c3.Dispose()
        }

        $bmp.Dispose()
        $modeLabel = switch ($verb) {
            'SCAN' { 'short_range' }
            'SCAN_LONG' { 'long_range' }
            default { 'vrct_bubble' }
        }
        [Console]::Out.WriteLine((@{ ok = $true; mode = $modeLabel; lines = @($allLines) } | ConvertTo-Json -Compress -Depth 4))
        [Console]::Out.Flush()
    } catch {
        [Console]::Out.WriteLine((@{ ok = $false; mode = 'error'; error = $_.Exception.Message; lines = @() } | ConvertTo-Json -Compress))
        [Console]::Out.Flush()
    }
}
"#
    .to_string()
}
