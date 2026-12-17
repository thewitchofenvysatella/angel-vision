use crate::models::{ParsedTelemetry, Severity};
use regex::Regex;
use std::sync::OnceLock;
use uuid::Uuid;

fn log_header_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| {
        Regex::new(r"^(\d{4}\.\d{2}\.\d{2}\s+\d{2}:\d{2}:\d{2})\s+(Log|Debug|Warning|Error|Exception)\s+-\s{1,2}(.*)$").unwrap()
    })
}

fn user_info_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r"(?i)^(.*?)(?:\s+\((usr_[a-f0-9-]{36})\))?$").unwrap())
}

fn cache_comp_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r"(?i)\[Behaviour\] CacheComponents:\s*ParticleSystems\s+(\d+),\s*AudioSources\s+(\d+)").unwrap())
}

fn colliders_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r"(?i)\[Behaviour\] Avatar has (\d+) colliders\.").unwrap())
}

fn download_complete_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| {
        Regex::new(r"(?i)\[AssetBundleDownloadManager\] Download for avatar \(Worn:(\d+) Dist:([\d.]+)\) \(([\d.]+) MB\) started (\d+) seconds and completed (\d+) seconds").unwrap()
    })
}

fn unpack_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r"\[AssetBundleDownloadManager\] \[\d+\] Unpacking Avatar \((.+) by ([^)]+)\)$").unwrap())
}

fn avatar_id_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r"(?i)(?:Loading Avatar Data:|\[Avatar\] Loading Avatar:\s+)(avtr_[a-f0-9-]{36})").unwrap())
}

fn analysis_req_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| {
        Regex::new(r"(?i)(?:Requesting Get |Sending GET request to [^\s]*/api/1/)analysis/(file_[a-f0-9-]{36})/(\d+)(?:/(security|standard))?").unwrap()
    })
}

fn sticker_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r"\[StickersManager\] User (usr_[a-f0-9-]{36}) \((.+?)\) spawned sticker (\S+)").unwrap())
}

fn pedestal_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r"\[SharingManager\] User (usr_[a-f0-9-]{36}) \((.+?)\) created sharing pedestal for (\S+) (\S+)").unwrap())
}

fn prop_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r"\[VRC(?:Items|Props)\] (?:Item|Prop) (\S+) spawned by (usr_[a-f0-9-]{36})").unwrap())
}

fn protv_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r"TVManager \(Simple \(ProTV\)\).*loading URL by user '([^']+)': (.+)$").unwrap())
}

fn remote_player_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| {
        Regex::new(r"\[Behaviour\] Configuring remote player VRCPlayer\[Remote\]\s+\S+\s+(\d+)").unwrap()
    })
}

fn mod_event_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| {
        Regex::new(r"(?i)\[(?:Behaviour|ModerationManager|Group)\].*\b(kicked|banned|warned)\b\s+([^\(\r\n]+?)(?:\s+\((usr_[a-f0-9-]{36})\))?(?:\s+by\s+([^\(\r\n]+))?(?:$|\s+[-–:])").unwrap()
    })
}

pub fn parse_vrc_timestamp(ts_text: &str) -> i64 {
    if let Ok(naive) = chrono::NaiveDateTime::parse_from_str(ts_text.trim(), "%Y.%m.%d %H:%M:%S") {
        if let Some(local_dt) = naive.and_local_timezone(chrono::Local).earliest() {
            return local_dt.timestamp_millis();
        }
    }
    chrono::Utc::now().timestamp_millis()
}

pub fn parse_user_display_and_id(raw: &str) -> (String, Option<String>) {
    let trimmed = raw.trim();
    if let Some(caps) = user_info_re().captures(trimmed) {
        let name = caps.get(1).map(|m| m.as_str().trim()).unwrap_or("");
        let uid = caps.get(2).map(|m| m.as_str().to_string());
        let display = if name.is_empty() {
            uid.clone().unwrap_or_else(|| trimmed.to_string())
        } else {
            name.to_string()
        };
        return (display, uid);
    }
    (trimmed.to_string(), None)
}

