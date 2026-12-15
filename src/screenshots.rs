use crate::models::{MutualEntityRef, ScreenshotEntry};
use std::collections::HashSet;
use std::fs::{self, File};
use std::io::{Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::time::UNIX_EPOCH;

const PNG_MAGIC: [u8; 8] = [137, 80, 78, 71, 13, 10, 26, 10];

fn decode_xml_entities(raw: &str) -> String {
    raw.replace("&amp;", "&")
        .replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&quot;", "\"")
        .replace("&apos;", "'")
}

fn extract_tag(text: &str, open_tag: &str, close_tag: &str) -> Option<String> {
    let start = text.find(open_tag)? + open_tag.len();
    let end = text[start..].find(close_tag)?;
    Some(decode_xml_entities(text[start..start + end].trim()))
}

pub fn parse_png_screenshot_metadata(path: &Path) -> ScreenshotEntry {
    let meta = fs::metadata(path).ok();
    let size_bytes = meta.as_ref().map(|m| m.len()).unwrap_or(0);
    let mtime_ms = meta
        .and_then(|m| m.modified().ok())
        .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
        .map(|d| d.as_millis() as i64)
        .unwrap_or_else(|| chrono::Utc::now().timestamp_millis());

    let mut entry = ScreenshotEntry {
        file_path: path.to_string_lossy().to_string(),
        file_name: path
            .file_name()
            .and_then(|s| s.to_str())
            .unwrap_or("screenshot.png")
            .to_string(),
        taken_at: mtime_ms,
        size_bytes,
        world_id: None,
        world_name: None,
        author_id: None,
        author_name: None,
        note: None,
        metadata_source: "none".to_string(),
        players: Vec::new(),
    };

    let Ok(mut file) = File::open(path) else {
        return entry;
    };
    let mut magic = [0u8; 8];
    if file.read_exact(&mut magic).is_err() || magic != PNG_MAGIC {
        return entry;
    }

    let mut pos: u64 = 8;
    let mut head = [0u8; 8];
    while pos + 8 <= size_bytes {
        if file.seek(SeekFrom::Start(pos)).is_err() || file.read_exact(&mut head).is_err() {
            break;
        }
        let len = u32::from_be_bytes([head[0], head[1], head[2], head[3]]) as u64;
        let ctype = std::str::from_utf8(&head[4..8]).unwrap_or("");
        if ctype == "IEND" {
            break;
        }
        if (ctype == "tEXt" || ctype == "iTXt") && len > 0 && len < 512_000 {
            let mut payload = vec![0u8; len as usize];
            if file.read_exact(&mut payload).is_ok() {
                let text = String::from_utf8_lossy(&payload);
                if let Some(after_desc) = text.strip_prefix("Description\0") {
                    if let Some(json_start) = after_desc.find('{') {
                        let json_str = after_desc[json_start..].trim();
                        if let Ok(v) = serde_json::from_str::<serde_json::Value>(json_str) {
                            entry.metadata_source = "vrcx".to_string();
                            let world = v.get("World").or_else(|| v.get("world"));
                            let author = v.get("Author").or_else(|| v.get("author"));
                            let players = v
                                .get("Players")
                                .or_else(|| v.get("players"))
                                .and_then(|p| p.as_array());
                            entry.world_id = world
                                .and_then(|w| w.get("Id").or_else(|| w.get("id")))
                                .and_then(|s| s.as_str())
                                .map(|s| s.to_string());
                            entry.world_name = world
                                .and_then(|w| w.get("Name").or_else(|| w.get("name")))
                                .and_then(|s| s.as_str())
                                .map(|s| s.to_string());
                            entry.author_id = author
                                .and_then(|a| a.get("Id").or_else(|| a.get("id")))
                                .and_then(|s| s.as_str())
                                .map(|s| s.to_string());
                            entry.author_name = author
                                .and_then(|a| a.get("DisplayName").or_else(|| a.get("displayName")))
                                .and_then(|s| s.as_str())
                                .map(|s| s.to_string());
                            entry.note = v
                                .get("Note")
                                .or_else(|| v.get("note"))
                                .and_then(|s| s.as_str())
                                .map(|s| s.to_string());
                            if let Some(ts_str) = v
                                .get("Timestamp")
                                .or_else(|| v.get("timestamp"))
                                .and_then(|s| s.as_str())
                            {
                                if let Ok(dt) = chrono::DateTime::parse_from_rfc3339(ts_str) {
                                    entry.taken_at = dt.timestamp_millis();
                                }
                            }
                            if let Some(arr) = players {
                                for p in arr {
                                    let pid = p
                                        .get("Id")
                                        .or_else(|| p.get("id"))
                                        .and_then(|s| s.as_str())
                                        .unwrap_or("")
                                        .to_string();
                                    let pname = p
                                        .get("DisplayName")
                                        .or_else(|| p.get("displayName"))
                                        .and_then(|s| s.as_str())
                                        .unwrap_or(if pid.is_empty() { "Unknown" } else { &pid })
                                        .to_string();
                                    entry.players.push(MutualEntityRef { id: pid, name: pname });
                                }
                            }
                            return entry;
                        }
                    }
                }

                if text.contains("XML:com.adobe.xmp") {
                    entry.metadata_source = "xmp".to_string();
                    if let Some(wid) = extract_tag(&text, "<vrc:WorldID>", "</vrc:WorldID>") {
                        entry.world_id = Some(wid);
                    }
                    if let Some(wn) = extract_tag(&text, "<vrc:WorldDisplayName>", "</vrc:WorldDisplayName>") {
                        entry.world_name = Some(wn);
                    }
                    if let Some(aid) = extract_tag(&text, "<vrc:AuthorID>", "</vrc:AuthorID>") {
                        entry.author_id = Some(aid);
                    }
                    if let Some(an) = extract_tag(&text, "<xmp:Author>", "</xmp:Author>") {
                        entry.author_name = Some(an);
                    }
                    if let Some(ts) = extract_tag(&text, "<xmp:CreateDate>", "</xmp:CreateDate>") {
                        if let Ok(dt) = chrono::DateTime::parse_from_rfc3339(&ts) {
                            entry.taken_at = dt.timestamp_millis();
                        }
                    }
                }
            }
        }
        pos = pos.saturating_add(12).saturating_add(len);
    }

    entry
}

