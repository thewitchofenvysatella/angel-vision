use crate::models::{AudioDeviceItem, WhisperDownloadProgress, WhisperModelStatus};
use std::io::{BufRead, BufReader, Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::{
    atomic::{AtomicBool, Ordering},
    Arc, Mutex,
};
use std::thread;
use std::time::Duration;

pub const WHISPER_RUNTIME_ZIP_URL: &str =
    "https://github.com/ggml-org/whisper.cpp/releases/download/b5907/whisper-bin-x64.zip";
pub const WHISPER_HF_BASE_URL: &str =
    "https://huggingface.co/ggerganov/whisper.cpp/resolve/main";

#[derive(Debug, Clone, Copy)]
pub struct WhisperModelSpec {
    pub id: &'static str,
    pub label: &'static str,
    pub filename: &'static str,
    pub language_scope: &'static str,
    pub size_mb: u32,
    pub expected_bytes: u64,
    pub recommended: bool,
    pub description: &'static str,
}

pub const WHISPER_MODEL_CATALOG: &[WhisperModelSpec] = &[
    WhisperModelSpec {
        id: "tiny.en-q5_1",
        label: "Whisper Tiny EN (Q5)",
        filename: "ggml-tiny.en-q5_1.bin",
        language_scope: "English",
        size_mb: 31,
        expected_bytes: 32_166_155,
        recommended: false,
        description: "Ultra-fast quantized English model — lowest CPU/RAM load.",
    },
    WhisperModelSpec {
        id: "tiny.en",
        label: "Whisper Tiny EN",
        filename: "ggml-tiny.en.bin",
        language_scope: "English",
        size_mb: 74,
        expected_bytes: 77_704_715,
        recommended: false,
        description: "Full-precision Tiny English model — quick everyday lobby hearing.",
    },
    WhisperModelSpec {
        id: "base.en-q5_1",
        label: "Whisper Base EN (Q5)",
        filename: "ggml-base.en-q5_1.bin",
        language_scope: "English",
        size_mb: 57,
        expected_bytes: 59_721_011,
        recommended: true,
        description: "Best speed/accuracy balance on CPU — quantized VRCT Base equivalent.",
    },
    WhisperModelSpec {
        id: "base.en",
        label: "Whisper Base EN",
        filename: "ggml-base.en.bin",
        language_scope: "English",
        size_mb: 141,
        expected_bytes: 147_964_211,
        recommended: false,
        description: "Full-precision Base English model — matches VRCT default whisper/base.",
    },
    WhisperModelSpec {
        id: "small.en-q5_1",
        label: "Whisper Small EN (Q5)",
        filename: "ggml-small.en-q5_1.bin",
        language_scope: "English",
        size_mb: 181,
        expected_bytes: 190_098_681,
        recommended: false,
        description: "High accuracy English for noisy VRChat lobbies (CPU-friendly Q5).",
    },
    WhisperModelSpec {
        id: "small.en",
        label: "Whisper Small EN",
        filename: "ggml-small.en.bin",
        language_scope: "English",
        size_mb: 465,
        expected_bytes: 487_614_201,
        recommended: false,
        description: "Full-precision Small English model — strong accuracy on slang & names.",
    },
    WhisperModelSpec {
        id: "medium.en-q5_0",
        label: "Whisper Medium EN (Q5)",
        filename: "ggml-medium.en-q5_0.bin",
        language_scope: "English",
        size_mb: 514,
        expected_bytes: 539_225_533,
        recommended: false,
        description: "Heavyweight English accuracy — best if you have spare CPU headroom.",
    },
    WhisperModelSpec {
        id: "small-q5_1",
        label: "Whisper Small Multi (Q5)",
        filename: "ggml-small-q5_1.bin",
        language_scope: "Multilingual (99 langs)",
        size_mb: 181,
        expected_bytes: 190_085_487,
        recommended: false,
        description: "99 languages + built-in Translate-to-English mode (JP/ES/DE/KR -> EN).",
    },
    WhisperModelSpec {
        id: "large-v3-turbo-q5_0",
        label: "Whisper Large-v3 Turbo (Q5)",
        filename: "ggml-large-v3-turbo-q5_0.bin",
        language_scope: "Multilingual (99 langs)",
        size_mb: 547,
        expected_bytes: 574_041_195,
        recommended: false,
        description: "Top-tier multilingual & English model — fast Turbo decoder.",
    },
];

pub fn find_whisper_spec(model_id: &str) -> Option<&'static WhisperModelSpec> {
    WHISPER_MODEL_CATALOG
        .iter()
        .find(|m| m.id.eq_ignore_ascii_case(model_id))
}

pub fn whisper_model_download_url(spec: &WhisperModelSpec) -> String {
    format!("{}/{}", WHISPER_HF_BASE_URL, spec.filename)
}

pub fn whisper_root_dir() -> PathBuf {
    let appdata = std::env::var("APPDATA").unwrap_or_else(|_| ".".to_string());
    let new_dir = PathBuf::from(&appdata).join("angel-vision").join("whisper");
    let old_dir = PathBuf::from(&appdata).join("vrc-sentinel-rs").join("whisper");
    if !new_dir.exists() && old_dir.exists() {
        old_dir
    } else {
        new_dir
    }
}

pub fn whisper_bin_dir() -> PathBuf {
    whisper_root_dir().join("bin")
}

pub fn whisper_models_dir() -> PathBuf {
    whisper_root_dir().join("models")
}

pub fn find_whisper_cli_exe() -> Option<PathBuf> {
    let bin = whisper_bin_dir();
    let candidates = [
        bin.join("whisper-cli.exe"),
        bin.join("Release").join("whisper-cli.exe"),
        bin.join("main.exe"),
    ];
    for c in candidates {
        if c.is_file() {
            return Some(c);
        }
    }
    // Search 1 subfolder deep inside bin/ in case zip extracted a versioned folder
    if let Ok(entries) = std::fs::read_dir(&bin) {
        for ent in entries.flatten() {
            let p = ent.path();
            if p.is_dir() {
                let cli = p.join("whisper-cli.exe");
                if cli.is_file() {
                    return Some(cli);
                }
            }
        }
    }
    None
}

pub fn is_whisper_runtime_installed() -> bool {
    find_whisper_cli_exe().is_some()
}

pub fn whisper_model_path(model_id: &str) -> Option<PathBuf> {
    let spec = find_whisper_spec(model_id)?;
    Some(whisper_models_dir().join(spec.filename))
}

pub fn list_whisper_model_statuses() -> Vec<WhisperModelStatus> {
    let dir = whisper_models_dir();
    WHISPER_MODEL_CATALOG
        .iter()
        .map(|spec| {
            let p = dir.join(spec.filename);
            let installed_bytes = std::fs::metadata(&p).map(|m| m.len()).unwrap_or(0);
            let installed = installed_bytes >= 10_000_000;
            WhisperModelStatus {
                id: spec.id.to_string(),
                label: spec.label.to_string(),
                filename: spec.filename.to_string(),
                language_scope: spec.language_scope.to_string(),
                size_mb: spec.size_mb,
                recommended: spec.recommended,
                description: spec.description.to_string(),
                installed,
                installed_bytes,
            }
        })
        .collect()
}

pub fn delete_whisper_model_file(model_id: &str) -> Result<(), String> {
    let p = whisper_model_path(model_id).ok_or_else(|| format!("Unknown model '{}'", model_id))?;
    if p.exists() {
        std::fs::remove_file(&p).map_err(|e| format!("Failed to delete model: {}", e))?;
    }
    Ok(())
}

