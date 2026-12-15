use std::net::UdpSocket;
use std::sync::mpsc::Sender;
use std::sync::{
    atomic::{AtomicBool, Ordering},
    Arc,
};
use std::thread;
use std::time::Duration;

fn push_padded_osc_str(buf: &mut Vec<u8>, s: &str) {
    buf.extend_from_slice(s.as_bytes());
    buf.push(0);
    while buf.len() % 4 != 0 {
        buf.push(0);
    }
}

/// Builds a standard 4-byte padded OSC `/chatbox/input` UDP packet `[message, immediate=true, play_sfx]`.
pub fn build_chatbox_osc_packet(message: &str, immediate: bool, play_sfx: bool) -> Vec<u8> {
    let mut pkt = Vec::with_capacity(64 + message.len());
    push_padded_osc_str(&mut pkt, "/chatbox/input");
    let tags = format!(",s{}{}", if immediate { 'T' } else { 'F' }, if play_sfx { 'T' } else { 'F' });
    push_padded_osc_str(&mut pkt, &tags);
    push_padded_osc_str(&mut pkt, message);
    pkt
}

pub fn build_param_osc_packet(param_name: &str, value_type: &str, bool_val: bool, num_val: f32) -> Vec<u8> {
    let addr = if param_name.starts_with("/avatar/parameters/") {
        param_name.to_string()
    } else {
        format!("/avatar/parameters/{}", param_name.trim_start_matches('/'))
    };
    let mut pkt = Vec::with_capacity(64);
    push_padded_osc_str(&mut pkt, &addr);
    match value_type {
        "int" => {
            push_padded_osc_str(&mut pkt, ",i");
            pkt.extend_from_slice(&(num_val.round() as i32).to_be_bytes());
        }
        "float" => {
            push_padded_osc_str(&mut pkt, ",f");
            pkt.extend_from_slice(&num_val.to_be_bytes());
        }
        _ => {
            push_padded_osc_str(&mut pkt, if bool_val { ",T" } else { ",F" });
        }
    }
    pkt
}

pub fn send_chatbox_osc(host: &str, port: u16, message: &str) -> Result<(), String> {
    send_chatbox_osc_ex(host, port, message, true, true)
}

pub fn send_chatbox_osc_ex(
    host: &str,
    port: u16,
    message: &str,
    immediate: bool,
    play_sfx: bool,
) -> Result<(), String> {
    let trimmed = message.trim();
    if trimmed.is_empty() {
        return Err("Chatbox message is empty".to_string());
    }
    let clipped: String = trimmed.chars().take(144).collect();
    let pkt = build_chatbox_osc_packet(&clipped, immediate, play_sfx);
    let sock = UdpSocket::bind("0.0.0.0:0").map_err(|e| e.to_string())?;
    let addr = format!("{}:{}", host.trim(), port);
    sock.send_to(&pkt, addr).map(|_| ()).map_err(|e| e.to_string())
}

pub fn clear_chatbox_osc(host: &str, port: u16) -> Result<(), String> {
    let pkt = build_chatbox_osc_packet("", true, false);
    let sock = UdpSocket::bind("0.0.0.0:0").map_err(|e| e.to_string())?;
    let addr = format!("{}:{}", host.trim(), port);
    sock.send_to(&pkt, addr).map(|_| ()).map_err(|e| e.to_string())
}

/// Inputs for building a MagicChatbox-style overhead VRChat `/chatbox/input` status bubble.
#[derive(Debug, Clone, Default)]
pub struct OscOverheadStatusInput<'a> {
    pub phase: usize,
    pub animate_chevrons: bool,
    pub title_text: &'a str,
    pub show_username: bool,
    pub username: Option<&'a str>,
    pub ear_active: bool,
    pub mic_active: bool,
    pub show_ear_icon: bool,
    pub chatbox_active: bool,
    pub show_chatbox_icon: bool,
    pub keyword_active: bool,
    pub show_keyword_icon: bool,
    pub osc_active: bool,
    pub show_osc_icon: bool,
    pub compact_icons: bool,
    pub custom_status: &'a str,
    pub extras_suffix: Option<&'a str>,
}

