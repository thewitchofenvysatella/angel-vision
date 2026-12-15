use crate::models::{AppSettings, EncounterRecord, PersistentNote, VrcConfigSettings, VrcFriend};
use crate::vrc_api::AvtrDbHit;
use serde_json::Value;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::process::Command;

pub fn get_vrc_appdata_dir() -> PathBuf {
    if let Ok(up) = std::env::var("USERPROFILE") {
        PathBuf::from(up).join("AppData").join("LocalLow").join("VRChat").join("VRChat")
    } else if let Ok(la) = std::env::var("LOCALAPPDATA") {
        PathBuf::from(la).join("..").join("LocalLow").join("VRChat").join("VRChat")
    } else {
        PathBuf::from(".")
    }
}

pub fn get_vrc_photos_dir() -> PathBuf {
    if let Ok(up) = std::env::var("USERPROFILE") {
        let onedrive = PathBuf::from(&up).join("OneDrive").join("Pictures").join("VRChat");
        if onedrive.exists() {
            return onedrive;
        }
        return PathBuf::from(up).join("Pictures").join("VRChat");
    }
    PathBuf::from(".")
}

/// Reads VRChat's `LocalPlayerModerations/{user_id}-show-hide-user.vrcset` file (from VRCX's `LocalPlayerModerations.cs`).
/// Returns `004` = hideAvatar, `005` = showAvatar mapped by `usr_...` ID.
pub fn read_local_vrcset_moderations(current_user_id: &str) -> HashMap<String, i16> {
    let mut map = HashMap::new();
    if current_user_id.trim().is_empty() {
        return map;
    }
    let path = get_vrc_appdata_dir()
        .join("LocalPlayerModerations")
        .join(format!("{}-show-hide-user.vrcset", current_user_id.trim()));
    let Ok(raw) = std::fs::read_to_string(&path) else {
        return map;
    };
    for line in raw.lines() {
        let trimmed = line.trim();
        if trimmed.len() < 4 {
            continue;
        }
        if let Some(space_idx) = trimmed.find(' ') {
            let uid = &trimmed[..space_idx];
            if let Ok(code) = trimmed[trimmed.len() - 3..].trim().parse::<i16>() {
                map.insert(uid.to_string(), code);
            }
        }
    }
    map
}

/// Reads VRChat's `%LocalLow%\VRChat\VRChat\config.json` and measures `Cache-WindowsPlayer` size.
pub fn read_vrc_config_and_cache() -> VrcConfigSettings {
    let dir = get_vrc_appdata_dir();
    let cfg_path = dir.join("config.json");
    let mut out = VrcConfigSettings::default();
    if let Ok(raw) = std::fs::read_to_string(&cfg_path) {
        out.raw_exists = true;
        if let Ok(v) = serde_json::from_str::<Value>(&raw) {
            out.cache_size_gb = v.get("cache_size").and_then(|x| x.as_u64()).map(|n| n as u32);
            out.cache_expiry_delay_days = v
                .get("cache_expiry_delay")
                .and_then(|x| x.as_u64())
                .map(|n| n as u32);
            out.cache_directory = v
                .get("cache_directory")
                .and_then(|x| x.as_str())
                .unwrap_or("")
                .to_string();
            out.picture_output_folder = v
                .get("picture_output_folder")
                .and_then(|x| x.as_str())
                .unwrap_or("")
                .to_string();
            out.fpv_steadycam_fov = v
                .get("fpv_steadycam_fov")
                .and_then(|x| x.as_u64())
                .map(|n| n as u32);
            out.camera_res_width = v
                .get("camera_res_width")
                .and_then(|x| x.as_u64())
                .map(|n| n as u32);
            out.camera_res_height = v
                .get("camera_res_height")
                .and_then(|x| x.as_u64())
                .map(|n| n as u32);
            out.screenshot_res_width = v
                .get("screenshot_res_width")
                .and_then(|x| x.as_u64())
                .map(|n| n as u32);
            out.screenshot_res_height = v
                .get("screenshot_res_height")
                .and_then(|x| x.as_u64())
                .map(|n| n as u32);
            out.disable_rich_presence = v
                .get("disableRichPresence")
                .and_then(|x| x.as_bool())
                .unwrap_or(false);
        }
    }
    let cache_root = if !out.cache_directory.trim().is_empty() {
        PathBuf::from(out.cache_directory.trim()).join("Cache-WindowsPlayer")
    } else {
        dir.join("Cache-WindowsPlayer")
    };
    out.used_cache_bytes = dir_size_limited(&cache_root, 0);
    out
}

fn dir_size_limited(path: &Path, depth: u8) -> u64 {
    if depth > 4 || !path.exists() {
        return 0;
    }
    let mut sum = 0u64;
    let Ok(rd) = std::fs::read_dir(path) else {
        return 0;
    };
    for ent in rd.flatten() {
        if let Ok(meta) = ent.metadata() {
            if meta.is_file() {
                sum = sum.saturating_add(meta.len());
            } else if meta.is_dir() {
                sum = sum.saturating_add(dir_size_limited(&ent.path(), depth + 1));
            }
        }
    }
    sum
}