/// Filters common Whisper silence/non-speech hallucinations so empty noise never triggers false alerts.
pub fn clean_whisper_transcript(raw: &str) -> Option<String> {
    let mut s = raw
        .lines()
        .map(|l| l.trim())
        .filter(|l| !l.is_empty())
        .collect::<Vec<_>>()
        .join(" ");
    s = s.trim().to_string();
    if s.is_empty() {
        return None;
    }
    let low = s.to_ascii_lowercase();
    if (low.starts_with('[') && low.ends_with(']'))
        || (low.starts_with('(') && low.ends_with(')'))
        || (low.starts_with('*') && low.ends_with('*'))
    {
        return None;
    }
    let blocked = [
        "[blank_audio]",
        "(blank audio)",
        "[silence]",
        "(silence)",
        "[music]",
        "(music)",
        "[applause]",
        "(applause)",
        "[laughter]",
        "(laughter)",
        "thank you.",
        "thanks for watching!",
        "thank you for watching.",
        "thank you for watching!",
        "you",
        "bye.",
        "...",
    ];
    if blocked.iter().any(|b| low == *b) {
        return None;
    }
    // Strip inline [BLANK_AUDIO] / (music) markers
    let cleaned = s
        .replace("[BLANK_AUDIO]", "")
        .replace("[blank_audio]", "")
        .replace("[SILENCE]", "")
        .replace("(music)", "")
        .replace("[Music]", "")
        .trim()
        .to_string();
    if cleaned.chars().filter(|c| c.is_alphanumeric()).count() < 2 {
        return None;
    }
    Some(cleaned)
}

#[derive(Clone)]
pub struct WhisperDownloadManager {
    progress: Arc<Mutex<WhisperDownloadProgress>>,
    cancel_flag: Arc<AtomicBool>,
}

impl WhisperDownloadManager {
    pub fn new() -> Self {
        Self {
            progress: Arc::new(Mutex::new(WhisperDownloadProgress::default())),
            cancel_flag: Arc::new(AtomicBool::new(false)),
        }
    }

    pub fn snapshot(&self) -> WhisperDownloadProgress {
        self.progress.lock().unwrap().clone()
    }

    pub fn cancel(&self) {
        self.cancel_flag.store(true, Ordering::SeqCst);
    }

    pub fn start_download(&self, model_id: String, on_complete: Arc<dyn Fn(String) + Send + Sync>) {
        let Some(spec) = find_whisper_spec(&model_id) else {
            if let Ok(mut p) = self.progress.lock() {
                p.active = false;
                p.error = Some(format!("Unknown Whisper model '{}'", model_id));
            }
            return;
        };

        {
            let mut p = self.progress.lock().unwrap();
            if p.active {
                return;
            }
            self.cancel_flag.store(false, Ordering::SeqCst);
            *p = WhisperDownloadProgress {
                active: true,
                target_id: Some(spec.id.to_string()),
                stage: "Preparing download...".to_string(),
                bytes_done: 0,
                bytes_total: spec.expected_bytes,
                percent: 0.0,
                error: None,
            };
        }

        let prog = self.progress.clone();
        let cancel = self.cancel_flag.clone();
        thread::Builder::new()
            .name("vrc-whisper-dl".to_string())
            .spawn(move || {
                let res = perform_whisper_download(spec, &prog, &cancel);
                match res {
                    Ok(()) => {
                        if let Ok(mut p) = prog.lock() {
                            p.active = false;
                            p.percent = 100.0;
                            p.stage = format!("Installed {} cleanly!", spec.label);
                            p.error = None;
                        }
                        on_complete(spec.id.to_string());
                    }
                    Err(err) => {
                        if let Ok(mut p) = prog.lock() {
                            p.active = false;
                            p.stage = "Download stopped".to_string();
                            p.error = Some(err);
                        }
                    }
                }
            })
            .ok();
    }
}

fn build_dl_agent() -> ureq::Agent {
    let tls = ureq::tls::TlsConfig::builder()
        .provider(ureq::tls::TlsProvider::NativeTls)
        .build();
    ureq::Agent::config_builder()
        .tls_config(tls)
        .timeout_connect(Some(Duration::from_secs(20)))
        .timeout_recv_response(Some(Duration::from_secs(30)))
        .timeout_recv_body(Some(Duration::from_secs(600)))
        .max_redirects(8)
        .build()
        .into()
}

fn stream_download_to_file(
    agent: &ureq::Agent,
    url: &str,
    dest: &Path,
    expected_bytes: u64,
    stage_label: &str,
    prog: &Arc<Mutex<WhisperDownloadProgress>>,
    cancel: &Arc<AtomicBool>,
) -> Result<(), String> {
    if let Some(parent) = dest.parent() {
        std::fs::create_dir_all(parent).map_err(|e| format!("Create dir failed: {}", e))?;
    }
    let part_path = dest.with_extension("part");
    let _ = std::fs::remove_file(&part_path);

    if let Ok(mut p) = prog.lock() {
        p.stage = stage_label.to_string();
        p.bytes_done = 0;
        p.bytes_total = expected_bytes;
        p.percent = 0.0;
    }

    let resp = agent
        .get(url)
        .header("User-Agent", "VRC-Sentinel-RS/0.1 (Windows)")
        .call()
        .map_err(|e| format!("HTTP request failed: {}", e))?;

    let content_len = resp
        .headers()
        .get("content-length")
        .and_then(|v| v.to_str().ok())
        .and_then(|s| s.parse::<u64>().ok())
        .unwrap_or(expected_bytes);

    let mut reader = resp.into_body().into_reader();
    let mut file =
        std::fs::File::create(&part_path).map_err(|e| format!("Create file failed: {}", e))?;
    let mut buf = [0u8; 65536];
    let mut done: u64 = 0;

    loop {
        if cancel.load(Ordering::SeqCst) {
            drop(file);
            let _ = std::fs::remove_file(&part_path);
            return Err("Download cancelled by user".to_string());
        }
        let n = reader
            .read(&mut buf)
            .map_err(|e| format!("Download read error: {}", e))?;
        if n == 0 {
            break;
        }
        file.write_all(&buf[..n])
            .map_err(|e| format!("Disk write error: {}", e))?;
        done += n as u64;
        if let Ok(mut p) = prog.lock() {
            p.bytes_done = done;
            p.bytes_total = content_len.max(done);
            p.percent = if p.bytes_total > 0 {
                (done as f32 / p.bytes_total as f32 * 100.0).clamp(0.0, 100.0)
            } else {
                0.0
            };
        }
    }
    file.flush().map_err(|e| format!("Flush error: {}", e))?;
    drop(file);

    if done < 500_000 {
        let _ = std::fs::remove_file(&part_path);
        return Err(format!("Downloaded file too small ({} bytes)", done));
    }

    if dest.exists() {
        let _ = std::fs::remove_file(dest);
    }
    std::fs::rename(&part_path, dest).map_err(|e| format!("Finalize file failed: {}", e))?;
    Ok(())
}

fn perform_whisper_download(
    spec: &WhisperModelSpec,
    prog: &Arc<Mutex<WhisperDownloadProgress>>,
    cancel: &Arc<AtomicBool>,
) -> Result<(), String> {
    let agent = build_dl_agent();

    // 1. Ensure native whisper.cpp Windows x64 runtime (whisper-cli.exe + DLLs) is installed
    if !is_whisper_runtime_installed() {
        let bin_dir = whisper_bin_dir();
        let zip_path = whisper_root_dir().join("whisper-bin-x64.zip");
        stream_download_to_file(
            &agent,
            WHISPER_RUNTIME_ZIP_URL,
            &zip_path,
            9_168_428,
            "Downloading whisper.cpp runtime (9 MB)...",
            prog,
            cancel,
        )?;
        if let Ok(mut p) = prog.lock() {
            p.stage = "Extracting whisper.cpp runtime...".to_string();
        }
        extract_zip_windows(&zip_path, &bin_dir)?;
        let _ = std::fs::remove_file(&zip_path);
        if !is_whisper_runtime_installed() {
            return Err("whisper-cli.exe not found after extracting runtime archive".to_string());
        }
    }

    // 2. Download the requested GGML model weights from Hugging Face
    let model_dest = whisper_models_dir().join(spec.filename);
    let url = whisper_model_download_url(spec);
    stream_download_to_file(
        &agent,
        &url,
        &model_dest,
        spec.expected_bytes,
        &format!("Downloading {} ({} MB)...", spec.label, spec.size_mb),
        prog,
        cancel,
    )?;

    Ok(())
}

