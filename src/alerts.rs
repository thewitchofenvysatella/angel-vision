use crate::models::{AlertRecord, AppSettings, Severity};
use std::collections::HashMap;
use std::net::UdpSocket;
use std::sync::mpsc::{self, Sender};
use std::thread;

#[derive(Debug, Clone)]
pub struct FloatingPopupItem {
    pub alert: AlertRecord,
    pub expires_at_ms: i64,
}

enum TtsCmd {
    Speak { text: String, volume: u8, voice: String },
    Clear,
}

pub struct AlertDispatcher {
    cooldowns: HashMap<String, i64>,
    pub active_popups: Vec<FloatingPopupItem>,
    tts_tx: Sender<TtsCmd>,
}

impl AlertDispatcher {
    pub fn new() -> Self {
        let (tts_tx, tts_rx) = mpsc::channel::<TtsCmd>();
        thread::spawn(move || {
            use std::io::Write;
            use std::process::{Child, ChildStdin, Command, Stdio};
            #[cfg(windows)]
            use std::os::windows::process::CommandExt;

            struct PsTts {
                child: Child,
                stdin: ChildStdin,
                last_vol: u8,
                last_voice: String,
            }

            fn spawn_ps_tts() -> Option<PsTts> {
                let script = r#"
Add-Type -AssemblyName System.Speech
$s = New-Object System.Speech.Synthesis.SpeechSynthesizer
$s.Rate = 1
while (($l = [Console]::In.ReadLine()) -ne $null) {
    if ($l -eq '__QUIT__') { break }
    if ($l -eq '__CLEAR__') { try { $s.SpeakAsyncCancelAll() } catch {}; continue }
    if ($l.StartsWith('__VOL__|')) { try { $s.Volume = [int]$l.Substring(8) } catch {}; continue }
    if ($l.StartsWith('__VOICE__|')) { $v=$l.Substring(10).Trim(); if ($v) { try { $s.SelectVoice($v) } catch {} }; continue }
    if (-not [string]::IsNullOrWhiteSpace($l)) { try { $s.SpeakAsync($l) | Out-Null } catch {} }
}
$s.Dispose()
"#;
                let mut cmd = Command::new("powershell.exe");
                cmd.args(["-NoLogo", "-NoProfile", "-NonInteractive", "-Command", script])
                    .stdin(Stdio::piped())
                    .stdout(Stdio::null())
                    .stderr(Stdio::null());
                #[cfg(windows)]
                {
                    cmd.creation_flags(0x08000000);
                }
                let mut child = cmd.spawn().ok()?;
                let stdin = child.stdin.take()?;
                Some(PsTts {
                    child,
                    stdin,
                    last_vol: 100,
                    last_voice: String::new(),
                })
            }

            let mut worker: Option<PsTts> = None;
            while let Ok(cmd) = tts_rx.recv() {
                match cmd {
                    TtsCmd::Clear => {
                        if let Some(w) = worker.as_mut() {
                            let _ = writeln!(w.stdin, "__CLEAR__");
                            let _ = w.stdin.flush();
                        }
                    }
                    TtsCmd::Speak { text, volume, voice } => {
                        if worker.is_none() {
                            worker = spawn_ps_tts();
                        }
                        if let Some(w) = worker.as_mut() {
                            if volume != w.last_vol {
                                w.last_vol = volume.min(100);
                                let _ = writeln!(w.stdin, "__VOL__|{}", w.last_vol);
                            }
                            if voice != w.last_voice && !voice.trim().is_empty() {
                                w.last_voice = voice.clone();
                                let _ = writeln!(w.stdin, "__VOICE__|{}", voice.replace(['\r', '\n'], " "));
                            }
                            let clean: String = text
                                .chars()
                                .filter(|c| !matches!(c, '\r' | '\n' | '"' | '`' | '$'))
                                .take(240)
                                .collect();
                            if writeln!(w.stdin, "{}", clean).is_err() || w.stdin.flush().is_err() {
                                let _ = w.child.kill();
                                worker = None;
                            }
                        }
                    }
                }
            }
        });

        Self {
            cooldowns: HashMap::new(),
            active_popups: Vec::new(),
            tts_tx,
        }
    }

    pub fn should_throttle(&mut self, dedupe_key: &str, cooldown_secs: u64) -> bool {
        let now = chrono::Utc::now().timestamp_millis();
        let cd_ms = (cooldown_secs.max(1) as i64) * 1000;
        if let Some(&last) = self.cooldowns.get(dedupe_key) {
            if now - last < cd_ms {
                return true;
            }
        }
        self.cooldowns.insert(dedupe_key.to_string(), now);
        if self.cooldowns.len() > 600 {
            self.cooldowns.retain(|_, &mut ts| now - ts < cd_ms * 2);
        }
        false
    }

    pub fn prune_popups(&mut self) {
        let now = chrono::Utc::now().timestamp_millis();
        self.active_popups.retain(|p| p.expires_at_ms > now);
    }

    pub fn dismiss_popup(&mut self, alert_id: &str) {
        self.active_popups.retain(|p| p.alert.id != alert_id);
    }

    pub fn silence_tts(&self) {
        let _ = self.tts_tx.send(TtsCmd::Clear);
    }