/// Formats an animated MagicChatbox-style overhead VRChat chatbox bubble showing
/// `>  >  >`, optional username, hardcoded active monitor icons (`👂` Ear for Audio,
/// `👂💬` Chatbox Ear for OCR/OSC chatbox monitoring), optional keyword/OSC badges,
/// custom status, and non-FPS extras within VRChat's 144-character limit.
pub fn format_osc_overhead_bubble(inp: &OscOverheadStatusInput<'_>) -> String {
    let chevrons = if inp.animate_chevrons {
        match inp.phase % 3 {
            0 => ">  ",
            1 => ">  >  ",
            _ => ">  >  >  ",
        }
    } else {
        ">  >  >  "
    };

    let raw_title = inp.title_text.trim();
    let title = if raw_title.is_empty() {
        "Angel Vision Running"
    } else {
        raw_title
    };

    let user_part = if inp.show_username {
        inp.username.map(str::trim).filter(|u| !u.is_empty())
    } else {
        None
    };

    let line1 = match user_part {
        Some(u) => format!("{}{} · {}", chevrons, u, title),
        None => format!("{}{}", chevrons, title),
    };

    let mut icons: Vec<String> = Vec::new();
    // Hardcoded: always display an Ear icon whenever audio/mic monitoring is active (cannot be disabled).
    if inp.ear_active || inp.mic_active {
        let emo = if inp.ear_active && inp.mic_active {
            "👂🎙"
        } else {
            "👂"
        };
        if inp.compact_icons {
            icons.push(emo.to_string());
        } else if inp.ear_active && inp.mic_active {
            icons.push(format!("{} Audio+Mic", emo));
        } else if inp.ear_active {
            icons.push("👂 Audio".to_string());
        } else {
            icons.push("👂 Mic".to_string());
        }
    }
    // Hardcoded: always display a Chatbox-Ear icon whenever OSC chatbox listener or Chat OCR is active (cannot be disabled).
    if inp.chatbox_active {
        icons.push(if inp.compact_icons {
            "👂💬".to_string()
        } else {
            "👂💬 Chatbox".to_string()
        });
    }
    if inp.show_keyword_icon && inp.keyword_active {
        icons.push(if inp.compact_icons {
            "🔍".to_string()
        } else {
            "🔍 KW".to_string()
        });
    }
    if inp.show_osc_icon && inp.osc_active {
        icons.push(if inp.compact_icons {
            "📡".to_string()
        } else {
            "📡 OSC".to_string()
        });
    }

    let mut lines = vec![line1];
    if !icons.is_empty() {
        lines.push(icons.join(if inp.compact_icons { "  " } else { " · " }));
    }

    let mut tail_parts: Vec<&str> = Vec::new();
    let cstat = inp.custom_status.trim();
    if !cstat.is_empty() {
        tail_parts.push(cstat);
    }
    if let Some(ext) = inp.extras_suffix.map(str::trim).filter(|s| !s.is_empty()) {
        tail_parts.push(ext);
    }
    if !tail_parts.is_empty() {
        lines.push(tail_parts.join(" | "));
    }

    lines.join("\n").chars().take(144).collect()
}

/// Formats the animated `>  >  > Angel Vision Running` OSC chatbox status frame within 144 chars.
pub fn format_osc_running_ticker(
    phase: usize,
    custom_text: &str,
    telemetry_suffix: Option<&str>,
) -> String {
    format_osc_overhead_bubble(&OscOverheadStatusInput {
        phase,
        animate_chevrons: true,
        title_text: custom_text,
        extras_suffix: telemetry_suffix,
        ..Default::default()
    })
}

pub fn send_param_osc(host: &str, port: u16, param: &str, value_type: &str, bool_val: bool, num_val: f32) -> Result<(), String> {
    let pkt = build_param_osc_packet(param, value_type, bool_val, num_val);
    let sock = UdpSocket::bind("0.0.0.0:0").map_err(|e| e.to_string())?;
    let addr = format!("{}:{}", host.trim(), port);
    sock.send_to(&pkt, addr).map(|_| ()).map_err(|e| e.to_string())
}

/// Parses an incoming OSC `/chatbox/input` packet to extract the text argument.
pub fn parse_osc_chatbox_packet(buf: &[u8]) -> Option<String> {
    let nul_pos = buf.iter().position(|&b| b == 0)?;
    let addr = std::str::from_utf8(&buf[..nul_pos]).ok()?;
    if addr != "/chatbox/input" {
        return None;
    }
    let after_addr = (nul_pos + 4) & !3;
    if after_addr >= buf.len() {
        return None;
    }
    let tag_nul = buf[after_addr..].iter().position(|&b| b == 0)?;
    let tags = std::str::from_utf8(&buf[after_addr..after_addr + tag_nul]).ok()?;
    if !tags.starts_with(",s") {
        return None;
    }
    let arg_start = (after_addr + tag_nul + 4) & !3;
    if arg_start >= buf.len() {
        return None;
    }
    let str_end = buf[arg_start..].iter().position(|&b| b == 0).unwrap_or(buf.len() - arg_start);
    let text = String::from_utf8_lossy(&buf[arg_start..arg_start + str_end]).trim().to_string();
    if text.is_empty() {
        None
    } else {
        Some(text)
    }
}

pub struct OscChatboxListener {
    stop_flag: Arc<AtomicBool>,
}

impl OscChatboxListener {
    pub fn start(port: u16, tx: Sender<String>) -> Result<Self, String> {
        let sock = UdpSocket::bind(format!("127.0.0.1:{}", port)).map_err(|e| e.to_string())?;
        let _ = sock.set_read_timeout(Some(Duration::from_millis(500)));
        let stop_flag = Arc::new(AtomicBool::new(false));
        let stop_clone = stop_flag.clone();
        thread::spawn(move || {
            let mut buf = [0u8; 4096];
            while !stop_clone.load(Ordering::Relaxed) {
                match sock.recv_from(&mut buf) {
                    Ok((len, _)) => {
                        if let Some(msg) = parse_osc_chatbox_packet(&buf[..len]) {
                            let _ = tx.send(msg);
                        }
                    }
                    Err(e) if e.kind() == std::io::ErrorKind::WouldBlock || e.kind() == std::io::ErrorKind::TimedOut => {}
                    Err(_) => break,
                }
            }
        });
        Ok(Self { stop_flag })
    }

    pub fn stop(&self) {
        self.stop_flag.store(true, Ordering::Relaxed);
    }
}

impl Drop for OscChatboxListener {
    fn drop(&mut self) {
        self.stop();
    }
}