pub fn write_vrc_config(cfg: &VrcConfigSettings) -> Result<(), String> {
    let dir = get_vrc_appdata_dir();
    let _ = std::fs::create_dir_all(&dir);
    let cfg_path = dir.join("config.json");
    let mut obj = if let Ok(raw) = std::fs::read_to_string(&cfg_path) {
        serde_json::from_str::<serde_json::Map<String, Value>>(&raw).unwrap_or_default()
    } else {
        serde_json::Map::new()
    };

    if let Some(sz) = cfg.cache_size_gb {
        obj.insert("cache_size".to_string(), Value::Number(sz.max(30).into()));
    } else {
        obj.remove("cache_size");
    }
    if let Some(exp) = cfg.cache_expiry_delay_days {
        obj.insert("cache_expiry_delay".to_string(), Value::Number(exp.max(30).into()));
    } else {
        obj.remove("cache_expiry_delay");
    }
    if !cfg.cache_directory.trim().is_empty() {
        obj.insert("cache_directory".to_string(), Value::String(cfg.cache_directory.trim().to_string()));
    } else {
        obj.remove("cache_directory");
    }
    if !cfg.picture_output_folder.trim().is_empty() {
        obj.insert("picture_output_folder".to_string(), Value::String(cfg.picture_output_folder.trim().to_string()));
    } else {
        obj.remove("picture_output_folder");
    }
    if let Some(fov) = cfg.fpv_steadycam_fov {
        obj.insert("fpv_steadycam_fov".to_string(), Value::Number(fov.clamp(30, 110).into()));
    } else {
        obj.remove("fpv_steadycam_fov");
    }
    if let (Some(w), Some(h)) = (cfg.camera_res_width, cfg.camera_res_height) {
        obj.insert("camera_res_width".to_string(), Value::Number(w.into()));
        obj.insert("camera_res_height".to_string(), Value::Number(h.into()));
    }
    if let (Some(w), Some(h)) = (cfg.screenshot_res_width, cfg.screenshot_res_height) {
        obj.insert("screenshot_res_width".to_string(), Value::Number(w.into()));
        obj.insert("screenshot_res_height".to_string(), Value::Number(h.into()));
    }
    obj.insert("disableRichPresence".to_string(), Value::Bool(cfg.disable_rich_presence));

    let text = serde_json::to_string_pretty(&Value::Object(obj)).map_err(|e| e.to_string())?;
    std::fs::write(&cfg_path, text).map_err(|e| e.to_string())
}

pub fn sweep_old_vrc_cache(older_than_days: u64) -> Result<(usize, u64), String> {
    let dir = get_vrc_appdata_dir().join("Cache-WindowsPlayer");
    if !dir.exists() {
        return Ok((0, 0));
    }
    let cutoff = std::time::SystemTime::now()
        .checked_sub(std::time::Duration::from_secs(older_than_days * 86400))
        .unwrap_or(std::time::UNIX_EPOCH);
    let mut removed_dirs = 0usize;
    let mut freed_bytes = 0u64;
    let rd = std::fs::read_dir(&dir).map_err(|e| e.to_string())?;
    for ent in rd.flatten() {
        let p = ent.path();
        if !p.is_dir() {
            continue;
        }
        if let Ok(meta) = ent.metadata() {
            if let Ok(modified) = meta.modified() {
                if modified < cutoff {
                    let sz = dir_size_limited(&p, 0);
                    if std::fs::remove_dir_all(&p).is_ok() {
                        removed_dirs += 1;
                        freed_bytes += sz;
                    }
                }
            }
        }
    }
    Ok((removed_dirs, freed_bytes))
}

pub fn backup_vrchat_registry(dest_path: &Path) -> Result<(), String> {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        let st = Command::new("reg")
            .args([
                "export",
                r"HKCU\Software\VRChat\VRChat",
                &dest_path.display().to_string(),
                "/y",
            ])
            .creation_flags(CREATE_NO_WINDOW)
            .status()
            .map_err(|e| e.to_string())?;
        if st.success() {
            Ok(())
        } else {
            Err("reg export exited with non-zero status".to_string())
        }
    }
    #[cfg(not(windows))]
    {
        let _ = dest_path;
        Err("Registry backup only supported on Windows".to_string())
    }
}

pub fn restore_vrchat_registry(src_path: &Path) -> Result<(), String> {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        let st = Command::new("reg")
            .args(["import", &src_path.display().to_string()])
            .creation_flags(CREATE_NO_WINDOW)
            .status()
            .map_err(|e| e.to_string())?;
        if st.success() {
            Ok(())
        } else {
            Err("reg import failed".to_string())
        }
    }
    #[cfg(not(windows))]
    {
        let _ = src_path;
        Err("Registry restore only supported on Windows".to_string())
    }
}

