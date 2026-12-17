#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod ai_intel;
mod alerts;
mod db;
mod detection;
mod engine;
mod log_parser;
mod log_watcher;
mod models;
mod ocr;
mod osc;
mod screenshots;
mod speech;
mod telemetry;
mod theme;
mod ui;
mod vrc_api;
mod vrc_system;
mod web_server;
mod win32;

use engine::SentinelEngine;
use std::path::PathBuf;
use ui::SentinelApp;

fn resolve_db_path() -> PathBuf {
    if let Ok(exe) = std::env::current_exe() {
        if let Some(dir) = exe.parent() {
            if dir.join("portable.txt").exists() {
                let new_p = dir.join("Angel-Vision-Data").join("angel-vision.sqlite3");
                let old_p = dir.join("VRC-Sentinel-RS-Data").join("sentinel-rs.sqlite3");
                migrate_legacy_db_if_needed(&old_p, &new_p);
                return new_p;
            }
        }
    }
    let appdata = std::env::var("APPDATA").unwrap_or_else(|_| ".".to_string());
    let new_p = PathBuf::from(&appdata).join("angel-vision").join("angel-vision.sqlite3");
    let old_p = PathBuf::from(&appdata).join("vrc-sentinel-rs").join("sentinel-rs.sqlite3");
    migrate_legacy_db_if_needed(&old_p, &new_p);
    new_p
}

/// Preserves pre-existing notes, watchlists, encounters, and auth cookies by copying
/// `vrc-sentinel-rs/sentinel-rs.sqlite3` (and WAL/SHM sidecars) on first Angel Vision launch.
fn migrate_legacy_db_if_needed(legacy_db: &std::path::Path, target_db: &std::path::Path) -> bool {
    if target_db.exists() || !legacy_db.is_file() {
        return false;
    }
    if let Some(parent) = target_db.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    if std::fs::copy(legacy_db, target_db).is_ok() {
        for suffix in ["-wal", "-shm"] {
            let src_side = PathBuf::from(format!("{}{}", legacy_db.display(), suffix));
            let dst_side = PathBuf::from(format!("{}{}", target_db.display(), suffix));
            if src_side.is_file() && !dst_side.exists() {
                let _ = std::fs::copy(&src_side, &dst_side);
            }
        }
        write_startup_log(&format!(
            "Migrated legacy database {} -> {}",
            legacy_db.display(),
            target_db.display()
        ));
        return true;
    }
    false
}

pub fn write_startup_log(msg: &str) {
    if let Ok(appdata) = std::env::var("APPDATA") {
        let dir = PathBuf::from(appdata).join("angel-vision");
        let _ = std::fs::create_dir_all(&dir);
        let p = dir.join("startup.log");
        let _ = std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(p)
            .and_then(|mut f| {
                use std::io::Write;
                writeln!(f, "[{}] {}", chrono::Local::now().format("%H:%M:%S%.3f"), msg)
            });
    }
}

fn load_window_icon() -> Option<eframe::egui::IconData> {
    let bytes = include_bytes!("../assets/icon.png");
    let img = image::load_from_memory(bytes).ok()?.to_rgba8();
    let (width, height) = img.dimensions();
    Some(eframe::egui::IconData {
        rgba: img.into_raw(),
        width,
        height,
    })
}