fn base_event(timestamp: i64, event_type: &str, summary: String, severity: Severity) -> ParsedTelemetry {
    ParsedTelemetry {
        id: Uuid::new_v4().to_string(),
        timestamp,
        event_type: event_type.to_string(),
        summary,
        severity,
        attributed_to_player: false,
        user_id: None,
        display_name: None,
        world_id: None,
        world_name: None,
        location: None,
        avatar_id: None,
        avatar_name: None,
        author_name: None,
        file_id: None,
        size_mb: None,
        particle_systems: None,
        audio_sources: None,
        colliders: None,
        is_local: false,
        detail: None,
        actor_name: None,
    }
}

pub fn parse_log_line(raw_line: &str) -> Option<ParsedTelemetry> {
    let line = raw_line.trim_end();
    if line.is_empty() {
        return None;
    }
    let header = log_header_re().captures(line)?;
    let timestamp = parse_vrc_timestamp(&header[1]);
    let level = &header[2];
    let body = &header[3];

    // 1. Authenticated user
    if body.starts_with("[Behaviour] [User Authenticated: ") || body.starts_with("[User Authenticated: ") {
        if let Some(start) = body.find("[User Authenticated: ").map(|i| i + 21) {
            if let Some(end) = body.rfind(')') {
                if end > start {
                    let (name, uid) = parse_user_display_and_id(&body[start..end]);
                    let mut ev = base_event(timestamp, "user-authenticated", format!("Authenticated as {}", name), Severity::Info);
                    ev.attributed_to_player = true;
                    ev.display_name = Some(name);
                    ev.user_id = uid;
                    ev.is_local = true;
                    return Some(ev);
                }
            }
        }
    }

    // 2. Room lifecycle
    if let Some(idx) = body.find("[Behaviour] Destination fetching: ") {
        let loc = body[idx + 32..].replace(['\r', '\n'], "").trim().to_string();
        let mut ev = base_event(timestamp, "destination-fetching", format!("Fetching destination {}", loc), Severity::Info);
        ev.location = Some(loc);
        return Some(ev);
    }

    if let Some(idx) = body.find("[Behaviour] Entering Room: ") {
        let world_name = body[idx + 27..].trim().to_string();
        let mut ev = base_event(timestamp, "world-name", format!("Entering world: {}", world_name), Severity::Info);
        ev.world_name = Some(world_name);
        return Some(ev);
    }

    if (body.contains("[Behaviour] Joining ") || body.contains("[RoomManager] Joining "))
        && !body.contains("Joining or Creating Room: ")
        && !body.contains("Joining friend: ")
    {
        if let Some(idx) = body.rfind("Joining ") {
            let loc = body[idx + 8..].replace(['\r', '\n'], "").trim().to_string();
            let world_id = loc.split(':').next().unwrap_or(&loc).to_string();
            let mut ev = base_event(timestamp, "location", format!("Joined instance {}", world_id), Severity::Info);
            ev.location = Some(loc);
            ev.world_id = Some(world_id);
            return Some(ev);
        }
    }

    if body.contains("[Behaviour] OnLeftRoom") || body.contains("[Behaviour] Successfully left room") {
        return Some(base_event(timestamp, "left-room", "Left instance".to_string(), Severity::Info));
    }

    if body.contains("VRCApplication: HandleApplicationQuit") || body.contains("Application Quit") {
        let mut ev = base_event(timestamp, "user-quit", "VRChat closed cleanly".to_string(), Severity::Info);
        ev.is_local = true;
        return Some(ev);
    }

    if body.contains("[Behaviour] I am MASTER") {
        let mut ev = base_event(timestamp, "instance-master", "You became Instance Master".to_string(), Severity::Info);
        ev.is_local = true;
        return Some(ev);
    }

    if let Some(idx) = body.find("[Behaviour] OnMasterClientSwitched") {
        let rest = body[idx + 34..].trim_start_matches("to").trim().to_string();
        let mut ev = base_event(timestamp, "instance-master", format!("Instance Master: {}", rest), Severity::Info);
        ev.display_name = Some(rest);
        return Some(ev);
    }

    // 3. Exact Player Join / Leave
    if body.contains("[Behaviour] OnPlayerJoined") && !body.contains("OnPlayerJoined:") {
        if let Some(idx) = body.rfind("OnPlayerJoined") {
            let raw = body[idx + 14..].trim();
            let raw_clean = if raw.starts_with('[') {
                raw.find(']').map(|e| raw[e + 1..].trim()).unwrap_or(raw)
            } else {
                raw
            };
            if !raw_clean.is_empty() {
                let (name, uid) = parse_user_display_and_id(raw_clean);
                let mut ev = base_event(timestamp, "player-joined", format!("{} joined", name), Severity::Info);
                ev.attributed_to_player = true;
                ev.display_name = Some(name);
                ev.user_id = uid;
                return Some(ev);
            }
        }
    }

    if body.contains("[Behaviour] OnPlayerLeft") && !body.contains("OnPlayerLeftRoom") && !body.contains("OnPlayerLeft:") {
        if let Some(idx) = body.rfind("OnPlayerLeft") {
            let raw = body[idx + 12..].trim();
            if !raw.is_empty() {
                let (name, uid) = parse_user_display_and_id(raw);
                let mut ev = base_event(timestamp, "player-left", format!("{} left", name), Severity::Info);
                ev.attributed_to_player = true;
                ev.display_name = Some(name);
                ev.user_id = uid;
                return Some(ev);
            }
        }
    }

    // 4. Avatar loading / switching / real metadata
    if body.starts_with("[Behaviour] Switching ") && body.contains(" to avatar ") {
        if let Some(pos) = body.rfind(" to avatar ") {
            let name = body[22..pos].trim().to_string();
            let av_name = body[pos + 11..].trim().to_string();
            let mut ev = base_event(timestamp, "avatar-switch", format!("{} switched to \"{}\"", name, av_name), Severity::Info);
            ev.attributed_to_player = true;
            ev.display_name = Some(name);
            ev.avatar_name = Some(av_name);
            return Some(ev);
        }
    }

    if let Some(idx) = body.find("[Behaviour] Loading avatar for ") {
        let name = body[idx + 31..].trim().to_string();
        let mut ev = base_event(timestamp, "avatar-loading", format!("Loading avatar for {}", name), Severity::Info);
        ev.attributed_to_player = true;
        ev.display_name = Some(name);
        return Some(ev);
    }

    if let Some(caps) = remote_player_re().captures(body) {
        let actor_id = caps[1].to_string();
        let mut ev = base_event(
            timestamp,
            "player-configuring",
            format!("Configuring remote Photon actor #{}", actor_id),
            Severity::Info,
        );
        ev.detail = Some(actor_id);
        return Some(ev);
    }

    if let Some(caps) = unpack_re().captures(body) {
        let av_name = caps[1].trim().to_string();
        let author = caps[2].trim().to_string();
        let mut ev = base_event(timestamp, "avatar-unpack", format!("Unpacking \"{}\" by {}", av_name, author), Severity::Info);
        ev.avatar_name = Some(av_name);
        ev.author_name = Some(author);
        return Some(ev);
    }

    if let Some(caps) = avatar_id_re().captures(body) {
        let aid = caps[1].to_string();
        let mut ev = base_event(timestamp, "avatar-id", format!("Loading avatar {}", aid), Severity::Info);
        ev.avatar_id = Some(aid);
        return Some(ev);
    }

    if let Some(caps) = analysis_req_re().captures(body) {
        let mut ev = base_event(timestamp, "avatar-analysis-request", format!("Analysis request {}", &caps[1]), Severity::Info);
        ev.file_id = Some(caps[1].to_string());
        ev.detail = Some(match caps.get(3) {
            Some(q) => format!("{}/{}/{}", &caps[1], &caps[2], q.as_str().to_ascii_lowercase()),
            None => format!("{}/{}", &caps[1], &caps[2]),
        });
        return Some(ev);
    }

    if let Some(caps) = cache_comp_re().captures(body) {
        let ps = caps[1].parse::<i64>().unwrap_or(0);
        let au = caps[2].parse::<i64>().unwrap_or(0);
        let sev = if ps >= 40 || au >= 30 { Severity::Warning } else { Severity::Info };
        let mut ev = base_event(
            timestamp,
            "avatar-components",
            format!("Avatar CacheComponents (unattributed): {} ParticleSystems, {} AudioSources", ps, au),
            sev,
        );
        ev.particle_systems = Some(ps);
        ev.audio_sources = Some(au);
        return Some(ev);
    }

    if let Some(caps) = colliders_re().captures(body) {
        let col = caps[1].parse::<i64>().unwrap_or(0);
        let sev = if col >= 32 { Severity::Warning } else { Severity::Info };
        let mut ev = base_event(timestamp, "avatar-colliders", format!("Avatar Colliders (unattributed): {}", col), sev);
        ev.colliders = Some(col);
        return Some(ev);
    }

    if let Some(caps) = download_complete_re().captures(body) {
        let size_mb = caps[3].parse::<f64>().unwrap_or(0.0);
        let sev = if size_mb >= 100.0 { Severity::Warning } else { Severity::Info };
        let mut ev = base_event(
            timestamp,
            "avatar-download-complete",
            format!("Avatar download completed ({:.1} MB)", size_mb),
            sev,
        );
        ev.size_mb = Some(size_mb);
        return Some(ev);
    }

    // 5. Real Moderation, Vote-Kick & World Events
    if body.starts_with("[ModerationManager] A vote kick has been initiated against ") && body.ends_with(", do you agree?") {
        let inner = &body[59..body.len() - 15];
        let (target, initiator) = if let Some(by_idx) = inner.find(" by ") {
            (inner[..by_idx].trim().to_string(), Some(inner[by_idx + 4..].trim().to_string()))
        } else {
            (inner.trim().to_string(), None)
        };
        let mut ev = base_event(
            timestamp,
            "vote-kick",
            match &initiator {
                Some(i) => format!("Vote-to-Kick against {} by {}", target, i),
                None => format!("Vote-to-Kick against {}", target),
            },
            Severity::High,
        );
        ev.attributed_to_player = true;
        ev.display_name = Some(target);
        ev.actor_name = initiator;
        ev.detail = Some(body.to_string());
        return Some(ev);
    }

    if let Some(caps) = mod_event_re().captures(body) {
        let action = caps[1].to_ascii_lowercase();
        let target = caps[2].trim().to_string();
        let target_uid = caps.get(3).map(|m| m.as_str().to_string());
        let actor = caps.get(4).map(|m| m.as_str().trim().to_string());
        let sev = if action == "banned" { Severity::High } else { Severity::Warning };
        let mut ev = base_event(
            timestamp,
            &format!("moderation-{}", action.trim_end_matches('d').trim_end_matches('e')),
            format!("Instance {}: {}", action, target),
            sev,
        );
        ev.attributed_to_player = true;
        ev.display_name = Some(target);
        ev.user_id = target_uid;
        ev.actor_name = actor;
        ev.detail = Some(body.to_string());
        return Some(ev);
    }

    // 6. Stickers / Pedestals / Portals / Video Players (authentic Scarlet/VRCX log lines)
    if let Some(caps) = sticker_re().captures(body) {
        let mut ev = base_event(timestamp, "sticker-spawn", format!("{} spawned sticker", &caps[2]), Severity::Info);
        ev.attributed_to_player = true;
        ev.user_id = Some(caps[1].to_string());
        ev.display_name = Some(caps[2].to_string());
        return Some(ev);
    }

    if let Some(caps) = pedestal_re().captures(body) {
        let mut ev = base_event(timestamp, "pedestal-spawn", format!("{} spawned {} pedestal", &caps[2], &caps[3]), Severity::Info);
        ev.attributed_to_player = true;
        ev.user_id = Some(caps[1].to_string());
        ev.display_name = Some(caps[2].to_string());
        return Some(ev);
    }

    if let Some(caps) = prop_re().captures(body) {
        let mut ev = base_event(timestamp, "prop-spawn", format!("Prop {} spawned", &caps[1]), Severity::Info);
        ev.attributed_to_player = true;
        ev.user_id = Some(caps[2].to_string());
        return Some(ev);
    }

    if body.contains("[Behaviour] Instantiated a (Clone [") && body.contains("] Portals/PortalInternalDynamic)") {
        return Some(base_event(timestamp, "portal-spawn", "Portal spawned in instance".to_string(), Severity::Info));
    }

    if let Some(caps) = protv_re().captures(body) {
        let mut ev = base_event(timestamp, "video-play", format!("Video requested by {}: {}", &caps[1], caps[2].trim()), Severity::Info);
        ev.attributed_to_player = true;
        ev.display_name = Some(caps[1].to_string());
        ev.detail = Some(caps[2].trim().to_string());
        return Some(ev);
    }

    // VRCX Media, Resource Downloads, Screenshots, Session Modes, & Warnings (from LogWatcher.cs)
    if let Some(idx) = body.find("[VRC Camera] Took screenshot to: ") {
        let path = body[idx + 33..].trim().to_string();
        let mut ev = base_event(timestamp, "screenshot", format!("Screenshot saved: {}", path), Severity::Info);
        ev.detail = Some(path);
        return Some(ev);
    }

    if let Some(idx) = body.find("nowplaying {") {
        let json_part = body[idx + 11..].trim().to_string();
        let mut ev = base_event(timestamp, "nowplaying", "Media NowPlaying updated".to_string(), Severity::Info);
        ev.detail = Some(json_part);
        return Some(ev);
    }

    if body.contains("[Video Playback] Attempting to resolve URL '") || body.contains("[Video Playback] Resolving URL '") {
        if let Some(q1) = body.find('\'') {
            if let Some(q2) = body.rfind('\'') {
                if q2 > q1 + 1 {
                    let url = body[q1 + 1..q2].to_string();
                    let mut ev = base_event(timestamp, "video-play", format!("Video resolving URL: {}", url), Severity::Info);
                    ev.detail = Some(url);
                    return Some(ev);
                }
            }
        }
    }

    if let Some(idx) = body.find("[String Download] Attempting to load String from URL '") {
        let rest = &body[idx + 54..];
        let url = rest.trim_end_matches('\'').to_string();
        if !url.starts_with("http://127.0.0.1:22500") && !url.starts_with("http://localhost:22500") {
            let mut ev = base_event(timestamp, "resource-load-string", format!("String download: {}", url), Severity::Info);
            ev.detail = Some(url);
            return Some(ev);
        }
    }

    if let Some(idx) = body.find("[Image Download] Attempting to load image from URL '") {
        let rest = &body[idx + 52..];
        let url = rest.trim_end_matches('\'').to_string();
        if !url.starts_with("http://127.0.0.1:22500") && !url.starts_with("http://localhost:22500") {
            let mut ev = base_event(timestamp, "resource-load-image", format!("Image download: {}", url), Severity::Info);
            ev.detail = Some(url);
            return Some(ev);
        }
    }

    if body.contains("[Video Playback] ERROR: ") || body.contains("[AVProVideo] Error: ") || body.contains("Attempted to play an untrusted URL") {
        let mut ev = base_event(timestamp, "video-error", format!("Video error: {}", body.chars().take(160).collect::<String>()), Severity::Warning);
        ev.detail = Some(body.to_string());
        return Some(ev);
    }

    if body.contains("[ModerationManager] This instance will be reset in ") {
        let mut ev = base_event(timestamp, "instance-reset-warning", body.to_string(), Severity::Warning);
        ev.detail = Some(body.to_string());
        return Some(ev);
    }

    if let Some(idx) = body.find("[ModerationManager] Vote to kick ") {
        let rest = &body[idx + 33..];
        let mut ev = base_event(timestamp, "vote-kick-succeeded", format!("Vote-to-kick outcome: {}", rest), Severity::High);
        ev.detail = Some(body.to_string());
        return Some(ev);
    }

    if body.contains("[ModerationManager]") && (body.to_ascii_lowercase().contains("warning") || body.to_ascii_lowercase().contains("warned") || body.to_ascii_lowercase().contains("kicked")) {
        let low = body.to_ascii_lowercase();
        let (et, sev) = if low.contains("warn") {
            ("moderation-warn", Severity::High)
        } else {
            ("moderation-kick", Severity::Critical)
        };
        let mut ev = base_event(timestamp, et, body.chars().take(180).collect(), sev);
        ev.detail = Some(body.to_string());
        return Some(ev);
    }

    if body.contains("Maximum number (384) of shader global keywords exceeded") {
        return Some(base_event(timestamp, "shader-keywords-limit", "Shader Global Keyword Limit (384) reached in world/avatar".to_string(), Severity::Warning));
    }

    if body.starts_with("Could not Start OSC: ") {
        return Some(base_event(timestamp, "osc-bind-error", format!("VRChat OSC failed to bind port: {}", body), Severity::Warning));
    }

    if body.contains("Initializing VRSDK.") || body.starts_with("STEAMVR HMD Model: ") {
        return Some(base_event(timestamp, "openvr-init", "VR mode initialized (OpenVR)".to_string(), Severity::Info));
    }

    if body == "VR Disabled" || body.starts_with("Initializing XR Failed.") {
        return Some(base_event(timestamp, "desktop-mode", "VRChat running in Desktop mode".to_string(), Severity::Info));
    }

    // 7. Real Crash / Disconnection Vectors (instance-level logs)
    if body.contains("DXGI_ERROR_DEVICE_REMOVED")
        || body.contains("DXGI_ERROR_DEVICE_HUNG")
        || body.contains("HRESULT: 0x887a0005")
        || body.contains("Graphics device crash")
    {
        let mut ev = base_event(timestamp, "gpu-driver-crash", format!("GPU / DirectX device error: {}", body), Severity::Critical);
        ev.detail = Some(body.to_string());
        return Some(ev);
    }

    if body.contains("OutOfMemoryException") || body.contains("[TextureManagement] Over cache size") {
        let mut ev = base_event(timestamp, "oom-crash", format!("Memory / VRAM exhaustion: {}", body), Severity::Critical);
        ev.detail = Some(body.to_string());
        return Some(ev);
    }

    if body.contains("Master is not sending any events! Moving to a new instance.")
        || body.contains("Failed to connect to instance")
        || body.contains("Could not join instance")
    {
        let mut ev = base_event(timestamp, "join-blocked", format!("Instance join / master failure: {}", body), Severity::Warning);
        ev.detail = Some(body.to_string());
        return Some(ev);
    }

    if body.contains("OnDisconnected") || body.contains("Disconnected from server") {
        let mut ev = base_event(timestamp, "disconnected", format!("Disconnected: {}", body), Severity::Warning);
        ev.detail = Some(body.to_string());
        return Some(ev);
    }

    if body.contains("Rejecting RPC")
        || body.contains("TooManyOperations")
        || (level == "Warning" && (body.contains("Photon") || body.contains("VRCPlayer")))
    {
        let short_sum = if body.chars().count() > 140 {
            format!("{}…", body.chars().take(140).collect::<String>())
        } else {
            body.to_string()
        };
        let mut ev = base_event(timestamp, "instance-network-log", short_sum, Severity::Info);
        ev.detail = Some(body.chars().take(240).collect());
        return Some(ev);
    }

    if (level == "Error" || level == "Exception")
        && !body.contains("Missing resource reference")
        && !body.contains("Request Finished with Error!")
    {
        let mut ev = base_event(
            timestamp,
            "vrc-error",
            format!("VRChat {}: {}", level, body.chars().take(160).collect::<String>()),
            Severity::Info,
        );
        ev.detail = Some(body.to_string());
        return Some(ev);
    }

    None
}