fn extract_zip_windows(zip_path: &Path, dest_dir: &Path) -> Result<(), String> {
    std::fs::create_dir_all(dest_dir).map_err(|e| format!("Create bin dir failed: {}", e))?;
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        let z = zip_path.to_string_lossy().replace('\'', "''");
        let d = dest_dir.to_string_lossy().replace('\'', "''");
        let cmd = format!(
            "Expand-Archive -LiteralPath '{}' -DestinationPath '{}' -Force",
            z, d
        );
        let out = Command::new("powershell")
            .args(["-NoProfile", "-ExecutionPolicy", "Bypass", "-Command", &cmd])
            .creation_flags(CREATE_NO_WINDOW)
            .output()
            .map_err(|e| format!("Extract spawn failed: {}", e))?;
        if !out.status.success() {
            let err = String::from_utf8_lossy(&out.stderr);
            return Err(format!("Extract failed: {}", err.trim()));
        }
        Ok(())
    }
    #[cfg(not(windows))]
    {
        let _ = (zip_path, dest_dir);
        Err("Windows zip extraction unavailable on this OS".to_string())
    }
}

#[derive(Debug, Clone)]
pub struct SpeechRunConfig {
    pub engine: String, // "whisper" | "windows"
    pub locale: String,
    pub whisper_model_id: String,
    pub whisper_translate_to_en: bool,
    pub whisper_vad_threshold: u8,
    pub whisper_silence_ms: u32,
    pub whisper_threads: u8,
    pub mic_device_id: String,
    pub speaker_device_id: String,
}

/// Enumerates active Windows WASAPI Capture (Microphone) and Render (Speaker/Headset) devices
/// so users with VR headsets, VoiceMeeter, or SteelSeries Sonar can pick the exact endpoint.
pub fn list_wasapi_audio_devices() -> (Vec<AudioDeviceItem>, Vec<AudioDeviceItem>) {
    #[cfg(not(windows))]
    {
        return (Vec::new(), Vec::new());
    }
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;

        let script = r#"
$ErrorActionPreference = 'Stop'
[Console]::OutputEncoding = [System.Text.Encoding]::UTF8
$cs = @'
using System;
using System.Collections.Generic;
using System.Runtime.InteropServices;

[ComImport, Guid("BCDE0395-E52F-467C-8E3D-C4579291692E")] class MMDeviceEnumerator {}
[Guid("A95664D2-9614-4F35-A746-DE8DB63617E6"), InterfaceType(ComInterfaceType.InterfaceIsIUnknown)]
interface IMMDeviceEnumerator {
    [PreserveSig] int EnumAudioEndpoints(int dataFlow, int dwStateMask, out IMMDeviceCollection ppDevices);
    [PreserveSig] int GetDefaultAudioEndpoint(int dataFlow, int role, out IMMDevice ppDevice);
    [PreserveSig] int GetDevice([MarshalAs(UnmanagedType.LPWStr)] string pwstrId, out IMMDevice ppDevice);
}
[Guid("0BD7A1BE-7A1A-44DB-8397-CC5392387B5E"), InterfaceType(ComInterfaceType.InterfaceIsIUnknown)]
interface IMMDeviceCollection {
    [PreserveSig] int GetCount(out uint pcDevices);
    [PreserveSig] int Item(uint nDevice, out IMMDevice ppDevice);
}
[Guid("D666063F-1587-4E43-81F1-B948E807363F"), InterfaceType(ComInterfaceType.InterfaceIsIUnknown)]
interface IMMDevice {
    [PreserveSig] int Activate(ref Guid iid, int dwClsCtx, IntPtr pActivationParams, [MarshalAs(UnmanagedType.IUnknown)] out object ppInterface);
    [PreserveSig] int OpenPropertyStore(int stgmAccess, out IPropertyStore ppProperties);
    [PreserveSig] int GetId([MarshalAs(UnmanagedType.LPWStr)] out string ppstrId);
}
[StructLayout(LayoutKind.Sequential)]
public struct PROPERTYKEY {
    public Guid fmtid;
    public uint pid;
}
[StructLayout(LayoutKind.Explicit)]
public struct PROPVARIANT {
    [FieldOffset(0)] public ushort vt;
    [FieldOffset(8)] public IntPtr ptr;
    [FieldOffset(16)] public long pad;
}
[Guid("886d8eeb-8cf2-4446-8d02-cdba1dbdcf99"), InterfaceType(ComInterfaceType.InterfaceIsIUnknown)]
interface IPropertyStore {
    [PreserveSig] int GetCount(out uint cProps);
    [PreserveSig] int GetAt(uint iProp, out PROPERTYKEY pkey);
    [PreserveSig] int GetValue(ref PROPERTYKEY key, out PROPVARIANT pv);
}
public class AudioDevEnum {
    [DllImport("ole32.dll")] static extern int PropVariantClear(ref PROPVARIANT pvar);
    public static void PrintAll() {
        var en = (IMMDeviceEnumerator)(new MMDeviceEnumerator());
        var pk = new PROPERTYKEY { fmtid = new Guid("a45c254e-df1c-4efd-8020-67d146a850e0"), pid = 14 };
        for (int flow = 0; flow <= 1; flow++) {
            string kind = flow == 0 ? "SPK" : "MIC";
            string defId = "";
            IMMDevice defDev;
            if (en.GetDefaultAudioEndpoint(flow, 1, out defDev) == 0 && defDev != null) {
                defDev.GetId(out defId);
            }
            IMMDeviceCollection col;
            if (en.EnumAudioEndpoints(flow, 1, out col) != 0 || col == null) continue;
            uint cnt = 0;
            col.GetCount(out cnt);
            for (uint i = 0; i < cnt; i++) {
                IMMDevice dev;
                if (col.Item(i, out dev) != 0 || dev == null) continue;
                string id = "";
                dev.GetId(out id);
                string name = id;
                IPropertyStore ps;
                if (dev.OpenPropertyStore(0, out ps) == 0 && ps != null) {
                    PROPVARIANT pv;
                    if (ps.GetValue(ref pk, out pv) == 0) {
                        if (pv.vt == 31 && pv.ptr != IntPtr.Zero) {
                            name = Marshal.PtrToStringUni(pv.ptr) ?? id;
                        }
                        PropVariantClear(ref pv);
                    }
                }
                string isDef = (id == defId) ? "1" : "0";
                Console.Out.WriteLine(kind + "|" + isDef + "|" + id + "|" + name.Replace("\r","").Replace("\n",""));
            }
        }
    }
}
'@
Add-Type -TypeDefinition $cs
[AudioDevEnum]::PrintAll()
"#;
        let Ok(script_path) = crate::win32::write_powershell_temp_script("audio_enum", script) else {
            return (Vec::new(), Vec::new());
        };
        let out = Command::new("powershell")
            .args(["-NoProfile", "-ExecutionPolicy", "Bypass", "-File"])
            .arg(&script_path)
            .stdin(Stdio::null())
            .creation_flags(CREATE_NO_WINDOW)
            .output();
        let _ = std::fs::remove_file(&script_path);
        let Ok(o) = out else {
            return (Vec::new(), Vec::new());
        };
        let mut mics = Vec::new();
        let mut speakers = Vec::new();
        for line in String::from_utf8_lossy(&o.stdout).lines() {
            let parts: Vec<&str> = line.splitn(4, '|').collect();
            if parts.len() == 4 {
                let item = AudioDeviceItem {
                    id: parts[2].trim().to_string(),
                    name: parts[3].trim().to_string(),
                    is_default: parts[1] == "1",
                };
                if !item.id.is_empty() {
                    if parts[0] == "MIC" {
                        mics.push(item);
                    } else if parts[0] == "SPK" {
                        speakers.push(item);
                    }
                }
            }
        }
        (mics, speakers)
    }
}

#[derive(Debug, Clone)]
pub enum SpeechWorkerEvent {
    Status { source: String, message: String },
    AudioLevel { source: String, level: u8 },
    Hypothesis { source: String, text: String },
    Final { source: String, text: String },
}

pub struct SpeechWorkerHandle {
    stop_flag: Arc<AtomicBool>,
    child: Arc<Mutex<Option<Child>>>,
    script_path: Option<PathBuf>,
}

impl SpeechWorkerHandle {
    pub fn stop(&self) {
        self.stop_flag.store(true, Ordering::Relaxed);
        if let Ok(mut guard) = self.child.lock() {
            if let Some(mut ch) = guard.take() {
                crate::win32::kill_process_tree(ch.id());
                let _ = ch.kill();
                let _ = ch.wait();
            }
        }
        if let Some(ref p) = self.script_path {
            let _ = std::fs::remove_file(p);
        }
    }
}