fn walk_pngs(dir: &Path, depth: usize, out: &mut Vec<(i64, PathBuf)>) {
    if depth > 3 {
        return;
    }
    let Ok(rd) = fs::read_dir(dir) else {
        return;
    };
    for ent in rd.flatten() {
        let p = ent.path();
        if p.is_dir() {
            walk_pngs(&p, depth + 1, out);
        } else if p
            .extension()
            .and_then(|e| e.to_str())
            .map(|e| e.eq_ignore_ascii_case("png"))
            .unwrap_or(false)
        {
            let mt = ent
                .metadata()
                .ok()
                .and_then(|m| m.modified().ok())
                .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
                .map(|d| d.as_millis() as i64)
                .unwrap_or(0);
            out.push((mt, p));
        }
    }
}

pub fn scan_vrchat_screenshots(limit: usize) -> Vec<ScreenshotEntry> {
    let mut dirs = HashSet::new();
    if let Ok(up) = std::env::var("USERPROFILE") {
        dirs.insert(PathBuf::from(&up).join("Pictures").join("VRChat"));
        dirs.insert(PathBuf::from(&up).join("OneDrive").join("Pictures").join("VRChat"));
    }
    let mut found = Vec::new();
    for d in dirs {
        if d.exists() {
            walk_pngs(&d, 0, &mut found);
        }
    }
    found.sort_by(|a, b| b.0.cmp(&a.0));
    found
        .into_iter()
        .take(limit)
        .map(|(_, p)| parse_png_screenshot_metadata(&p))
        .collect()
}