pub fn open_folder_in_explorer(path: &Path) {
    #[cfg(windows)]
    {
        let _ = Command::new("explorer").arg(path).spawn();
    }
    #[cfg(not(windows))]
    {
        let _ = path;
    }
}

pub fn build_launch_args_preview(s: &AppSettings) -> String {
    let mut args = Vec::new();
    if let Some(fps) = s.launch_fps {
        if fps > 0 {
            args.push(format!("--fps={}", fps));
        }
    }
    if s.launch_sdk_debug_logs {
        args.push("--enable-sdk-log-levels".to_string());
    }
    if s.launch_debug_gui {
        args.push("--enable-debug-gui".to_string());
    }
    if s.launch_udon_debug {
        args.push("--enable-udon-debug-logging".to_string());
    }
    if !s.launch_extra_args.trim().is_empty() {
        args.push(s.launch_extra_args.trim().to_string());
    }
    args.join(" ")
}

fn csv_escape(raw: &str) -> String {
    if raw.contains(',') || raw.contains('"') || raw.contains('\n') || raw.contains('\r') {
        format!("\"{}\"", raw.replace('"', "\"\""))
    } else {
        raw.to_string()
    }
}

/// Extracts Discord handles from friends' statusDescription & bios just like VRCX's `ExportDiscordNamesDialog`.
pub fn export_discord_names_csv(friends: &[VrcFriend]) -> String {
    let mut lines = vec!["DisplayName,UserID,DiscordHandle".to_string()];
    let re = regex::Regex::new(r"(?i)(?:discord|dc|dis)(?: |=|:|˸|;)(.+)").ok();
    for f in friends {
        let mut handle = None;
        if let Some(sd) = &f.status_description {
            if let Some(r) = &re {
                if let Some(cap) = r.captures(sd) {
                    handle = Some(cap[1].trim().to_string());
                }
            }
        }
        if handle.is_none() {
            if let Some(bio) = &f.bio {
                if let Some(r) = &re {
                    if let Some(cap) = r.captures(bio) {
                        handle = Some(cap[1].trim().to_string());
                    }
                }
            }
        }
        if let Some(h) = handle {
            if !h.is_empty() {
                lines.push(format!(
                    "{},{},{}",
                    csv_escape(&f.display_name),
                    csv_escape(&f.id),
                    csv_escape(&h)
                ));
            }
        }
    }
    lines.join("\n")
}

pub fn export_friends_csv(friends: &[VrcFriend]) -> String {
    let mut lines = vec!["DisplayName,UserID,TrustRank,State,WorldName".to_string()];
    for f in friends {
        lines.push(format!(
            "{},{},{},{},{}",
            csv_escape(&f.display_name),
            csv_escape(&f.id),
            csv_escape(&f.trust_rank),
            csv_escape(&f.state),
            csv_escape(f.world_name.as_deref().unwrap_or(""))
        ));
    }
    lines.join("\n")
}

pub fn export_notes_csv(notes: &[PersistentNote], encounters: &[EncounterRecord]) -> String {
    let mut lines = vec!["EntityType,EntityID,EntityName,Tag,Severity,Note".to_string()];
    for n in notes {
        lines.push(format!(
            "{},{},{},{},{},{}",
            n.entity_type.as_str(),
            csv_escape(&n.entity_id),
            csv_escape(&n.entity_name),
            csv_escape(&n.category_tag),
            n.severity.as_str(),
            csv_escape(&n.content)
        ));
    }
    for e in encounters {
        if !e.notes.trim().is_empty() {
            lines.push(format!(
                "encounter,{},{},Encounter Memo,info,{}",
                csv_escape(e.user_id.as_deref().unwrap_or(&e.user_key)),
                csv_escape(&e.display_name),
                csv_escape(e.notes.trim())
            ));
        }
    }
    lines.join("\n")
}

pub fn export_own_avatars_csv(avatars: &[crate::models::VrcOwnAvatarItem], avtrdb: &[AvtrDbHit]) -> String {
    let mut lines = vec!["AvatarID,Name,ReleaseStatus,Tags,UpdatedAt".to_string()];
    for a in avatars {
        lines.push(format!(
            "{},{},{},{},{}",
            csv_escape(&a.id),
            csv_escape(&a.name),
            csv_escape(&a.release_status),
            csv_escape(&a.tags.join(" | ")),
            csv_escape(&a.updated_at)
        ));
    }
    if avatars.is_empty() {
        for h in avtrdb {
            lines.push(format!(
                "{},{},public,{},",
                csv_escape(&h.id),
                csv_escape(&h.name),
                csv_escape(&h.author_name)
            ));
        }
    }
    lines.join("\n")
}