impl Drop for SpeechWorkerHandle {
    fn drop(&mut self) {
        self.stop();
    }
}

pub struct SpeechEngineHub {
    tx: Sender<SpeechWorkerEvent>,
    rx: Receiver<SpeechWorkerEvent>,
    mic_handle: Option<SpeechWorkerHandle>,
    speaker_handle: Option<SpeechWorkerHandle>,
}

impl SpeechEngineHub {
    pub fn new() -> Self {
        let (tx, rx) = mpsc::channel();
        Self {
            tx,
            rx,
            mic_handle: None,
            speaker_handle: None,
        }
    }

    pub fn is_mic_running(&self) -> bool {
        self.mic_handle.is_some()
    }

    pub fn is_speaker_running(&self) -> bool {
        self.speaker_handle.is_some()
    }

    pub fn start_mic(&mut self, cfg: &SpeechRunConfig) {
        self.stop_mic();
        if let Some(h) = spawn_speech_subprocess("mic", cfg, self.tx.clone()) {
            self.mic_handle = Some(h);
        } else {
            let _ = self.tx.send(SpeechWorkerEvent::Status {
                source: "mic".to_string(),
                message: "Microphone speech recognition unavailable".to_string(),
            });
        }
    }

    pub fn stop_mic(&mut self) {
        if let Some(h) = self.mic_handle.take() {
            h.stop();
            let _ = self.tx.send(SpeechWorkerEvent::AudioLevel {
                source: "mic".to_string(),
                level: 0,
            });
        }
    }

    pub fn start_speaker(&mut self, cfg: &SpeechRunConfig) {
        self.stop_speaker();
        if let Some(h) = spawn_speech_subprocess("speaker", cfg, self.tx.clone()) {
            self.speaker_handle = Some(h);
        } else {
            let _ = self.tx.send(SpeechWorkerEvent::Status {
                source: "speaker".to_string(),
                message: "Speaker WASAPI hearing engine unavailable".to_string(),
            });
        }
    }

    pub fn stop_speaker(&mut self) {
        if let Some(h) = self.speaker_handle.take() {
            h.stop();
            let _ = self.tx.send(SpeechWorkerEvent::AudioLevel {
                source: "speaker".to_string(),
                level: 0,
            });
        }
    }

    pub fn poll_events(&self) -> Vec<SpeechWorkerEvent> {
        self.rx.try_iter().collect()
    }
}

pub fn parse_speech_worker_line(source: &str, line: &str) -> Option<SpeechWorkerEvent> {
    let trimmed = line.trim();
    if trimmed.is_empty() {
        return None;
    }
    let mut parts = trimmed.splitn(2, '|');
    let tag = parts.next()?;
    let rest = parts.next().unwrap_or("").trim();
    match tag {
        "STATUS" => Some(SpeechWorkerEvent::Status {
            source: source.to_string(),
            message: rest.to_string(),
        }),
        "LVL" => rest.parse::<u8>().ok().map(|level| SpeechWorkerEvent::AudioLevel {
            source: source.to_string(),
            level: level.min(100),
        }),
        "HYP" => {
            if rest.is_empty() {
                None
            } else {
                Some(SpeechWorkerEvent::Hypothesis {
                    source: source.to_string(),
                    text: rest.to_string(),
                })
            }
        }
        "FINAL" => clean_whisper_transcript(rest).map(|text| SpeechWorkerEvent::Final {
            source: source.to_string(),
            text,
        }),
        _ => None,
    }
}