    pub fn dispatch(&mut self, alert: &AlertRecord, settings: &AppSettings, force_popup: bool, sound_override: Option<bool>, tts_override: Option<bool>) {
        if !settings.alerts_master_enabled && !force_popup {
            return;
        }
        let now = chrono::Utc::now().timestamp_millis();

        // 1. Floating always-on-top Toast Popup Stack (top 3 sorted by priority)
        if settings.popup_enabled || force_popup {
            let dur_ms = (settings.popup_duration_seconds.clamp(3, 30) as i64) * 1000;
            self.active_popups.retain(|p| p.alert.id != alert.id && p.expires_at_ms > now);
            self.active_popups.push(FloatingPopupItem {
                alert: alert.clone(),
                expires_at_ms: now + dur_ms,
            });
            self.active_popups.sort_by(|a, b| {
                a.alert
                    .priority
                    .cmp(&b.alert.priority)
                    .then_with(|| b.alert.priority_score.cmp(&a.alert.priority_score))
                    .then_with(|| b.alert.timestamp.cmp(&a.alert.timestamp))
            });
            if self.active_popups.len() > 3 {
                self.active_popups.truncate(3);
            }
        }

        // 2. Windows native chime / beep
        let allow_sound = settings.sound_enabled && sound_override.unwrap_or(true);
        if allow_sound {
            crate::win32::play_alert_beep(alert.severity >= Severity::High);
        }

        // 3. Windows SAPI TTS Voice Alert
        let allow_tts = settings.tts_enabled && tts_override.unwrap_or(true);
        let min_tts_sev = Severity::from_str(&settings.tts_min_severity);
        if allow_tts && (alert.priority <= 2 || alert.severity >= min_tts_sev) {
            let tags_txt = if alert.tags.is_empty() {
                String::new()
            } else {
                format!("Tagged {}. ", alert.tags.join(", "))
            };
            let msg = format!("Priority {} alert. {}. {}{}", alert.priority, alert.title, tags_txt, alert.message);
            let _ = self.tts_tx.send(TtsCmd::Speak {
                text: msg,
                volume: settings.tts_volume_percent,
                voice: settings.tts_voice_name.clone(),
            });
        }

        // 4. XSOverlay VR Headset UDP notification (non-blocking)
        if settings.xsoverlay_enabled && settings.xsoverlay_port > 0 {
            let port = settings.xsoverlay_port;
            let title = format!("[P{}] {}", alert.priority, alert.title);
            let body = if let Some(np) = &alert.note_preview {
                format!("{}\nNote: {}", alert.message, np)
            } else {
                alert.message.clone()
            };
            let timeout = settings.popup_duration_seconds.clamp(3, 15) as f32;
            thread::spawn(move || {
                send_xsoverlay_udp(port, &title, &body, timeout);
            });
        }

        // 5. Optional Discord Webhook Embed
        let min_wh_sev = Severity::from_str(&settings.discord_webhook_min_severity);
        if settings.discord_webhook_enabled && !settings.discord_webhook_url.trim().is_empty() && alert.severity >= min_wh_sev {
            let url = settings.discord_webhook_url.trim().to_string();
            let a = alert.clone();
            thread::spawn(move || {
                send_discord_webhook(&url, &a);
            });
        }

        // Note: Never automatically forward internal alerts (e.g. bot raid, watchlist matches)
        // to VRChat's public /chatbox/input OSC channel; only explicit user actions or opt-in
        // rules should ever post to VRChat chatbox.
    }
}

fn send_xsoverlay_udp(port: u16, title: &str, content: &str, timeout: f32) {
    let payload = serde_json::json!({
        "messageType": 1,
        "index": 0,
        "timeout": timeout,
        "height": 175.0,
        "opacity": 0.92,
        "volume": 0.6,
        "audioPath": "default",
        "title": title,
        "content": content,
        "useBase64Icon": false,
        "sourceApp": "Angel Vision"
    });
    if let Ok(sock) = UdpSocket::bind("0.0.0.0:0") {
        let _ = sock.send_to(payload.to_string().as_bytes(), format!("127.0.0.1:{}", port));
    }
}

pub fn send_discord_webhook(url: &str, alert: &AlertRecord) {
    let color: u32 = match alert.severity {
        Severity::Critical => 0xf43f5e,
        Severity::High => 0xf97316,
        Severity::Warning => 0xf59e0b,
        Severity::Info => 0x38bdf8,
        Severity::Trusted => 0x10b981,
    };
    let mut desc = alert.message.clone();
    if let Some(np) = &alert.note_preview {
        desc.push_str(&format!("\n**Note:** {}", np));
    }
    if !alert.evidence.is_empty() {
        desc.push_str("\n• ");
        desc.push_str(&alert.evidence.iter().take(4).cloned().collect::<Vec<_>>().join("\n• "));
    }
    let body = serde_json::json!({
        "username": "Angel Vision",
        "embeds": [{
            "title": format!("[P{}] {}", alert.priority, alert.title),
            "description": desc,
            "color": color,
            "footer": { "text": alert.world_name.clone().unwrap_or_else(|| "Angel Vision".to_string()) }
        }]
    });
    let tls = ureq::tls::TlsConfig::builder()
        .provider(ureq::tls::TlsProvider::NativeTls)
        .build();
    let agent = ureq::config::Config::builder()
        .tls_config(tls)
        .http_status_as_error(false)
        .timeout_global(Some(std::time::Duration::from_secs(8)))
        .build()
        .new_agent();
    let _ = agent.post(url).send_json(&body);
}