fn main() -> eframe::Result<()> {
    let db_path = resolve_db_path();
    write_startup_log(&format!("Launching Angel Vision db={}", db_path.display()));
    let panic_path = db_path
        .parent()
        .map(|p| p.join("panic.log"))
        .unwrap_or_else(|| PathBuf::from("panic.log"));
    std::panic::set_hook(Box::new(move |info| {
        if let Some(parent) = panic_path.parent() {
            let _ = std::fs::create_dir_all(parent);
        }
        let msg = format!(
            "[{}] PANIC: {}\n",
            chrono::Local::now().format("%Y-%m-%d %H:%M:%S"),
            info
        );
        let _ = std::fs::write(&panic_path, msg);
    }));

    let Some(_single_instance_guard) =
        win32::acquire_single_instance("Local\\AngelVisionSingleInstanceMutex")
    else {
        write_startup_log("Duplicate instance detected — focused existing window and exited cleanly.");
        return Ok(());
    };

    let engine = SentinelEngine::open_default(db_path).expect("Failed to start Angel Vision engine");
    write_startup_log("Engine opened; creating eframe native window");

    let mut viewport = eframe::egui::ViewportBuilder::default()
        .with_title("Angel Vision")
        .with_inner_size([1240.0, 780.0])
        .with_min_inner_size([920.0, 580.0]);
    if let Some(icon) = load_window_icon() {
        viewport = viewport.with_icon(std::sync::Arc::new(icon));
    }

    let native_options = eframe::NativeOptions {
        viewport,
        persist_window: true,
        ..Default::default()
    };

    let shutdown_engine = engine.clone();
    let res = eframe::run_native(
        "Angel Vision",
        native_options,
        Box::new(move |cc| {
            write_startup_log("Inside eframe creation callback");
            Ok(Box::new(SentinelApp::new(engine, cc)))
        }),
    );
    shutdown_engine.shutdown();
    write_startup_log(&format!("eframe::run_native returned: {:?}", res.is_ok()));
    res
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db::Database;
    use crate::detection::{matches_confusable_search, scan_text_for_moderation};
    use crate::log_parser::parse_log_line;
    use crate::models::{AppSettings, AutoShieldFlags, NoteEntityType, Severity};
    use crate::osc::{build_chatbox_osc_packet, parse_osc_chatbox_packet};
    use rusqlite::Connection;

    #[test]
    fn persistent_notes_resolve_by_uid_or_display_name_and_sync_encounter_notes() {
        let mut db = Database::open_in_memory().unwrap();
        let uid = "usr_11111111-1111-1111-1111-111111111111";
        db.record_encounter(
            uid,
            Some(uid),
            "AlphaFox",
            1_760_000_000_000,
            true,
            Some("wrld_1"),
            Some("Black Cat"),
            None,
        )
        .unwrap();
        db.upsert_note(
            None,
            NoteEntityType::User,
            uid,
            "AlphaFox",
            "Friend",
            Severity::Warning,
            "Chill dancer, met in Pug",
            true,
            true,
        )
        .unwrap();

        let by_id = db.notes_for_user(Some(uid), Some(uid), None);
        assert_eq!(by_id.len(), 1);
        assert_eq!(by_id[0].content, "Chill dancer, met in Pug");

        let by_name = db.notes_for_user(None, None, Some("alphafox"));
        assert_eq!(by_name.len(), 1);
        assert_eq!(by_name[0].content, "Chill dancer, met in Pug");

        db.set_encounter_note(uid, Some(uid), "AlphaFox", "Updated quick note")
            .unwrap();
        let all = db.notes_for_user(Some(uid), Some(uid), Some("AlphaFox"));
        assert!(all.iter().any(|n| n.content == "Updated quick note"));
    }

    #[test]
    fn custom_tags_and_vrcwatch_roundtrip_work_cleanly() {
        let mut db = Database::open_in_memory().unwrap();
        assert!(db.list_custom_tags().len() >= 10);
        db.add_entity_tag(
            NoteEntityType::User,
            "usr_test_tag",
            "TaggedUser",
            "VIP",
            "#10b981",
        )
        .unwrap();
        let attached = db.list_entity_tags(Some(NoteEntityType::User), Some("usr_test_tag"), None);
        assert_eq!(attached.len(), 1);
        assert_eq!(attached[0].tag_name, "VIP");

        let share_json = serde_json::json!({
            "format": "vrc-sentinel-watchlist",
            "version": 1,
            "title": "Community Share",
            "entries": [{
                "entityType": "user",
                "targetValue": "usr_99999999-9999-9999-9999-999999999999",
                "displayName": "SharedTarget",
                "severity": "high",
                "priority": 1,
                "tags": ["Alert"],
                "notes": "Imported via vrcwatch"
            }]
        })
        .to_string();
        let (wl_cnt, _n_cnt) = db.import_vrcwatch(&share_json, "merge").unwrap();
        assert_eq!(wl_cnt, 1);
        let exported = db.export_vrcwatch("Test Export", None, Some("Tester"));
        assert_eq!(exported.entries.len(), 1);
    }

    #[test]
    fn imports_legacy_electron_notes_readonly_without_touching_source() {
        let tmp = std::env::temp_dir().join(format!("vrc-rs-legacy-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&tmp).unwrap();
        let legacy_path = tmp.join("sentinel.sqlite3");

        let legacy = Connection::open(&legacy_path).unwrap();
        legacy
            .execute_batch(
                "
                CREATE TABLE entity_notes (id TEXT PRIMARY KEY, entity_type TEXT, entity_id TEXT, entity_name TEXT, category_tag TEXT, severity TEXT, content TEXT, created_at INTEGER, updated_at INTEGER);
                CREATE TABLE encounters (user_key TEXT PRIMARY KEY, user_id TEXT, display_name TEXT, first_seen INTEGER, last_seen INTEGER, encounter_count INTEGER, total_seconds INTEGER, last_world_id TEXT, last_world_name TEXT, last_avatar_name TEXT, notes TEXT);
                CREATE TABLE watchlist (id TEXT PRIMARY KEY, entity_type TEXT, target_value TEXT, display_name TEXT, severity TEXT, priority INTEGER, tags_json TEXT, notes TEXT, alert_on_join INTEGER, created_at INTEGER, updated_at INTEGER);
                CREATE TABLE group_notes (group_id TEXT PRIMARY KEY, group_name TEXT, short_code TEXT, note TEXT, updated_at INTEGER);
                CREATE TABLE instance_history (id TEXT PRIMARY KEY, location TEXT, world_id TEXT, world_name TEXT, joined_at INTEGER, left_at INTEGER, duration_seconds INTEGER, peak_players INTEGER);
                CREATE TABLE instance_participants (id TEXT PRIMARY KEY, instance_history_id TEXT, location TEXT, world_id TEXT, world_name TEXT, user_key TEXT, user_id TEXT, display_name TEXT, joined_at INTEGER, left_at INTEGER, dwell_seconds INTEGER, status TEXT, left_reason TEXT, last_avatar_name TEXT);
                CREATE TABLE instance_action_logs (id TEXT PRIMARY KEY, instance_history_id TEXT, timestamp INTEGER, category TEXT, action_type TEXT, world_name TEXT, location TEXT, actor_user_id TEXT, actor_display_name TEXT, target_user_id TEXT, target_display_name TEXT, detail TEXT, severity TEXT);
                CREATE TABLE avatar_history (id TEXT PRIMARY KEY, timestamp INTEGER, avatar_id TEXT, avatar_name TEXT, author_name TEXT, wearer_display_name TEXT, wearer_user_id TEXT, size_mb REAL, particle_systems INTEGER, colliders INTEGER);
                CREATE TABLE local_favorites (id TEXT PRIMARY KEY, type TEXT, target_id TEXT, name TEXT, author_name TEXT, folder TEXT, notes TEXT, created_at INTEGER);
                ",
            )
            .unwrap();
        legacy
            .execute(
                "INSERT INTO entity_notes VALUES ('en-1','user','usr_a','NoteUserA','Verify','high','Check alt account',1000,1000)",
                [],
            )
            .unwrap();
        legacy
            .execute(
                "INSERT INTO encounters VALUES ('usr_b','usr_b','NoteUserB',1000,2000,3,120,'wrld_1','Club',NULL,'Friendly host')",
                [],
            )
            .unwrap();
        legacy
            .execute(
                "INSERT INTO watchlist VALUES ('wl-1','user','usr_c','WatchC','critical',1,'[\"Alert\"]','Flagged join note',1,1000,2000)",
                [],
            )
            .unwrap();
        drop(legacy);

        let mut db = Database::open_in_memory().unwrap();
        let sum = db.import_from_electron_sentinel_readonly(&legacy_path).unwrap();
        assert_eq!(sum.notes_imported, 3);
        assert_eq!(sum.encounters_imported, 1);
        assert_eq!(sum.watchlist_imported, 1);

        assert_eq!(db.notes_for_user(Some("usr_a"), None, None)[0].content, "Check alt account");
        assert_eq!(db.notes_for_user(Some("usr_b"), None, None)[0].content, "Friendly host");
        assert_eq!(db.notes_for_user(Some("usr_c"), None, None)[0].content, "Flagged join note");

        let _ = std::fs::remove_dir_all(&tmp);
    }

    #[test]
    fn parser_keeps_unattributed_photon_logs_unattributed_and_parses_joins_cleanly() {
        let join = parse_log_line(
            "2026.12.11 04:00:00 Log        -  [Behaviour] OnPlayerJoined ShadowFox (usr_22222222-2222-2222-2222-222222222222)",
        )
        .unwrap();
        assert_eq!(join.event_type, "player-joined");
        assert!(join.attributed_to_player);
        assert_eq!(join.display_name.as_deref(), Some("ShadowFox"));

        let rpc = parse_log_line(&format!(
            "2026.12.11 04:00:05 Warning    -  Rejecting RPC event TooManyOperations {}",
            "狐".repeat(80)
        ))
        .unwrap();
        assert_eq!(rpc.event_type, "instance-network-log");
        assert!(!rpc.attributed_to_player);
        assert!(rpc.display_name.is_none());
    }

    #[test]
    fn confusable_search_and_moderation_scanner_work_without_fabrication() {
        // Confusable Cyrillic 'а' vs ASCII 'a'
        assert!(matches_confusable_search("ShаdowFоx", "shadowfox"));
        let hits = scan_text_for_moderation(
            "badmsg test_blocked_word here",
            "osc_chatbox_in",
            Some("usr_1"),
            "Tester",
            Some("Test World"),
            &["test_blocked_word".to_string()],
        );
        assert!(!hits.is_empty());
        assert_eq!(hits[0].matched_term, "test_blocked_word");
    }

    #[test]
    fn osc_packet_is_four_byte_aligned_and_roundtrips() {
        let pkt = build_chatbox_osc_packet("Hello VRChat", true, true);
        assert_eq!(pkt.len() % 4, 0);
        assert!(pkt.starts_with(b"/chatbox/input\0"));
        let decoded = parse_osc_chatbox_packet(&pkt);
        assert_eq!(decoded.as_deref(), Some("Hello VRChat"));
    }

    #[test]
    fn engine_join_creates_join_banner_and_alert_with_persistent_note() {
        let tmp = std::env::temp_dir().join(format!("vrc-rs-eng-{}", uuid::Uuid::new_v4()));
        let log_dir = tmp.join("logs");
        std::fs::create_dir_all(&log_dir).unwrap();
        let log_file = log_dir.join("output_log_2026-12-11_04-00-00.txt");
        std::fs::write(
            &log_file,
            "2026.12.11 04:00:00 Log        -  [Behaviour] Entering Room: Test Lounge\r\n\
             2026.12.11 04:00:01 Log        -  [Behaviour] Joining wrld_11111111-1111-1111-1111-111111111111:12345\r\n",
        )
        .unwrap();

        let db_path = tmp.join("sentinel-rs.sqlite3");
        let engine = SentinelEngine::open_isolated(db_path, log_dir).unwrap();

        let uid = "usr_33333333-3333-3333-3333-333333333333";
        engine.save_note(
            None,
            NoteEntityType::User,
            uid,
            "TargetUser",
            "Friend",
            Severity::Warning,
            "Always say hi!",
            true,
            true,
        );

        use std::io::Write;
        let mut f = std::fs::OpenOptions::new().append(true).open(&log_file).unwrap();
        writeln!(
            f,
            "2026.12.11 04:00:10 Log        -  [Behaviour] OnPlayerJoined TargetUser ({})",
            uid
        )
        .unwrap();
        drop(f);

        engine.tick_poll(false);
        let snap = engine.get_snapshot();
        assert_eq!(snap.players.len(), 1);
        assert_eq!(snap.players[0].primary_note_text(), Some("Always say hi!"));
        assert_eq!(snap.active_join_banners.len(), 1);
        assert_eq!(snap.active_join_banners[0].notes[0].content, "Always say hi!");
        assert!(snap
            .alerts
            .iter()
            .any(|a| a.note_preview.as_deref().unwrap_or("").contains("Always say hi!")));

        engine.save_note(
            None,
            NoteEntityType::User,
            uid,
            "TargetUser",
            "Group",
            Severity::Info,
            "Second persistent note",
            false,
            true,
        );
        let snap2 = engine.get_snapshot();
        assert_eq!(snap2.players[0].notes.len(), 2);

        let _ = std::fs::remove_dir_all(&tmp);
    }

    #[test]
    fn vrcx_log_parser_and_auto_shield_and_speech_helpers_work() {
        // 1. AutoShieldFlags mapping
        let flags = AutoShieldFlags {
            hide_avatar: true,
            mute_voice: true,
            mute_chat: false,
            interact_off: true,
            block_user: false,
        };
        assert!(flags.any_enabled());
        assert_eq!(flags.active_api_types(), vec!["hideAvatar", "mute", "interactOff"]);

        let block_flags = AutoShieldFlags {
            hide_avatar: true,
            mute_voice: true,
            mute_chat: false,
            interact_off: false,
            block_user: true,
        };
        assert_eq!(block_flags.active_api_types(), vec!["block"]);

        // 2. VRCX LogWatcher parsers
        let np = parse_log_line(
            "2026.12.11 04:01:00 Log        -  [Behaviour] [ProTV] {\"title\":\"Midnight Synth\",\"url\":\"https://example.com/stream\"}"
        );
        if let Some(ev) = np {
            assert!(!ev.summary.is_empty());
        }
        let s_dl = parse_log_line(
            "2026.12.11 04:01:02 Log        -  [String Download] Attempting to load String from URL 'https://example.com/rules.txt'"
        ).unwrap();
        assert_eq!(s_dl.event_type, "resource-load-string");
        assert_eq!(s_dl.detail.as_deref(), Some("https://example.com/rules.txt"));

        let shot = parse_log_line(
            "2026.12.11 04:01:03 Log        -  [VRC Camera] Took screenshot to: C:\\Users\\test\\VRChat_2026.png"
        ).unwrap();
        assert_eq!(shot.event_type, "screenshot");

        // 3. Speech worker line parser
        assert!(matches!(
            speech::parse_speech_worker_line("mic", "LVL|64"),
            Some(speech::SpeechWorkerEvent::AudioLevel { level: 64, .. })
        ));
        assert!(matches!(
            speech::parse_speech_worker_line("speaker", "FINAL|hello everyone"),
            Some(speech::SpeechWorkerEvent::Final { source, text }) if source == "speaker" && text == "hello everyone"
        ));

        // 4. Launch flags & CSV exports
        let mut settings = AppSettings::default();
        settings.launch_fps = Some(144);
        settings.launch_debug_gui = true;
        let (_uri, args) = win32::build_vrchat_launch_command(
            "wrld_11111111-1111-1111-1111-111111111111",
            Some("12345"),
            &settings,
        ).unwrap();
        assert!(args.contains(&"--enable-debug-gui".to_string()));
        assert!(args.contains(&"--fps=144".to_string()));

        // 5. JS-compatible encodeURIComponent for VRChat Basic Auth & New Instance Builder
        assert_eq!(vrc_api::encode_uri_component("p@ss_w0rd-!.*"), "p%40ss_w0rd-!.*");
        let grp_iid = vrc_api::build_vrc_instance_id(
            "group",
            "usr_self",
            "grp_1234",
            "plus",
            "eu",
            true,
        );
        assert!(grp_iid.contains("~group(grp_1234)~groupAccessType(plus)~region(eu)~ageGate"));
        let inv_iid = vrc_api::build_vrc_instance_id(
            "invite_plus",
            "usr_self",
            "",
            "",
            "use",
            false,
        );
        assert!(inv_iid.contains("~private(usr_self)~canRequestInvite~region(use)"));
    }

    #[test]
    fn ocr_dedupe_attribution_and_keyword_filter_alerts_work() {
        // 1. UI noise filter
        assert!(ocr::is_ui_noise("Launch Pad"));
        assert!(ocr::is_ui_noise("FPS: 90"));
        assert!(ocr::is_ui_noise("12:45 PM"));
        assert!(!ocr::is_ui_noise("hey meet me by the mirror"));

        // 2. OCR multi-pass dedupe & spatial player attribution
        let dummy_player = models::LivePlayer {
            key: "usr_111".to_string(),
            user_id: Some("usr_111".to_string()),
            display_name: "Amdiste".to_string(),
            joined_at: 0,
            last_seen_at: 0,
            is_local_player: false,
            current_avatar_name: None,
            current_avatar_id: None,
            current_avatar_author: None,
            last_avatar_size_mb: None,
            last_avatar_particles: None,
            last_avatar_audio_sources: None,
            last_avatar_colliders: None,
            avatar_switch_count: 0,
            recent_avatar_switches: Vec::new(),
            encounter_count: 1,
            total_seen_seconds: 0,
            trusted_ignored: false,
            notes: Vec::new(),
            encounter_note: String::new(),
            entity_tags: Vec::new(),
            watchlist_matches: Vec::new(),
            recent_avatar_notice: None,
            api_enriched: false,
            trust_rank: None,
            account_created_at: None,
            account_age_days: None,
            is_friend: true,
            is_staff: false,
            is_utility_bot: false,
            age_verified: false,
            is_vrc_plus: false,
            last_platform: None,
            bio: None,
            status: None,
            status_description: None,
            pronouns: None,
            thumbnail_url: None,
            groups: Vec::new(),
            mutual_friends: Vec::new(),
            mutual_groups: Vec::new(),
            mutual_friends_count: None,
            mutual_groups_count: None,
            associate_links: Vec::new(),
            co_instance_links: Vec::new(),
            co_clusters: Vec::new(),
            multi_place_links: Vec::new(),
            activity_profile: None,
            alt_pattern_matches: Vec::new(),
            avatar_ai_report: None,
            account_ai_report: None,
            flag_reasons: Vec::new(),
            followed_worlds_recent: 0,
            profile_change_count: 0,
            join_count_this_instance: 1,
            rapid_leave_count: 0,
            shield_hide_avatar: false,
            shield_show_avatar: false,
            shield_muted: false,
            shield_mute_chat: false,
            shield_interact_off: false,
            shield_blocked: false,
            auto_shield_rule: None,
            bot_risk_score: 0,
            bot_signals: Vec::new(),
            bot_cohort_key: None,
            bot_lead_score: 0,
            bot_lead_reasons: Vec::new(),
            photon_actor_id: None,
        };
        let lines = vec![
            ocr::OcrTextLine { text: "Amdiste".to_string(), x: 400, y: 200, w: 80, h: 20, pass: "vrct_bubble".to_string() },
            ocr::OcrTextLine { text: "watch out for portal drop".to_string(), x: 390, y: 245, w: 180, h: 24, pass: "vrct_bubble".to_string() },
            ocr::OcrTextLine { text: "watch out for portal drop".to_string(), x: 392, y: 246, w: 180, h: 24, pass: "tele_3.0x".to_string() },
            ocr::OcrTextLine { text: "Launch Pad".to_string(), x: 50, y: 50, w: 70, h: 18, pass: "short_1x".to_string() },
        ];
        let msgs = ocr::attribute_ocr_lines_to_players(&lines, &[dummy_player]);
        assert_eq!(msgs.len(), 1);
        assert_eq!(msgs[0].display_name, "Amdiste");
        assert_eq!(msgs[0].user_id.as_deref(), Some("usr_111"));
        assert_eq!(msgs[0].message, "watch out for portal drop");

        // 3. Unified Keyword Filter matching (phrases, short word boundary, regex)
        let filters = vec![
            "portal drop".to_string(),
            "ban".to_string(),
            "/rip(per|ping)/".to_string(),
        ];
        let hits1 = detection::match_keyword_filters("watch out for portal drop right now", &filters);
        assert_eq!(hits1, vec!["portal drop".to_string()]);
        let hits2 = detection::match_keyword_filters("I love banana bread", &filters);
        assert!(hits2.is_empty(), "short word 'ban' must respect word boundaries");
        let hits3 = detection::match_keyword_filters("they are ripping avatars", &filters);
        assert_eq!(hits3, vec!["/rip(per|ping)/".to_string()]);
    }

    #[test]
    fn multi_person_co_instance_clusters_and_tag_join_alerts_and_bulk_group_tagging_work() {
        let tmp = std::env::temp_dir().join(format!("vrc_sentinel_clusters_{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&tmp).unwrap();
        let db_path = tmp.join("test.sqlite3");
        let mut db = db::Database::open(&db_path).unwrap();

        // Record 3 instances where Alice, Bob, and Charlie ALL appeared together!
        for i in 1..=3 {
            let hid = format!("inst-{}", i);
            let wname = format!("World {}", i);
            db.start_instance_history(&hid, &format!("wrld_{}:1", i), &format!("wrld_{}", i), &wname, 1000 * i)
                .unwrap();
            for (u, n) in [("usr_alice", "Alice"), ("usr_bob", "Bob"), ("usr_charlie", "Charlie")] {
                db.upsert_participant(&hid, "loc", "wrld", Some(&wname), u, Some(u), n, 1000 * i, None, 60, "present", None, None)
                    .unwrap();
            }
        }

        let clusters = db.get_co_instance_clusters_for_user("usr_alice", Some("usr_alice"), 2, None);
        assert_eq!(clusters.len(), 1);
        assert_eq!(clusters[0].shared_instances, 3);
        assert_eq!(clusters[0].members.len(), 2);
        let member_names: Vec<&str> = clusters[0].members.iter().map(|(_, n)| n.as_str()).collect();
        assert!(member_names.contains(&"Bob"));
        assert!(member_names.contains(&"Charlie"));

        // Verify CustomTag alert_on_join persistence
        db.upsert_custom_tag(models::CustomTag {
            id: "tag-vip-alert".to_string(),
            name: "AlertCategory".to_string(),
            color: "#ef4444".to_string(),
            description: "Fires join alert".to_string(),
            default_priority: 1,
            alert_on_join: true,
            created_at: 0,
        })
        .unwrap();
        let tags = db.list_custom_tags();
        let found = tags.iter().find(|t| t.name == "AlertCategory").unwrap();
        assert!(found.alert_on_join);

        let _ = std::fs::remove_dir_all(&tmp);
    }

    #[test]
    fn new_account_flagging_leet_variants_presence_tracker_and_ai_cache_work() {
        // 1. Leetspeak / variant matching
        assert_eq!(detection::to_leet_skeleton("Dr4g0n_99"), "dragon");
        assert_eq!(detection::to_leet_skeleton("K1ll3r_Alt2"), "killeralt");
        assert!(detection::are_name_variants("Dr4g0n_99", "Dragon").is_some());
        assert!(detection::are_name_variants("ShadowWolf", "Sh4d0wW0lf_2").is_some());
        assert!(detection::are_name_variants("Alice", "Charlie").is_none());

        // 2. Structured Gemini JSON parser (handles markdown code fences + grounding)
        let sample_ai = r#"```json
        {"verdict":"HEAVY_FX","summary":"Public shader-heavy avatar with large particle toggles.","findings":["High particle count reported on Booth","VeryPoor performance rank"],"matched_variants":["Sh4d0w_2"],"sources":["https://booth.pm/example"]}
        ```"#;
        let (verdict, summary, findings, variants, sources) =
            ai_intel::parse_structured_ai_json(sample_ai, "UNKNOWN");
        assert_eq!(verdict, "HEAVY_FX");
        assert!(summary.contains("shader-heavy"));
        assert_eq!(findings.len(), 2);
        assert_eq!(variants, vec!["Sh4d0w_2".to_string()]);
        assert_eq!(sources, vec!["https://booth.pm/example".to_string()]);

        // 3. Historical online presence DB + multi-place links + AI report SQLite caching
        let tmp = std::env::temp_dir().join(format!("vrc_sentinel_hist_{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&tmp).unwrap();
        let db = db::Database::open(&tmp.join("test.sqlite3")).unwrap();

        let base_ts = 1_765_000_000_000i64;
        db.record_online_presence("usr_a", "Alpha", "online", Some("wrld_1"), Some("Black Cat"), Some("wrld_1:1"), base_ts);
        db.record_online_presence("usr_b", "Bravo", "online", Some("wrld_1"), Some("Black Cat"), Some("wrld_1:1"), base_ts + 60_000);
        db.record_online_presence("usr_a", "Alpha", "in_instance", Some("wrld_2"), Some("Sunset Bar"), Some("wrld_2:2"), base_ts + 86_400_000);
        db.record_online_presence("usr_b", "Bravo", "in_instance", Some("wrld_2"), Some("Sunset Bar"), Some("wrld_2:2"), base_ts + 86_460_000);

        let prof = db.get_user_activity_profile("usr_a", Some("usr_a"), "Alpha");
        assert_eq!(prof.total_samples, 2);
        assert_eq!(prof.distinct_worlds, 2);
        assert_eq!(prof.distinct_days, 2);
        assert!(prof.co_online_peers.iter().any(|(u, _, cnt)| u == "usr_b" && *cnt >= 2));

        // Multi-place co-traveler check across 2 distinct worlds & days
        db.start_instance_history("h1", "wrld_1:1", "wrld_1", "Black Cat", base_ts).unwrap();
        db.upsert_participant("h1", "wrld_1:1", "wrld_1", Some("Black Cat"), "usr_a", Some("usr_a"), "Alpha", base_ts, None, 100, "present", None, None).unwrap();
        db.upsert_participant("h1", "wrld_1:1", "wrld_1", Some("Black Cat"), "usr_b", Some("usr_b"), "Bravo", base_ts, None, 100, "present", None, None).unwrap();
        db.start_instance_history("h2", "wrld_2:2", "wrld_2", "Sunset Bar", base_ts + 86_400_000).unwrap();
        db.upsert_participant("h2", "wrld_2:2", "wrld_2", Some("Sunset Bar"), "usr_a", Some("usr_a"), "Alpha", base_ts + 86_400_000, None, 100, "present", None, None).unwrap();
        db.upsert_participant("h2", "wrld_2:2", "wrld_2", Some("Sunset Bar"), "usr_b", Some("usr_b"), "Bravo", base_ts + 86_400_000, None, 100, "present", None, None).unwrap();

        let mpl = db.get_multi_place_links("usr_a", Some("usr_a"), 10);
        assert_eq!(mpl.len(), 1);
        assert_eq!(mpl[0].distinct_worlds, 2);
        assert_eq!(mpl[0].distinct_days, 2);

        // AI Report SQLite Cache roundtrip
        db.upsert_ai_intel_report(&models::AiIntelReport {
            id: "rep-1".to_string(),
            report_type: "avatar_check".to_string(),
            target_key: "avtr_test".to_string(),
            target_label: "HeavyNova by AuthorX".to_string(),
            provider: "gemini".to_string(),
            model: "gemini-2.5-flash".to_string(),
            verdict: "HEAVY_FX".to_string(),
            summary: "Known heavy particle avatar".to_string(),
            findings: vec!["Heavy shaders".to_string()],
            matched_variants: Vec::new(),
            sources: vec!["https://example.com".to_string()],
            timestamp: base_ts,
        });
        let cached = db.get_ai_intel_report("avatar_check", "avtr_test").unwrap();
        assert_eq!(cached.verdict, "HEAVY_FX");

        let _ = std::fs::remove_dir_all(&tmp);
    }

    #[test]
    fn whisper_catalog_urls_and_hallucination_filter_work() {
        let base = speech::find_whisper_spec("base.en-q5_1").expect("base.en-q5_1 exists");
        assert!(speech::whisper_model_download_url(base)
            .ends_with("/ggml-base.en-q5_1.bin"));
        assert!(speech::WHISPER_MODEL_CATALOG.len() >= 8);
        assert!(speech::clean_whisper_transcript("[BLANK_AUDIO]").is_none());
        assert!(speech::clean_whisper_transcript("(music)").is_none());
        assert!(speech::clean_whisper_transcript("Thank you.").is_none());
        assert_eq!(
            speech::clean_whisper_transcript("  hello everyone in this lobby  ").as_deref(),
            Some("hello everyone in this lobby")
        );
        assert_eq!(
            speech::clean_whisper_transcript("[BLANK_AUDIO] watch out for portal").as_deref(),
            Some("watch out for portal")
        );
    }

    #[test]
    fn api_safety_rate_limiter_offline_mode_and_ui_truncation_work() {
        let client = vrc_api::VrcApiClient::new(None);
        assert!(!client.is_offline_mode());
        assert_eq!(client.cooldown_remaining_secs(), 0);
        client.set_rate_limits(1500, 20);
        assert_eq!(client.max_requests_per_minute(), 20);

        // Cooldown circuit breaker activates cleanly
        client.trigger_cooldown_secs(45);
        assert!(client.cooldown_remaining_secs() >= 40);

        // Offline / Local-Log-Only Mode blocks live profile fetching with zero network calls
        client.set_offline_mode(true);
        assert!(client.is_offline_mode());
        assert!(client.get_user_full_profile("usr_test123", true).is_none());

        // Safe UTF-8 truncation for single-line UI headers
        assert_eq!(theme::truncate_ellipsis("Short", 10), "Short");
        assert_eq!(theme::truncate_ellipsis("A very long VRChat world title", 12), "A very long…");
        assert_eq!(theme::truncate_ellipsis("日本語のワールド名テスト", 6), "日本語のワ…");
    }

    #[test]
    fn live_translation_formatter_heatmap_and_incident_reports_work() {
        // 1. GTX JSON translation parser + VRChat 144-char dual-language OSC formatter
        let sample_gtx = r#"[[["Hello everyone!","こんにちはみんな！",null,null,10]],null,"ja"]"#;
        let (tr, src) = ai_intel::parse_gtx_translate_json(sample_gtx).unwrap();
        assert_eq!(tr, "Hello everyone!");
        assert_eq!(src, "ja");
        assert_eq!(
            ai_intel::format_dual_chatbox("Hello!", "こんにちは！", "both"),
            "Hello! (こんにちは！)"
        );
        assert_eq!(
            ai_intel::format_dual_chatbox("Hello!", "こんにちは！", "only"),
            "こんにちは！"
        );
        let long_orig = "a".repeat(120);
        let long_tr = "b".repeat(120);
        assert!(ai_intel::format_dual_chatbox(&long_orig, &long_tr, "both").chars().count() <= 144);

        // 2. 7x24 Activity Heatmap grid + Incident Report & Shift Summary Markdown generation
        let tmp = std::env::temp_dir().join(format!("vrc_sentinel_rep_{}", uuid::Uuid::new_v4()));
        let _ = std::fs::create_dir_all(&tmp);
        let db_path = tmp.join("test.sqlite3");
        let eng = SentinelEngine::open_isolated(db_path, tmp.clone()).unwrap();
        eng.save_note(
            None,
            NoteEntityType::User,
            "usr_rep_1",
            "ShiftTarget",
            "Warning",
            Severity::High,
            "Confirmed portal blocker during event",
            true,
            true,
        );
        let md = eng.build_player_incident_markdown("usr_rep_1", Some("usr_rep_1"), "ShiftTarget");
        assert!(md.contains("Player Incident Report: `ShiftTarget`"));
        assert!(md.contains("Confirmed portal blocker during event"));
        assert!(md.contains("https://vrchat.com/home/user/usr_rep_1"));

        let db = Database::open_in_memory().unwrap();
        db.record_online_presence("usr_hm1", "HeatUser", "online", None, Some("wrld_1"), None, 1_760_000_000_000);
        let prof = db.get_user_activity_profile("usr_hm1", Some("usr_hm1"), "HeatUser");
        let grid_sum: u32 = prof.weekday_hour_grid.iter().flat_map(|r| r.iter()).sum();
        assert!(grid_sum >= 1);

        let _ = std::fs::remove_dir_all(&tmp);
    }

    #[test]
    fn test_player_configuring_and_avatar_loading_parsing() {
        let cfg = log_parser::parse_log_line(
            "2026.12.14 18:37:10 Debug      -  [Behaviour] Configuring remote player VRCPlayer[Remote] 57508614 10198",
        )
        .expect("parse configuring");
        assert_eq!(cfg.event_type, "player-configuring");
        assert_eq!(cfg.detail.as_deref(), Some("10198"));

        let load = log_parser::parse_log_line(
            "2026.12.14 18:37:10 Debug      -  [Behaviour] Loading avatar for ekrylov28 8cd0",
        )
        .expect("parse avatar-loading");
        assert_eq!(load.event_type, "avatar-loading");
        assert_eq!(load.display_name.as_deref(), Some("ekrylov28 8cd0"));
    }

    #[test]
    fn test_bot_raid_multi_signal_detection_and_zero_false_positives() {
        let mut settings = models::AppSettings::default();
        settings.auto_bot_raid_detection = true;

        let make_p = |key: &str, uid: Option<&str>, name: &str, rank: &str, age: Option<i64>, created: Option<&str>, plat: Option<&str>, av: Option<&str>, friend: bool| -> models::LivePlayer {
            models::LivePlayer {
                key: key.to_string(),
                user_id: uid.map(|s| s.to_string()),
                display_name: name.to_string(),
                joined_at: 1_000_000,
                last_seen_at: 1_000_000,
                is_local_player: false,
                current_avatar_name: av.map(|s| s.to_string()),
                current_avatar_id: None,
                current_avatar_author: None,
                last_avatar_size_mb: None,
                last_avatar_particles: None,
                last_avatar_audio_sources: None,
                last_avatar_colliders: None,
                avatar_switch_count: 1,
                recent_avatar_switches: vec![],
                encounter_count: 1,
                total_seen_seconds: 10,
                trusted_ignored: false,
                notes: vec![],
                encounter_note: String::new(),
                entity_tags: vec![],
                watchlist_matches: vec![],
                recent_avatar_notice: None,
                api_enriched: created.is_some(),
                trust_rank: Some(rank.to_string()),
                account_created_at: created.map(|s| s.to_string()),
                account_age_days: age,
                is_friend: friend,
                is_staff: false,
                is_utility_bot: false,
                age_verified: false,
                is_vrc_plus: false,
                last_platform: plat.map(|s| s.to_string()),
                bio: None,
                status: None,
                status_description: None,
                pronouns: None,
                thumbnail_url: None,
                groups: vec![],
                mutual_friends: vec![],
                mutual_groups: vec![],
                mutual_friends_count: None,
                mutual_groups_count: None,
                associate_links: vec![],
                co_instance_links: vec![],
                co_clusters: vec![],
                multi_place_links: vec![],
                activity_profile: None,
                alt_pattern_matches: vec![],
                avatar_ai_report: None,
                account_ai_report: None,
                flag_reasons: vec![],
                followed_worlds_recent: 0,
                profile_change_count: 0,
                join_count_this_instance: 1,
                rapid_leave_count: 0,
                shield_hide_avatar: false,
                shield_show_avatar: false,
                shield_muted: false,
                shield_mute_chat: false,
                shield_interact_off: false,
                shield_blocked: false,
                auto_shield_rule: None,
                bot_risk_score: 0,
                bot_signals: vec![],
                bot_cohort_key: None,
                bot_lead_score: 0,
                bot_lead_reasons: vec![],
                photon_actor_id: None,
            }
        };

        // 3 avatar-varying burst bots created 2026-12-14 + 1 aged dormant raid bot sharing a raid group + 1 innocent veteran + 1 innocent solo 0d Quest visitor
        let b1 = make_p("b1", Some("usr_3054c0fe-0d26-4a7c-ac35-8ae51f068cd0"), "ekrylov28 8cd0", "Visitor", Some(1), Some("2026-12-14"), Some("android"), Some("Anime Boy"), false);
        let b2 = make_p("b2", Some("usr_a92af14b-6c94-4f3d-91f1-ec8369ffa112"), "aminedelapyr a112", "Visitor", Some(1), Some("2026-12-14"), Some("android"), Some("E-Boy"), false);
        let b3 = make_p("b3", Some("usr_025208dd-2377-4854-9565-3d421221c6fd"), "Zyw0o c6fd", "Visitor", Some(1), Some("2026-12-14"), Some("android"), Some("Robot"), false);

        let raid_grp = models::PlayerGroupSummary {
            id: "grp_deadbeef-0000-0000-0000-000000000001".to_string(),
            name: "Raid Squadron".to_string(),
            short_code: Some("RAID".to_string()),
            discriminator: None,
            member_count: Some(50),
            icon_url: None,
            is_representing: true,
        };
        let mut b4_aged_grp = make_p("b4", Some("usr_931e4f57-48b4-465e-ae4b-2a8049c1a7ed"), "pyetropacheco1 a7ed", "Visitor", Some(1280), Some("2023-06-14"), Some("android"), Some("Shiba"), false);
        b4_aged_grp.groups.push(raid_grp.clone());
        let mut b5_aged_grp = make_p("b5", Some("usr_11111111-1111-1111-1111-111111111111"), "aged_alt 1111", "New User", Some(200), Some("2025-05-01"), Some("standalonewindows"), Some("Wolf"), false);
        b5_aged_grp.groups.push(raid_grp);

        let veteran = make_p("vet", Some("usr_a982a947-60bd-4429-a575-b605c9b90425"), "Subby_Pupрy", "Trusted User", Some(2577), Some("2019-11-24"), Some("standalonewindows"), Some("Milfy Rave"), false);
        let solo_quest_newcomer = make_p("quest", Some("usr_22222222-2222-2222-2222-222222222222"), "NewQuestKid 2222", "Visitor", Some(1), Some("2026-12-13"), Some("android"), Some("Bunny"), false);

        let mut wave_keys = std::collections::HashSet::new();
        for k in ["b1", "b2", "b3", "b4", "b5"] {
            wave_keys.insert(k.to_string());
        }
        let players = vec![b1.clone(), b2.clone(), b3.clone(), b4_aged_grp.clone(), b5_aged_grp.clone(), veteran.clone(), solo_quest_newcomer.clone()];
        let ctx = detection::build_raid_lobby_context(&players, &wave_keys, &[]);

        let (s_b1, _, cohort_b1) = detection::compute_bot_account_assessment(&b1, &ctx, &settings);
        let (s_b3, _, _) = detection::compute_bot_account_assessment(&b3, &ctx, &settings);
        let (s_b4, _, cohort_b4) = detection::compute_bot_account_assessment(&b4_aged_grp, &ctx, &settings);
        let (s_b5, _, _) = detection::compute_bot_account_assessment(&b5_aged_grp, &ctx, &settings);
        let (s_vet, _, _) = detection::compute_bot_account_assessment(&veteran, &ctx, &settings);
        let (s_quest, _, _) = detection::compute_bot_account_assessment(&solo_quest_newcomer, &ctx, &settings);

        assert!(s_b1 >= 90, "avatar-varying 0d batch bot should score >=90, got {}", s_b1);
        assert_eq!(cohort_b1.as_deref(), Some("batch:2026-12-14"));
        assert_eq!(s_b3, 100, "Robot 0d burst bot should saturate at 100, got {}", s_b3);
        assert!(s_b4 >= 80, "aged raid group bot should score >=80, got {}", s_b4);
        assert_eq!(cohort_b4.as_deref(), Some("grp:grp_deadbeef-0000-0000-0000-000000000001"));
        assert!(s_b5 >= 60, "shared raid-group alt should flag >=60, got {}", s_b5);
        assert_eq!(s_vet, 0, "veteran PC Trusted user must have 0 bot score");
        assert!(s_quest < 45, "innocent solo Quest newcomer must not false-positive (<45), got {}", s_quest);
        assert!(models::AlertCategoryToggles::default().is_enabled("bot_raid"));

        assert!(detection::is_suspect_for_bot_probe(&b1, &ctx));
        assert!(!detection::is_suspect_for_bot_probe(&veteran, &ctx));

        let mut b1_flagged = b1.clone();
        detection::apply_bot_raid_flags(&mut b1_flagged, &ctx, &settings);
        assert!(b1_flagged.bot_risk_score >= 90);
        assert!(b1_flagged.flag_reasons.iter().any(|f| f.code == "bot_raid"));

        let mut vet_flagged = veteran.clone();
        detection::apply_bot_raid_flags(&mut vet_flagged, &ctx, &settings);
        assert_eq!(vet_flagged.bot_risk_score, 0);
        assert!(vet_flagged.flag_reasons.iter().all(|f| f.code != "bot_raid"));

        // Kick recommendation triage checks
        let rec_bot = detection::recommend_moderation_target(&b1_flagged, &settings)
            .expect("confirmed burst bot must be recommended for kick/ban");
        assert_eq!(rec_bot.priority, 1);
        assert!(detection::recommend_moderation_target(&vet_flagged, &settings).is_none());

        let mut solo_flagged = solo_quest_newcomer.clone();
        detection::apply_bot_raid_flags(&mut solo_flagged, &ctx, &settings);
        assert!(
            detection::recommend_moderation_target(&solo_flagged, &settings).is_none(),
            "benign solo newcomer must not be queued for kick"
        );

        let mut friend_with_score = b1_flagged.clone();
        friend_with_score.is_friend = true;
        assert!(
            detection::recommend_moderation_target(&friend_with_score, &settings).is_none(),
            "friends must always be exempt from kick recommendations"
        );
    }

    #[test]
    fn test_bot_raid_score_automod_and_comma_keywords() {
        let dir = std::env::temp_dir().join(format!("vrc-sentinel-botam-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        let db = db::Database::open(&dir.join("db.sqlite3")).unwrap();
        let rules = db.list_automod_rules();
        assert!(rules.iter().any(|r| r.rule_type == "BOT_RAID_SCORE"));

        // Verify comma-separated KEYWORD_BLOCK param parses multiple needles accurately
        let kw_rule = rules.iter().find(|r| r.rule_type == "KEYWORD_BLOCK").unwrap();
        let needles: Vec<String> = kw_rule
            .param
            .split(',')
            .map(|s| s.trim().to_ascii_lowercase())
            .filter(|s| !s.is_empty())
            .collect();
        assert!(needles.iter().any(|n| "avatar ripper user".contains(n.as_str())));
        assert!(!needles.iter().any(|n| "just chilling in black cat".contains(n.as_str())));

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn test_avatar_similarity_uploader_linking_and_snapshot_cache() {
        assert_eq!(detection::normalize_avatar_stem("Updated Malice Server Freebie"), "malice server");
        assert_eq!(detection::normalize_avatar_stem("Malice Server V2 [Quest]"), "malice server");
        assert!(detection::avatars_are_similar("Updated Malice Server Freebie", "Malice Server V2 [Quest]"));
        assert!(detection::avatars_are_similar("Voided Femboy (PS)", "Voided Femboy v3"));
        assert!(!detection::avatars_are_similar("Robot", "Robot v2"));

        let dir = std::env::temp_dir().join(format!("vrc-sentinel-avlink-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        let mut db = db::Database::open(&dir.join("db.sqlite3")).unwrap();

        // Watchlist a crasher/client offender and record two avatar variants uploaded by the same alt creator
        let wl_offender = models::WatchlistEntry {
            id: "wl-off-1".to_string(),
            entity_type: "user".to_string(),
            target_value: "usr_aaaaaaaa-1111-1111-1111-111111111111".to_string(),
            display_name: "CrasherMain".to_string(),
            severity: models::Severity::Critical,
            priority: 1,
            tags: vec!["Crasher".to_string(), "Client User".to_string()],
            notes: "Known client crasher".to_string(),
            alert_on_join: true,
            alert_on_online: true,
            alert_on_offline: false,
            sound_enabled: true,
            tts_enabled: true,
            silent: false,
            auto_shield: models::AutoShieldFlags::default(),
            last_known_state: "unknown".to_string(),
            last_known_location: None,
            last_status_change: None,
            created_at: 1000,
            updated_at: 1000,
        };
        db.upsert_watchlist(wl_offender.clone()).unwrap();
        db.record_avatar(&models::AvatarHistoryRecord {
            id: uuid::Uuid::new_v4().to_string(),
            timestamp: 1000,
            avatar_id: None,
            avatar_name: "Updated Malice Server Freebie".to_string(),
            author_name: Some("AltUploader99".to_string()),
            wearer_display_name: Some("CrasherMain".to_string()),
            wearer_user_id: Some("usr_aaaaaaaa-1111-1111-1111-111111111111".to_string()),
            size_mb: Some(107.1),
            particle_systems: Some(120),
            colliders: None,
            audio_sources: None,
            perf_rank: None,
        }).unwrap();

        // Newcomer wearing a tweaked name OR another avatar by AltUploader99
        let cross = db.find_avatar_cross_links(
            Some("Malice Server V2 [Quest]"),
            None,
            Some("AltUploader99"),
            Some("usr_bbbbbbbb-2222-2222-2222-222222222222"),
            "AltNewcomer",
        );
        assert!(cross.iter().any(|c| c.link_kind == "same_uploader" && c.display_name == "CrasherMain"));
        assert!(cross.iter().any(|c| c.link_kind == "similar_avatar" && c.display_name == "CrasherMain"));

        let p = models::LivePlayer {
            key: "usr_bbbbbbbb-2222-2222-2222-222222222222".to_string(),
            user_id: Some("usr_bbbbbbbb-2222-2222-2222-222222222222".to_string()),
            display_name: "AltNewcomer".to_string(),
            joined_at: 2000,
            last_seen_at: 2000,
            is_local_player: false,
            current_avatar_name: Some("Malice Server V2 [Quest]".to_string()),
            current_avatar_id: None,
            current_avatar_author: Some("AltUploader99".to_string()),
            last_avatar_size_mb: None,
            last_avatar_particles: None,
            last_avatar_audio_sources: None,
            last_avatar_colliders: None,
            avatar_switch_count: 1,
            recent_avatar_switches: vec![],
            encounter_count: 1,
            total_seen_seconds: 10,
            trusted_ignored: false,
            notes: vec![],
            encounter_note: String::new(),
            entity_tags: vec![],
            watchlist_matches: vec![],
            recent_avatar_notice: None,
            api_enriched: false,
            trust_rank: Some("Visitor".to_string()),
            account_created_at: Some("2026-12-14".to_string()),
            account_age_days: Some(0),
            is_friend: false,
            is_staff: false,
            is_utility_bot: false,
            age_verified: false,
            is_vrc_plus: false,
            last_platform: Some("android".to_string()),
            bio: None,
            status: None,
            status_description: None,
            pronouns: None,
            thumbnail_url: None,
            groups: vec![],
            mutual_friends: vec![],
            mutual_groups: vec![],
            mutual_friends_count: None,
            mutual_groups_count: None,
            associate_links: vec![],
            co_instance_links: vec![],
            co_clusters: vec![],
            multi_place_links: vec![],
            activity_profile: None,
            alt_pattern_matches: vec![],
            avatar_ai_report: None,
            account_ai_report: None,
            flag_reasons: vec![],
            followed_worlds_recent: 0,
            profile_change_count: 0,
            join_count_this_instance: 1,
            rapid_leave_count: 0,
            shield_hide_avatar: false,
            shield_show_avatar: false,
            shield_muted: false,
            shield_mute_chat: false,
            shield_interact_off: false,
            shield_blocked: false,
            auto_shield_rule: None,
            bot_risk_score: 0,
            bot_signals: vec![],
            bot_cohort_key: None,
            bot_lead_score: 0,
            bot_lead_reasons: vec![],
            photon_actor_id: None,
        };
        let mut alt_m = Vec::new();
        detection::enrich_alt_patterns_with_avatar_links(&mut alt_m, &p, &cross, &[wl_offender], std::slice::from_ref(&p));
        assert_eq!(alt_m.len(), 1);
        assert!(alt_m[0].is_flagged_offender);
        assert_eq!(alt_m[0].confidence_level, "High");

        // Shared uploader cohort in lobby boosts bot risk score cleanly
        let mut p2 = p.clone();
        p2.key = "p2".to_string();
        p2.user_id = Some("usr_cccccccc-3333-3333-3333-333333333333".to_string());
        p2.display_name = "SecondAlt".to_string();
        p2.current_avatar_name = Some("TotallyDifferentAvi".to_string());
        let settings = models::AppSettings::default();
        let ctx = detection::build_raid_lobby_context(&[p.clone(), p2.clone()], &std::collections::HashSet::new(), &[]);
        let (sc, sigs, _) = detection::compute_bot_account_assessment(&p2, &ctx, &settings);
        assert!(sc >= 30 && sigs.iter().any(|s| s.contains("AltUploader99")), "shared uploader should score cleanly: {} {:?}", sc, sigs);

        // Snapshot save + fast reload check
        let prof = models::PlayerDetailProfile {
            user_id: "usr_fast1234".to_string(),
            display_name: "FastUser".to_string(),
            bio: Some("Hello".to_string()),
            bio_links: vec![],
            status: Some("active".to_string()),
            status_description: Some("Chilling".to_string()),
            pronouns: Some("they/them".to_string()),
            trust_rank: "Known User".to_string(),
            account_created_at: Some("2022-01-01".to_string()),
            account_age_days: Some(1500),
            last_login: None,
            last_platform: Some("standalonewindows".to_string()),
            is_vrc_plus: true,
            age_verified: true,
            is_friend: false,
            user_icon: None,
            thumbnail_url: None,
            location: None,
            world_name: None,
            mutual_friends_count: None,
            mutual_groups_count: None,
            mutual_friends: vec![],
            mutual_groups: vec![],
            groups: vec![],
        };
        db.save_full_profile_snapshot(&prof);
        let loaded = db.load_cached_profile_snapshot("usr_fast1234", 60_000).expect("load cached snap");
        assert_eq!(loaded.trust_rank.as_deref(), Some("Known User"));
        assert!(loaded.age_verified);
        assert!(loaded.is_vrc_plus);

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn disconnect_preserves_lobby_memory_across_transitions_and_restarts() {
        let dir = std::env::temp_dir().join(format!("vrc_sentinel_dc_mem_{}", uuid::Uuid::new_v4()));
        let log_dir = dir.join("logs");
        let empty_log_dir = dir.join("empty_logs");
        std::fs::create_dir_all(&log_dir).unwrap();
        std::fs::create_dir_all(&empty_log_dir).unwrap();
        let db_path = dir.join("sentinel_dc_mem.sqlite3");
        let log_file = log_dir.join("output_log_2026-12-14_20-00-00.txt");

        let initial_log = concat!(
            "2026.12.14 20:00:00 Log        -  [Behaviour] Joining wrld_11111111-1111-1111-1111-111111111111:12345~group(grp_deadbeef-0000-0000-0000-000000000001)\n",
            "2026.12.14 20:00:01 Log        -  [Behaviour] Entering Room: Test Club\n",
            "2026.12.14 20:00:02 Log        -  [Behaviour] OnPlayerJoined Alice (usr_11111111-1111-1111-1111-111111111111)\n",
            "2026.12.14 20:00:03 Log        -  [Behaviour] OnPlayerJoined BotRaid01 (usr_22222222-2222-2222-2222-222222222222)\n",
            "2026.12.14 20:00:04 Log        -  [Behaviour] OnPlayerJoined EarlyLeaver (usr_33333333-3333-3333-3333-333333333333)\n",
            "2026.12.14 20:00:05 Log        -  [Behaviour] OnPlayerLeft EarlyLeaver (usr_33333333-3333-3333-3333-333333333333)\n",
        );
        std::fs::write(&log_file, initial_log).unwrap();

        {
            let engine = crate::engine::SentinelEngine::open_isolated(db_path.clone(), log_dir.clone()).unwrap();
            engine.tick_poll(false);
            let snap0 = engine.get_snapshot();
            assert_eq!(snap0.players.len(), 2);
            assert_eq!(snap0.recent_left.len(), 1);

            // Simulate forced disconnect / OnLeftRoom followed by loading into Home World
            use std::io::Write;
            let mut f = std::fs::OpenOptions::new().append(true).open(&log_file).unwrap();
            writeln!(f, "2026.12.14 20:01:00 Log        -  [Behaviour] Disconnected from room").unwrap();
            writeln!(f, "2026.12.14 20:01:01 Log        -  [Behaviour] OnLeftRoom").unwrap();
            writeln!(f, "2026.12.14 20:01:05 Log        -  [Behaviour] Joining wrld_home0000-0000-0000-0000-000000000000:99999").unwrap();
            writeln!(f, "2026.12.14 20:01:06 Log        -  [Behaviour] Entering Room: My Home").unwrap();
            f.flush().unwrap();

            engine.tick_poll(false);
            let snap1 = engine.get_snapshot();
            assert!(snap1.players.is_empty(), "home world starts empty");
            let mem = snap1
                .last_disconnected_instance
                .as_ref()
                .expect("last_disconnected_instance must survive world transition after disconnect");
            assert_eq!(mem.world_id, "wrld_11111111-1111-1111-1111-111111111111");
            assert_eq!(mem.players.len(), 3, "Alice, BotRaid01, AND EarlyLeaver must all be preserved");
            assert!(mem.players.iter().any(|p| p.display_name == "Alice"));
            assert!(mem.players.iter().any(|p| p.display_name == "BotRaid01"));
            assert!(mem.players.iter().any(|p| p.display_name == "EarlyLeaver"));

            // Watchlisting from preserved disconnected memory must immediately refresh badges
            engine.upsert_watchlist(models::WatchlistEntry {
                id: "wl-botraid01".to_string(),
                entity_type: "user".to_string(),
                target_value: "usr_22222222-2222-2222-2222-222222222222".to_string(),
                display_name: "BotRaid01".to_string(),
                severity: Severity::Critical,
                priority: 1,
                tags: vec!["BotRaid".to_string()],
                notes: "Flagged after disconnect".to_string(),
                alert_on_join: true,
                alert_on_online: true,
                alert_on_offline: false,
                sound_enabled: true,
                tts_enabled: true,
                silent: false,
                auto_shield: AutoShieldFlags::default(),
                last_known_state: "offline".to_string(),
                last_known_location: Some(mem.location.clone()),
                last_status_change: None,
                created_at: 0,
                updated_at: 0,
            });
            let snap_wl = engine.get_snapshot();
            let bot_p = snap_wl
                .last_disconnected_instance
                .as_ref()
                .unwrap()
                .players
                .iter()
                .find(|p| p.display_name == "BotRaid01")
                .unwrap();
            assert_eq!(bot_p.watchlist_matches.len(), 1);
        }

        // Persist a cached profile snapshot for Alice and verify restart restores SQLite session memory
        {
            let db = Database::open(&db_path).unwrap();
            db.save_full_profile_snapshot(&models::PlayerDetailProfile {
                user_id: "usr_11111111-1111-1111-1111-111111111111".to_string(),
                display_name: "Alice".to_string(),
                bio: Some("Restored bio".to_string()),
                bio_links: vec![],
                status: Some("active".to_string()),
                status_description: None,
                pronouns: Some("she/her".to_string()),
                trust_rank: "Trusted User".to_string(),
                account_created_at: Some("2021-05-01".to_string()),
                account_age_days: Some(2000),
                last_login: None,
                last_platform: Some("standalonewindows".to_string()),
                is_vrc_plus: true,
                age_verified: true,
                is_friend: false,
                user_icon: None,
                thumbnail_url: None,
                location: None,
                world_name: None,
                mutual_friends_count: None,
                mutual_groups_count: None,
                mutual_friends: vec![],
                mutual_groups: vec![],
                groups: vec![],
            });
        }

        {
            let engine2 = crate::engine::SentinelEngine::open_isolated(db_path.clone(), empty_log_dir.clone()).unwrap();
            let snap2 = engine2.get_snapshot();
            let mem2 = snap2
                .last_disconnected_instance
                .as_ref()
                .expect("SQLite startup restore should populate last_disconnected_instance");
            assert!(mem2.restored_from_db);
            assert_eq!(mem2.players.len(), 3);
            let alice = mem2.players.iter().find(|p| p.display_name == "Alice").unwrap();
            assert_eq!(alice.trust_rank.as_deref(), Some("Trusted User"));
            assert_eq!(alice.bio.as_deref(), Some("Restored bio"));
            assert!(alice.age_verified);
            let bot = mem2.players.iter().find(|p| p.display_name == "BotRaid01").unwrap();
            assert_eq!(bot.watchlist_matches.len(), 1);
        }

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn chatbox_and_audio_keyword_moderation_huds_and_strikes_work() {
        let dir = std::env::temp_dir().join(format!("vrc_sentinel_kw_hud_{}", uuid::Uuid::new_v4()));
        let log_dir = dir.join("logs");
        std::fs::create_dir_all(&log_dir).unwrap();
        let db_path = dir.join("sentinel_kw_hud.sqlite3");
        let log_file = log_dir.join("output_log_2026-12-15_00-20-00.txt");

        let log_text = concat!(
            "2026.12.15 00:20:00 Log        -  [Behaviour] Joining wrld_22222222-2222-2222-2222-222222222222:11111\n",
            "2026.12.15 00:20:01 Log        -  [Behaviour] Entering Room: Keyword Lounge\n",
            "2026.12.15 00:20:02 Log        -  [Behaviour] OnPlayerJoined BadChatter (usr_aaaa1111-1111-1111-1111-111111111111)\n",
        );
        std::fs::write(&log_file, log_text).unwrap();

        let engine = crate::engine::SentinelEngine::open_isolated(db_path, log_dir).unwrap();
        engine.tick_poll(false);

        let mut settings = engine.get_snapshot().settings;
        settings.chatbox.keyword_alerts_enabled = true;
        settings.chatbox.keyword_alert_filters = vec!["crashword".to_string(), "toxic".to_string()];
        settings.chatbox.mod_strike_threshold = 2;
        engine.update_settings(settings);

        // 1. 1-on-1 Lobby audio keyword should confirm BadChatter automatically
        assert!(engine.test_inject_keyword_event(
            "that toxic avatar again",
            "speaker_audio",
            "Audio Hearing",
            None,
            "Lobby Audio Hearing",
        ));
        let snap1 = engine.get_snapshot();
        assert_eq!(snap1.keyword_mod_hits.len(), 1);
        assert_eq!(snap1.keyword_mod_hits[0].channel, "audio");
        assert_eq!(snap1.keyword_mod_hits[0].attribution_confidence, "Confirmed");
        assert_eq!(snap1.keyword_mod_hits[0].display_name, "BadChatter");
        assert_eq!(snap1.keyword_mod_hits[0].strike_count, 1);

        // 2. Add a second player so audio becomes multi-user; mark BadChatter nametag visible in OCR
        use std::io::Write;
        let mut f = std::fs::OpenOptions::new().append(true).open(&log_file).unwrap();
        writeln!(f, "2026.12.15 00:20:05 Log        -  [Behaviour] OnPlayerJoined QuietGuest (usr_bbbb2222-2222-2222-2222-222222222222)").unwrap();
        f.flush().unwrap();
        engine.tick_poll(false);

        let lines = vec![ocr::OcrTextLine {
            text: "BadChatter".to_string(),
            x: 100,
            y: 120,
            w: 80,
            h: 20,
            pass: "short".to_string(),
        }];
        let vis_keys = ocr::extract_visible_nametag_keys(&lines, &engine.get_snapshot().players);
        assert_eq!(vis_keys.len(), 1);
        engine.test_mark_visible_nametag(&vis_keys[0]);

        // Unattributed audio now ranks BadChatter as Likely candidate due to visible OCR nametag
        assert!(engine.test_inject_keyword_event(
            "someone said crashword nearby",
            "speaker_audio",
            "Audio Hearing",
            None,
            "Lobby Audio Hearing",
        ));
        let snap2 = engine.get_snapshot();
        let top_audio = &snap2.keyword_mod_hits[0];
        assert_eq!(top_audio.channel, "audio");
        assert_eq!(top_audio.attribution_confidence, "Likely");
        assert!(!top_audio.speaker_candidates.is_empty());
        assert_eq!(top_audio.speaker_candidates[0].display_name, "BadChatter");

        // Moderator confirms speaker via Assign button -> increments strike to 2x & sets Confirmed
        let hit_id = top_audio.id.clone();
        engine.assign_keyword_hit_speaker(
            &hit_id,
            "usr_aaaa1111-1111-1111-1111-111111111111".to_string(),
            Some("usr_aaaa1111-1111-1111-1111-111111111111".to_string()),
            "BadChatter".to_string(),
        );

        // 3. Chatbox OCR offender with duplicate bubble dedupe + real 3rd strike
        assert!(engine.test_inject_keyword_event(
            "toxic msg from bubble",
            "ocr_bubble",
            "Text Bubble OCR",
            Some("usr_aaaa1111-1111-1111-1111-111111111111"),
            "BadChatter",
        ));
        // Exact repeat OCR scan frame should NOT inflate strike count above 3
        assert!(engine.test_inject_keyword_event(
            "toxic msg from bubble",
            "ocr_bubble",
            "Text Bubble OCR",
            Some("usr_aaaa1111-1111-1111-1111-111111111111"),
            "BadChatter",
        ));
        let snap3 = engine.get_snapshot();
        let cb_hits: Vec<_> = snap3.keyword_mod_hits.iter().filter(|h| h.channel == "chatbox").collect();
        let au_hits: Vec<_> = snap3.keyword_mod_hits.iter().filter(|h| h.channel == "audio").collect();
        assert_eq!(cb_hits.len(), 2);
        assert_eq!(au_hits.len(), 2);
        assert_eq!(cb_hits[0].strike_count, 3, "repeated identical frame within 20s must not double-strike");

        engine.ack_keyword_mod_hit(&cb_hits[0].id);
        engine.clear_keyword_mod_hits(Some("audio"));
        let snap4 = engine.get_snapshot();
        assert!(snap4.keyword_mod_hits.iter().all(|h| h.channel == "chatbox"));
        assert!(snap4.keyword_mod_hits[0].acknowledged);

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn comma_keywords_custom_mod_without_stt_flag_and_theme_dark_lock_work() {
        // 1. Comma/semicolon keyword expansion preserves /regex/ entries cleanly
        let filters = vec![
            "badone, fuck you; thirdword".to_string(),
            "/rip(per|ping)/".to_string(),
        ];
        let matched = detection::match_keyword_filters("someone said fuck you in chat", &filters);
        assert_eq!(matched, vec!["fuck you".to_string()]);
        let matched2 = detection::match_keyword_filters("check THIRDWORD and ripping", &filters);
        assert_eq!(matched2, vec!["thirdword".to_string(), "/rip(per|ping)/".to_string()]);

        // 2. OCR chatbox custom moderation works even if stt_moderation_scan == false
        let dir = std::env::temp_dir().join(format!("vrc-sentinel-kwfix-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        let engine = SentinelEngine::open_default(dir.join("db.sqlite3")).unwrap();
        let mut s = engine.get_snapshot().settings;
        s.content_moderation_enabled = true;
        s.chatbox.stt_moderation_scan = false;
        s.moderation_custom_terms = vec!["portalkiller".to_string()];
        engine.update_settings(s);

        assert!(engine.test_inject_keyword_event(
            "watch out portalkiller is here",
            "ocr_bubble",
            "Text Bubble OCR",
            None,
            "VRChat Chatbox",
        ));
        let snap = engine.get_snapshot();
        assert!(!snap.keyword_mod_hits.is_empty());
        assert_eq!(snap.keyword_mod_hits[0].channel, "chatbox");
        assert!(snap.alerts.iter().any(|a| a.category == "automod"));

        // 3. Obsidian Dark Theme lock defeats Light preference on root & HUD contexts
        let ctx = eframe::egui::Context::default();
        ctx.set_theme(eframe::egui::ThemePreference::Light);
        theme::ensure_black_theme(&ctx);
        assert!(ctx.options(|o| o.theme_preference == eframe::egui::ThemePreference::Dark));
        assert!(ctx.style().visuals.dark_mode);
        assert_eq!(ctx.style().visuals.panel_fill, theme::BG_PANEL);
        assert_eq!(ctx.style().visuals.window_fill, theme::BG_ROOT);
        let light_style = ctx.style_of(eframe::egui::Theme::Light);
        assert_eq!(light_style.visuals.window_fill, theme::BG_ROOT);

        // 4. HUD layout reset epoch increments cleanly
        ui::overlays::trigger_hud_layout_reset(&ctx);
        let epoch1 = ctx.data(|d| d.get_temp::<u64>(eframe::egui::Id::new("sentinel_hud_layout_epoch")).unwrap_or(0));
        ui::overlays::trigger_hud_layout_reset(&ctx);
        let epoch2 = ctx.data(|d| d.get_temp::<u64>(eframe::egui::Id::new("sentinel_hud_layout_epoch")).unwrap_or(0));
        assert!(epoch2 > epoch1 && epoch1 >= 1);

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[cfg(windows)]
    #[test]
    fn host_winrt_ocr_and_whisper_wasapi_workers_initialize_cleanly() {
        // 1. Live WinRT OCR PowerShell worker compiles & reaches READY on Windows host
        let mut hub = ocr::OcrHub::new();
        hub.start();
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(6);
        let mut ready = false;
        let mut errs: Vec<String> = Vec::new();
        while std::time::Instant::now() < deadline {
            for ev in hub.poll_events() {
                if let ocr::OcrEvent::Status(msg) = ev {
                    if msg.contains("Ready") {
                        ready = true;
                    } else if msg.contains("Error") || msg.contains("stderr") {
                        errs.push(msg);
                    }
                }
            }
            if ready {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(50));
        }
        hub.stop();
        assert!(ready, "WinRT OCR worker failed to reach READY; errs={:?}", errs);
        assert!(errs.is_empty(), "WinRT OCR worker emitted stderr/errors: {:?}", errs);

        // 2. Live Whisper.cpp WASAPI loopback worker compiles & starts cleanly if installed
        if speech::is_whisper_runtime_installed()
            && speech::whisper_model_path("base.en-q5_1")
                .map(|p| p.is_file())
                .unwrap_or(false)
        {
            let mut shub = speech::SpeechEngineHub::new();
            let cfg = speech::SpeechRunConfig {
                engine: "whisper".to_string(),
                locale: "en-US".to_string(),
                whisper_model_id: "base.en-q5_1".to_string(),
                whisper_translate_to_en: false,
                whisper_vad_threshold: 7,
                whisper_silence_ms: 850,
                whisper_threads: 4,
                mic_device_id: String::new(),
                speaker_device_id: String::new(),
            };
            shub.start_speaker(&cfg);
            let s_deadline = std::time::Instant::now() + std::time::Duration::from_secs(6);
            let mut active = false;
            let mut s_errs: Vec<String> = Vec::new();
            while std::time::Instant::now() < s_deadline {
                for ev in shub.poll_events() {
                    if let speech::SpeechWorkerEvent::Status { message, .. } = ev {
                        if message.contains("Whisper.cpp") && message.contains("active") {
                            active = true;
                        } else if message.contains("stderr") || message.contains("Failed") || message.contains("error") {
                            s_errs.push(message);
                        }
                    }
                }
                if active {
                    break;
                }
                std::thread::sleep(std::time::Duration::from_millis(50));
            }
            shub.stop_speaker();
            assert!(active, "Whisper WASAPI speaker worker failed to activate; errs={:?}", s_errs);
            assert!(s_errs.is_empty(), "Whisper WASAPI worker emitted errors: {:?}", s_errs);
        }
    }

    #[test]
    fn lead_actor_anchor_human_guards_and_sleeper_clusters_work() {
        let settings = models::AppSettings::default();
        let make_base = |key: &str, name: &str, rank: &str, age: Option<i64>, created: Option<&str>| -> models::LivePlayer {
            models::LivePlayer {
                key: key.to_string(),
                user_id: Some(format!("usr_{}", key)),
                display_name: name.to_string(),
                joined_at: 0,
                last_seen_at: 0,
                is_local_player: false,
                current_avatar_name: Some("CustomAvatar".to_string()),
                current_avatar_id: None,
                current_avatar_author: Some("CreatorOne".to_string()),
                last_avatar_size_mb: None,
                last_avatar_particles: None,
                last_avatar_audio_sources: None,
                last_avatar_colliders: None,
                avatar_switch_count: 0,
                recent_avatar_switches: vec![],
                encounter_count: 1,
                total_seen_seconds: 0,
                trusted_ignored: false,
                notes: vec![],
                encounter_note: String::new(),
                entity_tags: vec![],
                watchlist_matches: vec![],
                recent_avatar_notice: None,
                api_enriched: true,
                trust_rank: Some(rank.to_string()),
                account_created_at: created.map(|s| s.to_string()),
                account_age_days: age,
                is_friend: false,
                is_staff: false,
                is_utility_bot: false,
                age_verified: false,
                is_vrc_plus: false,
                last_platform: Some("standalonewindows".to_string()),
                bio: None,
                status: None,
                status_description: None,
                pronouns: None,
                thumbnail_url: None,
                groups: vec![],
                mutual_friends: vec![],
                mutual_groups: vec![],
                mutual_friends_count: None,
                mutual_groups_count: None,
                associate_links: vec![],
                co_instance_links: vec![],
                co_clusters: vec![],
                multi_place_links: vec![],
                activity_profile: None,
                alt_pattern_matches: vec![],
                avatar_ai_report: None,
                account_ai_report: None,
                flag_reasons: vec![],
                followed_worlds_recent: 0,
                profile_change_count: 0,
                join_count_this_instance: 1,
                rapid_leave_count: 0,
                shield_hide_avatar: false,
                shield_show_avatar: false,
                shield_muted: false,
                shield_mute_chat: false,
                shield_interact_off: false,
                shield_blocked: false,
                auto_shield_rule: None,
                bot_risk_score: 0,
                bot_signals: vec![],
                bot_cohort_key: None,
                bot_lead_score: 0,
                bot_lead_reasons: vec![],
                photon_actor_id: None,
            }
        };

        let raid_grp = models::PlayerGroupSummary {
            id: "grp_raid_1111".to_string(),
            name: "RaidCrew".to_string(),
            short_code: Some("RAID".to_string()),
            discriminator: None,
            member_count: Some(12),
            icon_url: None,
            is_representing: true,
        };
        let mut drone1 = make_base("d1", "bot01 a1b2", "Visitor", Some(1), Some("2026-12-14"));
        drone1.groups.push(raid_grp.clone());
        let mut drone2 = make_base("d2", "bot02 c3d4", "Visitor", Some(1), Some("2026-12-14"));
        drone2.groups.push(raid_grp.clone());
        let mut drone3 = make_base("d3", "bot03 e5f6", "Visitor", Some(1), Some("2026-12-14"));
        drone3.groups.push(raid_grp.clone());

        // Real lead actor arrived ahead of wave + dropped portal + shares raid group + uploaded wave avatar
        let mut lead_actor = make_base("lead", "CreatorOne", "Trusted User", Some(600), Some("2024-01-01"));
        lead_actor.groups.push(raid_grp);

        // Innocent human bystander who also walked in 30s before wave with zero relational bridge
        let mut bystander = make_base("innocent", "RandomHuman", "Known User", Some(400), Some("2024-09-01"));
        bystander.current_avatar_author = Some("SomeOtherCreator".to_string());
        bystander.bio = Some("Just vibing in Black Cat".to_string());

        // Verified 18+ human newcomer who happened to wear wave avatar / arrive near burst gets -40 Human Guard
        let mut human_18_plus = make_base("h18", "RealAdult a9b8", "Visitor", Some(2), Some("2026-12-13"));
        human_18_plus.age_verified = true;
        human_18_plus.bio = Some("New Quest player 18+".to_string());

        let wave_keys: std::collections::HashSet<String> = ["d1", "d2", "d3"].iter().map(|s| s.to_string()).collect();
        let pre_keys: std::collections::HashSet<String> = ["lead", "innocent"].iter().map(|s| s.to_string()).collect();
        let portal_keys: std::collections::HashSet<String> = ["lead"].iter().map(|s| s.to_string()).collect();
        let prior = std::collections::HashMap::new();

        let all = vec![drone1, drone2, drone3, lead_actor.clone(), bystander.clone(), human_18_plus.clone()];
        let ctx = detection::build_raid_lobby_context_ex(&all, &wave_keys, &[], &pre_keys, &portal_keys, &prior);

        detection::apply_bot_raid_flags(&mut lead_actor, &ctx, &settings);
        detection::apply_bot_raid_flags(&mut bystander, &ctx, &settings);
        detection::apply_bot_raid_flags(&mut human_18_plus, &ctx, &settings);

        assert!(lead_actor.bot_lead_score >= 75, "Lead actor must trigger high lead score, got {}", lead_actor.bot_lead_score);
        assert!(lead_actor.flag_reasons.iter().any(|f| f.code == "raid_lead"));
        assert_eq!(bystander.bot_lead_score, 0, "Unlinked bystander must never be flagged as Raid Lead");
        assert!(human_18_plus.bot_risk_score < 50, "Verified 18+ newcomer must stay below kick risk ({})", human_18_plus.bot_risk_score);

        // Sleeper cluster check: 3 members joined within 4 minutes + 1 outlier 5 hours later
        let rows = vec![
            models::GroupMemberScanRow { user_id: "usr_a".into(), display_name: "BotA".into(), role_names: vec![], joined_at: Some("2026-12-14T10:00:00Z".into()), flagged_watchlist: false, note_count: 0, tag_names: vec![] },
            models::GroupMemberScanRow { user_id: "usr_b".into(), display_name: "BotB".into(), role_names: vec![], joined_at: Some("2026-12-14T10:02:00Z".into()), flagged_watchlist: false, note_count: 0, tag_names: vec![] },
            models::GroupMemberScanRow { user_id: "usr_c".into(), display_name: "BotC".into(), role_names: vec![], joined_at: Some("2026-12-14T10:04:30Z".into()), flagged_watchlist: false, note_count: 0, tag_names: vec![] },
            models::GroupMemberScanRow { user_id: "usr_h".into(), display_name: "NormalJoin".into(), role_names: vec![], joined_at: Some("2026-12-14T15:30:00Z".into()), flagged_watchlist: false, note_count: 0, tag_names: vec![] },
        ];
        let clusters = detection::cluster_sleeper_group_members(&rows);
        assert_eq!(clusters.len(), 1);
        assert_eq!(clusters[0].count, 3);
        assert_eq!(clusters[0].user_ids, vec!["usr_a", "usr_b", "usr_c"]);
    }

    #[test]
    fn remote_web_server_auth_state_and_action_gating_work() {
        use std::io::{Read, Write};
        let dir = std::env::temp_dir().join(format!("vrc-sentinel-web-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        let engine = SentinelEngine::open_isolated(dir.join("db.sqlite3"), dir.join("logs")).unwrap();
        let mut s = engine.get_snapshot().settings;
        s.remote_web_allow_actions = false;
        s.remote_web_token = "test_secret_token_123".to_string();
        engine.update_settings(s.clone());
        let _ = engine.test_inject_keyword_event("test keyword bitch", "ocr_bubble", "Text Bubble OCR", None, "ChatBox");

        let probe_sock = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let port = probe_sock.local_addr().unwrap().port();
        drop(probe_sock);

        let mut srv = web_server::RemoteWebServerHandle::start(
            engine.clone(),
            false,
            port,
            "test_secret_token_123".to_string(),
        )
        .unwrap();

        let http_call = |req: &str| -> String {
            let mut stream = std::net::TcpStream::connect(format!("127.0.0.1:{}", port)).unwrap();
            stream.write_all(req.as_bytes()).unwrap();
            stream.flush().unwrap();
            let mut out = String::new();
            let _ = stream.read_to_string(&mut out);
            out
        };

        // 1. Dashboard HTML served cleanly
        let html_resp = http_call("GET / HTTP/1.1\r\nHost: 127.0.0.1\r\n\r\n");
        assert!(html_resp.starts_with("HTTP/1.1 200 OK"));
        assert!(html_resp.contains("Angel Vision — Live Remote Monitor"));

        // 2. Unauthorized /api/state rejected with 401
        let unauth = http_call("GET /api/state HTTP/1.1\r\nHost: 127.0.0.1\r\n\r\n");
        assert!(unauth.starts_with("HTTP/1.1 401 Unauthorized"));

        // 3. Authorized /api/state returns JSON with keyword hits & alerts
        let auth_ok = http_call("GET /api/state HTTP/1.1\r\nHost: 127.0.0.1\r\nX-Sentinel-Token: test_secret_token_123\r\n\r\n");
        assert!(auth_ok.starts_with("HTTP/1.1 200 OK"));
        assert!(auth_ok.contains("\"allow_actions\":false"));
        assert!(auth_ok.contains("\"keyword_mod_hits\""));

        // 4. Remote action blocked with 403 when read-only
        let body = r#"{"action":"ack_all"}"#;
        let act_req = format!(
            "POST /api/action HTTP/1.1\r\nHost: 127.0.0.1\r\nX-Sentinel-Token: test_secret_token_123\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n{}",
            body.len(),
            body
        );
        let forbidden = http_call(&act_req);
        assert!(forbidden.starts_with("HTTP/1.1 403 Forbidden"));

        // 5. Enable remote actions -> ack_all returns 200 OK
        let mut s2 = engine.get_snapshot().settings;
        s2.remote_web_allow_actions = true;
        engine.update_settings(s2);
        let ok_act = http_call(&act_req);
        assert!(ok_act.starts_with("HTTP/1.1 200 OK"));

        srv.stop();
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn migrate_legacy_db_copies_wal_and_preserves_existing_target() {
        let dir = std::env::temp_dir().join(format!("angel-vision-mig-{}", uuid::Uuid::new_v4()));
        let old_dir = dir.join("vrc-sentinel-rs");
        let new_dir = dir.join("angel-vision");
        std::fs::create_dir_all(&old_dir).unwrap();
        let old_db = old_dir.join("sentinel-rs.sqlite3");
        let new_db = new_dir.join("angel-vision.sqlite3");

        std::fs::write(&old_db, b"LEGACY_SQLITE_DATA").unwrap();
        std::fs::write(old_dir.join("sentinel-rs.sqlite3-wal"), b"LEGACY_WAL").unwrap();
        std::fs::write(old_dir.join("sentinel-rs.sqlite3-shm"), b"LEGACY_SHM").unwrap();

        assert!(migrate_legacy_db_if_needed(&old_db, &new_db));
        assert_eq!(std::fs::read(&new_db).unwrap(), b"LEGACY_SQLITE_DATA");
        assert_eq!(
            std::fs::read(new_dir.join("angel-vision.sqlite3-wal")).unwrap(),
            b"LEGACY_WAL"
        );
        assert_eq!(
            std::fs::read(new_dir.join("angel-vision.sqlite3-shm")).unwrap(),
            b"LEGACY_SHM"
        );

        // Must never overwrite an already-initialized Angel Vision database
        std::fs::write(&new_db, b"NEW_DATA").unwrap();
        assert!(!migrate_legacy_db_if_needed(&old_db, &new_db));
        assert_eq!(std::fs::read(&new_db).unwrap(), b"NEW_DATA");

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn avatar_watchlist_matches_id_name_and_author() {
        let mut p = models::LivePlayer {
            key: "k1".to_string(),
            user_id: Some("usr_1".to_string()),
            display_name: "Wearer".to_string(),
            joined_at: 0,
            last_seen_at: 0,
            is_local_player: false,
            current_avatar_name: Some("Seraphim Wing v2".to_string()),
            current_avatar_id: Some("avtr_11112222-3333-4444-5555-666677778888".to_string()),
            current_avatar_author: Some("CelestialMaker".to_string()),
            last_avatar_size_mb: None,
            last_avatar_particles: None,
            last_avatar_audio_sources: None,
            last_avatar_colliders: None,
            avatar_switch_count: 0,
            recent_avatar_switches: vec![],
            encounter_count: 1,
            total_seen_seconds: 0,
            trusted_ignored: false,
            notes: vec![],
            encounter_note: String::new(),
            entity_tags: vec![],
            watchlist_matches: vec![],
            recent_avatar_notice: None,
            api_enriched: false,
            trust_rank: None,
            account_created_at: None,
            account_age_days: None,
            is_friend: false,
            is_staff: false,
            is_utility_bot: false,
            age_verified: false,
            is_vrc_plus: false,
            last_platform: None,
            bio: None,
            status: None,
            status_description: None,
            pronouns: None,
            thumbnail_url: None,
            groups: vec![],
            mutual_friends: vec![],
            mutual_groups: vec![],
            mutual_friends_count: None,
            mutual_groups_count: None,
            associate_links: vec![],
            co_instance_links: vec![],
            co_clusters: vec![],
            multi_place_links: vec![],
            activity_profile: None,
            alt_pattern_matches: vec![],
            avatar_ai_report: None,
            account_ai_report: None,
            flag_reasons: vec![],
            followed_worlds_recent: 0,
            profile_change_count: 0,
            join_count_this_instance: 1,
            rapid_leave_count: 0,
            shield_hide_avatar: false,
            shield_show_avatar: false,
            shield_muted: false,
            shield_mute_chat: false,
            shield_interact_off: false,
            shield_blocked: false,
            auto_shield_rule: None,
            bot_risk_score: 0,
            bot_signals: vec![],
            bot_cohort_key: None,
            bot_lead_score: 0,
            bot_lead_reasons: vec![],
            photon_actor_id: None,
        };
        let make_avi_entry = |id: &str, target: &str| models::WatchlistEntry {
            id: id.to_string(),
            entity_type: "avatar".to_string(),
            target_value: target.to_string(),
            display_name: target.to_string(),
            severity: models::Severity::High,
            priority: 1,
            tags: vec!["AvatarWatch".to_string()],
            notes: String::new(),
            alert_on_join: true,
            alert_on_online: false,
            alert_on_offline: false,
            sound_enabled: true,
            tts_enabled: true,
            silent: false,
            auto_shield: models::AutoShieldFlags::default(),
            last_known_state: "unknown".to_string(),
            last_known_location: None,
            last_status_change: None,
            created_at: 0,
            updated_at: 0,
        };
        let wl = vec![
            make_avi_entry("w_id", "avtr_11112222-3333-4444-5555-666677778888"),
            make_avi_entry("w_name", "seraphim"),
            make_avi_entry("w_auth", "celestialmaker"),
            make_avi_entry("w_miss", "completely_unrelated"),
        ];
        let hits = detection::match_watchlist_for_player(&p, &wl, None);
        assert_eq!(hits.len(), 3);
        p.current_avatar_id = None;
        p.current_avatar_name = Some("OtherAvi".to_string());
        p.current_avatar_author = Some("CelestialMaker".to_string());
        let auth_hits = detection::match_watchlist_for_player(&p, &wl, None);
        assert_eq!(auth_hits.len(), 1);
        assert_eq!(auth_hits[0].id, "w_auth");
    }

    #[test]
    fn public_starter_avatar_4hex_newcomers_do_not_trigger_confirmed_bot() {
        let settings = models::AppSettings::default();
        let make_frog_user = |key: &str, name: &str| models::LivePlayer {
            key: key.to_string(),
            user_id: Some(format!("usr_{}", key)),
            display_name: name.to_string(),
            joined_at: 0,
            last_seen_at: 0,
            is_local_player: false,
            current_avatar_name: Some("Frog".to_string()),
            current_avatar_id: None,
            current_avatar_author: Some("Dazs".to_string()),
            last_avatar_size_mb: None,
            last_avatar_particles: None,
            last_avatar_audio_sources: None,
            last_avatar_colliders: None,
            avatar_switch_count: 0,
            recent_avatar_switches: vec![],
            encounter_count: 1,
            total_seen_seconds: 0,
            trusted_ignored: false,
            notes: vec![],
            encounter_note: String::new(),
            entity_tags: vec![],
            watchlist_matches: vec![],
            recent_avatar_notice: None,
            api_enriched: true,
            trust_rank: Some("Visitor".to_string()),
            account_created_at: Some("2026-12-12".to_string()),
            account_age_days: Some(3),
            is_friend: false,
            is_staff: false,
            is_utility_bot: false,
            age_verified: false,
            is_vrc_plus: false,
            last_platform: Some("standalonewindows".to_string()),
            bio: None,
            status: None,
            status_description: None,
            pronouns: None,
            thumbnail_url: None,
            groups: vec![],
            mutual_friends: vec![],
            mutual_groups: vec![],
            mutual_friends_count: None,
            mutual_groups_count: None,
            associate_links: vec![],
            co_instance_links: vec![],
            co_clusters: vec![],
            multi_place_links: vec![],
            activity_profile: None,
            alt_pattern_matches: vec![],
            avatar_ai_report: None,
            account_ai_report: None,
            flag_reasons: vec![],
            followed_worlds_recent: 0,
            profile_change_count: 0,
            join_count_this_instance: 1,
            rapid_leave_count: 0,
            shield_hide_avatar: false,
            shield_show_avatar: false,
            shield_muted: false,
            shield_mute_chat: false,
            shield_interact_off: false,
            shield_blocked: false,
            auto_shield_rule: None,
            bot_risk_score: 0,
            bot_signals: vec![],
            bot_cohort_key: None,
            bot_lead_score: 0,
            bot_lead_reasons: vec![],
            photon_actor_id: None,
        };
        let mut users = vec![
            make_frog_user("f1", "jastinlamonlehos 3747"),
            make_frog_user("f2", "neverdie444ss 25c2"),
            make_frog_user("f3", "muhdanish908 da2b"),
            make_frog_user("f4", "oforip598 9ab3"),
        ];
        let wave_keys: std::collections::HashSet<String> =
            ["f1", "f2", "f3", "f4"].iter().map(|s| s.to_string()).collect();
        let ctx = detection::build_raid_lobby_context(&users, &wave_keys, &[]);
        for u in &mut users {
            detection::apply_bot_raid_flags(u, &ctx, &settings);
            assert!(
                u.bot_risk_score < settings.bot_raid_action_threshold,
                "Public Frog avatar + 4hex newcomer {} must stay below confirmed bot threshold ({}), got {}",
                u.display_name,
                settings.bot_raid_action_threshold,
                u.bot_risk_score
            );
            let rec = detection::recommend_moderation_target(u, &settings);
            assert!(
                rec.as_ref().map(|r| r.priority > 1).unwrap_or(true),
                "Normal newcomer {} must NEVER get Priority-1 KICK REC",
                u.display_name
            );
        }
    }

    #[test]
    fn format_osc_running_ticker_cycles_chevrons() {
        assert_eq!(
            osc::format_osc_running_ticker(0, "", None),
            ">  Angel Vision Running"
        );
        assert_eq!(
            osc::format_osc_running_ticker(1, "Angel Vision Running", None),
            ">  >  Angel Vision Running"
        );
        assert_eq!(
            osc::format_osc_running_ticker(2, "Angel Vision Running", Some("72fps · 21ms")),
            ">  >  >  Angel Vision Running\n72fps · 21ms"
        );
        assert_eq!(
            osc::format_osc_running_ticker(3, "Angel Vision Running", None),
            ">  Angel Vision Running"
        );
        let long_txt = "X".repeat(200);
        assert_eq!(osc::format_osc_running_ticker(2, &long_txt, None).chars().count(), 144);
    }

    #[test]
    fn format_osc_overhead_bubble_hardcodes_ear_and_chatbox_ear_without_frames() {
        // Even if callers set show_ear_icon = false or show_chatbox_icon = false,
        // active audio or chatbox monitoring hardcodes the Ear and Chatbox-Ear icons on.
        let out = osc::format_osc_overhead_bubble(&osc::OscOverheadStatusInput {
            phase: 2,
            animate_chevrons: true,
            title_text: "Angel Vision Running",
            show_username: true,
            username: Some("Satella"),
            ear_active: true,
            mic_active: false,
            show_ear_icon: false,
            chatbox_active: true,
            show_chatbox_icon: false,
            keyword_active: true,
            show_keyword_icon: true,
            osc_active: true,
            show_osc_icon: false,
            compact_icons: false,
            custom_status: "🍔 Eating",
            extras_suffix: Some("19ms · 12 online"),
        });
        assert!(out.starts_with(">  >  >  Satella · Angel Vision Running"));
        assert!(out.contains("👂 Audio"));
        assert!(out.contains("👂💬 Chatbox"));
        assert!(out.contains("🔍 KW"));
        assert!(out.contains("🍔 Eating | 19ms · 12 online"));
        assert!(!out.contains("fps"));

        let compact = osc::format_osc_overhead_bubble(&osc::OscOverheadStatusInput {
            phase: 1,
            animate_chevrons: true,
            title_text: "",
            show_username: false,
            username: Some("Satella"),
            ear_active: true,
            mic_active: true,
            show_ear_icon: false,
            chatbox_active: true,
            show_chatbox_icon: false,
            keyword_active: true,
            show_keyword_icon: true,
            osc_active: true,
            show_osc_icon: true,
            compact_icons: true,
            custom_status: "",
            extras_suffix: None,
        });
        assert!(compact.starts_with(">  >  Angel Vision Running"));
        assert!(compact.contains("👂🎙  👂💬  🔍  📡"));
    }

    #[test]
    fn alerts_dispatcher_does_not_leak_bot_raid_to_osc_chatbox() {
        let sock = std::net::UdpSocket::bind("127.0.0.1:0").unwrap();
        let port = sock.local_addr().unwrap().port();
        sock.set_read_timeout(Some(std::time::Duration::from_millis(120)))
            .unwrap();

        let mut disp = alerts::AlertDispatcher::new();
        let mut settings = models::AppSettings::default();
        settings.osc_target_host = "127.0.0.1".to_string();
        settings.osc_target_port = port;
        settings.sound_enabled = false;
        settings.tts_enabled = false;

        let alert = models::AlertRecord {
            id: "a1".to_string(),
            timestamp: 1000,
            category: "bot_raid".to_string(),
            severity: models::Severity::Critical,
            priority: 1,
            priority_score: 100,
            title: "BOT RAID WAVE DETECTED (12 accounts)".to_string(),
            message: "Raid wave detected".to_string(),
            user_id: None,
            display_name: None,
            world_name: Some("The Black Cat".to_string()),
            location: None,
            note_preview: None,
            tags: vec!["BotRaid".to_string()],
            evidence: vec![],
            acknowledged: false,
        };
        disp.dispatch(&alert, &settings, false, Some(false), Some(false));
        let mut buf = [0u8; 512];
        assert!(
            sock.recv_from(&mut buf).is_err(),
            "Alert dispatcher must NEVER leak bot raid or internal alerts into VRChat OSC chatbox"
        );
    }

    #[test]
    fn quick_chatpad_upsert_edit_and_delete_preserves_clean_state() {
        let mut presets = vec![models::QuickChatPreset {
            id: "p1".to_string(),
            label: "Old Label".to_string(),
            category: "Moderation".to_string(),
            message: "Old message".to_string(),
            color: Some("#fb923c".to_string()),
            hotkey_hint: Some("Key 1".to_string()),
        }];

        // Edit existing preset in-place without duplicating
        let edited = models::upsert_quick_chat_preset(
            &mut presets,
            Some("p1"),
            "Stay Clear Portal",
            "Moderation Warnings",
            "Please keep the portal clear.",
            Some("#ef4444"),
            Some("Key 1"),
        );
        assert!(edited);
        assert_eq!(presets.len(), 1);
        assert_eq!(presets[0].label, "Stay Clear Portal");
        assert_eq!(presets[0].message, "Please keep the portal clear.");
        assert_eq!(presets[0].color.as_deref(), Some("#ef4444"));

        // Insert a second preset
        assert!(models::upsert_quick_chat_preset(
            &mut presets,
            None,
            "Welcome",
            "Social",
            "Welcome to the instance!",
            Some("#22d3ee"),
            None,
        ));
        assert_eq!(presets.len(), 2);

        // Delete original preset cleanly
        assert!(models::delete_quick_chat_preset(&mut presets, "p1"));
        assert_eq!(presets.len(), 1);
        assert_eq!(presets[0].label, "Welcome");
        assert!(!models::delete_quick_chat_preset(&mut presets, "missing-id"));
    }

    #[test]
    fn moderation_username_highlights_persist_distinct_colors_for_kick_warn_ban() {
        let actions = vec![
            models::InstanceActionLog {
                id: "act-kick".to_string(),
                instance_history_id: None,
                timestamp: 1_000,
                category: "moderation".to_string(),
                action_type: "group_kick".to_string(),
                world_name: None,
                location: None,
                actor_user_id: None,
                actor_display_name: None,
                target_user_id: Some("usr_kicked_1".to_string()),
                target_display_name: Some("CrashyUser".to_string()),
                detail: "Kicked CrashyUser for portal spam".to_string(),
                severity: models::Severity::High,
            },
            models::InstanceActionLog {
                id: "act-warn".to_string(),
                instance_history_id: None,
                timestamp: 2_000,
                category: "moderation".to_string(),
                action_type: "warn".to_string(),
                world_name: None,
                location: None,
                actor_user_id: None,
                actor_display_name: None,
                target_user_id: Some("usr_warned_1".to_string()),
                target_display_name: Some("NoisyUser".to_string()),
                detail: "Warned for mic spam".to_string(),
                severity: models::Severity::High,
            },
            models::InstanceActionLog {
                id: "act-ban".to_string(),
                instance_history_id: None,
                timestamp: 3_000,
                category: "moderation".to_string(),
                action_type: "group_ban".to_string(),
                world_name: None,
                location: None,
                actor_user_id: None,
                actor_display_name: None,
                target_user_id: Some("usr_unbanned_1".to_string()),
                target_display_name: Some("RedeemedUser".to_string()),
                detail: "Temporary ban".to_string(),
                severity: models::Severity::Critical,
            },
            models::InstanceActionLog {
                id: "act-unban".to_string(),
                instance_history_id: None,
                timestamp: 4_000,
                category: "moderation".to_string(),
                action_type: "group_unban".to_string(),
                world_name: None,
                location: None,
                actor_user_id: None,
                actor_display_name: None,
                target_user_id: Some("usr_unbanned_1".to_string()),
                target_display_name: Some("RedeemedUser".to_string()),
                detail: "Unbanned".to_string(),
                severity: models::Severity::Info,
            },
        ];

        let map = models::build_user_mod_highlights(&actions, &[], &[], &[]);
        let kick_hl = map.get("usr_kicked_1").expect("kicked user should be highlighted by user_id");
        assert_eq!(kick_hl.badge_label, "KICKED");
        assert_eq!(
            map.get("crashyuser").map(|h| h.color_hex.as_str()),
            Some(kick_hl.color_hex.as_str())
        );

        let warn_hl = map.get("usr_warned_1").expect("warned user should be highlighted");
        assert_eq!(warn_hl.badge_label, "WARNED");
        assert_ne!(kick_hl.color_hex, warn_hl.color_hex);

        assert!(
            !map.contains_key("usr_unbanned_1"),
            "Chronologically later group_unban should clear temporary ban highlight"
        );
    }

    #[test]
    fn behavior_code_encode_decode_roundtrip_and_checksum() {
        let rep = models::UserBehaviorReportCode {
            v: 1,
            user_id: Some("usr_abc12345".to_string()),
            display_name: "BadActor99".to_string(),
            behaviors: vec!["CRASH".to_string(), "PORTAL".to_string()],
            severity: models::Severity::Critical,
            note: "Dropped portal on spawn repeatedly".to_string(),
            created_at: 1_760_000_000_000,
        };
        let code = models::encode_behavior_code(&rep).expect("encode should succeed");
        assert!(code.starts_with("AV1:"));
        let decoded = models::decode_behavior_code(&code).expect("decode should verify checksum");
        assert_eq!(decoded, rep);

        // Tampering with checksum must fail verification
        let tampered = format!("{}Z", code);
        assert!(models::decode_behavior_code(&tampered).is_err());
    }

    #[test]
    fn per_keyword_batch_rule_triggers_osc_reply_queue_warn_and_ack() {
        let sock = std::net::UdpSocket::bind("127.0.0.1:0").unwrap();
        let port = sock.local_addr().unwrap().port();
        sock.set_read_timeout(Some(std::time::Duration::from_millis(250)))
            .unwrap();

        let tmp = std::env::temp_dir().join(format!("av_kw_rule_{}", uuid::Uuid::new_v4()));
        let log_dir = tmp.join("logs");
        let _ = std::fs::create_dir_all(&log_dir);
        let engine =
            engine::SentinelEngine::open_isolated(tmp.join("db.sqlite3"), log_dir).unwrap();

        let mut s = engine.get_snapshot().settings;
        s.osc_target_host = "127.0.0.1".to_string();
        s.osc_target_port = port;
        engine.update_settings(s);

        engine.upsert_automod_rule(models::AutoModRule {
            id: "rule-slur-batch".to_string(),
            name: "Slur Batch Guard".to_string(),
            enabled: true,
            rule_type: "CHAT_KEYWORD".to_string(),
            param: "nigger, nigga, custombatch".to_string(),
            action: "WARN".to_string(),
            osc_reply_enabled: true,
            osc_reply_template: "[MOD WARN] {user} stop saying {keyword} in chat.".to_string(),
            min_strikes: 1,
            cooldown_secs: 15,
            sfx_hotkey_override: String::new(),
            created_at: 0,
        });

        let matched = engine.test_inject_keyword_event(
            "someone typed nigger in bubble",
            "ocr_bubble",
            "Text Bubble OCR",
            Some("usr_badlang1-1111-1111-1111-111111111111"),
            "ToxicGuest",
        );
        assert!(matched);

        // Verify OSC reply packet actually went out over UDP /chatbox/input
        let mut buf = [0u8; 1024];
        let (len, _) = sock
            .recv_from(&mut buf)
            .expect("Expected OSC reply packet over UDP");
        let parsed = osc::parse_osc_chatbox_packet(&buf[..len]).expect("Valid OSC packet");
        assert!(parsed.contains("[MOD WARN] ToxicGuest stop saying nigger"));

        // Verify Language & Moderation Queue HUD item is unacknowledged + marked warned
        let snap1 = engine.get_snapshot();
        let q_hit = snap1
            .keyword_mod_hits
            .iter()
            .find(|h| h.display_name == "ToxicGuest")
            .expect("Queue item should be present");
        assert!(q_hit.warned);
        assert!(!q_hit.acknowledged);
        assert!(q_hit.rule_names.iter().any(|r| r == "Slur Batch Guard"));

        // Verify Instance Mod Log and persistent username WARNED highlight recorded
        assert!(snap1
            .all_moderation_actions
            .iter()
            .any(|a| a.action_type == "mod_warn"
                && a.target_display_name.as_deref() == Some("ToxicGuest")));
        let hl = snap1
            .mod_highlight_for(
                Some("usr_badlang1-1111-1111-1111-111111111111"),
                None,
                "ToxicGuest",
            )
            .expect("ToxicGuest should be highlighted as WARNED");
        assert_eq!(hl.badge_label, "WARNED");

        // Verify Ack handles queue item and underlying incident
        engine.ack_keyword_mod_hit(&q_hit.id);
        let snap2 = engine.get_snapshot();
        assert!(
            snap2
                .keyword_mod_hits
                .iter()
                .find(|h| h.id == q_hit.id)
                .unwrap()
                .acknowledged
        );

        let _ = std::fs::remove_dir_all(&tmp);
    }

    #[test]
    fn instance_mod_log_captures_votekicks_kicks_and_warnings() {
        let batch_hits = detection::match_rule_keyword_batch(
            "stop saying N1GGER in lobby please",
            "badword1, nigger, ass",
        );
        assert_eq!(batch_hits, vec!["nigger".to_string()]);
        // Short word 'ass' should not trigger inside 'classic'
        assert!(detection::match_rule_keyword_batch("classic avatar", "ass").is_empty());

        let vtk = log_parser::parse_log_line(
            "2026.12.15 18:10:00 Log        -  [ModerationManager] A vote kick has been initiated against BadPlayer by Moderator1, do you agree?",
        )
        .expect("Should parse VRChat vote-kick line");
        assert_eq!(vtk.event_type, "vote-kick");
        assert_eq!(vtk.display_name.as_deref(), Some("BadPlayer"));
        assert_eq!(vtk.actor_name.as_deref(), Some("Moderator1"));

        let warn_ev = log_parser::parse_log_line(
            "2026.12.15 18:11:00 Warning    -  [ModerationManager] Room owner warned NoisyGuest by HostUser",
        )
        .expect("Should parse moderation warning line");
        assert_eq!(warn_ev.event_type, "moderation-warn");

        assert_eq!(ui::overlays::classify_mod_action_bucket("vote_kick"), "vtk");
        assert_eq!(ui::overlays::classify_mod_action_bucket("vote_kick_succeeded"), "vtk");
        assert_eq!(ui::overlays::classify_mod_action_bucket("group_kick"), "kick_ban");
        assert_eq!(ui::overlays::classify_mod_action_bucket("moderation_kick"), "kick_ban");
        assert_eq!(ui::overlays::classify_mod_action_bucket("mod_warn"), "warn");
        assert_eq!(ui::overlays::classify_mod_action_bucket("moderation_warn"), "warn");
        assert_eq!(ui::overlays::classify_mod_action_bucket("block"), "shield");
    }

    #[test]
    fn voicemod_hotkey_parser_and_rule_break_toggle_settings_work() {
        let p1 = win32::parse_hotkey_combo("ctrl+alt+f9").expect("valid chord");
        assert_eq!(p1.canonical, "Ctrl+Alt+F9");
        assert_eq!(p1.modifiers, vec![0x11, 0x12]);
        assert_eq!(p1.key_vk, 0x78);

        let p2 = win32::parse_hotkey_combo("num1").expect("valid numpad key");
        assert_eq!(p2.canonical, "Numpad1");
        assert_eq!(p2.key_vk, 0x61);

        assert!(win32::parse_hotkey_combo("").is_err());
        assert!(win32::parse_hotkey_combo("Ctrl+Alt").is_err());

        let tmp = std::env::temp_dir().join(format!("av_sfx_{}", uuid::Uuid::new_v4()));
        let log_dir = tmp.join("logs");
        let _ = std::fs::create_dir_all(&log_dir);
        let engine =
            engine::SentinelEngine::open_isolated(tmp.join("db.sqlite3"), log_dir).unwrap();

        engine.upsert_automod_rule(models::AutoModRule {
            id: "rule-sfx".to_string(),
            name: "Slur SFX Guard".to_string(),
            enabled: true,
            rule_type: "CHAT_KEYWORD".to_string(),
            param: "nigger".to_string(),
            action: "WARN".to_string(),
            osc_reply_enabled: false,
            osc_reply_template: String::new(),
            min_strikes: 1,
            cooldown_secs: 15,
            sfx_hotkey_override: "F10".to_string(),
            created_at: 0,
        });

        // 1. With rule_hotkey_sfx_enabled OFF in settings, rule violation must NOT trigger Voicemod hotkey
        assert!(engine.test_inject_keyword_event(
            "nigger",
            "ocr_bubble",
            "Text Bubble OCR",
            Some("usr_sfx_1"),
            "OffenderOne",
        ));
        assert!(engine.get_snapshot().last_sfx_hotkey_event.is_none());

        // 2. Toggle ON in settings -> rule break fires the configured Voicemod hotkey (rule override F10)
        let mut s = engine.get_snapshot().settings;
        s.rule_hotkey_sfx_enabled = true;
        s.rule_hotkey_sfx_combo = "Ctrl+Alt+F9".to_string();
        s.rule_hotkey_sfx_cooldown_secs = 2;
        engine.update_settings(s);

        assert!(engine.test_inject_keyword_event(
            "nigger",
            "ocr_bubble",
            "Text Bubble OCR",
            Some("usr_sfx_2"),
            "OffenderTwo",
        ));
        let fired = engine
            .get_snapshot()
            .last_sfx_hotkey_event
            .expect("Expected hotkey trigger when rule_hotkey_sfx_enabled is true");
        assert_eq!(fired.1, "F10");
        assert!(fired.2.contains("Slur SFX Guard"));

        let _ = std::fs::remove_dir_all(&tmp);
    }

    #[test]
    fn avatar_flagging_notes_and_live_instance_detection_work_by_name() {
        use std::io::Write;

        let dir = std::env::temp_dir().join(format!("av_flags_tab_{}", uuid::Uuid::new_v4()));
        let log_dir = dir.join("logs");
        std::fs::create_dir_all(&log_dir).unwrap();
        let db_path = dir.join("sentinel_avatar_tab.sqlite3");
        let log_file = log_dir.join("output_log_2026-12-15_19-00-00.txt");

        let init_log = concat!(
            "2026.12.15 19:00:00 Log        -  [Behaviour] Joining wrld_33333333-3333-3333-3333-333333333333:22222\n",
            "2026.12.15 19:00:01 Log        -  [Behaviour] Entering Room: Avatar Inspection Hall\n",
        );
        std::fs::write(&log_file, init_log).unwrap();

        let engine = engine::SentinelEngine::open_isolated(db_path, log_dir).unwrap();
        engine.tick_poll(false);

        // 1. Flag an avatar by NAME only (no avtr_... ID) using the Avatars tab helper
        let snap0 = engine.get_snapshot();
        ui::avatars::upsert_avatar_watchlist(
            &engine,
            &snap0,
            None,
            "BadGreenCrasher",
            Some("ShadyMaker"),
            "Crasher",
            models::Severity::Critical,
            1,
            "Green shader crasher kicks Quest",
            true,
            true,
        );
        // Save a standalone persistent note (NoteEntityType::Avatar) on another avatar by name
        engine.save_note(
            None,
            models::NoteEntityType::Avatar,
            "yellowheavyavi",
            "YellowHeavyAvi",
            "Audio Earrape",
            models::Severity::High,
            "Screaming earrape audio",
            true,
            true,
        );

        let snap_pre = engine.get_snapshot();
        assert!(ui::avatars::is_avatar_flagged_p1(
            &snap_pre,
            None,
            "BadGreenCrasher"
        ));
        let saved_av_notes = engine.list_notes("", Some(models::NoteEntityType::Avatar));
        assert_eq!(saved_av_notes.len(), 1);
        assert_eq!(saved_av_notes[0].entity_name, "YellowHeavyAvi");

        // 2. Append live VRChat join + avatar switch events without catchup
        let mut f = std::fs::OpenOptions::new().append(true).open(&log_file).unwrap();
        writeln!(f, "2026.12.15 19:00:04 Log        -  [Behaviour] OnPlayerJoined BadWearer (usr_11111111-1111-1111-1111-111111111111)").unwrap();
        writeln!(f, "2026.12.15 19:00:05 Log        -  [Behaviour] Switching BadWearer to avatar BadGreenCrasher").unwrap();
        writeln!(f, "2026.12.15 19:00:06 Log        -  [Behaviour] OnPlayerJoined NoteWearer (usr_22222222-2222-2222-2222-222222222222)").unwrap();
        writeln!(f, "2026.12.15 19:00:07 Log        -  [Behaviour] Switching NoteWearer to avatar YellowHeavyAvi").unwrap();
        f.flush().unwrap();
        engine.tick_poll(false);

        let snap1 = engine.get_snapshot();
        assert_eq!(snap1.players.len(), 2);

        let bad_wearer = snap1
            .players
            .iter()
            .find(|p| p.display_name == "BadWearer")
            .expect("BadWearer in live instance");
        assert_eq!(
            bad_wearer.current_avatar_name.as_deref(),
            Some("BadGreenCrasher")
        );
        assert!(
            bad_wearer
                .watchlist_matches
                .iter()
                .any(|w| w.entity_type == "avatar" && w.display_name == "BadGreenCrasher"),
            "Name-only flagged avatar should match live wearer"
        );
        assert!(
            snap1
                .alerts
                .iter()
                .any(|a| a.title.contains("Watchlisted Avatar: BadGreenCrasher")),
            "Wearing a name-flagged avatar should trigger an alert"
        );

        let note_wearer = snap1
            .players
            .iter()
            .find(|p| p.display_name == "NoteWearer")
            .expect("NoteWearer in live instance");
        assert_eq!(
            note_wearer.recent_avatar_notice.as_deref(),
            Some("Screaming earrape audio")
        );
        assert!(
            note_wearer
                .flag_reasons
                .iter()
                .any(|fl| fl.code == "avatar_note_flag"),
            "High-severity avatar note should produce avatar_note_flag on wearer"
        );
        assert!(
            snap1
                .alerts
                .iter()
                .any(|a| a.title.contains("Noted Avatar") && a.title.contains("YellowHeavyAvi")),
            "High-severity show_on_join avatar note should trigger alert on swap"
        );
        assert!(ui::avatars::count_live_flagged_or_heavy(&snap1) >= 2);

        // 3. Verify ID-target entries also fall back cleanly to display_name matching,
        // while 2-char names require exact match (no substring false positive).
        let mut p = bad_wearer.clone();
        p.current_avatar_id = None;
        p.current_avatar_name = Some("Green Crasher v2".to_string());
        p.current_avatar_author = None;
        let wl = vec![
            models::WatchlistEntry {
                id: "w_id_with_name".to_string(),
                entity_type: "avatar".to_string(),
                target_value: "avtr_deadbeef-0000-0000-0000-000000000000".to_string(),
                display_name: "Green Crasher".to_string(),
                severity: models::Severity::Critical,
                priority: 1,
                tags: vec!["Crasher".to_string()],
                notes: "Known crasher".to_string(),
                alert_on_join: true,
                alert_on_online: false,
                alert_on_offline: false,
                sound_enabled: true,
                tts_enabled: true,
                silent: false,
                auto_shield: Default::default(),
                last_known_state: "unknown".to_string(),
                last_known_location: None,
                last_status_change: None,
                created_at: 0,
                updated_at: 0,
            },
            models::WatchlistEntry {
                id: "w_short_exact".to_string(),
                entity_type: "avatar".to_string(),
                target_value: "XD".to_string(),
                display_name: "XD".to_string(),
                severity: models::Severity::High,
                priority: 2,
                tags: vec!["AvatarWatch".to_string()],
                notes: String::new(),
                alert_on_join: true,
                alert_on_online: false,
                alert_on_offline: false,
                sound_enabled: false,
                tts_enabled: false,
                silent: false,
                auto_shield: Default::default(),
                last_known_state: "unknown".to_string(),
                last_known_location: None,
                last_status_change: None,
                created_at: 0,
                updated_at: 0,
            },
        ];
        let hits = detection::match_watchlist_for_player(&p, &wl, None);
        assert_eq!(hits.len(), 1);
        assert_eq!(hits[0].id, "w_id_with_name");

        p.current_avatar_name = Some("Extended".to_string());
        assert!(detection::match_watchlist_for_player(&p, &wl, None).is_empty());

        p.current_avatar_name = Some("XD".to_string());
        let short_hits = detection::match_watchlist_for_player(&p, &wl, None);
        assert_eq!(short_hits.len(), 1);
        assert_eq!(short_hits[0].id, "w_short_exact");

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn mic_chatbox_dictation_defaults_off_and_resets_accidental_legacy_enable() {
        let def = models::ChatboxSettings::default();
        assert!(!def.allow_mic_capture, "Microphone capture must default locked off");
        assert!(!def.stt_mic_enabled, "Mic capture must default off");
        assert!(
            !def.stt_auto_send_mic_osc,
            "Auto-sending microphone speech to VRChat OSC chatbox must default off"
        );

        let dir = std::env::temp_dir().join(format!("av_mic_reset_{}", uuid::Uuid::new_v4()));
        let log_dir = dir.join("logs");
        std::fs::create_dir_all(&log_dir).unwrap();
        let db_path = dir.join("sentinel_mic_reset.sqlite3");

        // Simulate an existing user database where Mic + Auto-send OSC were previously saved ON
        {
            let mut db = db::Database::open(&db_path).unwrap();
            let mut s = db.get_settings();
            s.chatbox.allow_mic_capture = true;
            s.chatbox.stt_mic_enabled = true;
            s.chatbox.stt_auto_send_mic_osc = true;
            s.chatbox.stt_speaker_enabled = true;
            db.save_settings(&s).unwrap();
        }

        // Opening SentinelEngine applies the one-time safety reset (while keeping speaker hearing enabled!)
        let engine = engine::SentinelEngine::open_isolated(db_path, log_dir).unwrap();
        let snap = engine.get_snapshot();
        assert!(!snap.settings.chatbox.allow_mic_capture);
        assert!(!snap.settings.chatbox.stt_mic_enabled);
        assert!(!snap.settings.chatbox.stt_auto_send_mic_osc);
        assert!(!snap.speech_mic_active);
        assert!(snap.settings.chatbox.stt_speaker_enabled);

        // Attempting to start mic while allow_mic_capture is false must remain blocked
        engine.set_speech_mic_active(true);
        let snap_blocked = engine.get_snapshot();
        assert!(!snap_blocked.settings.chatbox.stt_mic_enabled);
        assert!(!snap_blocked.speech_mic_active);

        // stop_all_audio_capture disables both playback hearing and mic flags cleanly
        engine.stop_all_audio_capture();
        let snap_stopped = engine.get_snapshot();
        assert!(!snap_stopped.settings.chatbox.stt_speaker_enabled);
        assert!(!snap_stopped.settings.chatbox.stt_mic_enabled);
        engine.shutdown();

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn watchlist_ban_evader_branching_and_aliases_match_variants() {
        let dir = std::env::temp_dir().join(format!("av_branch_wl_{}", uuid::Uuid::new_v4()));
        let log_dir = dir.join("logs");
        std::fs::create_dir_all(&log_dir).unwrap();
        let db_path = dir.join("sentinel_branch.sqlite3");
        let log_file = log_dir.join("output_log_2026-12-16_01-00-00.txt");
        let init_txt = concat!(
            "2026.12.16 01:00:00 Log        -  [Behaviour] Joining wrld_11111111-1111-1111-1111-111111111111:12345\n",
            "2026.12.16 01:00:01 Log        -  [Behaviour] Entering Room: Test Club\n",
        );
        std::fs::write(&log_file, init_txt).unwrap();

        let engine = engine::SentinelEngine::open_isolated(db_path, log_dir).unwrap();
        engine.tick_poll(false);
        {
            use std::io::Write as _;
            let mut f = std::fs::OpenOptions::new().append(true).open(&log_file).unwrap();
            writeln!(f, "2026.12.16 01:00:02 Log        -  [Behaviour] OnPlayerJoined H4t3r_02 (usr_11111111-1111-1111-1111-222222222222)").unwrap();
            writeln!(f, "2026.12.16 01:00:03 Log        -  [Behaviour] OnPlayerJoined ShadowAltX (usr_11111111-1111-1111-1111-333333333333)").unwrap();
            f.flush().unwrap();
        }
        engine.tick_poll(false);
        let snap = engine.get_snapshot();
        let p_leet = snap.players.iter().find(|p| p.display_name == "H4t3r_02").unwrap();
        let p_alias = snap.players.iter().find(|p| p.display_name == "ShadowAltX").unwrap();

        let mut wl = models::WatchlistEntry {
            id: "wl-user-hater".to_string(),
            entity_type: "user".to_string(),
            target_value: "Hater".to_string(),
            display_name: "Hater".to_string(),
            severity: models::Severity::High,
            priority: 1,
            tags: vec!["Toxic".to_string()],
            notes: "Ban evader test".to_string(),
            alert_on_join: true,
            alert_on_online: true,
            alert_on_offline: false,
            sound_enabled: true,
            tts_enabled: false,
            silent: false,
            auto_shield: models::AutoShieldFlags::default(),
            last_known_state: "unknown".to_string(),
            last_known_location: None,
            last_status_change: None,
            created_at: 0,
            updated_at: 0,
        };
        // Without ban-evader branching enabled, leet variant should not match
        assert!(detection::match_watchlist_for_player(p_leet, &[wl.clone()], None).is_empty());

        wl.set_ban_evader_branch(true);
        wl.set_branch_aliases(vec!["ShadowAltX".to_string()]);
        assert!(wl.is_ban_evader_branched());
        assert_eq!(wl.visible_tags(), vec!["Toxic".to_string()]);

        assert_eq!(detection::match_watchlist_for_player(p_leet, &[wl.clone()], None).len(), 1);
        assert_eq!(detection::match_watchlist_for_player(p_alias, &[wl], None).len(), 1);

        engine.shutdown();
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn speaker_trace_tally_progressively_narrows_repeat_speaker() {
        let incidents = vec![
            models::SpeakerTraceIncident {
                id: "t1".to_string(),
                timestamp: 1000,
                matched_keywords: vec!["slur".to_string()],
                snippet: "bad word 1".to_string(),
                screenshot_path: None,
                identified_names: vec!["BystanderA".to_string(), "OffenderX".to_string()],
                talking_cue_names: vec!["OffenderX".to_string()],
                ai_summary: "Frame 1".to_string(),
                provider: "gemini".to_string(),
                error: None,
                world_name: None,
                location: None,
            },
            models::SpeakerTraceIncident {
                id: "t2".to_string(),
                timestamp: 2000,
                matched_keywords: vec!["slur".to_string()],
                snippet: "bad word 2".to_string(),
                screenshot_path: None,
                identified_names: vec!["BystanderB".to_string(), "OffenderX".to_string()],
                talking_cue_names: vec!["OffenderX".to_string()],
                ai_summary: "Frame 2".to_string(),
                provider: "gemini".to_string(),
                error: None,
                world_name: None,
                location: None,
            },
        ];
        let tallies = engine::compute_speaker_suspect_tallies(&incidents, &[]);
        assert_eq!(tallies[0].display_name, "OffenderX");
        assert_eq!(tallies[0].hit_count, 2);
        assert_eq!(tallies[0].talking_badge_hits, 2);
        assert_eq!(tallies[1].hit_count, 1);
    }

    #[test]
    fn f12_field_mod_report_codes_format_and_db_clear_alerts_work() {
        assert_eq!(models::MODERATION_REASON_CODES.len(), 40);
        assert_eq!(models::MODERATION_REASON_CODES[0].0, "01");
        assert_eq!(models::MODERATION_REASON_CODES[39].0, "40");
        assert_eq!(
            std::mem::discriminant(&win32::GlobalHotkeyAction::ToggleF12ReportOverlay),
            std::mem::discriminant(&win32::GlobalHotkeyAction::ToggleF12ReportOverlay)
        );

        let dir = std::env::temp_dir().join(format!("av_f12_rep_{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        let db = db::Database::open(&dir.join("rep.sqlite3")).unwrap();

        let rep = models::FieldModReport {
            id: "rep-1".to_string(),
            timestamp: 1_700_000_000_000,
            day_key: "2026-12-16".to_string(),
            instance_location: Some("wrld_abc:999".to_string()),
            world_name: Some("Black Cat".to_string()),
            target_display_name: "BadGuest".to_string(),
            target_user_id: Some("usr_bad_123".to_string()),
            profile_url: "https://vrchat.com/home/user/usr_bad_123".to_string(),
            codes: vec!["05".to_string(), "15".to_string()],
            video_clip_link: "https://medal.tv/clip/xyz".to_string(),
            comments: "Repeated racism + audio abuse".to_string(),
            tags: vec!["BOS".to_string()],
        };
        assert_eq!(
            rep.format_codes_only(),
            "05 | Racism, 15 | Avatar/Mic Abuse (Audio, Particle, and/or Shader abuse)"
        );
        let full = rep.format_structured_report();
        assert!(full.contains("User name vrc: BadGuest  https://vrchat.com/home/user/usr_bad_123"));
        assert!(full.contains("Code: 05 | Racism, 15 | Avatar/Mic Abuse"));
        assert!(full.contains("Video Clip Link: https://medal.tv/clip/xyz"));
        assert!(full.contains("Comments: Repeated racism + audio abuse"));

        db.insert_field_mod_report(&rep).unwrap();
        let list = db.list_field_mod_reports(20);
        assert_eq!(list.len(), 1);
        assert_eq!(list[0].codes, vec!["05".to_string(), "15".to_string()]);
        db.delete_field_mod_report("rep-1").unwrap();
        assert!(db.list_field_mod_reports(20).is_empty());

        // Verify clear_alerts_only wipes alerts while keeping field reports/notes intact
        let alert = models::AlertRecord {
            id: "a1".to_string(),
            timestamp: 1000,
            category: "watchlist".to_string(),
            severity: models::Severity::High,
            priority: 1,
            priority_score: 500,
            title: "Test Alert".to_string(),
            message: "msg".to_string(),
            user_id: None,
            display_name: Some("Guest".to_string()),
            world_name: None,
            location: None,
            note_preview: None,
            tags: vec![],
            evidence: vec![],
            acknowledged: false,
        };
        db.record_alert(&alert).unwrap();
        assert_eq!(db.list_alerts(10).len(), 1);
        assert_eq!(db.clear_alerts_only().unwrap(), 1);
        assert!(db.list_alerts(10).is_empty());

        drop(db);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn user_profile_dossier_queries_common_avatars_and_last_seen_companions() {
        let dir = std::env::temp_dir().join(format!("av_dossier_q_{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        let db = db::Database::open(&dir.join("dossier.sqlite3")).unwrap();

        db.record_avatar(&models::AvatarHistoryRecord {
            id: "avh1".to_string(),
            timestamp: 1000,
            avatar_id: Some("avtr_1".to_string()),
            avatar_name: "FavAvi".to_string(),
            author_name: Some("CreatorA".to_string()),
            wearer_display_name: Some("TargetUser".to_string()),
            wearer_user_id: Some("usr_t1".to_string()),
            size_mb: None,
            particle_systems: None,
            colliders: None,
            audio_sources: None,
            perf_rank: None,
        })
        .unwrap();
        db.record_avatar(&models::AvatarHistoryRecord {
            id: "avh2".to_string(),
            timestamp: 2000,
            avatar_id: Some("avtr_1".to_string()),
            avatar_name: "FavAvi".to_string(),
            author_name: Some("CreatorA".to_string()),
            wearer_display_name: Some("TargetUser".to_string()),
            wearer_user_id: Some("usr_t1".to_string()),
            size_mb: None,
            particle_systems: None,
            colliders: None,
            audio_sources: None,
            perf_rank: None,
        })
        .unwrap();

        db.start_instance_history("inst1", "wrld_w1:111", "wrld_w1", "Sunset Bar", 5000)
            .unwrap();
        let _ = db.record_encounter("usr_t1", Some("usr_t1"), "TargetUser", 6000, true, Some("wrld_w1"), Some("Sunset Bar"), Some("FavAvi"));
        db.upsert_participant(
            "inst1",
            "wrld_w1:111",
            "wrld_w1",
            Some("Sunset Bar"),
            "usr_t1",
            Some("usr_t1"),
            "TargetUser",
            5000,
            Some(6000),
            600,
            "left",
            None,
            Some("FavAvi"),
        )
        .unwrap();
        db.upsert_participant(
            "inst1",
            "wrld_w1:111",
            "wrld_w1",
            Some("Sunset Bar"),
            "usr_co",
            Some("usr_co"),
            "CompanionOne",
            5100,
            Some(6100),
            500,
            "left",
            None,
            Some("OtherAvi"),
        )
        .unwrap();

        let avs = db.get_user_common_avatars("usr_t1", Some("usr_t1"), "TargetUser", 10);
        assert_eq!(avs.len(), 1);
        assert_eq!(avs[0].avatar_name, "FavAvi");
        assert_eq!(avs[0].wear_count, 2);

        let ls = db
            .get_user_last_seen_detail("usr_t1", Some("usr_t1"), "TargetUser")
            .expect("Expected last seen detail");
        assert_eq!(ls.world_name.as_deref(), Some("Sunset Bar"));
        assert_eq!(ls.co_players.len(), 1);
        assert_eq!(ls.co_players[0].1, "CompanionOne");

        drop(db);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn full_lobby_scan_targets_all_players_without_20_cap_and_fast_defaults_hold() {
        let def = models::AppSettings::default();
        assert!(def.auto_scan_instance_intel);
        assert!(def.api_max_req_per_min >= 50);
        assert!(def.api_rate_limit_ms <= 500);

        let dir = std::env::temp_dir().join(format!("av_full_lobby_{}", uuid::Uuid::new_v4()));
        let log_dir = dir.join("logs");
        std::fs::create_dir_all(&log_dir).unwrap();
        let db_path = dir.join("sentinel_full_lobby.sqlite3");
        let log_file = log_dir.join("output_log_2026-12-16_02-00-00.txt");
        let init_txt = concat!(
            "2026.12.16 02:00:00 Log        -  [Behaviour] Joining wrld_44444444-4444-4444-4444-444444444444:10101\n",
            "2026.12.16 02:00:01 Log        -  [Behaviour] Entering Room: Big Lobby\n",
        );
        std::fs::write(&log_file, init_txt).unwrap();

        let eng = engine::SentinelEngine::open_isolated(db_path, log_dir).unwrap();
        eng.tick_poll(false);
        {
            use std::io::Write as _;
            let mut f = std::fs::OpenOptions::new().append(true).open(&log_file).unwrap();
            for i in 1..=35 {
                writeln!(
                    f,
                    "2026.12.16 02:00:{:02} Log        -  [Behaviour] OnPlayerJoined GuestUser{:02} (usr_44444444-4444-4444-4444-{:012})",
                    (i % 50) + 2,
                    i,
                    i
                )
                .unwrap();
            }
            f.flush().unwrap();
        }
        eng.tick_poll(false);
        let snap = eng.get_snapshot();
        assert_eq!(snap.players.len(), 35);

        let mut pmap = std::collections::HashMap::new();
        for p in snap.players {
            pmap.insert(p.key.clone(), p);
        }
        let mut failed = std::collections::HashSet::new();
        let all_targets = engine::collect_lobby_scan_targets(&pmap, &failed, false);
        assert_eq!(
            all_targets.len(),
            35,
            "Full lobby scan must target all 35 players rather than capping at 20"
        );

        failed.insert("usr_44444444-4444-4444-4444-000000000001".to_string());
        let after_skip = engine::collect_lobby_scan_targets(&pmap, &failed, false);
        assert_eq!(after_skip.len(), 34);
        let forced = engine::collect_lobby_scan_targets(&pmap, &failed, true);
        assert_eq!(forced.len(), 35);

        let client = vrc_api::VrcApiClient::new(None);
        client.set_rate_limits(420, 55);
        assert_eq!(client.max_requests_per_minute(), 55);
        assert_eq!(client.cooldown_remaining_secs(), 0);

        eng.shutdown();
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn celeste_speed_defaults_and_longest_cooldown_hold() {
        let def = models::AppSettings::default();
        assert_eq!(def.api_rate_limit_ms, 100);
        assert_eq!(def.api_max_req_per_min, 600);
        assert!((def.ui_scale - 1.0).abs() < 0.001);
        assert!(def.scan_pronouns_and_status);

        let client = vrc_api::VrcApiClient::new(None);
        assert_eq!(client.max_requests_per_minute(), 600);
        client.set_rate_limits(100, 600);
        assert_eq!(client.max_requests_per_minute(), 600);

        client.trigger_cooldown_secs(45);
        let first_rem = client.cooldown_remaining_secs();
        assert!(first_rem >= 43);
        client.trigger_cooldown_secs(5);
        let after_shorter = client.cooldown_remaining_secs();
        assert!(
            after_shorter >= 43,
            "Overlapping shorter 429 must never truncate existing cooldown (got {}s)",
            after_shorter
        );
    }

    #[test]
    fn pronouns_and_status_scanner_handles_vrc_lookalikes_and_benign_cases() {
        let def = models::AppSettings::default();
        for ok in ["she/her", "they/them", "she/her puppy", "ze/hir", "ask me", "any pronouns", "   "] {
            assert!(
                detection::scan_pronouns_concerning(Some(ok), &def.flagged_pronoun_keywords).is_none(),
                "Benign pronouns `{}` should not be flagged",
                ok
            );
        }
        assert!(detection::scan_pronouns_concerning(None, &def.flagged_pronoun_keywords).is_none());

        let self_harm = detection::scan_pronouns_concerning(Some("she/kys"), &def.flagged_pronoun_keywords)
            .expect("she/kys should be flagged");
        assert_eq!(self_harm.severity, models::Severity::Critical);

        let leet = detection::scan_pronouns_concerning(Some("k1ll y0urs3lf"), &def.flagged_pronoun_keywords)
            .expect("leet obfuscated self-harm should be flagged");
        assert_eq!(leet.severity, models::Severity::Critical);

        let link = detection::scan_pronouns_concerning(
            Some("discord\u{2024}gg\u{2044}badinvite"),
            &def.flagged_pronoun_keywords,
        )
        .expect("VRChat lookalike invite link in pronouns should be flagged");
        assert_eq!(link.field, "pronouns");

        let slur = detection::scan_pronouns_concerning(Some("nick/her"), &def.flagged_pronoun_keywords)
            .expect("deny-list pronoun entry should flag");
        assert_eq!(slur.severity, models::Severity::High);

        let long_dump = "x".repeat(90);
        assert!(
            detection::scan_pronouns_concerning(Some(&long_dump), &def.flagged_pronoun_keywords)
                .is_some()
        );

        let st_hit = detection::scan_status_concerning(
            Some("active"),
            Some("Using hexed\u{2024}cc client right now"),
            &def.flagged_status_keywords,
        )
        .expect("VRChat lookalike domain in statusDescription should flag");
        assert_eq!(st_hit.field, "status");
        assert!(
            detection::scan_status_concerning(
                Some("active"),
                Some("Chilling with friends at The Black Cat"),
                &def.flagged_status_keywords,
            )
            .is_none()
        );

        let p = models::LivePlayer {
            key: "usr_scan1".to_string(),
            user_id: Some("usr_scan1".to_string()),
            display_name: "ScanTarget".to_string(),
            joined_at: 0,
            last_seen_at: 0,
            is_local_player: false,
            current_avatar_name: None,
            current_avatar_id: None,
            current_avatar_author: None,
            last_avatar_size_mb: None,
            last_avatar_particles: None,
            last_avatar_audio_sources: None,
            last_avatar_colliders: None,
            avatar_switch_count: 0,
            recent_avatar_switches: Vec::new(),
            encounter_count: 1,
            total_seen_seconds: 0,
            trusted_ignored: false,
            notes: Vec::new(),
            encounter_note: String::new(),
            entity_tags: Vec::new(),
            watchlist_matches: Vec::new(),
            recent_avatar_notice: None,
            api_enriched: false,
            trust_rank: None,
            account_created_at: None,
            account_age_days: None,
            is_friend: false,
            is_staff: false,
            is_utility_bot: false,
            age_verified: false,
            is_vrc_plus: false,
            last_platform: None,
            bio: None,
            status: None,
            status_description: Some("crasher lobby testing".to_string()),
            pronouns: Some("she/kys".to_string()),
            thumbnail_url: None,
            groups: Vec::new(),
            mutual_friends: Vec::new(),
            mutual_groups: Vec::new(),
            mutual_friends_count: None,
            mutual_groups_count: None,
            associate_links: Vec::new(),
            co_instance_links: Vec::new(),
            co_clusters: Vec::new(),
            multi_place_links: Vec::new(),
            activity_profile: None,
            alt_pattern_matches: Vec::new(),
            avatar_ai_report: None,
            account_ai_report: None,
            flag_reasons: Vec::new(),
            followed_worlds_recent: 0,
            profile_change_count: 0,
            join_count_this_instance: 1,
            rapid_leave_count: 0,
            shield_hide_avatar: false,
            shield_show_avatar: false,
            shield_muted: false,
            shield_mute_chat: false,
            shield_interact_off: false,
            shield_blocked: false,
            auto_shield_rule: None,
            bot_risk_score: 0,
            bot_signals: Vec::new(),
            bot_cohort_key: None,
            bot_lead_score: 0,
            bot_lead_reasons: Vec::new(),
            photon_actor_id: None,
        };
        let flags = detection::evaluate_factual_flags(&p, &[p.clone()], &def);
        assert!(flags.iter().any(|f| f.code == "pronoun_flagged"));
        assert!(flags.iter().any(|f| f.code == "status_flagged"));
    }

    #[test]
    fn log_parser_extracts_api_analysis_bundle_request() {
        let line1 = "2026.12.16 14:10:05 Log        -  [API] Sending GET request to https://api.vrchat.cloud/api/1/analysis/file_12345678-1234-1234-1234-1234567890ab/7/security";
        let ev1 = log_parser::parse_log_line(line1).expect("Should parse [API] analysis request");
        assert_eq!(ev1.event_type, "avatar-analysis-request");
        assert_eq!(
            ev1.file_id.as_deref(),
            Some("file_12345678-1234-1234-1234-1234567890ab")
        );
        assert_eq!(
            ev1.detail.as_deref(),
            Some("file_12345678-1234-1234-1234-1234567890ab/7/security")
        );

        let line2 = "2026.12.16 14:10:06 Log        -  Requesting Get analysis/file_abcdef12-3456-7890-abcd-ef1234567890/3";
        let ev2 = log_parser::parse_log_line(line2).expect("Should parse legacy analysis request");
        assert_eq!(ev2.event_type, "avatar-analysis-request");
        assert_eq!(
            ev2.file_id.as_deref(),
            Some("file_abcdef12-3456-7890-abcd-ef1234567890")
        );
        assert_eq!(
            ev2.detail.as_deref(),
            Some("file_abcdef12-3456-7890-abcd-ef1234567890/3")
        );
    }
}