fn spawn_speech_subprocess(
    mode: &str,
    cfg: &SpeechRunConfig,
    tx: Sender<SpeechWorkerEvent>,
) -> Option<SpeechWorkerHandle> {
    #[cfg(not(windows))]
    {
        let _ = (mode, cfg, tx);
        return None;
    }

    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;

        // Pick Local Whisper.cpp when selected & installed, otherwise gracefully fall back to Windows Speech
        let use_whisper = cfg.engine == "whisper"
            && find_whisper_cli_exe().is_some()
            && whisper_model_path(&cfg.whisper_model_id)
                .map(|p| p.is_file())
                .unwrap_or(false);

        let script = if use_whisper {
            let cli_path = find_whisper_cli_exe().unwrap();
            let model_path = whisper_model_path(&cfg.whisper_model_id).unwrap();
            build_whisper_wasapi_script(mode, &cli_path, &model_path, cfg)
        } else {
            if cfg.engine == "whisper" {
                let _ = tx.send(SpeechWorkerEvent::Status {
                    source: mode.to_string(),
                    message: format!(
                        "Whisper model '{}' not downloaded yet — using Windows Speech fallback",
                        cfg.whisper_model_id
                    ),
                });
            }
            build_windows_speech_script(mode, &cfg.locale)
        };

        let script_path = match crate::win32::write_powershell_temp_script(
            &format!("speech_{}", mode),
            &script,
        ) {
            Ok(p) => p,
            Err(e) => {
                let _ = tx.send(SpeechWorkerEvent::Status {
                    source: mode.to_string(),
                    message: format!("Speech script temp write failed: {}", e),
                });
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
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .creation_flags(CREATE_NO_WINDOW)
            .spawn()
        {
            Ok(c) => c,
            Err(e) => {
                let _ = std::fs::remove_file(&script_path);
                let _ = tx.send(SpeechWorkerEvent::Status {
                    source: mode.to_string(),
                    message: format!("Speech worker spawn failed: {}", e),
                });
                return None;
            }
        };
        let _ = crate::win32::attach_child_to_kill_job(&child);

        let stdout = child.stdout.take()?;
        let stderr = child.stderr.take();
        let child_arc = Arc::new(Mutex::new(Some(child)));
        let stop_flag = Arc::new(AtomicBool::new(false));
        let stop_clone = stop_flag.clone();
        let src_name = mode.to_string();

        if let Some(err_stream) = stderr {
            let err_tx = tx.clone();
            let err_stop = stop_flag.clone();
            let err_src = mode.to_string();
            let _ = thread::Builder::new()
                .name(format!("vrc-speech-{}-err", mode))
                .spawn(move || {
                    let reader = BufReader::new(err_stream);
                    for line in reader.lines().flatten() {
                        if err_stop.load(Ordering::Relaxed) {
                            break;
                        }
                        let t = line.trim();
                        if !t.is_empty() && !t.starts_with('#') {
                            let _ = err_tx.send(SpeechWorkerEvent::Status {
                                source: err_src.clone(),
                                message: format!("Speech worker stderr: {}", t),
                            });
                        }
                    }
                });
        }

        thread::Builder::new()
            .name(format!("vrc-speech-{}", mode))
            .spawn(move || {
                let reader = BufReader::new(stdout);
                for line in reader.lines().flatten() {
                    if stop_clone.load(Ordering::Relaxed) {
                        break;
                    }
                    if let Some(ev) = parse_speech_worker_line(&src_name, &line) {
                        if tx.send(ev).is_err() {
                            break;
                        }
                    }
                }
            })
            .ok()?;

        Some(SpeechWorkerHandle {
            stop_flag,
            child: child_arc,
            script_path: Some(script_path),
        })
    }
}

#[cfg(windows)]
fn build_whisper_wasapi_script(
    mode: &str,
    cli_path: &Path,
    model_path: &Path,
    cfg: &SpeechRunConfig,
) -> String {
    let is_speaker = mode == "speaker";
    let cli_esc = cli_path.to_string_lossy().replace('\'', "''");
    let model_esc = model_path.to_string_lossy().replace('\'', "''");
    let lang_code = if cfg.whisper_model_id.contains(".en") {
        "en".to_string()
    } else if cfg.locale.trim().is_empty() {
        "auto".to_string()
    } else {
        cfg.locale
            .split('-')
            .next()
            .unwrap_or("en")
            .to_ascii_lowercase()
    };
    let translate_flag = if cfg.whisper_translate_to_en && !cfg.whisper_model_id.contains(".en") {
        "true"
    } else {
        "false"
    };
    let vad_thresh = cfg.whisper_vad_threshold.clamp(2, 50);
    let silence_ms = cfg.whisper_silence_ms.clamp(350, 2500);
    let threads = cfg.whisper_threads.clamp(1, 12);
    let model_name_esc = cfg.whisper_model_id.replace('\'', "");
    let data_flow = if is_speaker { 0 } else { 1 }; // 0=eRender(Loopback), 1=eCapture(Mic)
    let stream_flags = if is_speaker { "0x00020000" } else { "0" };
    let dev_id_esc = if is_speaker {
        cfg.speaker_device_id.trim().replace('\'', "''")
    } else {
        cfg.mic_device_id.trim().replace('\'', "''")
    };

    format!(
        r#"
$ErrorActionPreference = 'Stop'
[Console]::OutputEncoding = [System.Text.Encoding]::UTF8
try {{ [System.Diagnostics.Process]::GetCurrentProcess().PriorityClass = 'BelowNormal' }} catch {{}}
$cs = @'
using System;
using System.IO;
using System.Text;
using System.Diagnostics;
using System.Collections.Concurrent;
using System.Runtime.InteropServices;
using System.Threading;

[ComImport, Guid("BCDE0395-E52F-467C-8E3D-C4579291692E")] class MMDeviceEnumerator {{}}
[Guid("A95664D2-9614-4F35-A746-DE8DB63617E6"), InterfaceType(ComInterfaceType.InterfaceIsIUnknown)]
interface IMMDeviceEnumerator {{
    int EnumAudioEndpoints(int dataFlow, int dwStateMask, out IntPtr ppDevices);
    [PreserveSig] int GetDefaultAudioEndpoint(int dataFlow, int role, out IMMDevice ppDevice);
    [PreserveSig] int GetDevice([MarshalAs(UnmanagedType.LPWStr)] string pwstrId, out IMMDevice ppDevice);
}}
[Guid("D666063F-1587-4E43-81F1-B948E807363F"), InterfaceType(ComInterfaceType.InterfaceIsIUnknown)]
interface IMMDevice {{
    [PreserveSig] int Activate(ref Guid iid, int dwClsCtx, IntPtr pActivationParams, [MarshalAs(UnmanagedType.IUnknown)] out object ppInterface);
}}
[Guid("1CB9AD4C-DBFA-4c32-B178-C2F568A703B2"), InterfaceType(ComInterfaceType.InterfaceIsIUnknown)]
interface IAudioClient {{
    [PreserveSig] int Initialize(int ShareMode, int StreamFlags, long hnsBufferDuration, long hnsPeriodicity, IntPtr pFormat, IntPtr AudioSessionGuid);
    [PreserveSig] int GetBufferSize(out uint pNumBufferFrames);
    [PreserveSig] int GetStreamLatency(out long phnsLatency);
    [PreserveSig] int GetCurrentPadding(out uint pNumPaddingFrames);
    [PreserveSig] int IsFormatSupported(int ShareMode, IntPtr pFormat, out IntPtr ppClosestMatch);
    [PreserveSig] int GetMixFormat(out IntPtr ppDeviceFormat);
    [PreserveSig] int GetDevicePeriod(out long phnsDefaultDevicePeriod, out long phnsMinimumDevicePeriod);
    [PreserveSig] int Start();
    [PreserveSig] int Stop();
    [PreserveSig] int Reset();
    [PreserveSig] int SetEventHandle(IntPtr eventHandle);
    [PreserveSig] int GetService(ref Guid riid, [MarshalAs(UnmanagedType.IUnknown)] out object ppv);
}}
[Guid("C8ADBD64-E71E-48a0-A4DE-185C395CD317"), InterfaceType(ComInterfaceType.InterfaceIsIUnknown)]
interface IAudioCaptureClient {{
    [PreserveSig] int GetBuffer(out IntPtr ppData, out uint pNumFramesToRead, out uint pdwFlags, out ulong pu64DevicePosition, out ulong pu64QPCPosition);
    [PreserveSig] int ReleaseBuffer(uint NumFramesRead);
    [PreserveSig] int GetNextPacketSize(out uint pNumFramesInNextPacket);
}}
[StructLayout(LayoutKind.Sequential)]
public struct WAVEFORMATEX {{
    public ushort wFormatTag;
    public ushort nChannels;
    public uint nSamplesPerSec;
    public uint nAvgBytesPerSec;
    public ushort nBlockAlign;
    public ushort wBitsPerSample;
    public ushort cbSize;
}}

public class WhisperWasapiEngine {{
    private readonly BlockingCollection<byte[]> _utterances = new BlockingCollection<byte[]>(8);
    private volatile bool _running = true;
    public volatile int LastLevel = 0;

    public void Run(string cliPath, string modelPath, string lang, bool translate, int vadThreshold, int silenceMs, int threads, int dataFlow, int streamFlags, string modeName, string deviceId) {{
        var worker = new Thread(() => TranscribeWorker(cliPath, modelPath, lang, translate, threads, modeName)) {{ IsBackground = true }};
        worker.Start();

        try {{
            var en = (IMMDeviceEnumerator)(new MMDeviceEnumerator());
            IMMDevice dev = null;
            if (!string.IsNullOrWhiteSpace(deviceId)) {{
                if (en.GetDevice(deviceId, out dev) != 0) {{ dev = null; }}
            }}
            if (dev == null && en.GetDefaultAudioEndpoint(dataFlow, 0, out dev) != 0) {{ dev = null; }}
            if (dev == null && en.GetDefaultAudioEndpoint(dataFlow, 1, out dev) != 0) {{
                Console.Out.WriteLine("STATUS|Failed to open WASAPI audio device");
                Console.Out.Flush();
                return;
            }}
            var iidClient = new Guid("1CB9AD4C-DBFA-4c32-B178-C2F568A703B2");
            object objClient;
            if (dev.Activate(ref iidClient, 23, IntPtr.Zero, out objClient) != 0) return;
            var client = (IAudioClient)objClient;
            IntPtr fmtPtr;
            if (client.GetMixFormat(out fmtPtr) != 0) return;
            var fmt = Marshal.PtrToStructure<WAVEFORMATEX>(fmtPtr);
            if (client.Initialize(0, streamFlags, 10000000, 0, fmtPtr, IntPtr.Zero) != 0) {{
                Marshal.FreeCoTaskMem(fmtPtr);
                Console.Out.WriteLine("STATUS|WASAPI Initialize failed for " + modeName);
                Console.Out.Flush();
                return;
            }}
            var iidCap = new Guid("C8ADBD64-E71E-48a0-A4DE-185C395CD317");
            object objCap;
            client.GetService(ref iidCap, out objCap);
            var cap = (IAudioCaptureClient)objCap;
            client.Start();
            Marshal.FreeCoTaskMem(fmtPtr);

            int channels = Math.Max(1, (int)fmt.nChannels);
            double srcRate = Math.Max(8000.0, (double)fmt.nSamplesPerSec);
            double step = srcRate / 16000.0;
            double acc = 0.0;
            bool isFloat = (fmt.wFormatTag == 3 || fmt.wFormatTag == 65534) && fmt.wBitsPerSample == 32;
            bool isPcm24 = fmt.wBitsPerSample == 24;
            bool isPcm32 = !isFloat && fmt.wBitsPerSample == 32;

            var preRoll = new byte[9600]; // ~300ms @ 16kHz 16-bit mono
            int prePos = 0;
            bool preWrapped = false;
            var activeBuf = new MemoryStream(16000 * 2 * 7);
            bool inSpeech = false;
            var sw = Stopwatch.StartNew();
            long speechStartMs = 0;
            long lastVoiceMs = 0;
            long lastLvlEmit = 0;
            const int minSpeechBytes = 16000 * 2 * 35 / 100; // 350ms
            const int maxPhraseMs = 6500;

            while (_running) {{
                long now = sw.ElapsedMilliseconds;
                if (now - lastLvlEmit >= 130) {{
                    Console.Out.WriteLine("LVL|" + LastLevel);
                    Console.Out.Flush();
                    lastLvlEmit = now;
                }}

                uint pktFrames = 0;
                cap.GetNextPacketSize(out pktFrames);
                if (pktFrames == 0) {{
                    LastLevel = 0;
                    if (inSpeech && (now - lastVoiceMs >= silenceMs || now - speechStartMs >= maxPhraseMs)) {{
                        if (activeBuf.Length >= minSpeechBytes) {{
                            EnqueueUtterance(activeBuf.ToArray());
                        }}
                        activeBuf.SetLength(0);
                        inSpeech = false;
                    }}
                    Thread.Sleep(18);
                    continue;
                }}

                while (pktFrames > 0 && _running) {{
                    IntPtr dataPtr;
                    uint framesRead, flags;
                    ulong devPos, qpc;
                    if (cap.GetBuffer(out dataPtr, out framesRead, out flags, out devPos, out qpc) != 0) break;
                    bool silent = (flags & 2) != 0;
                    int outCount = Math.Max(1, (int)(framesRead / step) + 2);
                    var pcmOut = new byte[outCount * 2];
                    int outBytes = 0;
                    double sumSq = 0.0;
                    int sampleCnt = 0;

                    if (!silent && framesRead > 0) {{
                        int byteLen = (int)(framesRead * fmt.nBlockAlign);
                        var raw = new byte[byteLen];
                        Marshal.Copy(dataPtr, raw, 0, byteLen);
                        while (acc < framesRead && outBytes + 2 <= pcmOut.Length) {{
                            int fIdx = (int)acc;
                            int baseByte = fIdx * fmt.nBlockAlign;
                            float mono = 0f;
                            for (int c = 0; c < channels; c++) {{
                                if (isFloat) {{
                                    mono += BitConverter.ToSingle(raw, baseByte + c * 4);
                                }} else if (isPcm24) {{
                                    int off = baseByte + c * 3;
                                    int v24 = (raw[off]) | (raw[off + 1] << 8) | ((sbyte)raw[off + 2] << 16);
                                    mono += v24 / 8388608f;
                                }} else if (isPcm32) {{
                                    mono += BitConverter.ToInt32(raw, baseByte + c * 4) / 2147483648f;
                                }} else {{
                                    mono += BitConverter.ToInt16(raw, baseByte + c * 2) / 32768f;
                                }}
                            }}
                            mono /= channels;
                            if (mono > 1f) mono = 1f;
                            if (mono < -1f) mono = -1f;
                            short s = (short)(mono * 32767f);
                            pcmOut[outBytes++] = (byte)(s & 0xff);
                            pcmOut[outBytes++] = (byte)((s >> 8) & 0xff);
                            sumSq += mono * mono;
                            sampleCnt++;
                            acc += step;
                        }}
                        acc -= framesRead;
                    }}

                    int lvl = 0;
                    if (sampleCnt > 0) {{
                        double rms = Math.Sqrt(sumSq / sampleCnt);
                        lvl = Math.Min(100, (int)(Math.Pow(rms, 0.72) * 260.0));
                    }}
                    LastLevel = lvl;
                    now = sw.ElapsedMilliseconds;

                    if (outBytes > 0) {{
                        if (lvl >= vadThreshold) {{
                            if (!inSpeech) {{
                                inSpeech = true;
                                speechStartMs = now;
                                activeBuf.SetLength(0);
                                if (preWrapped) {{
                                    activeBuf.Write(preRoll, prePos, preRoll.Length - prePos);
                                    activeBuf.Write(preRoll, 0, prePos);
                                }} else if (prePos > 0) {{
                                    activeBuf.Write(preRoll, 0, prePos);
                                }}
                                Console.Out.WriteLine("HYP|Listening...");
                                Console.Out.Flush();
                            }}
                            lastVoiceMs = now;
                            activeBuf.Write(pcmOut, 0, outBytes);
                        }} else if (inSpeech) {{
                            activeBuf.Write(pcmOut, 0, outBytes);
                            if (now - lastVoiceMs >= silenceMs || now - speechStartMs >= maxPhraseMs) {{
                                if (activeBuf.Length >= minSpeechBytes) {{
                                    EnqueueUtterance(activeBuf.ToArray());
                                }}
                                activeBuf.SetLength(0);
                                inSpeech = false;
                            }}
                        }} else {{
                            // Update pre-roll ring buffer
                            for (int i = 0; i < outBytes; i++) {{
                                preRoll[prePos++] = pcmOut[i];
                                if (prePos >= preRoll.Length) {{
                                    prePos = 0;
                                    preWrapped = true;
                                }}
                            }}
                        }}
                    }}
                    cap.ReleaseBuffer(framesRead);
                    cap.GetNextPacketSize(out pktFrames);
                }}
            }}
            client.Stop();
        }} catch (Exception ex) {{
            Console.Out.WriteLine("STATUS|Whisper WASAPI error: " + ex.Message);
            Console.Out.Flush();
        }} finally {{
            _utterances.CompleteAdding();
        }}
    }}

    private void EnqueueUtterance(byte[] pcm) {{
        if (!_utterances.TryAdd(pcm)) {{
            byte[] dropped;
            _utterances.TryTake(out dropped);
            _utterances.TryAdd(pcm);
        }}
    }}

    private static void WriteWav16kMono(string path, byte[] pcm) {{
        byte[] outPcm = pcm;
        int maxAbs = 0;
        for (int i = 0; i + 1 < pcm.Length; i += 2) {{
            int v = Math.Abs((short)(pcm[i] | (pcm[i + 1] << 8)));
            if (v > maxAbs) maxAbs = v;
        }}
        if (maxAbs >= 180 && maxAbs < 16000) {{
            double gain = Math.Min(6.5, 19000.0 / maxAbs);
            outPcm = new byte[pcm.Length];
            for (int i = 0; i + 1 < pcm.Length; i += 2) {{
                short s = (short)(pcm[i] | (pcm[i + 1] << 8));
                int scaled = (int)Math.Round(s * gain);
                if (scaled > 32767) scaled = 32767;
                if (scaled < -32767) scaled = -32767;
                short ns = (short)scaled;
                outPcm[i] = (byte)(ns & 0xff);
                outPcm[i + 1] = (byte)((ns >> 8) & 0xff);
            }}
        }}
        using (var fs = new FileStream(path, FileMode.Create, FileAccess.Write, FileShare.None))
        using (var bw = new BinaryWriter(fs)) {{
            int dataLen = outPcm.Length;
            bw.Write(Encoding.ASCII.GetBytes("RIFF"));
            bw.Write(36 + dataLen);
            bw.Write(Encoding.ASCII.GetBytes("WAVE"));
            bw.Write(Encoding.ASCII.GetBytes("fmt "));
            bw.Write(16);
            bw.Write((short)1); // PCM
            bw.Write((short)1); // Mono
            bw.Write(16000);
            bw.Write(32000);
            bw.Write((short)2);
            bw.Write((short)16);
            bw.Write(Encoding.ASCII.GetBytes("data"));
            bw.Write(dataLen);
            bw.Write(outPcm);
        }}
    }}

    private void TranscribeWorker(string cliPath, string modelPath, string lang, bool translate, int threads, string modeName) {{
        int seq = 0;
        string tempDir = Path.GetTempPath();
        foreach (var pcm in _utterances.GetConsumingEnumerable()) {{
            seq++;
            string wavPath = Path.Combine(tempDir, "vrc_sentinel_stt_" + modeName + "_" + Process.GetCurrentProcess().Id + "_" + seq + ".wav");
            try {{
                WriteWav16kMono(wavPath, pcm);
                var psi = new ProcessStartInfo();
                psi.FileName = cliPath;
                psi.WorkingDirectory = Path.GetDirectoryName(cliPath);
                psi.Arguments = "-m \"" + modelPath + "\" -f \"" + wavPath + "\" -l " + lang + " -t " + threads + " --no-timestamps --no-prints" + (translate ? " --translate" : "");
                psi.UseShellExecute = false;
                psi.CreateNoWindow = true;
                psi.RedirectStandardOutput = true;
                psi.RedirectStandardError = true;
                psi.StandardOutputEncoding = Encoding.UTF8;
                psi.StandardErrorEncoding = Encoding.UTF8;
                using (var proc = Process.Start(psi)) {{
                    try {{ proc.PriorityClass = ProcessPriorityClass.BelowNormal; }} catch {{}}
                    var errSb = new StringBuilder();
                    proc.ErrorDataReceived += (s, ev) => {{
                        if (!string.IsNullOrWhiteSpace(ev.Data)) lock (errSb) {{ errSb.Append(ev.Data).Append(' '); }}
                    }};
                    proc.BeginErrorReadLine();
                    string output = proc.StandardOutput.ReadToEnd();
                    proc.WaitForExit(20000);
                    if (!proc.HasExited) {{
                        try {{ proc.Kill(); }} catch {{}}
                    }}
                    if (!string.IsNullOrWhiteSpace(output)) {{
                        string cleaned = output.Replace("\r", " ").Replace("\n", " ").Trim();
                        if (!string.IsNullOrWhiteSpace(cleaned)) {{
                            Console.Out.WriteLine("FINAL|" + cleaned);
                            Console.Out.Flush();
                        }}
                    }} else if (proc.ExitCode != 0) {{
                        string errMsg = "";
                        lock (errSb) {{ errMsg = errSb.ToString().Trim(); }}
                        if (!string.IsNullOrWhiteSpace(errMsg)) {{
                            Console.Out.WriteLine("STATUS|Whisper exit " + proc.ExitCode + ": " + errMsg.Substring(0, Math.Min(120, errMsg.Length)));
                            Console.Out.Flush();
                        }}
                    }}
                }}
            }} catch (Exception ex) {{
                Console.Out.WriteLine("STATUS|Whisper transcribe error: " + ex.Message);
                Console.Out.Flush();
            }} finally {{
                try {{ if (File.Exists(wavPath)) File.Delete(wavPath); }} catch {{}}
            }}
        }}
    }}
}}
'@
Add-Type -TypeDefinition $cs
[Console]::Out.WriteLine('STATUS|Whisper.cpp ({model_name_esc}) active on {mode} (VAD={vad_thresh}, {threads}T)')
[Console]::Out.Flush()
$eng = New-Object WhisperWasapiEngine
$eng.Run('{cli_esc}', '{model_esc}', '{lang_code}', ${translate_flag}, {vad_thresh}, {silence_ms}, {threads}, {data_flow}, {stream_flags}, '{mode}', '{dev_id_esc}')
"#
    )
}

#[cfg(windows)]
fn build_windows_speech_script(mode: &str, locale: &str) -> String {
    let raw_loc = locale.trim();
    let effective_loc = if raw_loc.is_empty() { "en-US" } else { raw_loc };
    let loc_escaped = effective_loc.replace('\'', "");
    let is_speaker = mode == "speaker";
    if is_speaker {
        format!(
            r#"
$ErrorActionPreference = 'Stop'
[Console]::OutputEncoding = [System.Text.Encoding]::UTF8
try {{ [System.Diagnostics.Process]::GetCurrentProcess().PriorityClass = 'BelowNormal' }} catch {{}}
Add-Type -AssemblyName System.Speech
$cs = @'
using System;
using System.IO;
using System.Collections.Concurrent;
using System.Runtime.InteropServices;
using System.Threading;

[ComImport, Guid("BCDE0395-E52F-467C-8E3D-C4579291692E")] class MMDeviceEnumerator {{}}
[Guid("A95664D2-9614-4F35-A746-DE8DB63617E6"), InterfaceType(ComInterfaceType.InterfaceIsIUnknown)]
interface IMMDeviceEnumerator {{
    int EnumAudioEndpoints(int dataFlow, int dwStateMask, out IntPtr ppDevices);
    [PreserveSig] int GetDefaultAudioEndpoint(int dataFlow, int role, out IMMDevice ppDevice);
}}
[Guid("D666063F-1587-4E43-81F1-B948E807363F"), InterfaceType(ComInterfaceType.InterfaceIsIUnknown)]
interface IMMDevice {{
    [PreserveSig] int Activate(ref Guid iid, int dwClsCtx, IntPtr pActivationParams, [MarshalAs(UnmanagedType.IUnknown)] out object ppInterface);
}}
[Guid("1CB9AD4C-DBFA-4c32-B178-C2F568A703B2"), InterfaceType(ComInterfaceType.InterfaceIsIUnknown)]
interface IAudioClient {{
    [PreserveSig] int Initialize(int ShareMode, int StreamFlags, long hnsBufferDuration, long hnsPeriodicity, IntPtr pFormat, IntPtr AudioSessionGuid);
    [PreserveSig] int GetBufferSize(out uint pNumBufferFrames);
    [PreserveSig] int GetStreamLatency(out long phnsLatency);
    [PreserveSig] int GetCurrentPadding(out uint pNumPaddingFrames);
    [PreserveSig] int IsFormatSupported(int ShareMode, IntPtr pFormat, out IntPtr ppClosestMatch);
    [PreserveSig] int GetMixFormat(out IntPtr ppDeviceFormat);
    [PreserveSig] int GetDevicePeriod(out long phnsDefaultDevicePeriod, out long phnsMinimumDevicePeriod);
    [PreserveSig] int Start();
    [PreserveSig] int Stop();
    [PreserveSig] int Reset();
    [PreserveSig] int SetEventHandle(IntPtr eventHandle);
    [PreserveSig] int GetService(ref Guid riid, [MarshalAs(UnmanagedType.IUnknown)] out object ppv);
}}
[Guid("C8ADBD64-E71E-48a0-A4DE-185C395CD317"), InterfaceType(ComInterfaceType.InterfaceIsIUnknown)]
interface IAudioCaptureClient {{
    [PreserveSig] int GetBuffer(out IntPtr ppData, out uint pNumFramesToRead, out uint pdwFlags, out ulong pu64DevicePosition, out ulong pu64QPCPosition);
    [PreserveSig] int ReleaseBuffer(uint NumFramesRead);
    [PreserveSig] int GetNextPacketSize(out uint pNumFramesInNextPacket);
}}
[StructLayout(LayoutKind.Sequential)]
public struct WAVEFORMATEX {{
    public ushort wFormatTag;
    public ushort nChannels;
    public uint nSamplesPerSec;
    public uint nAvgBytesPerSec;
    public ushort nBlockAlign;
    public ushort wBitsPerSample;
    public ushort cbSize;
}}

public class WasapiLoopbackStream : Stream {{
    private readonly BlockingCollection<byte[]> _queue = new BlockingCollection<byte[]>(200);
    private byte[] _cur = null;
    private int _curPos = 0;
    private volatile bool _running = true;
    private Thread _pump;
    public volatile int LastLevel = 0;

    public void StartLoopback() {{
        _pump = new Thread(PumpLoop) {{ IsBackground = true }};
        _pump.Start();
    }}

    public void StopLoopback() {{
        _running = false;
        _queue.CompleteAdding();
    }}

    private void PumpLoop() {{
        try {{
            var en = (IMMDeviceEnumerator)(new MMDeviceEnumerator());
            IMMDevice dev = null;
            if (en.GetDefaultAudioEndpoint(0, 0, out dev) != 0) {{ dev = null; }}
            if (dev == null && en.GetDefaultAudioEndpoint(0, 1, out dev) != 0) {{ _running = false; _queue.CompleteAdding(); return; }}
            var iidClient = new Guid("1CB9AD4C-DBFA-4c32-B178-C2F568A703B2");
            object objClient;
            if (dev.Activate(ref iidClient, 23, IntPtr.Zero, out objClient) != 0) {{ _running = false; _queue.CompleteAdding(); return; }}
            var client = (IAudioClient)objClient;
            IntPtr fmtPtr;
            if (client.GetMixFormat(out fmtPtr) != 0) {{ _running = false; _queue.CompleteAdding(); return; }}
            var fmt = Marshal.PtrToStructure<WAVEFORMATEX>(fmtPtr);
            if (client.Initialize(0, 0x00020000, 10000000, 0, fmtPtr, IntPtr.Zero) != 0) {{ Marshal.FreeCoTaskMem(fmtPtr); _running = false; _queue.CompleteAdding(); return; }}
            var iidCap = new Guid("C8ADBD64-E71E-48a0-A4DE-185C395CD317");
            object objCap;
            client.GetService(ref iidCap, out objCap);
            var cap = (IAudioCaptureClient)objCap;
            client.Start();
            Marshal.FreeCoTaskMem(fmtPtr);

            int channels = Math.Max(1, (int)fmt.nChannels);
            double srcRate = Math.Max(8000.0, (double)fmt.nSamplesPerSec);
            double step = srcRate / 16000.0;
            double acc = 0.0;
            bool isFloat = (fmt.wFormatTag == 3 || fmt.wFormatTag == 65534) && fmt.wBitsPerSample == 32;
            bool isPcm24 = fmt.wBitsPerSample == 24;
            bool isPcm32 = !isFloat && fmt.wBitsPerSample == 32;

            while (_running) {{
                uint pktFrames = 0;
                cap.GetNextPacketSize(out pktFrames);
                if (pktFrames == 0) {{
                    var sil = new byte[640];
                    if (!_queue.TryAdd(sil)) {{ byte[] d; _queue.TryTake(out d); _queue.TryAdd(sil); }}
                    LastLevel = 0;
                    Thread.Sleep(20);
                    continue;
                }}
                while (pktFrames > 0 && _running) {{
                    IntPtr dataPtr;
                    uint framesRead, flags;
                    ulong devPos, qpc;
                    if (cap.GetBuffer(out dataPtr, out framesRead, out flags, out devPos, out qpc) != 0) break;
                    bool silent = (flags & 2) != 0;
                    int outCount = Math.Max(1, (int)(framesRead / step) + 2);
                    var pcmOut = new byte[outCount * 2];
                    int outBytes = 0;
                    double sumSq = 0.0;
                    int sampleCnt = 0;

                    if (!silent && framesRead > 0) {{
                        int byteLen = (int)(framesRead * fmt.nBlockAlign);
                        var raw = new byte[byteLen];
                        Marshal.Copy(dataPtr, raw, 0, byteLen);
                        while (acc < framesRead && outBytes + 2 <= pcmOut.Length) {{
                            int fIdx = (int)acc;
                            int baseByte = fIdx * fmt.nBlockAlign;
                            float mono = 0f;
                            for (int c = 0; c < channels; c++) {{
                                if (isFloat) {{
                                    mono += BitConverter.ToSingle(raw, baseByte + c * 4);
                                }} else if (isPcm24) {{
                                    int off = baseByte + c * 3;
                                    int v24 = (raw[off]) | (raw[off + 1] << 8) | ((sbyte)raw[off + 2] << 16);
                                    mono += v24 / 8388608f;
                                }} else if (isPcm32) {{
                                    mono += BitConverter.ToInt32(raw, baseByte + c * 4) / 2147483648f;
                                }} else {{
                                    mono += BitConverter.ToInt16(raw, baseByte + c * 2) / 32768f;
                                }}
                            }}
                            mono /= channels;
                            if (mono > 1f) mono = 1f;
                            if (mono < -1f) mono = -1f;
                            short s = (short)(mono * 32767f);
                            pcmOut[outBytes++] = (byte)(s & 0xff);
                            pcmOut[outBytes++] = (byte)((s >> 8) & 0xff);
                            sumSq += mono * mono;
                            sampleCnt++;
                            acc += step;
                        }}
                        acc -= framesRead;
                    }} else {{
                        int silFrames = Math.Max(1, (int)(framesRead / step));
                        outBytes = Math.Min(pcmOut.Length, silFrames * 2);
                    }}

                    if (sampleCnt > 0) {{
                        double rms = Math.Sqrt(sumSq / sampleCnt);
                        LastLevel = Math.Min(100, (int)(rms * 240.0));
                    }} else {{
                        LastLevel = 0;
                    }}

                    if (outBytes > 0) {{
                        var trimmed = new byte[outBytes];
                        Buffer.BlockCopy(pcmOut, 0, trimmed, 0, outBytes);
                        if (!_queue.TryAdd(trimmed)) {{ byte[] d; _queue.TryTake(out d); _queue.TryAdd(trimmed); }}
                    }}
                    cap.ReleaseBuffer(framesRead);
                    cap.GetNextPacketSize(out pktFrames);
                }}
            }}
            client.Stop();
        }} catch {{
            _queue.CompleteAdding();
        }}
    }}

    public override bool CanRead => true;
    public override bool CanSeek => false;
    public override bool CanWrite => false;
    public override long Length => 0;
    public override long Position {{ get => 0; set {{}} }}
    public override void Flush() {{}}
    public override long Seek(long offset, SeekOrigin origin) => 0;
    public override void SetLength(long value) {{}}
    public override void Write(byte[] buffer, int offset, int count) {{}}
    public override int Read(byte[] buffer, int offset, int count) {{
        while (_running) {{
            if (_cur != null && _curPos < _cur.Length) {{
                int n = Math.Min(count, _cur.Length - _curPos);
                Buffer.BlockCopy(_cur, _curPos, buffer, offset, n);
                _curPos += n;
                if (_curPos >= _cur.Length) {{ _cur = null; _curPos = 0; }}
                return n;
            }}
            byte[] next;
            if (!_queue.TryTake(out next, 250)) {{
                if (_queue.IsCompleted) return 0;
                continue;
            }}
            _cur = next;
            _curPos = 0;
        }}
        return 0;
    }}
}}
'@
Add-Type -TypeDefinition $cs
$stream = New-Object WasapiLoopbackStream
$stream.StartLoopback()
$rec = $null
try {{ $rec = New-Object System.Speech.Recognition.SpeechRecognitionEngine (New-Object System.Globalization.CultureInfo '{loc_escaped}') }} catch {{ $rec = New-Object System.Speech.Recognition.SpeechRecognitionEngine }}
$rec.LoadGrammar((New-Object System.Speech.Recognition.DictationGrammar))
$fmt = New-Object System.Speech.AudioFormat.SpeechAudioFormatInfo 16000, ([System.Speech.AudioFormat.AudioBitsPerSample]::Sixteen), ([System.Speech.AudioFormat.AudioChannel]::Mono)
$rec.SetInputToAudioStream($stream, $fmt)
$rec.add_SpeechHypothesized({{ param($s,$e) if ($e.Result.Text) {{ [Console]::Out.WriteLine(('HYP|' + $e.Result.Text)) }} }})
$rec.add_SpeechRecognized({{ param($s,$e) if ($e.Result.Text -and $e.Result.Confidence -ge 0.18) {{ [Console]::Out.WriteLine(('FINAL|' + $e.Result.Text)) }} }})
[Console]::Out.WriteLine(('STATUS|Windows Speech active (' + $rec.RecognizerInfo.Culture.Name + ', WASAPI Loopback)'))
[Console]::Out.Flush()
$rec.RecognizeAsync([System.Speech.Recognition.RecognizeMode]::Multiple)
while ($true) {{
    Start-Sleep -Milliseconds 150
    [Console]::Out.WriteLine(('LVL|' + $stream.LastLevel))
    [Console]::Out.Flush()
}}
"#
        )
    } else {
        format!(
            r#"
$ErrorActionPreference = 'Stop'
[Console]::OutputEncoding = [System.Text.Encoding]::UTF8
Add-Type -AssemblyName System.Speech
$rec = if ('{loc_escaped}' -ne '') {{ New-Object System.Speech.Recognition.SpeechRecognitionEngine (New-Object System.Globalization.CultureInfo '{loc_escaped}') }} else {{ New-Object System.Speech.Recognition.SpeechRecognitionEngine }}
$rec.LoadGrammar((New-Object System.Speech.Recognition.DictationGrammar))
$rec.SetInputToDefaultAudioDevice()
$rec.add_AudioLevelUpdated({{ param($s,$e) [Console]::Out.WriteLine(('LVL|' + $e.AudioLevel)) }})
$rec.add_SpeechHypothesized({{ param($s,$e) if ($e.Result.Text) {{ [Console]::Out.WriteLine(('HYP|' + $e.Result.Text)) }} }})
$rec.add_SpeechRecognized({{ param($s,$e) if ($e.Result.Text -and $e.Result.Confidence -ge 0.25) {{ [Console]::Out.WriteLine(('FINAL|' + $e.Result.Text)) }} }})
[Console]::Out.WriteLine(('STATUS|Windows Mic Speech active (' + $rec.RecognizerInfo.Culture.Name + ')'))
[Console]::Out.Flush()
$rec.RecognizeAsync([System.Speech.Recognition.RecognizeMode]::Multiple)
while ($true) {{
    Start-Sleep -Milliseconds 250
    [Console]::Out.Flush()
}}
"#
        )
    }
}
