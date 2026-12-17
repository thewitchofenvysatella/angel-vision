use crate::models::{
    AiIntelReport, AlertRecord, AnalyticsBundle, AppSettings, AutoModRule, AutoShieldFlags,
    AvatarCrossLink, AvatarHistoryRecord, CachedProfileSnapshot, CachedUserProfileDetail,
    ChatMessageRecord, CoInstanceCluster, CoInstanceLink, CrashSnapshot, CustomTag,
    EncounterRecord, EntityTagRecord, FieldModReport, FriendLogEntry, ImportSummary,
    InstanceActionLog, InstanceHistoryRecord, InstanceParticipantRecord, LocalFavoriteItem,
    ModerationIncident, MultiPlaceLink, MutualEntityRef, NoteEntityType, OnlinePresenceEntry,
    PersistentNote, PlayerDetailProfile, PlayerGroupSummary, ProfileChangeRecord,
    ResourceLoadEvent, Severity, SharedInstanceRecord, SocialFeedEntry, SpeakerTraceIncident,
    UserActivityProfile, UserCommonAvatar, UserLastSeenDetail, UserShieldOverride,
    VrcwatchShareFile, WatchlistEntry, WatchlistSubscription, WorldVisitSummary,
};
use chrono::{Datelike, TimeZone, Timelike};
use rusqlite::{params, Connection, OpenFlags, OptionalExtension};
use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::Path;
use uuid::Uuid;

fn now_ms() -> i64 {
    chrono::Utc::now().timestamp_millis()
}

pub fn norm_key(s: &str) -> String {
    s.trim().to_ascii_lowercase()
}

/// Fast in-memory index of all persistent notes for O(1) join and table rendering lookups.
#[derive(Debug, Default, Clone)]
pub struct NoteIndex {
    pub all: Vec<PersistentNote>,
    by_user_id: HashMap<String, Vec<usize>>,
    by_user_name: HashMap<String, Vec<usize>>,
    by_other_key: HashMap<(String, String), Vec<usize>>,
    by_other_name: HashMap<(String, String), Vec<usize>>,
}

impl NoteIndex {
    pub fn build(notes: Vec<PersistentNote>) -> Self {
        let mut idx = Self {
            all: notes,
            ..Default::default()
        };
        for (i, n) in idx.all.iter().enumerate() {
            let eid = norm_key(&n.entity_id);
            let ename = norm_key(&n.entity_name);
            match n.entity_type {
                NoteEntityType::User => {
                    if !eid.is_empty() {
                        idx.by_user_id.entry(eid).or_default().push(i);
                    }
                    if !ename.is_empty() {
                        idx.by_user_name.entry(ename).or_default().push(i);
                    }
                }
                _ => {
                    let t = n.entity_type.as_str().to_string();
                    if !eid.is_empty() {
                        idx.by_other_key.entry((t.clone(), eid)).or_default().push(i);
                    }
                    if !ename.is_empty() {
                        idx.by_other_name.entry((t, ename)).or_default().push(i);
                    }
                }
            }
        }
        idx
    }

    pub fn for_user(
        &self,
        user_id: Option<&str>,
        user_key: Option<&str>,
        display_name: Option<&str>,
    ) -> Vec<PersistentNote> {
        let mut seen = HashSet::new();
        let mut out = Vec::new();
        let mut push_list = |indices: Option<&Vec<usize>>| {
            if let Some(list) = indices {
                for &i in list {
                    if seen.insert(i) {
                        out.push(self.all[i].clone());
                    }
                }
            }
        };
        if let Some(uid) = user_id {
            let k = norm_key(uid);
            if !k.is_empty() {
                push_list(self.by_user_id.get(&k));
            }
        }
        if let Some(uk) = user_key {
            let k = norm_key(uk);
            if !k.is_empty() {
                push_list(self.by_user_id.get(&k));
                push_list(self.by_user_name.get(&k));
            }
        }
        if let Some(name) = display_name {
            let k = norm_key(name);
            if !k.is_empty() {
                push_list(self.by_user_id.get(&k));
                push_list(self.by_user_name.get(&k));
            }
        }
        out.sort_by(|a, b| {
            b.pinned
                .cmp(&a.pinned)
                .then_with(|| b.severity.cmp(&a.severity))
                .then_with(|| b.updated_at.cmp(&a.updated_at))
        });
        out
    }

    pub fn for_entity(
        &self,
        entity_type: NoteEntityType,
        entity_id: Option<&str>,
        entity_name: Option<&str>,
    ) -> Vec<PersistentNote> {
        if entity_type == NoteEntityType::User {
            return self.for_user(entity_id, entity_id, entity_name);
        }
        let t = entity_type.as_str().to_string();
        let mut seen = HashSet::new();
        let mut out = Vec::new();
        if let Some(id) = entity_id {
            let k = norm_key(id);
            if let Some(list) = self.by_other_key.get(&(t.clone(), k)) {
                for &i in list {
                    if seen.insert(i) {
                        out.push(self.all[i].clone());
                    }
                }
            }
        }
        if let Some(name) = entity_name {
            let k = norm_key(name);
            if let Some(list) = self.by_other_name.get(&(t, k)) {
                for &i in list {
                    if seen.insert(i) {
                        out.push(self.all[i].clone());
                    }
                }
            }
        }
        out.sort_by(|a, b| {
            b.pinned
                .cmp(&a.pinned)
                .then_with(|| b.severity.cmp(&a.severity))
                .then_with(|| b.updated_at.cmp(&a.updated_at))
        });
        out
    }
}

pub struct Database {
    conn: Connection,
    note_index_cache: Option<NoteIndex>,
    settings_cache: Option<AppSettings>,
    watchlist_cache: Option<Vec<WatchlistEntry>>,
    custom_tags_cache: Option<Vec<CustomTag>>,
}

impl Database {
    pub fn open(path: &Path) -> rusqlite::Result<Self> {
        if let Some(parent) = path.parent() {
            let _ = std::fs::create_dir_all(parent);
        }
        let conn = Connection::open(path)?;
        conn.execute_batch(
            "
            PRAGMA journal_mode = WAL;
            PRAGMA synchronous = NORMAL;
            PRAGMA temp_store = MEMORY;
            PRAGMA cache_size = -16000;
            PRAGMA busy_timeout = 3000;
            ",
        )?;
        let db = Self {
            conn,
            note_index_cache: None,
            settings_cache: None,
            watchlist_cache: None,
            custom_tags_cache: None,
        };
        db.init_schema()?;
        Ok(db)
    }

    #[cfg(test)]
    pub fn open_in_memory() -> rusqlite::Result<Self> {
        let conn = Connection::open_in_memory()?;
        let db = Self {
            conn,
            note_index_cache: None,
            settings_cache: None,
            watchlist_cache: None,
            custom_tags_cache: None,
        };
        db.init_schema()?;
        Ok(db)
    }

    fn ensure_column(&self, table: &str, col: &str, def: &str) {
        let mut stmt = match self.conn.prepare(&format!("PRAGMA table_info({})", table)) {
            Ok(s) => s,
            Err(_) => return,
        };
        let exists = stmt
            .query_map([], |r| r.get::<_, String>(1))
            .map(|rows| rows.flatten().any(|n| n == col))
            .unwrap_or(false);
        if !exists {
            let _ = self
                .conn
                .execute(&format!("ALTER TABLE {} ADD COLUMN {} {}", table, col, def), []);
        }
    }

    fn init_schema(&self) -> rusqlite::Result<()> {
        self.conn.execute_batch(
            "
            CREATE TABLE IF NOT EXISTS settings (
                key TEXT PRIMARY KEY,
                value_json TEXT NOT NULL
            );

            CREATE TABLE IF NOT EXISTS kv_secrets (
                key TEXT PRIMARY KEY,
                value TEXT NOT NULL
            );

            CREATE TABLE IF NOT EXISTS persistent_notes (
                id TEXT PRIMARY KEY,
                entity_type TEXT NOT NULL,
                entity_id TEXT NOT NULL,
                entity_name TEXT NOT NULL,
                category_tag TEXT NOT NULL DEFAULT 'General',
                severity TEXT NOT NULL DEFAULT 'info',
                content TEXT NOT NULL,
                pinned INTEGER NOT NULL DEFAULT 0,
                show_on_join INTEGER NOT NULL DEFAULT 1,
                created_at INTEGER NOT NULL,
                updated_at INTEGER NOT NULL
            );
            CREATE INDEX IF NOT EXISTS idx_pnotes_target ON persistent_notes(entity_type, lower(entity_id));
            CREATE INDEX IF NOT EXISTS idx_pnotes_name ON persistent_notes(entity_type, lower(entity_name));
            CREATE INDEX IF NOT EXISTS idx_pnotes_updated ON persistent_notes(pinned DESC, updated_at DESC);

            CREATE TABLE IF NOT EXISTS custom_tags (
                id TEXT PRIMARY KEY,
                name TEXT UNIQUE NOT NULL,
                color TEXT NOT NULL,
                description TEXT NOT NULL DEFAULT '',
                default_priority INTEGER NOT NULL DEFAULT 3,
                created_at INTEGER NOT NULL
            );

            CREATE TABLE IF NOT EXISTS entity_tags (
                id TEXT PRIMARY KEY,
                entity_type TEXT NOT NULL,
                entity_id TEXT NOT NULL,
                entity_name TEXT NOT NULL,
                tag_name TEXT NOT NULL,
                color TEXT NOT NULL,
                created_at INTEGER NOT NULL,
                UNIQUE(entity_type, entity_id, tag_name)
            );
            CREATE INDEX IF NOT EXISTS idx_entity_tags_lookup ON entity_tags(entity_type, lower(entity_id));

            CREATE TABLE IF NOT EXISTS watchlist (
                id TEXT PRIMARY KEY,
                entity_type TEXT NOT NULL,
                target_value TEXT NOT NULL,
                display_name TEXT NOT NULL,
                severity TEXT NOT NULL,
                priority INTEGER NOT NULL DEFAULT 3,
                tags_json TEXT NOT NULL DEFAULT '[]',
                notes TEXT NOT NULL DEFAULT '',
                alert_on_join INTEGER NOT NULL DEFAULT 1,
                alert_on_online INTEGER NOT NULL DEFAULT 1,
                alert_on_offline INTEGER NOT NULL DEFAULT 0,
                sound_enabled INTEGER NOT NULL DEFAULT 1,
                tts_enabled INTEGER NOT NULL DEFAULT 1,
                silent INTEGER NOT NULL DEFAULT 0,
                last_known_state TEXT NOT NULL DEFAULT 'unknown',
                last_known_location TEXT,
                last_status_change INTEGER,
                created_at INTEGER NOT NULL,
                updated_at INTEGER NOT NULL
            );
            CREATE INDEX IF NOT EXISTS idx_watchlist_prio ON watchlist(priority ASC, updated_at DESC);

            CREATE TABLE IF NOT EXISTS watchlist_subscriptions (
                id TEXT PRIMARY KEY,
                name TEXT NOT NULL,
                source_url TEXT NOT NULL UNIQUE,
                mode TEXT NOT NULL DEFAULT 'merge',
                enabled INTEGER NOT NULL DEFAULT 1,
                last_synced_at INTEGER,
                last_count INTEGER,
                last_error TEXT
            );

            CREATE TABLE IF NOT EXISTS encounters (
                user_key TEXT PRIMARY KEY,
                user_id TEXT,
                display_name TEXT NOT NULL,
                first_seen INTEGER NOT NULL,
                last_seen INTEGER NOT NULL,
                encounter_count INTEGER NOT NULL DEFAULT 1,
                total_seconds INTEGER NOT NULL DEFAULT 0,
                last_world_id TEXT,
                last_world_name TEXT,
                last_avatar_name TEXT,
                trust_rank TEXT,
                account_created_at TEXT,
                notes TEXT NOT NULL DEFAULT ''
            );
            CREATE INDEX IF NOT EXISTS idx_encounters_last_seen ON encounters(last_seen DESC);
            CREATE INDEX IF NOT EXISTS idx_encounters_uid ON encounters(user_id);

            CREATE TABLE IF NOT EXISTS alerts (
                id TEXT PRIMARY KEY,
                timestamp INTEGER NOT NULL,
                category TEXT NOT NULL,
                severity TEXT NOT NULL,
                priority INTEGER NOT NULL DEFAULT 3,
                priority_score INTEGER NOT NULL DEFAULT 50,
                title TEXT NOT NULL,
                message TEXT NOT NULL,
                user_id TEXT,
                display_name TEXT,
                world_name TEXT,
                location TEXT,
                note_preview TEXT,
                tags_json TEXT NOT NULL DEFAULT '[]',
                evidence_json TEXT NOT NULL DEFAULT '[]',
                acknowledged INTEGER NOT NULL DEFAULT 0
            );
            CREATE INDEX IF NOT EXISTS idx_alerts_sort ON alerts(acknowledged ASC, timestamp DESC);

            CREATE TABLE IF NOT EXISTS instance_history (
                id TEXT PRIMARY KEY,
                location TEXT NOT NULL,
                world_id TEXT NOT NULL,
                world_name TEXT NOT NULL,
                joined_at INTEGER NOT NULL,
                left_at INTEGER,
                duration_seconds INTEGER NOT NULL DEFAULT 0,
                peak_players INTEGER NOT NULL DEFAULT 1
            );
            CREATE INDEX IF NOT EXISTS idx_inst_hist_joined ON instance_history(joined_at DESC);

            CREATE TABLE IF NOT EXISTS instance_participants (
                id TEXT PRIMARY KEY,
                instance_history_id TEXT NOT NULL,
                location TEXT NOT NULL,
                world_id TEXT NOT NULL,
                world_name TEXT,
                user_key TEXT NOT NULL,
                user_id TEXT,
                display_name TEXT NOT NULL,
                trust_rank TEXT,
                joined_at INTEGER NOT NULL,
                left_at INTEGER,
                dwell_seconds INTEGER NOT NULL DEFAULT 0,
                status TEXT NOT NULL DEFAULT 'present',
                left_reason TEXT,
                last_avatar_name TEXT
            );
            CREATE UNIQUE INDEX IF NOT EXISTS idx_inst_part_unique ON instance_participants(instance_history_id, user_key);
            CREATE INDEX IF NOT EXISTS idx_inst_part_hist ON instance_participants(instance_history_id);
            CREATE INDEX IF NOT EXISTS idx_inst_part_user ON instance_participants(user_key, joined_at DESC);
            CREATE INDEX IF NOT EXISTS idx_inst_part_uid ON instance_participants(user_id, joined_at DESC);

            CREATE TABLE IF NOT EXISTS instance_action_logs (
                id TEXT PRIMARY KEY,
                instance_history_id TEXT,
                timestamp INTEGER NOT NULL,
                category TEXT NOT NULL,
                action_type TEXT NOT NULL,
                world_name TEXT,
                location TEXT,
                actor_user_id TEXT,
                actor_display_name TEXT,
                target_user_id TEXT,
                target_display_name TEXT,
                detail TEXT NOT NULL,
                severity TEXT NOT NULL DEFAULT 'info'
            );
            CREATE INDEX IF NOT EXISTS idx_inst_act_ts ON instance_action_logs(timestamp DESC);
            CREATE INDEX IF NOT EXISTS idx_inst_act_hist ON instance_action_logs(instance_history_id, timestamp DESC);

            CREATE TABLE IF NOT EXISTS avatar_history (
                id TEXT PRIMARY KEY,
                timestamp INTEGER NOT NULL,
                avatar_id TEXT,
                avatar_name TEXT NOT NULL,
                author_name TEXT,
                wearer_display_name TEXT,
                wearer_user_id TEXT,
                size_mb REAL,
                particle_systems INTEGER,
                audio_sources INTEGER,
                colliders INTEGER,
                perf_rank TEXT
            );
            CREATE INDEX IF NOT EXISTS idx_avatar_hist_ts ON avatar_history(timestamp DESC);

            CREATE TABLE IF NOT EXISTS local_favorites (
                id TEXT PRIMARY KEY,
                fav_type TEXT NOT NULL,
                target_id TEXT NOT NULL,
                name TEXT NOT NULL,
                author_name TEXT,
                folder TEXT NOT NULL DEFAULT 'General',
                thumbnail_url TEXT,
                notes TEXT NOT NULL DEFAULT '',
                created_at INTEGER NOT NULL,
                UNIQUE(fav_type, target_id)
            );

            CREATE TABLE IF NOT EXISTS crash_snapshots (
                id TEXT PRIMARY KEY,
                timestamp INTEGER NOT NULL,
                world_id TEXT,
                world_name TEXT,
                reason TEXT NOT NULL,
                recent_joiners_json TEXT NOT NULL DEFAULT '[]',
                recent_telemetry_json TEXT NOT NULL DEFAULT '[]'
            );
            CREATE INDEX IF NOT EXISTS idx_crash_snap_ts ON crash_snapshots(timestamp DESC);

            CREATE TABLE IF NOT EXISTS player_groups (
                user_id TEXT NOT NULL,
                group_id TEXT NOT NULL,
                group_name TEXT NOT NULL,
                short_code TEXT,
                discriminator TEXT,
                member_count INTEGER,
                icon_url TEXT,
                is_representing INTEGER NOT NULL DEFAULT 0,
                updated_at INTEGER NOT NULL,
                PRIMARY KEY (user_id, group_id)
            );
            CREATE INDEX IF NOT EXISTS idx_pg_gid ON player_groups(group_id);

            CREATE TABLE IF NOT EXISTS player_mutuals (
                user_id TEXT NOT NULL,
                mutual_type TEXT NOT NULL,
                target_id TEXT NOT NULL,
                target_name TEXT NOT NULL,
                updated_at INTEGER NOT NULL,
                PRIMARY KEY (user_id, mutual_type, target_id)
            );

            CREATE TABLE IF NOT EXISTS player_profile_snapshots (
                user_id TEXT PRIMARY KEY,
                display_name TEXT NOT NULL,
                bio TEXT NOT NULL DEFAULT '',
                status_description TEXT NOT NULL DEFAULT '',
                pronouns TEXT NOT NULL DEFAULT '',
                updated_at INTEGER NOT NULL
            );

            CREATE TABLE IF NOT EXISTS profile_changes (
                id TEXT PRIMARY KEY,
                timestamp INTEGER NOT NULL,
                user_id TEXT NOT NULL,
                display_name TEXT NOT NULL,
                field TEXT NOT NULL,
                old_value TEXT NOT NULL,
                new_value TEXT NOT NULL
            );
            CREATE INDEX IF NOT EXISTS idx_prof_changes_ts ON profile_changes(timestamp DESC);

            CREATE TABLE IF NOT EXISTS social_feed (
                id TEXT PRIMARY KEY,
                timestamp INTEGER NOT NULL,
                feed_type TEXT NOT NULL,
                user_id TEXT NOT NULL,
                display_name TEXT NOT NULL,
                world_name TEXT,
                location TEXT,
                detail TEXT NOT NULL
            );
            CREATE INDEX IF NOT EXISTS idx_social_feed_ts ON social_feed(timestamp DESC);

            CREATE TABLE IF NOT EXISTS friend_log (
                id TEXT PRIMARY KEY,
                timestamp INTEGER NOT NULL,
                log_type TEXT NOT NULL,
                user_id TEXT NOT NULL,
                display_name TEXT NOT NULL,
                previous_value TEXT,
                new_value TEXT
            );
            CREATE INDEX IF NOT EXISTS idx_friend_log_ts ON friend_log(timestamp DESC);

            CREATE TABLE IF NOT EXISTS friends_snapshot (
                user_id TEXT PRIMARY KEY,
                display_name TEXT NOT NULL,
                trust_rank TEXT NOT NULL,
                updated_at INTEGER NOT NULL
            );

            CREATE TABLE IF NOT EXISTS world_visits (
                world_id TEXT PRIMARY KEY,
                world_name TEXT NOT NULL,
                visit_count INTEGER NOT NULL DEFAULT 1,
                total_seconds INTEGER NOT NULL DEFAULT 0,
                last_visited INTEGER NOT NULL
            );

            CREATE TABLE IF NOT EXISTS automod_rules (
                id TEXT PRIMARY KEY,
                name TEXT NOT NULL,
                enabled INTEGER NOT NULL DEFAULT 1,
                rule_type TEXT NOT NULL,
                param TEXT NOT NULL DEFAULT '',
                action TEXT NOT NULL,
                created_at INTEGER NOT NULL
            );

            CREATE TABLE IF NOT EXISTS moderation_incidents (
                id TEXT PRIMARY KEY,
                timestamp INTEGER NOT NULL,
                category TEXT NOT NULL,
                category_label TEXT NOT NULL,
                severity TEXT NOT NULL,
                user_id TEXT,
                display_name TEXT NOT NULL,
                world_name TEXT,
                source TEXT NOT NULL,
                matched_term TEXT NOT NULL,
                snippet TEXT NOT NULL,
                acknowledged INTEGER NOT NULL DEFAULT 0
            );
            CREATE INDEX IF NOT EXISTS idx_mod_inc_ts ON moderation_incidents(timestamp DESC);

            CREATE TABLE IF NOT EXISTS chat_messages (
                id TEXT PRIMARY KEY,
                timestamp INTEGER NOT NULL,
                user_key TEXT NOT NULL,
                user_id TEXT,
                display_name TEXT NOT NULL,
                message TEXT NOT NULL,
                source TEXT NOT NULL,
                world_name TEXT,
                location TEXT,
                moderation_flagged INTEGER NOT NULL DEFAULT 0,
                outgoing INTEGER NOT NULL DEFAULT 0
            );
            CREATE INDEX IF NOT EXISTS idx_chat_msg_ts ON chat_messages(timestamp DESC);

            CREATE TABLE IF NOT EXISTS user_shield_overrides (
                user_id TEXT PRIMARY KEY,
                display_name TEXT NOT NULL,
                flags_json TEXT NOT NULL DEFAULT '{}',
                updated_at INTEGER NOT NULL
            );

            CREATE TABLE IF NOT EXISTS resource_loads (
                id TEXT PRIMARY KEY,
                timestamp INTEGER NOT NULL,
                kind TEXT NOT NULL,
                url TEXT NOT NULL,
                detail TEXT,
                world_name TEXT
            );
            CREATE INDEX IF NOT EXISTS idx_res_load_ts ON resource_loads(timestamp DESC);

            CREATE TABLE IF NOT EXISTS online_presence_logs (
                id TEXT PRIMARY KEY,
                user_id TEXT NOT NULL,
                display_name TEXT NOT NULL,
                state TEXT NOT NULL,
                world_id TEXT,
                world_name TEXT,
                location TEXT,
                hour_of_day INTEGER NOT NULL,
                day_of_week INTEGER NOT NULL,
                timestamp INTEGER NOT NULL
            );
            CREATE INDEX IF NOT EXISTS idx_presence_user_ts ON online_presence_logs(user_id, timestamp DESC);
            CREATE INDEX IF NOT EXISTS idx_presence_ts ON online_presence_logs(timestamp DESC);

            CREATE TABLE IF NOT EXISTS ai_intel_reports (
                id TEXT PRIMARY KEY,
                report_type TEXT NOT NULL,
                target_key TEXT NOT NULL,
                target_label TEXT NOT NULL,
                provider TEXT NOT NULL,
                model TEXT NOT NULL,
                verdict TEXT NOT NULL,
                summary TEXT NOT NULL,
                findings_json TEXT NOT NULL DEFAULT '[]',
                matched_variants_json TEXT NOT NULL DEFAULT '[]',
                sources_json TEXT NOT NULL DEFAULT '[]',
                timestamp INTEGER NOT NULL,
                UNIQUE(report_type, target_key)
            );
            CREATE INDEX IF NOT EXISTS idx_ai_reports_ts ON ai_intel_reports(timestamp DESC);

            CREATE TABLE IF NOT EXISTS field_mod_reports (
                id TEXT PRIMARY KEY,
                timestamp INTEGER NOT NULL,
                day_key TEXT NOT NULL,
                instance_location TEXT,
                world_name TEXT,
                target_display_name TEXT NOT NULL,
                target_user_id TEXT,
                profile_url TEXT NOT NULL DEFAULT '',
                codes_json TEXT NOT NULL DEFAULT '[]',
                video_clip_link TEXT NOT NULL DEFAULT '',
                comments TEXT NOT NULL DEFAULT '',
                tags_json TEXT NOT NULL DEFAULT '[]'
            );
            CREATE INDEX IF NOT EXISTS idx_field_mod_ts ON field_mod_reports(timestamp DESC);
            CREATE INDEX IF NOT EXISTS idx_field_mod_day ON field_mod_reports(day_key DESC);

            CREATE TABLE IF NOT EXISTS speaker_trace_incidents (
                id TEXT PRIMARY KEY,
                timestamp INTEGER NOT NULL,
                matched_keywords_json TEXT NOT NULL DEFAULT '[]',
                snippet TEXT NOT NULL DEFAULT '',
                screenshot_path TEXT,
                identified_names_json TEXT NOT NULL DEFAULT '[]',
                talking_cue_names_json TEXT NOT NULL DEFAULT '[]',
                ai_summary TEXT NOT NULL DEFAULT '',
                provider TEXT NOT NULL DEFAULT '',
                error TEXT,
                world_name TEXT,
                location TEXT
            );
            CREATE INDEX IF NOT EXISTS idx_speaker_trace_ts ON speaker_trace_incidents(timestamp DESC);
            ",
        )?;

        // Backwards-compatible column migrations for pre-existing sentinel-rs.sqlite3 databases
        for (col, def) in [
            ("alert_on_online", "INTEGER NOT NULL DEFAULT 1"),
            ("alert_on_offline", "INTEGER NOT NULL DEFAULT 0"),
            ("sound_enabled", "INTEGER NOT NULL DEFAULT 1"),
            ("tts_enabled", "INTEGER NOT NULL DEFAULT 1"),
            ("silent", "INTEGER NOT NULL DEFAULT 0"),
            ("auto_shield_json", "TEXT NOT NULL DEFAULT '{}'"),
            ("last_known_state", "TEXT NOT NULL DEFAULT 'unknown'"),
            ("last_known_location", "TEXT"),
            ("last_status_change", "INTEGER"),
        ] {
            self.ensure_column("watchlist", col, def);
        }
        for (col, def) in [
            ("priority", "INTEGER NOT NULL DEFAULT 3"),
            ("priority_score", "INTEGER NOT NULL DEFAULT 50"),
            ("location", "TEXT"),
            ("tags_json", "TEXT NOT NULL DEFAULT '[]'"),
            ("evidence_json", "TEXT NOT NULL DEFAULT '[]'"),
        ] {
            self.ensure_column("alerts", col, def);
        }
        self.ensure_column("custom_tags", "alert_on_join", "INTEGER NOT NULL DEFAULT 0");
        self.ensure_column("encounters", "trust_rank", "TEXT");
        self.ensure_column("encounters", "account_created_at", "TEXT");
        self.ensure_column("instance_participants", "trust_rank", "TEXT");
        self.ensure_column("avatar_history", "audio_sources", "INTEGER");
        self.ensure_column("avatar_history", "perf_rank", "TEXT");
        self.ensure_column("local_favorites", "thumbnail_url", "TEXT");
        for (col, def) in [
            ("trust_rank", "TEXT"),
            ("account_created_at", "TEXT"),
            ("last_platform", "TEXT"),
            ("age_verified", "INTEGER NOT NULL DEFAULT 0"),
            ("is_vrc_plus", "INTEGER NOT NULL DEFAULT 0"),
            ("thumbnail_url", "TEXT"),
        ] {
            self.ensure_column("player_profile_snapshots", col, def);
        }
        for (col, def) in [
            ("osc_reply_enabled", "INTEGER NOT NULL DEFAULT 0"),
            ("osc_reply_template", "TEXT NOT NULL DEFAULT ''"),
            ("min_strikes", "INTEGER NOT NULL DEFAULT 1"),
            ("cooldown_secs", "INTEGER NOT NULL DEFAULT 20"),
            ("sfx_hotkey_override", "TEXT NOT NULL DEFAULT ''"),
        ] {
            self.ensure_column("automod_rules", col, def);
        }
        let _ = self.conn.execute_batch(
            "CREATE INDEX IF NOT EXISTS idx_avatar_hist_author ON avatar_history(lower(author_name));
             CREATE INDEX IF NOT EXISTS idx_avatar_hist_name ON avatar_history(lower(avatar_name));",
        );

        self.seed_default_custom_tags();
        self.seed_default_automod_rules();
        Ok(())
    }

    fn seed_default_custom_tags(&self) {
        let count: i64 = self
            .conn
            .query_row("SELECT COUNT(*) FROM custom_tags", [], |r| r.get(0))
            .unwrap_or(0);
        if count > 0 {
            return;
        }
        let now = now_ms();
        let defaults = [
            ("Crasher", "#f43f5e", "User-flagged avatar/shader/audio crasher", 1, true),
            ("Client User", "#e11d48", "User-flagged modified client user", 1, true),
            ("Predator / CS Risk", "#be123c", "Child safety, grooming, or CSAM risk flag for urgent review", 1, true),
            ("Groomer Suspect", "#e11d48", "Suspected grooming or minor solicitation", 1, true),
            ("Hate Speech", "#f43f5e", "Repeated slurs, discrimination, or harassment", 1, true),
            ("Ban Evader", "#f97316", "Evades bans via alts or name spoofing", 1, true),
            ("Stalker / Sniper", "#fb923c", "Follows users or lobbies across instances", 2, true),
            ("Alt Account", "#f59e0b", "Confirmed or suspected alt account", 2, false),
            ("Harasser", "#f97316", "Repeat harassment or vote-kick abuser", 2, true),
            ("Ripper", "#a855f7", "Avatar or world asset ripper", 2, false),
            ("Watch", "#38bdf8", "General monitoring target", 3, true),
            ("Friend Circle", "#06b6d4", "Known friend group / social circle", 4, false),
            ("Trusted / VIP / Safe Circle", "#10b981", "Friend or VIP in your safe circle", 4, false),
            ("Trusted Mod", "#10b981", "Verified community moderator / trusted safety contact", 5, false),
            ("Staff", "#22d3ee", "Trusted group staff/moderator", 5, false),
        ];
        for (name, color, desc, prio, alert_join) in defaults {
            let id = format!(
                "tag-{}",
                name.to_ascii_lowercase()
                    .chars()
                    .map(|c| if c.is_ascii_alphanumeric() { c } else { '-' })
                    .collect::<String>()
            );
            let _ = self.conn.execute(
                "INSERT OR IGNORE INTO custom_tags (id, name, color, description, default_priority, alert_on_join, created_at) VALUES (?, ?, ?, ?, ?, ?, ?)",
                params![id, name, color, desc, prio, if alert_join { 1 } else { 0 }, now],
            );
        }
    }

    fn seed_default_automod_rules(&self) {
        let count: i64 = self
            .conn
            .query_row("SELECT COUNT(*) FROM automod_rules", [], |r| r.get(0))
            .unwrap_or(0);
        if count > 0 {
            return;
        }
        let now = now_ms();
        let rules = [
            ("rule-def-new", "Flag Brand-New Accounts (< 3 days)", "MIN_ACCOUNT_AGE", "3", "NOTIFY_ONLY"),
            ("rule-def-bio", "Flag Crasher / Client Bio Keywords", "KEYWORD_BLOCK", "crasher, ripper, nuker, doxx", "NOTIFY_ONLY"),
            ("rule-def-nuisance", "Flag Nuisance Trust Ranks", "MIN_TRUST_RANK", "Nuisance, Probable Nuisance", "NOTIFY_ONLY"),
            ("rule-def-botraid", "Bot / Raid Account Triage (Score >= 75)", "BOT_RAID_SCORE", "75", "NOTIFY_ONLY"),
        ];
        for (id, name, rtype, param, act) in rules {
            let _ = self.conn.execute(
                "INSERT OR IGNORE INTO automod_rules (id, name, enabled, rule_type, param, action, created_at) VALUES (?, ?, 1, ?, ?, ?, ?)",
                params![id, name, rtype, param, act, now],
            );
        }
    }

    pub fn begin_batch(&self) -> rusqlite::Result<()> {
        self.conn.execute_batch("BEGIN IMMEDIATE;")
    }

    pub fn commit_batch(&self) -> rusqlite::Result<()> {
        self.conn.execute_batch("COMMIT;")
    }

    pub fn rollback_batch(&self) {
        let _ = self.conn.execute_batch("ROLLBACK;");
    }

    // ---------- SECRETS & SETTINGS ----------

    pub fn get_secret(&self, key: &str) -> Option<String> {
        self.conn
            .query_row("SELECT value FROM kv_secrets WHERE key = ?", params![key], |r| r.get(0))
            .optional()
            .unwrap_or(None)
    }

    pub fn set_secret(&self, key: &str, value: Option<&str>) {
        if let Some(v) = value {
            let _ = self.conn.execute(
                "INSERT OR REPLACE INTO kv_secrets (key, value) VALUES (?, ?)",
                params![key, v],
            );
        } else {
            let _ = self.conn.execute("DELETE FROM kv_secrets WHERE key = ?", params![key]);
        }
    }

    pub fn get_settings(&mut self) -> AppSettings {
        if let Some(cached) = &self.settings_cache {
            return cached.clone();
        }
        let raw: Option<String> = self
            .conn
            .query_row("SELECT value_json FROM settings WHERE key = 'app_settings'", [], |row| row.get(0))
            .optional()
            .unwrap_or(None);
        let parsed = raw
            .and_then(|s| serde_json::from_str::<AppSettings>(&s).ok())
            .unwrap_or_default();
        self.settings_cache = Some(parsed.clone());
        parsed
    }

    pub fn save_settings(&mut self, settings: &AppSettings) -> rusqlite::Result<()> {
        let json = serde_json::to_string(settings).unwrap_or_else(|_| "{}".to_string());
        self.conn.execute(
            "INSERT OR REPLACE INTO settings (key, value_json) VALUES ('app_settings', ?)",
            params![json],
        )?;
        self.settings_cache = Some(settings.clone());
        Ok(())
    }

    pub fn get_meta_flag(&self, key: &str) -> Option<String> {
        self.conn
            .query_row("SELECT value_json FROM settings WHERE key = ?", params![key], |row| row.get(0))
            .optional()
            .unwrap_or(None)
    }

    pub fn set_meta_flag(&self, key: &str, value: &str) -> rusqlite::Result<()> {
        self.conn.execute(
            "INSERT OR REPLACE INTO settings (key, value_json) VALUES (?, ?)",
            params![key, value],
        )?;
        Ok(())
    }

    // ---------- CUSTOM TAGS & ENTITY TAGS ----------

    pub fn list_custom_tags(&mut self) -> Vec<CustomTag> {
        if let Some(c) = &self.custom_tags_cache {
            return c.clone();
        }
        let mut stmt = match self.conn.prepare(
            "SELECT id, name, color, description, default_priority, alert_on_join, created_at FROM custom_tags ORDER BY default_priority ASC, name ASC",
        ) {
            Ok(s) => s,
            Err(_) => return Vec::new(),
        };
        let list: Vec<CustomTag> = stmt
            .query_map([], |r| {
                let p: i64 = r.get(4)?;
                let aj: i64 = r.get(5).unwrap_or(0);
                Ok(CustomTag {
                    id: r.get(0)?,
                    name: r.get(1)?,
                    color: r.get(2)?,
                    description: r.get(3)?,
                    default_priority: p.clamp(1, 5) as u8,
                    alert_on_join: aj != 0,
                    created_at: r.get(6)?,
                })
            })
            .map(|rows| rows.filter_map(|r| r.ok()).collect())
            .unwrap_or_default();
        self.custom_tags_cache = Some(list.clone());
        list
    }

    pub fn upsert_custom_tag(&mut self, mut tag: CustomTag) -> rusqlite::Result<CustomTag> {
        let now = now_ms();
        if tag.id.trim().is_empty() {
            tag.id = Uuid::new_v4().to_string();
        }
        if tag.created_at == 0 {
            tag.created_at = now;
        }
        tag.default_priority = tag.default_priority.clamp(1, 5);
        self.conn.execute(
            "INSERT INTO custom_tags (id, name, color, description, default_priority, alert_on_join, created_at)
             VALUES (?, ?, ?, ?, ?, ?, ?)
             ON CONFLICT(name) DO UPDATE SET
               color = excluded.color,
               description = excluded.description,
               default_priority = excluded.default_priority,
               alert_on_join = excluded.alert_on_join",
            params![
                tag.id,
                tag.name.trim(),
                tag.color.trim(),
                tag.description.trim(),
                tag.default_priority as i64,
                if tag.alert_on_join { 1 } else { 0 },
                tag.created_at
            ],
        )?;
        self.custom_tags_cache = None;
        Ok(tag)
    }

    pub fn delete_custom_tag(&mut self, id: &str) {
        let _ = self.conn.execute("DELETE FROM custom_tags WHERE id = ?", params![id]);
        self.custom_tags_cache = None;
    }

    pub fn add_entity_tag(
        &self,
        entity_type: NoteEntityType,
        entity_id: &str,
        entity_name: &str,
        tag_name: &str,
        color: &str,
    ) -> rusqlite::Result<()> {
        let eid = if entity_id.trim().is_empty() { norm_key(entity_name) } else { entity_id.trim().to_string() };
        let ename = if entity_name.trim().is_empty() { eid.clone() } else { entity_name.trim().to_string() };
        let id = Uuid::new_v4().to_string();
        self.conn.execute(
            "INSERT INTO entity_tags (id, entity_type, entity_id, entity_name, tag_name, color, created_at)
             VALUES (?, ?, ?, ?, ?, ?, ?)
             ON CONFLICT(entity_type, entity_id, tag_name) DO UPDATE SET entity_name = excluded.entity_name, color = excluded.color",
            params![id, entity_type.as_str(), eid, ename, tag_name.trim(), color, now_ms()],
        )?;
        Ok(())
    }

    pub fn remove_entity_tag(&self, entity_type: NoteEntityType, entity_id: &str, tag_name: &str) {
        let _ = self.conn.execute(
            "DELETE FROM entity_tags WHERE entity_type = ? AND lower(entity_id) = lower(?) AND lower(tag_name) = lower(?)",
            params![entity_type.as_str(), entity_id, tag_name],
        );
    }

    pub fn list_entity_tags(&self, entity_type: Option<NoteEntityType>, entity_id: Option<&str>, entity_name: Option<&str>) -> Vec<EntityTagRecord> {
        let mut stmt = match self.conn.prepare(
            "SELECT id, entity_type, entity_id, entity_name, tag_name, color, created_at FROM entity_tags ORDER BY created_at DESC LIMIT 1000",
        ) {
            Ok(s) => s,
            Err(_) => return Vec::new(),
        };
        let all: Vec<EntityTagRecord> = stmt
            .query_map([], |r| {
                Ok(EntityTagRecord {
                    id: r.get(0)?,
                    entity_type: NoteEntityType::from_str(&r.get::<_, String>(1)?),
                    entity_id: r.get(2)?,
                    entity_name: r.get(3)?,
                    tag_name: r.get(4)?,
                    color: r.get(5)?,
                    created_at: r.get(6)?,
                })
            })
            .map(|rows| rows.filter_map(|r| r.ok()).collect())
            .unwrap_or_default();

        all.into_iter()
            .filter(|t| {
                if let Some(et) = entity_type {
                    if t.entity_type != et {
                        return false;
                    }
                }
                if entity_id.is_none() && entity_name.is_none() {
                    return true;
                }
                let id_match = entity_id
                    .filter(|s| !s.trim().is_empty())
                    .map(|eid| t.entity_id.eq_ignore_ascii_case(eid.trim()))
                    .unwrap_or(false);
                let name_match = entity_name
                    .filter(|s| !s.trim().is_empty())
                    .map(|en| t.entity_name.eq_ignore_ascii_case(en.trim()) || t.entity_id.eq_ignore_ascii_case(en.trim()))
                    .unwrap_or(false);
                id_match || name_match
            })
            .collect()
    }

    // ---------- PERSISTENT NOTES (UNIFIED + FAST CACHE) ----------

    pub fn note_index(&mut self) -> &NoteIndex {
        if self.note_index_cache.is_none() {
            let notes = self.list_all_notes_raw(3000).unwrap_or_default();
            self.note_index_cache = Some(NoteIndex::build(notes));
        }
        self.note_index_cache.as_ref().unwrap()
    }

    fn list_all_notes_raw(&self, limit: usize) -> rusqlite::Result<Vec<PersistentNote>> {
        let mut stmt = self.conn.prepare(
            "SELECT id, entity_type, entity_id, entity_name, category_tag, severity, content, pinned, show_on_join, created_at, updated_at
             FROM persistent_notes
             ORDER BY pinned DESC, updated_at DESC
             LIMIT ?",
        )?;
        let rows = stmt.query_map(params![limit as i64], |r| {
            Ok(PersistentNote {
                id: r.get(0)?,
                entity_type: NoteEntityType::from_str(&r.get::<_, String>(1)?),
                entity_id: r.get(2)?,
                entity_name: r.get(3)?,
                category_tag: r.get(4)?,
                severity: Severity::from_str(&r.get::<_, String>(5)?),
                content: r.get(6)?,
                pinned: r.get::<_, i64>(7)? != 0,
                show_on_join: r.get::<_, i64>(8)? != 0,
                created_at: r.get(9)?,
                updated_at: r.get(10)?,
            })
        })?;
        Ok(rows.filter_map(|r| r.ok()).collect())
    }

    pub fn list_notes(&self, query: &str, entity_filter: Option<NoteEntityType>, limit: usize) -> Vec<PersistentNote> {
        let all = self.list_all_notes_raw(limit.max(500)).unwrap_or_default();
        let q = query.trim().to_ascii_lowercase();
        all.into_iter()
            .filter(|n| {
                if let Some(ft) = entity_filter {
                    if n.entity_type != ft {
                        return false;
                    }
                }
                if q.is_empty() {
                    return true;
                }
                n.entity_name.to_ascii_lowercase().contains(&q)
                    || n.entity_id.to_ascii_lowercase().contains(&q)
                    || n.category_tag.to_ascii_lowercase().contains(&q)
                    || n.content.to_ascii_lowercase().contains(&q)
            })
            .take(limit)
            .collect()
    }

    pub fn notes_for_user(
        &mut self,
        user_id: Option<&str>,
        user_key: Option<&str>,
        display_name: Option<&str>,
    ) -> Vec<PersistentNote> {
        self.note_index().for_user(user_id, user_key, display_name)
    }

    pub fn notes_for_entity(
        &mut self,
        entity_type: NoteEntityType,
        entity_id: Option<&str>,
        entity_name: Option<&str>,
    ) -> Vec<PersistentNote> {
        self.note_index().for_entity(entity_type, entity_id, entity_name)
    }

    pub fn upsert_note(
        &mut self,
        id: Option<&str>,
        entity_type: NoteEntityType,
        entity_id: &str,
        entity_name: &str,
        category_tag: &str,
        severity: Severity,
        content: &str,
        pinned: bool,
        show_on_join: bool,
    ) -> rusqlite::Result<PersistentNote> {
        let now = now_ms();
        let clean_content = content.trim().to_string();
        let clean_name = if entity_name.trim().is_empty() {
            entity_id.trim().to_string()
        } else {
            entity_name.trim().to_string()
        };
        let clean_id = if entity_id.trim().is_empty() {
            norm_key(&clean_name)
        } else {
            entity_id.trim().to_string()
        };
        let note_id = id
            .filter(|s| !s.trim().is_empty())
            .map(|s| s.to_string())
            .unwrap_or_else(|| Uuid::new_v4().to_string());

        let existing_created: Option<i64> = self
            .conn
            .query_row("SELECT created_at FROM persistent_notes WHERE id = ?", params![&note_id], |r| r.get(0))
            .optional()?;
        let created_at = existing_created.unwrap_or(now);
        let tag_clean = if category_tag.trim().is_empty() { "General" } else { category_tag.trim() };

        self.conn.execute(
            "INSERT OR REPLACE INTO persistent_notes
             (id, entity_type, entity_id, entity_name, category_tag, severity, content, pinned, show_on_join, created_at, updated_at)
             VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?)",
            params![
                note_id,
                entity_type.as_str(),
                clean_id,
                clean_name,
                tag_clean,
                severity.as_str(),
                clean_content,
                if pinned { 1 } else { 0 },
                if show_on_join { 1 } else { 0 },
                created_at,
                now
            ],
        )?;

        self.note_index_cache = None;

        Ok(PersistentNote {
            id: note_id,
            entity_type,
            entity_id: clean_id,
            entity_name: clean_name,
            category_tag: tag_clean.to_string(),
            severity,
            content: clean_content,
            pinned,
            show_on_join,
            created_at,
            updated_at: now,
        })
    }

    pub fn delete_note(&mut self, id: &str) -> rusqlite::Result<bool> {
        let changed = self
            .conn
            .execute("DELETE FROM persistent_notes WHERE id = ?", params![id])?;
        if changed > 0 {
            self.note_index_cache = None;
        }
        Ok(changed > 0)
    }

    pub fn set_encounter_note(
        &mut self,
        user_key: &str,
        user_id: Option<&str>,
        display_name: &str,
        note: &str,
    ) -> rusqlite::Result<()> {
        let trimmed = note.trim();
        self.conn.execute(
            "UPDATE encounters SET notes = ? WHERE user_key = ? OR (user_id IS NOT NULL AND user_id = ?)",
            params![trimmed, user_key, user_id.unwrap_or("")],
        )?;

        let primary_target = user_id.filter(|s| !s.trim().is_empty()).unwrap_or(user_key);
        let sync_note_id = format!("enc-primary-{}", norm_key(primary_target));
        if trimmed.is_empty() {
            self.delete_note(&sync_note_id)?;
        } else {
            self.upsert_note(
                Some(&sync_note_id),
                NoteEntityType::User,
                primary_target,
                display_name,
                "Profile Note",
                Severity::Info,
                trimmed,
                true,
                true,
            )?;
        }
        Ok(())
    }

    // ---------- WATCHLIST & SUBSCRIPTIONS ----------

    pub fn list_watchlist(&self) -> Vec<WatchlistEntry> {
        let mut stmt = match self.conn.prepare(
            "SELECT id, entity_type, target_value, display_name, severity, priority, tags_json, notes,
                    alert_on_join, alert_on_online, alert_on_offline, sound_enabled, tts_enabled, silent,
                    last_known_state, last_known_location, last_status_change, created_at, updated_at, auto_shield_json
             FROM watchlist
             ORDER BY priority ASC, updated_at DESC",
        ) {
            Ok(s) => s,
            Err(_) => return Vec::new(),
        };
        let rows = match stmt.query_map([], |r| {
            let tags_str: String = r.get(6)?;
            let tags: Vec<String> = serde_json::from_str(&tags_str).unwrap_or_default();
            let auto_shield_str: String = r.get::<_, Option<String>>(19)?.unwrap_or_default();
            let auto_shield: AutoShieldFlags =
                serde_json::from_str(&auto_shield_str).unwrap_or_default();
            let prio: i64 = r.get(5)?;
            Ok(WatchlistEntry {
                id: r.get(0)?,
                entity_type: r.get(1)?,
                target_value: r.get(2)?,
                display_name: r.get(3)?,
                severity: Severity::from_str(&r.get::<_, String>(4)?),
                priority: prio.clamp(1, 5) as u8,
                tags,
                notes: r.get(7)?,
                alert_on_join: r.get::<_, i64>(8)? != 0,
                alert_on_online: r.get::<_, i64>(9)? != 0,
                alert_on_offline: r.get::<_, i64>(10)? != 0,
                sound_enabled: r.get::<_, i64>(11)? != 0,
                tts_enabled: r.get::<_, i64>(12)? != 0,
                silent: r.get::<_, i64>(13)? != 0,
                auto_shield,
                last_known_state: r.get(14)?,
                last_known_location: r.get(15)?,
                last_status_change: r.get(16)?,
                created_at: r.get(17)?,
                updated_at: r.get(18)?,
            })
        }) {
            Ok(r) => r,
            Err(_) => return Vec::new(),
        };
        rows.filter_map(|r| r.ok()).collect()
    }

    pub fn upsert_watchlist(&mut self, mut entry: WatchlistEntry) -> rusqlite::Result<WatchlistEntry> {
        let now = now_ms();
        if entry.id.trim().is_empty() {
            entry.id = Uuid::new_v4().to_string();
        }
        if entry.created_at == 0 {
            entry.created_at = now;
        }
        entry.updated_at = now;
        entry.priority = entry.priority.clamp(1, 5);
        if entry.display_name.trim().is_empty() {
            entry.display_name = entry.target_value.trim().to_string();
        }
        let tags_json = serde_json::to_string(&entry.tags).unwrap_or_else(|_| "[]".to_string());
        let shield_json =
            serde_json::to_string(&entry.auto_shield).unwrap_or_else(|_| "{}".to_string());
        self.conn.execute(
            "INSERT OR REPLACE INTO watchlist
             (id, entity_type, target_value, display_name, severity, priority, tags_json, notes,
              alert_on_join, alert_on_online, alert_on_offline, sound_enabled, tts_enabled, silent,
              last_known_state, last_known_location, last_status_change, created_at, updated_at, auto_shield_json)
             VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?)",
            params![
                entry.id,
                entry.entity_type,
                entry.target_value.trim(),
                entry.display_name.trim(),
                entry.severity.as_str(),
                entry.priority as i64,
                tags_json,
                entry.notes.trim(),
                if entry.alert_on_join { 1 } else { 0 },
                if entry.alert_on_online { 1 } else { 0 },
                if entry.alert_on_offline { 1 } else { 0 },
                if entry.sound_enabled { 1 } else { 0 },
                if entry.tts_enabled { 1 } else { 0 },
                if entry.silent { 1 } else { 0 },
                entry.last_known_state,
                entry.last_known_location,
                entry.last_status_change,
                entry.created_at,
                entry.updated_at,
                shield_json
            ],
        )?;
        self.watchlist_cache = None;
        Ok(entry)
    }

    pub fn list_shield_overrides(&self) -> Vec<UserShieldOverride> {
        let mut stmt = match self.conn.prepare(
            "SELECT user_id, display_name, flags_json, updated_at FROM user_shield_overrides ORDER BY updated_at DESC",
        ) {
            Ok(s) => s,
            Err(_) => return Vec::new(),
        };
        stmt.query_map([], |r| {
            let fstr: String = r.get(2)?;
            Ok(UserShieldOverride {
                user_id: r.get(0)?,
                display_name: r.get(1)?,
                flags: serde_json::from_str(&fstr).unwrap_or_default(),
                updated_at: r.get(3)?,
            })
        })
        .map(|rows| rows.filter_map(|r| r.ok()).collect())
        .unwrap_or_default()
    }

    pub fn upsert_shield_override(&self, user_id: &str, display_name: &str, flags: &AutoShieldFlags) {
        let fjson = serde_json::to_string(flags).unwrap_or_else(|_| "{}".to_string());
        if !flags.any_enabled() {
            let _ = self.conn.execute("DELETE FROM user_shield_overrides WHERE user_id = ?", params![user_id]);
            return;
        }
        let _ = self.conn.execute(
            "INSERT OR REPLACE INTO user_shield_overrides (user_id, display_name, flags_json, updated_at) VALUES (?, ?, ?, ?)",
            params![user_id, display_name, fjson, now_ms()],
        );
    }

    pub fn record_resource_load(&self, ev: &ResourceLoadEvent) {
        let _ = self.conn.execute(
            "INSERT OR IGNORE INTO resource_loads (id, timestamp, kind, url, detail, world_name) VALUES (?, ?, ?, ?, ?, ?)",
            params![ev.id, ev.timestamp, ev.kind, ev.url, ev.detail, ev.world_name],
        );
    }

    pub fn list_resource_loads(&self, limit: usize) -> Vec<ResourceLoadEvent> {
        let mut stmt = match self.conn.prepare(
            "SELECT id, timestamp, kind, url, detail, world_name FROM resource_loads ORDER BY timestamp DESC LIMIT ?",
        ) {
            Ok(s) => s,
            Err(_) => return Vec::new(),
        };
        stmt.query_map(params![limit as i64], |r| {
            Ok(ResourceLoadEvent {
                id: r.get(0)?,
                timestamp: r.get(1)?,
                kind: r.get(2)?,
                url: r.get(3)?,
                detail: r.get(4)?,
                world_name: r.get(5)?,
            })
        })
        .map(|rows| rows.filter_map(|r| r.ok()).collect())
        .unwrap_or_default()
    }

    pub fn update_watchlist_presence(&mut self, id: &str, state: &str, location: Option<&str>) {
        let _ = self.conn.execute(
            "UPDATE watchlist SET last_known_state = ?, last_known_location = ?, last_status_change = ? WHERE id = ?",
            params![state, location, now_ms(), id],
        );
        self.watchlist_cache = None;
    }

    pub fn delete_watchlist(&mut self, id: &str) -> rusqlite::Result<()> {
        self.conn.execute("DELETE FROM watchlist WHERE id = ?", params![id])?;
        self.watchlist_cache = None;
        Ok(())
    }

    pub fn match_watchlist(&mut self, user_id: Option<&str>, display_name: &str) -> Vec<WatchlistEntry> {
        if self.watchlist_cache.is_none() {
            self.watchlist_cache = Some(self.list_watchlist());
        }
        let uid_lower = user_id.map(norm_key).unwrap_or_default();
        let name_lower = norm_key(display_name);
        self.watchlist_cache
            .as_ref()
            .unwrap()
            .iter()
            .filter(|w| {
                let target = norm_key(&w.target_value);
                if target.is_empty() {
                    return false;
                }
                match w.entity_type.as_str() {
                    "user" => {
                        (!uid_lower.is_empty() && uid_lower == target)
                            || (!name_lower.is_empty() && name_lower == target)
                            || (!name_lower.is_empty() && norm_key(&w.display_name) == name_lower)
                    }
                    "avatar" => {
                        (!uid_lower.is_empty() && uid_lower == target)
                            || (!name_lower.is_empty() && name_lower.contains(&target))
                    }
                    "keyword" => regex::RegexBuilder::new(&w.target_value)
                        .case_insensitive(true)
                        .build()
                        .map(|re| re.is_match(display_name))
                        .unwrap_or_else(|_| name_lower.contains(&target)),
                    _ => false,
                }
            })
            .cloned()
            .collect()
    }

    pub fn list_watchlist_subscriptions(&self) -> Vec<WatchlistSubscription> {
        let mut stmt = match self.conn.prepare(
            "SELECT id, name, source_url, mode, enabled, last_synced_at, last_count, last_error FROM watchlist_subscriptions ORDER BY name ASC",
        ) {
            Ok(s) => s,
            Err(_) => return Vec::new(),
        };
        stmt.query_map([], |r| {
            Ok(WatchlistSubscription {
                id: r.get(0)?,
                name: r.get(1)?,
                source_url: r.get(2)?,
                mode: r.get(3)?,
                enabled: r.get::<_, i64>(4)? != 0,
                last_synced_at: r.get(5)?,
                last_count: r.get(6)?,
                last_error: r.get(7)?,
            })
        })
        .map(|rows| rows.filter_map(|r| r.ok()).collect())
        .unwrap_or_default()
    }

    pub fn upsert_watchlist_subscription(&self, mut sub: WatchlistSubscription) -> rusqlite::Result<()> {
        if sub.id.trim().is_empty() {
            sub.id = Uuid::new_v4().to_string();
        }
        self.conn.execute(
            "INSERT INTO watchlist_subscriptions (id, name, source_url, mode, enabled, last_synced_at, last_count, last_error)
             VALUES (?, ?, ?, ?, ?, ?, ?, ?)
             ON CONFLICT(source_url) DO UPDATE SET name = excluded.name, mode = excluded.mode, enabled = excluded.enabled,
               last_synced_at = excluded.last_synced_at, last_count = excluded.last_count, last_error = excluded.last_error",
            params![
                sub.id,
                sub.name,
                sub.source_url,
                sub.mode,
                if sub.enabled { 1 } else { 0 },
                sub.last_synced_at,
                sub.last_count,
                sub.last_error
            ],
        )?;
        Ok(())
    }

    pub fn delete_watchlist_subscription(&self, id: &str) {
        let _ = self.conn.execute("DELETE FROM watchlist_subscriptions WHERE id = ?", params![id]);
    }

    // ---------- ENCOUNTERS, RELATIONSHIPS & PLAYER INTEL ----------

    pub fn record_encounter(
        &self,
        user_key: &str,
        user_id: Option<&str>,
        display_name: &str,
        seen_at: i64,
        increment_count: bool,
        world_id: Option<&str>,
        world_name: Option<&str>,
        avatar_name: Option<&str>,
    ) -> rusqlite::Result<EncounterRecord> {
        let existing: Option<(i64, i64)> = self
            .conn
            .query_row(
                "SELECT first_seen, encounter_count FROM encounters WHERE user_key = ?",
                params![user_key],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .optional()?;

        match existing {
            None => {
                self.conn.execute(
                    "INSERT INTO encounters (user_key, user_id, display_name, first_seen, last_seen, encounter_count, total_seconds, last_world_id, last_world_name, last_avatar_name, notes)
                     VALUES (?, ?, ?, ?, ?, 1, 0, ?, ?, ?, '')",
                    params![user_key, user_id, display_name, seen_at, seen_at, world_id, world_name, avatar_name],
                )?;
            }
            Some((_first_seen, count)) => {
                let next_count = count + if increment_count { 1 } else { 0 };
                self.conn.execute(
                    "UPDATE encounters SET
                        user_id = COALESCE(?, user_id),
                        display_name = ?,
                        last_seen = MAX(last_seen, ?),
                        encounter_count = ?,
                        last_world_id = COALESCE(?, last_world_id),
                        last_world_name = COALESCE(?, last_world_name),
                        last_avatar_name = COALESCE(?, last_avatar_name)
                     WHERE user_key = ?",
                    params![user_id, display_name, seen_at, next_count, world_id, world_name, avatar_name, user_key],
                )?;
            }
        }
        self.get_encounter(user_key).map(|o| o.unwrap())
    }

    pub fn update_encounter_meta(&self, user_key: &str, trust_rank: Option<&str>, created_at: Option<&str>) {
        let _ = self.conn.execute(
            "UPDATE encounters SET trust_rank = COALESCE(?, trust_rank), account_created_at = COALESCE(?, account_created_at) WHERE user_key = ?",
            params![trust_rank, created_at, user_key],
        );
    }

    pub fn update_encounter_avatar(&self, user_key: &str, avatar_name: &str) {
        let trimmed = avatar_name.trim();
        if trimmed.is_empty() || trimmed.eq_ignore_ascii_case("Unknown Avatar") {
            return;
        }
        let _ = self.conn.execute(
            "UPDATE encounters SET last_avatar_name = ? WHERE user_key = ?",
            params![trimmed, user_key],
        );
    }

    pub fn add_encounter_seconds(&self, user_key: &str, delta_secs: i64) -> rusqlite::Result<()> {
        if delta_secs <= 0 {
            return Ok(());
        }
        self.conn.execute(
            "UPDATE encounters SET total_seconds = total_seconds + ? WHERE user_key = ?",
            params![delta_secs, user_key],
        )?;
        Ok(())
    }

    pub fn get_encounter(&self, user_key: &str) -> rusqlite::Result<Option<EncounterRecord>> {
        self.conn
            .query_row(
                "SELECT user_key, user_id, display_name, first_seen, last_seen, encounter_count, total_seconds, last_world_id, last_world_name, last_avatar_name, notes, trust_rank, account_created_at
                 FROM encounters WHERE user_key = ?",
                params![user_key],
                |r| {
                    Ok(EncounterRecord {
                        user_key: r.get(0)?,
                        user_id: r.get(1)?,
                        display_name: r.get(2)?,
                        first_seen: r.get(3)?,
                        last_seen: r.get(4)?,
                        encounter_count: r.get(5)?,
                        total_seconds: r.get(6)?,
                        last_world_id: r.get(7)?,
                        last_world_name: r.get(8)?,
                        last_avatar_name: r.get(9)?,
                        notes: r.get(10)?,
                        trust_rank: r.get(11)?,
                        account_created_at: r.get(12)?,
                    })
                },
            )
            .optional()
    }

    pub fn search_encounters(&self, query: &str, limit: usize) -> Vec<EncounterRecord> {
        let q = query.trim().to_ascii_lowercase();
        let like = format!("%{}%", q);
        let sql = if q.is_empty() {
            "SELECT user_key, user_id, display_name, first_seen, last_seen, encounter_count, total_seconds, last_world_id, last_world_name, last_avatar_name, notes, trust_rank, account_created_at
             FROM encounters ORDER BY last_seen DESC LIMIT ?"
        } else {
            "SELECT user_key, user_id, display_name, first_seen, last_seen, encounter_count, total_seconds, last_world_id, last_world_name, last_avatar_name, notes, trust_rank, account_created_at
             FROM encounters
             WHERE lower(display_name) LIKE ? OR lower(COALESCE(user_id,'')) LIKE ? OR lower(COALESCE(last_world_name,'')) LIKE ? OR lower(notes) LIKE ?
             ORDER BY last_seen DESC LIMIT ?"
        };
        let mut stmt = match self.conn.prepare(sql) {
            Ok(s) => s,
            Err(_) => return Vec::new(),
        };
        let map_row = |r: &rusqlite::Row| -> rusqlite::Result<EncounterRecord> {
            Ok(EncounterRecord {
                user_key: r.get(0)?,
                user_id: r.get(1)?,
                display_name: r.get(2)?,
                first_seen: r.get(3)?,
                last_seen: r.get(4)?,
                encounter_count: r.get(5)?,
                total_seconds: r.get(6)?,
                last_world_id: r.get(7)?,
                last_world_name: r.get(8)?,
                last_avatar_name: r.get(9)?,
                notes: r.get(10)?,
                trust_rank: r.get(11)?,
                account_created_at: r.get(12)?,
            })
        };
        if q.is_empty() {
            stmt.query_map(params![limit as i64], map_row)
                .map(|rows| rows.filter_map(|r| r.ok()).collect())
                .unwrap_or_default()
        } else {
            stmt.query_map(params![&like, &like, &like, &like, limit as i64], map_row)
                .map(|rows| rows.filter_map(|r| r.ok()).collect())
                .unwrap_or_default()
        }
    }

    pub fn get_co_instance_links(
        &self,
        user_key: &str,
        user_id: Option<&str>,
        limit: usize,
    ) -> Vec<CoInstanceLink> {
        let uid = user_id.unwrap_or(user_key);
        let mut stmt = match self.conn.prepare(
            "SELECT
                p2.user_key AS other_key,
                MAX(p2.user_id) AS other_uid,
                MAX(p2.display_name) AS other_name,
                COUNT(DISTINCT p2.instance_history_id) AS shared_cnt,
                MAX(p2.joined_at) AS last_shared,
                MAX(p2.world_name) AS last_world
             FROM instance_participants p1
             JOIN instance_participants p2
               ON p1.instance_history_id = p2.instance_history_id
              AND p2.user_key != p1.user_key
             WHERE (p1.user_key = ? OR (p1.user_id IS NOT NULL AND p1.user_id = ?))
             GROUP BY p2.user_key
             ORDER BY shared_cnt DESC, last_shared DESC
             LIMIT ?",
        ) {
            Ok(s) => s,
            Err(_) => return Vec::new(),
        };
        stmt.query_map(params![user_key, uid, limit as i64], |r| {
            Ok(CoInstanceLink {
                other_key: r.get(0)?,
                other_user_id: r.get(1)?,
                other_display_name: r.get(2)?,
                shared_instances: r.get(3)?,
                last_shared_at: r.get(4)?,
                last_world_name: r.get(5)?,
            })
        })
        .map(|rows| rows.filter_map(|r| r.ok()).collect())
        .unwrap_or_default()
    }

    pub fn get_co_instance_counts_map(&self, target_uid: &str, candidate_uids: &[String]) -> HashMap<String, i64> {
        let mut map = HashMap::new();
        if target_uid.is_empty() || candidate_uids.is_empty() {
            return map;
        }
        let links = self.get_co_instance_links(target_uid, Some(target_uid), 250);
        let cand_set: HashSet<String> = candidate_uids.iter().map(|s| s.to_ascii_lowercase()).collect();
        for l in links {
            if let Some(uid) = l.other_user_id {
                let low = uid.to_ascii_lowercase();
                if cand_set.contains(&low) {
                    map.insert(low, l.shared_instances);
                }
            }
            let klow = l.other_key.to_ascii_lowercase();
            if cand_set.contains(&klow) {
                map.entry(klow).or_insert(l.shared_instances);
            }
        }
        map
    }

    /// Finds multi-person recurring co-instance clusters (2+ other people who all appeared in the
    /// exact same instances together with this user >= min_shared times).
    pub fn get_co_instance_clusters_for_user(
        &self,
        user_key: &str,
        user_id: Option<&str>,
        min_shared: i64,
        local_user_id: Option<&str>,
    ) -> Vec<CoInstanceCluster> {
        let uid = user_id.unwrap_or(user_key);
        let local_low = local_user_id.map(|s| s.to_ascii_lowercase());
        // Fetch (instance_history_id, world_name, joined_at, other_key, other_uid, other_name)
        let mut stmt = match self.conn.prepare(
            "SELECT
                p1.instance_history_id,
                COALESCE(p1.world_name, ''),
                p1.joined_at,
                p2.user_key,
                p2.user_id,
                p2.display_name
             FROM instance_participants p1
             JOIN instance_participants p2
               ON p1.instance_history_id = p2.instance_history_id
              AND p2.user_key != p1.user_key
             WHERE (p1.user_key = ? OR (p1.user_id IS NOT NULL AND p1.user_id = ?))
             ORDER BY p1.joined_at DESC
             LIMIT 1200",
        ) {
            Ok(s) => s,
            Err(_) => return Vec::new(),
        };

        // Map: other_id -> (display_name, set of instance_ids)
        let mut inst_meta: HashMap<String, (String, i64)> = HashMap::new();
        let mut other_instances: HashMap<String, (String, HashSet<String>)> = HashMap::new();

        let rows = stmt.query_map(params![user_key, uid], |r| {
            Ok((
                r.get::<_, String>(0)?,
                r.get::<_, String>(1)?,
                r.get::<_, i64>(2)?,
                r.get::<_, String>(3)?,
                r.get::<_, Option<String>>(4)?,
                r.get::<_, String>(5)?,
            ))
        });
        if let Ok(iter) = rows {
            for row in iter.flatten() {
                let (inst_id, wname, ts, okey, ouid, oname) = row;
                if let Some(ref luid) = local_low {
                    if ouid.as_deref().map(|u| u.to_ascii_lowercase()) == Some(luid.clone())
                        || okey.to_ascii_lowercase() == *luid
                    {
                        continue;
                    }
                }
                inst_meta
                    .entry(inst_id.clone())
                    .or_insert_with(|| (wname, ts));
                let canon = ouid.unwrap_or(okey);
                let entry = other_instances
                    .entry(canon)
                    .or_insert_with(|| (oname.clone(), HashSet::new()));
                entry.1.insert(inst_id);
            }
        }

        // Keep peers who co-appeared with this user >= min_shared times
        let mut recurring: Vec<(String, String, HashSet<String>)> = other_instances
            .into_iter()
            .filter(|(_, (_, set))| set.len() as i64 >= min_shared)
            .map(|(id, (name, set))| (id, name, set))
            .collect();

        if recurring.len() < 2 {
            return Vec::new();
        }
        recurring.sort_by(|a, b| b.2.len().cmp(&a.2.len()));
        recurring.truncate(24);

        // Greedy maximal multi-person cluster extraction:
        // Group peers who share >= min_shared EXACT SAME instances together with this user.
        let mut clusters: Vec<CoInstanceCluster> = Vec::new();
        let mut seen_sigs: HashSet<String> = HashSet::new();

        for i in 0..recurring.len() {
            let mut members = vec![(recurring[i].0.clone(), recurring[i].1.clone())];
            let mut common_insts = recurring[i].2.clone();
            for j in (i + 1)..recurring.len() {
                let inter: HashSet<String> = common_insts
                    .intersection(&recurring[j].2)
                    .cloned()
                    .collect();
                if inter.len() as i64 >= min_shared {
                    common_insts = inter;
                    members.push((recurring[j].0.clone(), recurring[j].1.clone()));
                }
            }
            if members.len() >= 2 {
                let mut sig_ids: Vec<String> = members.iter().map(|(id, _)| id.clone()).collect();
                sig_ids.sort();
                let sig = sig_ids.join("|");
                if seen_sigs.insert(sig) {
                    let mut worlds: Vec<String> = Vec::new();
                    let mut last_ts = 0i64;
                    for iid in &common_insts {
                        if let Some((w, ts)) = inst_meta.get(iid) {
                            if *ts > last_ts {
                                last_ts = *ts;
                            }
                            if !w.is_empty() && !worlds.contains(w) && worlds.len() < 4 {
                                worlds.push(w.clone());
                            }
                        }
                    }
                    clusters.push(CoInstanceCluster {
                        members,
                        shared_instances: common_insts.len() as i64,
                        last_shared_at: last_ts,
                        sample_worlds: worlds,
                    });
                }
            }
        }

        clusters.sort_by(|a, b| {
            b.shared_instances
                .cmp(&a.shared_instances)
                .then_with(|| b.members.len().cmp(&a.members.len()))
        });
        clusters.truncate(5);
        clusters
    }

    pub fn list_user_shared_instances(
        &self,
        user_key: &str,
        user_id: Option<&str>,
        limit: usize,
    ) -> Vec<SharedInstanceRecord> {
        let uid = user_id.unwrap_or(user_key);
        let mut stmt = match self.conn.prepare(
            "SELECT DISTINCT instance_history_id, COALESCE(world_name, world_id), joined_at
             FROM instance_participants
             WHERE user_key = ? OR (user_id IS NOT NULL AND user_id = ?)
             ORDER BY joined_at DESC
             LIMIT ?",
        ) {
            Ok(s) => s,
            Err(_) => return Vec::new(),
        };
        let insts: Vec<(String, String, i64)> = stmt
            .query_map(params![user_key, uid, limit as i64], |r| {
                Ok((r.get(0)?, r.get(1)?, r.get(2)?))
            })
            .map(|rows| rows.flatten().collect())
            .unwrap_or_default();

        let mut out = Vec::new();
        for (inst_id, wname, ts) in insts {
            let mut others = Vec::new();
            if let Ok(mut s2) = self.conn.prepare(
                "SELECT display_name FROM instance_participants
                 WHERE instance_history_id = ? AND user_key != ? AND (user_id IS NULL OR user_id != ?)
                 ORDER BY display_name ASC LIMIT 24",
            ) {
                if let Ok(r2) = s2.query_map(params![&inst_id, user_key, uid], |r| r.get::<_, String>(0)) {
                    others = r2.flatten().collect();
                }
            }
            out.push(SharedInstanceRecord {
                instance_history_id: inst_id,
                world_name: wname,
                joined_at: ts,
                others,
            });
        }
        out
    }

    pub fn get_encounter_by_user_id_or_name(&self, user_id: Option<&str>, display_name: &str) -> Option<EncounterRecord> {
        let sql = "SELECT user_key, user_id, display_name, first_seen, last_seen, encounter_count, total_seconds, last_world_id, last_world_name, last_avatar_name, notes, trust_rank, account_created_at
                   FROM encounters
                   WHERE (user_id IS NOT NULL AND lower(user_id) = lower(?)) OR lower(display_name) = lower(?)
                   ORDER BY last_seen DESC LIMIT 1";
        let uid = user_id.unwrap_or("");
        self.conn
            .query_row(sql, params![uid, display_name], |r| {
                Ok(EncounterRecord {
                    user_key: r.get(0)?,
                    user_id: r.get(1)?,
                    display_name: r.get(2)?,
                    first_seen: r.get(3)?,
                    last_seen: r.get(4)?,
                    encounter_count: r.get(5)?,
                    total_seconds: r.get(6)?,
                    last_world_id: r.get(7)?,
                    last_world_name: r.get(8)?,
                    last_avatar_name: r.get(9)?,
                    notes: r.get(10)?,
                    trust_rank: r.get(11)?,
                    account_created_at: r.get(12)?,
                })
            })
            .optional()
            .unwrap_or(None)
    }

    pub fn get_cross_world_follow_count(&self, user_id: &str, since_ms: i64) -> i64 {
        self.conn
            .query_row(
                "SELECT COUNT(DISTINCT world_id) FROM instance_participants WHERE user_id = ? AND joined_at >= ?",
                params![user_id, since_ms],
                |r| r.get(0),
            )
            .unwrap_or(0)
    }

    pub fn save_player_groups_and_mutuals(
        &self,
        user_id: &str,
        groups: &[PlayerGroupSummary],
        mutual_friends: &[MutualEntityRef],
        mutual_groups: &[MutualEntityRef],
    ) {
        let now = now_ms();
        let _ = self.conn.execute("DELETE FROM player_groups WHERE user_id = ?", params![user_id]);
        for g in groups {
            let _ = self.conn.execute(
                "INSERT OR REPLACE INTO player_groups (user_id, group_id, group_name, short_code, discriminator, member_count, icon_url, is_representing, updated_at)
                 VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?)",
                params![
                    user_id,
                    g.id,
                    g.name,
                    g.short_code,
                    g.discriminator,
                    g.member_count,
                    g.icon_url,
                    if g.is_representing { 1 } else { 0 },
                    now
                ],
            );
        }
        let _ = self.conn.execute("DELETE FROM player_mutuals WHERE user_id = ?", params![user_id]);
        for mf in mutual_friends {
            let _ = self.conn.execute(
                "INSERT OR REPLACE INTO player_mutuals (user_id, mutual_type, target_id, target_name, updated_at)
                 VALUES (?, 'friend', ?, ?, ?)",
                params![user_id, mf.id, mf.name, now],
            );
        }
        for mg in mutual_groups {
            let _ = self.conn.execute(
                "INSERT OR REPLACE INTO player_mutuals (user_id, mutual_type, target_id, target_name, updated_at)
                 VALUES (?, 'group', ?, ?, ?)",
                params![user_id, mg.id, mg.name, now],
            );
        }
    }

    pub fn get_cached_player_intel(&self, user_id: &str) -> (Vec<PlayerGroupSummary>, Vec<MutualEntityRef>, Vec<MutualEntityRef>) {
        let mut groups = Vec::new();
        if let Ok(mut stmt) = self.conn.prepare(
            "SELECT group_id, group_name, short_code, discriminator, member_count, icon_url, is_representing
             FROM player_groups WHERE user_id = ?",
        ) {
            if let Ok(rows) = stmt.query_map(params![user_id], |r| {
                Ok(PlayerGroupSummary {
                    id: r.get(0)?,
                    name: r.get(1)?,
                    short_code: r.get(2)?,
                    discriminator: r.get(3)?,
                    member_count: r.get(4)?,
                    icon_url: r.get(5)?,
                    is_representing: r.get::<_, i64>(6)? != 0,
                })
            }) {
                groups = rows.flatten().collect();
            }
        }
        let mut m_friends = Vec::new();
        let mut m_groups = Vec::new();
        if let Ok(mut stmt) = self.conn.prepare(
            "SELECT mutual_type, target_id, target_name FROM player_mutuals WHERE user_id = ?",
        ) {
            if let Ok(rows) = stmt.query_map(params![user_id], |r| {
                Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?, r.get::<_, String>(2)?))
            }) {
                for (mtype, tid, tname) in rows.flatten() {
                    if mtype == "friend" {
                        m_friends.push(MutualEntityRef { id: tid, name: tname });
                    } else {
                        m_groups.push(MutualEntityRef { id: tid, name: tname });
                    }
                }
            }
        }
        (groups, m_friends, m_groups)
    }

    pub fn track_and_diff_player_profile(
        &self,
        user_id: &str,
        display_name: &str,
        bio: Option<&str>,
        status_desc: Option<&str>,
        pronouns: Option<&str>,
    ) -> Vec<ProfileChangeRecord> {
        let now = now_ms();
        let existing: Option<(String, String, String, String)> = self
            .conn
            .query_row(
                "SELECT display_name, bio, status_description, pronouns FROM player_profile_snapshots WHERE user_id = ?",
                params![user_id],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)),
            )
            .optional()
            .unwrap_or(None);

        let mut changes = Vec::new();
        if let Some((old_dn, old_bio, old_status, old_pron)) = existing {
            let mut check = |field: &str, old_v: &str, new_opt: Option<&str>| {
                if let Some(new_v) = new_opt {
                    if !old_v.is_empty() && new_v.trim() != old_v.trim() {
                        let rec = ProfileChangeRecord {
                            id: Uuid::new_v4().to_string(),
                            timestamp: now,
                            user_id: user_id.to_string(),
                            display_name: display_name.to_string(),
                            field: field.to_string(),
                            old_value: old_v.to_string(),
                            new_value: new_v.trim().to_string(),
                        };
                        let _ = self.conn.execute(
                            "INSERT INTO profile_changes (id, timestamp, user_id, display_name, field, old_value, new_value)
                             VALUES (?, ?, ?, ?, ?, ?, ?)",
                            params![rec.id, rec.timestamp, rec.user_id, rec.display_name, rec.field, rec.old_value, rec.new_value],
                        );
                        changes.push(rec);
                    }
                }
            };
            check("displayName", &old_dn, Some(display_name));
            check("bio", &old_bio, bio);
            check("statusDescription", &old_status, status_desc);
            check("pronouns", &old_pron, pronouns);

            let _ = self.conn.execute(
                "UPDATE player_profile_snapshots SET
                    display_name = ?,
                    bio = COALESCE(?, bio),
                    status_description = COALESCE(?, status_description),
                    pronouns = COALESCE(?, pronouns),
                    updated_at = ?
                 WHERE user_id = ?",
                params![display_name, bio, status_desc, pronouns, now, user_id],
            );
        } else {
            let _ = self.conn.execute(
                "INSERT INTO player_profile_snapshots (user_id, display_name, bio, status_description, pronouns, updated_at)
                 VALUES (?, ?, ?, ?, ?, ?)",
                params![
                    user_id,
                    display_name,
                    bio.unwrap_or(""),
                    status_desc.unwrap_or(""),
                    pronouns.unwrap_or(""),
                    now
                ],
            );
        }
        changes
    }

    pub fn save_full_profile_snapshot(&self, prof: &PlayerDetailProfile) {
        let now = now_ms();
        let _ = self.conn.execute(
            "INSERT INTO player_profile_snapshots (user_id, display_name, bio, status_description, pronouns, updated_at, trust_rank, account_created_at, last_platform, age_verified, is_vrc_plus, thumbnail_url)
             VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?)
             ON CONFLICT(user_id) DO UPDATE SET
               display_name = excluded.display_name,
               bio = COALESCE(NULLIF(excluded.bio, ''), player_profile_snapshots.bio),
               status_description = COALESCE(NULLIF(excluded.status_description, ''), player_profile_snapshots.status_description),
               pronouns = COALESCE(NULLIF(excluded.pronouns, ''), player_profile_snapshots.pronouns),
               trust_rank = COALESCE(excluded.trust_rank, player_profile_snapshots.trust_rank),
               account_created_at = COALESCE(excluded.account_created_at, player_profile_snapshots.account_created_at),
               last_platform = COALESCE(excluded.last_platform, player_profile_snapshots.last_platform),
               age_verified = excluded.age_verified,
               is_vrc_plus = excluded.is_vrc_plus,
               thumbnail_url = COALESCE(excluded.thumbnail_url, player_profile_snapshots.thumbnail_url),
               updated_at = excluded.updated_at",
            params![
                prof.user_id,
                prof.display_name,
                prof.bio.as_deref().unwrap_or(""),
                prof.status_description.as_deref().unwrap_or(""),
                prof.pronouns.as_deref().unwrap_or(""),
                now,
                prof.trust_rank,
                prof.account_created_at,
                prof.last_platform,
                if prof.age_verified { 1 } else { 0 },
                if prof.is_vrc_plus { 1 } else { 0 },
                prof.thumbnail_url,
            ],
        );
    }

    pub fn load_cached_profile_snapshot(
        &self,
        user_id: &str,
        max_age_ms: i64,
    ) -> Option<CachedProfileSnapshot> {
        let snap = self
            .conn
            .query_row(
                "SELECT bio, status_description, pronouns, trust_rank, account_created_at, last_platform, age_verified, is_vrc_plus, thumbnail_url, updated_at
                 FROM player_profile_snapshots WHERE user_id = ?",
                params![user_id],
                |r| {
                    Ok(CachedProfileSnapshot {
                        bio: r.get::<_, String>(0).ok().filter(|s| !s.is_empty()),
                        status_description: r.get::<_, String>(1).ok().filter(|s| !s.is_empty()),
                        pronouns: r.get::<_, String>(2).ok().filter(|s| !s.is_empty()),
                        trust_rank: r.get(3)?,
                        account_created_at: r.get(4)?,
                        last_platform: r.get(5)?,
                        age_verified: r.get::<_, i64>(6).unwrap_or(0) != 0,
                        is_vrc_plus: r.get::<_, i64>(7).unwrap_or(0) != 0,
                        thumbnail_url: r.get(8)?,
                        updated_at: r.get(9)?,
                    })
                },
            )
            .optional()
            .unwrap_or(None)?;
        if max_age_ms > 0 && now_ms() - snap.updated_at > max_age_ms {
            return None;
        }
        Some(snap)
    }

    pub fn list_profile_changes(&self, user_id_filter: Option<&str>, limit: usize) -> Vec<ProfileChangeRecord> {
        let sql = if user_id_filter.is_some() {
            "SELECT id, timestamp, user_id, display_name, field, old_value, new_value FROM profile_changes WHERE user_id = ? ORDER BY timestamp DESC LIMIT ?"
        } else {
            "SELECT id, timestamp, user_id, display_name, field, old_value, new_value FROM profile_changes ORDER BY timestamp DESC LIMIT ?"
        };
        let mut stmt = match self.conn.prepare(sql) {
            Ok(s) => s,
            Err(_) => return Vec::new(),
        };
        let map_r = |r: &rusqlite::Row| -> rusqlite::Result<ProfileChangeRecord> {
            Ok(ProfileChangeRecord {
                id: r.get(0)?,
                timestamp: r.get(1)?,
                user_id: r.get(2)?,
                display_name: r.get(3)?,
                field: r.get(4)?,
                old_value: r.get(5)?,
                new_value: r.get(6)?,
            })
        };
        if let Some(uid) = user_id_filter {
            stmt.query_map(params![uid, limit as i64], map_r)
                .map(|rows| rows.filter_map(|r| r.ok()).collect())
                .unwrap_or_default()
        } else {
            stmt.query_map(params![limit as i64], map_r)
                .map(|rows| rows.filter_map(|r| r.ok()).collect())
                .unwrap_or_default()
        }
    }

    // ---------- ALERTS ----------

    pub fn record_alert(&self, alert: &AlertRecord) -> rusqlite::Result<()> {
        let tags_json = serde_json::to_string(&alert.tags).unwrap_or_else(|_| "[]".to_string());
        let ev_json = serde_json::to_string(&alert.evidence).unwrap_or_else(|_| "[]".to_string());
        self.conn.execute(
            "INSERT OR REPLACE INTO alerts (id, timestamp, category, severity, priority, priority_score, title, message, user_id, display_name, world_name, location, note_preview, tags_json, evidence_json, acknowledged)
             VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?)",
            params![
                alert.id,
                alert.timestamp,
                alert.category,
                alert.severity.as_str(),
                alert.priority as i64,
                alert.priority_score,
                alert.title,
                alert.message,
                alert.user_id,
                alert.display_name,
                alert.world_name,
                alert.location,
                alert.note_preview,
                tags_json,
                ev_json,
                if alert.acknowledged { 1 } else { 0 }
            ],
        )?;
        Ok(())
    }

    pub fn list_alerts(&self, limit: usize) -> Vec<AlertRecord> {
        let mut stmt = match self.conn.prepare(
            "SELECT id, timestamp, category, severity, priority, priority_score, title, message, user_id, display_name, world_name, location, note_preview, tags_json, evidence_json, acknowledged
             FROM alerts ORDER BY acknowledged ASC, priority ASC, priority_score DESC, timestamp DESC LIMIT ?",
        ) {
            Ok(s) => s,
            Err(_) => return Vec::new(),
        };
        stmt.query_map(params![limit as i64], |r| {
            let prio: i64 = r.get(4)?;
            let tj: String = r.get(13)?;
            let ej: String = r.get(14)?;
            Ok(AlertRecord {
                id: r.get(0)?,
                timestamp: r.get(1)?,
                category: r.get(2)?,
                severity: Severity::from_str(&r.get::<_, String>(3)?),
                priority: prio.clamp(1, 5) as u8,
                priority_score: r.get(5)?,
                title: r.get(6)?,
                message: r.get(7)?,
                user_id: r.get(8)?,
                display_name: r.get(9)?,
                world_name: r.get(10)?,
                location: r.get(11)?,
                note_preview: r.get(12)?,
                tags: serde_json::from_str(&tj).unwrap_or_default(),
                evidence: serde_json::from_str(&ej).unwrap_or_default(),
                acknowledged: r.get::<_, i64>(15)? != 0,
            })
        })
        .map(|rows| rows.filter_map(|r| r.ok()).collect())
        .unwrap_or_default()
    }

    pub fn acknowledge_alert(&self, id: &str) -> rusqlite::Result<()> {
        self.conn.execute("UPDATE alerts SET acknowledged = 1 WHERE id = ?", params![id])?;
        Ok(())
    }

    pub fn acknowledge_all_alerts(&self) -> rusqlite::Result<()> {
        self.conn.execute("UPDATE alerts SET acknowledged = 1 WHERE acknowledged = 0", [])?;
        Ok(())
    }

    pub fn acknowledge_alerts_for_user(&self, user_id: Option<&str>, display_name: &str) {
        if let Some(uid) = user_id {
            let _ = self.conn.execute("UPDATE alerts SET acknowledged = 1 WHERE lower(user_id) = lower(?)", params![uid]);
        }
        let _ = self.conn.execute("UPDATE alerts SET acknowledged = 1 WHERE lower(display_name) = lower(?)", params![display_name]);
    }

    // ---------- SOCIAL FEED, FRIEND LOG & WORLD VISITS (VRCX FEATURES) ----------

    pub fn record_social_feed(&self, e: &SocialFeedEntry) {
        let _ = self.conn.execute(
            "INSERT OR IGNORE INTO social_feed (id, timestamp, feed_type, user_id, display_name, world_name, location, detail)
             VALUES (?, ?, ?, ?, ?, ?, ?, ?)",
            params![e.id, e.timestamp, e.feed_type, e.user_id, e.display_name, e.world_name, e.location, e.detail],
        );
    }

    pub fn list_social_feed(&self, limit: usize) -> Vec<SocialFeedEntry> {
        let mut stmt = match self.conn.prepare(
            "SELECT id, timestamp, feed_type, user_id, display_name, world_name, location, detail
             FROM social_feed ORDER BY timestamp DESC LIMIT ?",
        ) {
            Ok(s) => s,
            Err(_) => return Vec::new(),
        };
        stmt.query_map(params![limit as i64], |r| {
            Ok(SocialFeedEntry {
                id: r.get(0)?,
                timestamp: r.get(1)?,
                feed_type: r.get(2)?,
                user_id: r.get(3)?,
                display_name: r.get(4)?,
                world_name: r.get(5)?,
                location: r.get(6)?,
                detail: r.get(7)?,
            })
        })
        .map(|rows| rows.filter_map(|r| r.ok()).collect())
        .unwrap_or_default()
    }

    pub fn sync_friend_snapshot(&self, friends: &[(String, String, String)]) {
        if friends.is_empty() {
            return;
        }
        let now = now_ms();
        let existing_count: i64 = self.conn.query_row("SELECT COUNT(*) FROM friends_snapshot", [], |r| r.get(0)).unwrap_or(0);
        let mut old_map: HashMap<String, (String, String)> = HashMap::new();
        if let Ok(mut stmt) = self.conn.prepare("SELECT user_id, display_name, trust_rank FROM friends_snapshot") {
            if let Ok(rows) = stmt.query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?, r.get::<_, String>(2)?))) {
                for (uid, dn, tr) in rows.flatten() {
                    old_map.insert(uid, (dn, tr));
                }
            }
        }
        let mut new_ids = HashSet::new();
        for (uid, dn, tr) in friends {
            new_ids.insert(uid.clone());
            if existing_count > 0 {
                if let Some((old_dn, old_tr)) = old_map.get(uid) {
                    if old_dn != dn {
                        let _ = self.conn.execute(
                            "INSERT INTO friend_log (id, timestamp, log_type, user_id, display_name, previous_value, new_value) VALUES (?, ?, 'display-name-changed', ?, ?, ?, ?)",
                            params![Uuid::new_v4().to_string(), now, uid, dn, old_dn, dn],
                        );
                    }
                    if old_tr != tr {
                        let _ = self.conn.execute(
                            "INSERT INTO friend_log (id, timestamp, log_type, user_id, display_name, previous_value, new_value) VALUES (?, ?, 'trust-rank-changed', ?, ?, ?, ?)",
                            params![Uuid::new_v4().to_string(), now, uid, dn, old_tr, tr],
                        );
                    }
                } else {
                    let _ = self.conn.execute(
                        "INSERT INTO friend_log (id, timestamp, log_type, user_id, display_name, previous_value, new_value) VALUES (?, ?, 'friend-added', ?, ?, NULL, ?)",
                        params![Uuid::new_v4().to_string(), now, uid, dn, tr],
                    );
                }
            }
            let _ = self.conn.execute(
                "INSERT OR REPLACE INTO friends_snapshot (user_id, display_name, trust_rank, updated_at) VALUES (?, ?, ?, ?)",
                params![uid, dn, tr, now],
            );
        }
        if existing_count > 0 && friends.len() >= 10 {
            for (old_uid, (old_dn, _)) in old_map {
                if !new_ids.contains(&old_uid) {
                    let _ = self.conn.execute(
                        "INSERT INTO friend_log (id, timestamp, log_type, user_id, display_name, previous_value, new_value) VALUES (?, ?, 'friend-removed', ?, ?, ?, NULL)",
                        params![Uuid::new_v4().to_string(), now, old_uid, old_dn, old_dn],
                    );
                    let _ = self.conn.execute("DELETE FROM friends_snapshot WHERE user_id = ?", params![old_uid]);
                }
            }
        }
    }

    pub fn record_friend_log_direct(&self, e: &FriendLogEntry) {
        let _ = self.conn.execute(
            "INSERT OR IGNORE INTO friend_log (id, timestamp, log_type, user_id, display_name, previous_value, new_value) VALUES (?, ?, ?, ?, ?, ?, ?)",
            params![e.id, e.timestamp, e.log_type, e.user_id, e.display_name, e.previous_value, e.new_value],
        );
    }

    pub fn list_friend_logs(&self, limit: usize) -> Vec<FriendLogEntry> {
        let mut stmt = match self.conn.prepare(
            "SELECT id, timestamp, log_type, user_id, display_name, previous_value, new_value FROM friend_log ORDER BY timestamp DESC LIMIT ?",
        ) {
            Ok(s) => s,
            Err(_) => return Vec::new(),
        };
        stmt.query_map(params![limit as i64], |r| {
            Ok(FriendLogEntry {
                id: r.get(0)?,
                timestamp: r.get(1)?,
                log_type: r.get(2)?,
                user_id: r.get(3)?,
                display_name: r.get(4)?,
                previous_value: r.get(5)?,
                new_value: r.get(6)?,
            })
        })
        .map(|rows| rows.filter_map(|r| r.ok()).collect())
        .unwrap_or_default()
    }

    pub fn record_world_visit(&self, world_id: &str, world_name: &str, add_sec: i64, visited_at: i64, increment_visit: bool) {
        if world_id.trim().is_empty() {
            return;
        }
        let existing: Option<(i64, i64)> = self
            .conn
            .query_row("SELECT visit_count, total_seconds FROM world_visits WHERE world_id = ?", params![world_id], |r| Ok((r.get(0)?, r.get(1)?)))
            .optional()
            .unwrap_or(None);
        match existing {
            None => {
                let _ = self.conn.execute(
                    "INSERT INTO world_visits (world_id, world_name, visit_count, total_seconds, last_visited) VALUES (?, ?, 1, ?, ?)",
                    params![world_id, world_name, add_sec.max(0), visited_at],
                );
            }
            Some((cnt, secs)) => {
                let _ = self.conn.execute(
                    "UPDATE world_visits SET world_name = COALESCE(NULLIF(?,''), world_name), visit_count = ?, total_seconds = ?, last_visited = MAX(last_visited, ?) WHERE world_id = ?",
                    params![world_name, cnt + if increment_visit { 1 } else { 0 }, secs + add_sec.max(0), visited_at, world_id],
                );
            }
        }
    }

    pub fn get_analytics_bundle(&self) -> AnalyticsBundle {
        let mut bundle = AnalyticsBundle::default();
        if let Ok(mut stmt) = self.conn.prepare("SELECT timestamp FROM instance_action_logs WHERE action_type = 'player_joined' ORDER BY timestamp DESC LIMIT 2000") {
            if let Ok(rows) = stmt.query_map([], |r| r.get::<_, i64>(0)) {
                let mut daily_ev: BTreeMap<String, i64> = BTreeMap::new();
                for ts in rows.flatten() {
                    if let Some(dt) = chrono::Local.timestamp_millis_opt(ts).single() {
                        use chrono::Timelike;
                        let h = dt.hour() as usize;
                        if h < 24 {
                            bundle.hourly_encounters[h] += 1;
                        }
                        let day = dt.format("%Y-%m-%d").to_string();
                        *daily_ev.entry(day).or_insert(0) += 1;
                    }
                }
                for (day, cnt) in daily_ev.into_iter().rev().take(14).collect::<Vec<_>>().into_iter().rev() {
                    bundle.daily_activity.push((day, cnt, 0));
                }
            }
        }
        if let Ok(mut stmt) = self.conn.prepare("SELECT timestamp FROM alerts ORDER BY timestamp DESC LIMIT 1000") {
            if let Ok(rows) = stmt.query_map([], |r| r.get::<_, i64>(0)) {
                for ts in rows.flatten() {
                    if let Some(dt) = chrono::Local.timestamp_millis_opt(ts).single() {
                        use chrono::Timelike;
                        let h = dt.hour() as usize;
                        if h < 24 {
                            bundle.hourly_alerts[h] += 1;
                        }
                        let day = dt.format("%Y-%m-%d").to_string();
                        if let Some(d) = bundle.daily_activity.iter_mut().find(|(k, _, _)| k == &day) {
                            d.2 += 1;
                        }
                    }
                }
            }
        }
        if let Ok(mut stmt) = self.conn.prepare("SELECT world_id, world_name, visit_count, total_seconds, last_visited FROM world_visits ORDER BY visit_count DESC, total_seconds DESC LIMIT 12") {
            if let Ok(rows) = stmt.query_map([], |r| {
                Ok(WorldVisitSummary {
                    world_id: r.get(0)?,
                    world_name: r.get(1)?,
                    visit_count: r.get(2)?,
                    total_seconds: r.get(3)?,
                    last_visited: r.get(4)?,
                })
            }) {
                bundle.top_worlds = rows.flatten().collect();
            }
        }
        bundle.top_encounters = self.search_encounters("", 12);
        bundle.top_encounters.sort_by(|a, b| b.encounter_count.cmp(&a.encounter_count));
        bundle
    }

    // ---------- AUTOMOD, MODERATION INCIDENTS & CHAT LOG ----------

    pub fn list_automod_rules(&self) -> Vec<AutoModRule> {
        let mut stmt = match self.conn.prepare(
            "SELECT id, name, enabled, rule_type, param, action, osc_reply_enabled, osc_reply_template, min_strikes, cooldown_secs, sfx_hotkey_override, created_at
             FROM automod_rules ORDER BY created_at DESC",
        ) {
            Ok(s) => s,
            Err(_) => return Vec::new(),
        };
        stmt.query_map([], |r| {
            Ok(AutoModRule {
                id: r.get(0)?,
                name: r.get(1)?,
                enabled: r.get::<_, i64>(2)? != 0,
                rule_type: r.get(3)?,
                param: r.get(4)?,
                action: r.get(5)?,
                osc_reply_enabled: r.get::<_, i64>(6).unwrap_or(0) != 0,
                osc_reply_template: r.get::<_, String>(7).unwrap_or_default(),
                min_strikes: r.get::<_, i64>(8).unwrap_or(1).max(1) as u32,
                cooldown_secs: r.get::<_, i64>(9).unwrap_or(20).max(3) as u64,
                sfx_hotkey_override: r.get::<_, String>(10).unwrap_or_default(),
                created_at: r.get(11)?,
            })
        })
        .map(|rows| rows.filter_map(|r| r.ok()).collect())
        .unwrap_or_default()
    }

    pub fn upsert_automod_rule(&self, mut r: AutoModRule) {
        if r.id.trim().is_empty() { r.id = Uuid::new_v4().to_string(); }
        if r.created_at == 0 { r.created_at = now_ms(); }
        let min_st = r.min_strikes.clamp(1, 10) as i64;
        let cd = r.cooldown_secs.clamp(3, 300) as i64;
        let _ = self.conn.execute(
            "INSERT OR REPLACE INTO automod_rules
             (id, name, enabled, rule_type, param, action, osc_reply_enabled, osc_reply_template, min_strikes, cooldown_secs, sfx_hotkey_override, created_at)
             VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?)",
            params![
                r.id,
                r.name,
                if r.enabled { 1 } else { 0 },
                r.rule_type,
                r.param,
                r.action,
                if r.osc_reply_enabled { 1 } else { 0 },
                r.osc_reply_template,
                min_st,
                cd,
                r.sfx_hotkey_override,
                r.created_at
            ],
        );
    }

    pub fn delete_automod_rule(&self, id: &str) {
        let _ = self.conn.execute("DELETE FROM automod_rules WHERE id = ?", params![id]);
    }

    pub fn record_moderation_incident(&self, inc: &ModerationIncident) {
        let _ = self.conn.execute(
            "INSERT OR IGNORE INTO moderation_incidents (id, timestamp, category, category_label, severity, user_id, display_name, world_name, source, matched_term, snippet, acknowledged)
             VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?)",
            params![
                inc.id,
                inc.timestamp,
                inc.category,
                inc.category_label,
                inc.severity.as_str(),
                inc.user_id,
                inc.display_name,
                inc.world_name,
                inc.source,
                inc.matched_term,
                inc.snippet,
                if inc.acknowledged { 1 } else { 0 }
            ],
        );
    }

    pub fn list_moderation_incidents(&self, limit: usize) -> Vec<ModerationIncident> {
        let mut stmt = match self.conn.prepare(
            "SELECT id, timestamp, category, category_label, severity, user_id, display_name, world_name, source, matched_term, snippet, acknowledged
             FROM moderation_incidents ORDER BY acknowledged ASC, timestamp DESC LIMIT ?",
        ) {
            Ok(s) => s,
            Err(_) => return Vec::new(),
        };
        stmt.query_map(params![limit as i64], |r| {
            Ok(ModerationIncident {
                id: r.get(0)?,
                timestamp: r.get(1)?,
                category: r.get(2)?,
                category_label: r.get(3)?,
                severity: Severity::from_str(&r.get::<_, String>(4)?),
                user_id: r.get(5)?,
                display_name: r.get(6)?,
                world_name: r.get(7)?,
                source: r.get(8)?,
                matched_term: r.get(9)?,
                snippet: r.get(10)?,
                acknowledged: r.get::<_, i64>(11)? != 0,
            })
        })
        .map(|rows| rows.filter_map(|r| r.ok()).collect())
        .unwrap_or_default()
    }

    pub fn ack_moderation_incident(&self, id: &str) {
        let _ = self.conn.execute("UPDATE moderation_incidents SET acknowledged = 1 WHERE id = ?", params![id]);
    }

    pub fn record_chat_message(&self, m: &ChatMessageRecord) {
        let _ = self.conn.execute(
            "INSERT OR IGNORE INTO chat_messages (id, timestamp, user_key, user_id, display_name, message, source, world_name, location, moderation_flagged, outgoing)
             VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?)",
            params![
                m.id,
                m.timestamp,
                m.user_key,
                m.user_id,
                m.display_name,
                m.message,
                m.source,
                m.world_name,
                m.location,
                if m.moderation_flagged { 1 } else { 0 },
                if m.outgoing { 1 } else { 0 }
            ],
        );
    }

    pub fn list_chat_messages(&self, search: &str, user_key: Option<&str>, limit: usize) -> Vec<ChatMessageRecord> {
        let q = search.trim().to_ascii_lowercase();
        let mut stmt = match self.conn.prepare(
            "SELECT id, timestamp, user_key, user_id, display_name, message, source, world_name, location, moderation_flagged, outgoing
             FROM chat_messages ORDER BY timestamp DESC LIMIT ?",
        ) {
            Ok(s) => s,
            Err(_) => return Vec::new(),
        };
        stmt.query_map(params![limit.max(200) as i64], |r| {
            Ok(ChatMessageRecord {
                id: r.get(0)?,
                timestamp: r.get(1)?,
                user_key: r.get(2)?,
                user_id: r.get(3)?,
                display_name: r.get(4)?,
                message: r.get(5)?,
                source: r.get(6)?,
                world_name: r.get(7)?,
                location: r.get(8)?,
                moderation_flagged: r.get::<_, i64>(9)? != 0,
                outgoing: r.get::<_, i64>(10)? != 0,
            })
        })
        .map(|rows| {
            rows.filter_map(|r| r.ok())
                .filter(|m| {
                    if let Some(uk) = user_key {
                        if m.user_key != uk && m.user_id.as_deref() != Some(uk) && !m.display_name.eq_ignore_ascii_case(uk) {
                            return false;
                        }
                    }
                    q.is_empty()
                        || m.display_name.to_ascii_lowercase().contains(&q)
                        || m.message.to_ascii_lowercase().contains(&q)
                })
                .take(limit)
                .collect()
        })
        .unwrap_or_default()
    }

    pub fn clear_chat_messages(&self) -> rusqlite::Result<usize> {
        self.conn.execute("DELETE FROM chat_messages", [])
    }

    // ---------- INSTANCES, PARTICIPANTS & ACTION LOGS ----------

    pub fn start_instance_history(&self, id: &str, location: &str, world_id: &str, world_name: &str, joined_at: i64) -> rusqlite::Result<()> {
        self.conn.execute(
            "INSERT OR IGNORE INTO instance_history (id, location, world_id, world_name, joined_at, peak_players)
             VALUES (?, ?, ?, ?, ?, 1)",
            params![id, location, world_id, world_name, joined_at],
        )?;
        Ok(())
    }

    pub fn update_instance_history(&self, id: &str, world_name: Option<&str>, left_at: Option<i64>, peak_players: Option<i64>) -> rusqlite::Result<()> {
        if let Some(wn) = world_name {
            self.conn.execute("UPDATE instance_history SET world_name = ? WHERE id = ?", params![wn, id])?;
        }
        if let Some(peak) = peak_players {
            self.conn.execute("UPDATE instance_history SET peak_players = MAX(peak_players, ?) WHERE id = ?", params![peak, id])?;
        }
        if let Some(la) = left_at {
            self.conn.execute(
                "UPDATE instance_history SET left_at = ?, duration_seconds = MAX(0, (? - joined_at) / 1000) WHERE id = ?",
                params![la, la, id],
            )?;
        }
        Ok(())
    }

    pub fn list_instance_history(&self, limit: usize) -> Vec<InstanceHistoryRecord> {
        let mut stmt = match self.conn.prepare(
            "SELECT id, location, world_id, world_name, joined_at, left_at, duration_seconds, peak_players
             FROM instance_history ORDER BY joined_at DESC LIMIT ?",
        ) {
            Ok(s) => s,
            Err(_) => return Vec::new(),
        };
        stmt.query_map(params![limit as i64], |r| {
            Ok(InstanceHistoryRecord {
                id: r.get(0)?,
                location: r.get(1)?,
                world_id: r.get(2)?,
                world_name: r.get(3)?,
                joined_at: r.get(4)?,
                left_at: r.get(5)?,
                duration_seconds: r.get(6)?,
                peak_players: r.get(7)?,
            })
        })
        .map(|rows| rows.filter_map(|r| r.ok()).collect())
        .unwrap_or_default()
    }

    pub fn upsert_participant(
        &self,
        instance_history_id: &str,
        location: &str,
        world_id: &str,
        world_name: Option<&str>,
        user_key: &str,
        user_id: Option<&str>,
        display_name: &str,
        joined_at: i64,
        left_at: Option<i64>,
        dwell_seconds: i64,
        status: &str,
        left_reason: Option<&str>,
        last_avatar_name: Option<&str>,
    ) -> rusqlite::Result<()> {
        let id = format!("{}-{}", instance_history_id, user_key);
        self.conn.execute(
            "INSERT INTO instance_participants
             (id, instance_history_id, location, world_id, world_name, user_key, user_id, display_name, joined_at, left_at, dwell_seconds, status, left_reason, last_avatar_name)
             VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?)
             ON CONFLICT(instance_history_id, user_key) DO UPDATE SET
               user_id = COALESCE(excluded.user_id, instance_participants.user_id),
               display_name = excluded.display_name,
               left_at = excluded.left_at,
               dwell_seconds = MAX(instance_participants.dwell_seconds, excluded.dwell_seconds),
               status = excluded.status,
               left_reason = COALESCE(excluded.left_reason, instance_participants.left_reason),
               last_avatar_name = COALESCE(excluded.last_avatar_name, instance_participants.last_avatar_name)",
            params![
                id,
                instance_history_id,
                location,
                world_id,
                world_name,
                user_key,
                user_id,
                display_name,
                joined_at,
                left_at,
                dwell_seconds,
                status,
                left_reason,
                last_avatar_name
            ],
        )?;
        Ok(())
    }

    pub fn list_instance_participants(&self, instance_history_id: &str, limit: usize) -> Vec<InstanceParticipantRecord> {
        let mut stmt = match self.conn.prepare(
            "SELECT id, instance_history_id, location, world_id, world_name, user_key, user_id, display_name, joined_at, left_at, dwell_seconds, status, left_reason, last_avatar_name, trust_rank
             FROM instance_participants WHERE instance_history_id = ?
             ORDER BY status = 'present' DESC, joined_at DESC LIMIT ?",
        ) {
            Ok(s) => s,
            Err(_) => return Vec::new(),
        };
        stmt.query_map(params![instance_history_id, limit as i64], |r| {
            Ok(InstanceParticipantRecord {
                id: r.get(0)?,
                instance_history_id: r.get(1)?,
                location: r.get(2)?,
                world_id: r.get(3)?,
                world_name: r.get(4)?,
                user_key: r.get(5)?,
                user_id: r.get(6)?,
                display_name: r.get(7)?,
                joined_at: r.get(8)?,
                left_at: r.get(9)?,
                dwell_seconds: r.get(10)?,
                status: r.get(11)?,
                left_reason: r.get(12)?,
                last_avatar_name: r.get(13)?,
                trust_rank: r.get(14)?,
            })
        })
        .map(|rows| rows.filter_map(|r| r.ok()).collect())
        .unwrap_or_default()
    }

    pub fn list_past_seen_by_instance(
        &self,
        inst_limit: usize,
        per_inst_limit: usize,
    ) -> Vec<(InstanceHistoryRecord, Vec<InstanceParticipantRecord>)> {
        let instances = self.list_instance_history(inst_limit);
        let mut out = Vec::with_capacity(instances.len());
        for inst in instances {
            let parts = self.list_instance_participants(&inst.id, per_inst_limit);
            out.push((inst, parts));
        }
        out
    }

    pub fn record_action_log(&self, log: &InstanceActionLog) -> rusqlite::Result<()> {
        self.conn.execute(
            "INSERT OR IGNORE INTO instance_action_logs
             (id, instance_history_id, timestamp, category, action_type, world_name, location, actor_user_id, actor_display_name, target_user_id, target_display_name, detail, severity)
             VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?)",
            params![
                log.id,
                log.instance_history_id,
                log.timestamp,
                log.category,
                log.action_type,
                log.world_name,
                log.location,
                log.actor_user_id,
                log.actor_display_name,
                log.target_user_id,
                log.target_display_name,
                log.detail,
                log.severity.as_str()
            ],
        )?;
        Ok(())
    }

    pub fn list_action_logs(&self, instance_history_id: Option<&str>, limit: usize) -> Vec<InstanceActionLog> {
        let sql = if instance_history_id.is_some() {
            "SELECT id, instance_history_id, timestamp, category, action_type, world_name, location, actor_user_id, actor_display_name, target_user_id, target_display_name, detail, severity
             FROM instance_action_logs WHERE instance_history_id = ? ORDER BY timestamp DESC LIMIT ?"
        } else {
            "SELECT id, instance_history_id, timestamp, category, action_type, world_name, location, actor_user_id, actor_display_name, target_user_id, target_display_name, detail, severity
             FROM instance_action_logs ORDER BY timestamp DESC LIMIT ?"
        };
        let mut stmt = match self.conn.prepare(sql) {
            Ok(s) => s,
            Err(_) => return Vec::new(),
        };
        let map_row = |r: &rusqlite::Row| -> rusqlite::Result<InstanceActionLog> {
            Ok(InstanceActionLog {
                id: r.get(0)?,
                instance_history_id: r.get(1)?,
                timestamp: r.get(2)?,
                category: r.get(3)?,
                action_type: r.get(4)?,
                world_name: r.get(5)?,
                location: r.get(6)?,
                actor_user_id: r.get(7)?,
                actor_display_name: r.get(8)?,
                target_user_id: r.get(9)?,
                target_display_name: r.get(10)?,
                detail: r.get(11)?,
                severity: Severity::from_str(&r.get::<_, String>(12)?),
            })
        };
        if let Some(ihid) = instance_history_id {
            stmt.query_map(params![ihid, limit as i64], map_row)
                .map(|rows| rows.filter_map(|r| r.ok()).collect())
                .unwrap_or_default()
        } else {
            stmt.query_map(params![limit as i64], map_row)
                .map(|rows| rows.filter_map(|r| r.ok()).collect())
                .unwrap_or_default()
        }
    }

    /// Loads historical moderation-related action logs across all sessions so kicked/warned/banned
    /// users retain their unique username highlight persistently.
    pub fn list_moderation_action_logs(&self, limit: usize) -> Vec<InstanceActionLog> {
        let mut stmt = match self.conn.prepare(
            "SELECT id, instance_history_id, timestamp, category, action_type, world_name, location, actor_user_id, actor_display_name, target_user_id, target_display_name, detail, severity
             FROM instance_action_logs
             WHERE category = 'moderation'
                OR lower(action_type) LIKE '%kick%'
                OR lower(action_type) LIKE '%ban%'
                OR lower(action_type) LIKE '%warn%'
                OR lower(action_type) LIKE '%block%'
                OR lower(action_type) LIKE '%mute%'
                OR lower(action_type) LIKE '%hide%'
                OR lower(action_type) LIKE '%interact%'
             ORDER BY timestamp DESC LIMIT ?",
        ) {
            Ok(s) => s,
            Err(_) => return Vec::new(),
        };
        let mut out: Vec<InstanceActionLog> = stmt
            .query_map(params![limit as i64], |r| {
                Ok(InstanceActionLog {
                    id: r.get(0)?,
                    instance_history_id: r.get(1)?,
                    timestamp: r.get(2)?,
                    category: r.get(3)?,
                    action_type: r.get(4)?,
                    world_name: r.get(5)?,
                    location: r.get(6)?,
                    actor_user_id: r.get(7)?,
                    actor_display_name: r.get(8)?,
                    target_user_id: r.get(9)?,
                    target_display_name: r.get(10)?,
                    detail: r.get(11)?,
                    severity: Severity::from_str(&r.get::<_, String>(12)?),
                })
            })
            .map(|rows| rows.filter_map(|r| r.ok()).collect())
            .unwrap_or_default();
        out.reverse();
        out
    }

    // ---------- AVATARS, FAVORITES & CRASH SNAPSHOTS ----------

    pub fn record_avatar(&self, rec: &AvatarHistoryRecord) -> rusqlite::Result<()> {
        self.conn.execute(
            "INSERT OR IGNORE INTO avatar_history (id, timestamp, avatar_id, avatar_name, author_name, wearer_display_name, wearer_user_id, size_mb, particle_systems, audio_sources, colliders, perf_rank)
             VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?)",
            params![
                rec.id,
                rec.timestamp,
                rec.avatar_id,
                rec.avatar_name,
                rec.author_name,
                rec.wearer_display_name,
                rec.wearer_user_id,
                rec.size_mb,
                rec.particle_systems,
                rec.audio_sources,
                rec.colliders,
                rec.perf_rank
            ],
        )?;
        Ok(())
    }

    pub fn list_avatar_history(&self, query: &str, limit: usize) -> Vec<AvatarHistoryRecord> {
        let q = query.trim().to_ascii_lowercase();
        let like = format!("%{}%", q);
        let sql = if q.is_empty() {
            "SELECT id, timestamp, avatar_id, avatar_name, author_name, wearer_display_name, wearer_user_id, size_mb, particle_systems, audio_sources, colliders, perf_rank
             FROM avatar_history ORDER BY timestamp DESC LIMIT ?"
        } else {
            "SELECT id, timestamp, avatar_id, avatar_name, author_name, wearer_display_name, wearer_user_id, size_mb, particle_systems, audio_sources, colliders, perf_rank
             FROM avatar_history
             WHERE lower(avatar_name) LIKE ? OR lower(COALESCE(avatar_id,'')) LIKE ? OR lower(COALESCE(wearer_display_name,'')) LIKE ?
             ORDER BY timestamp DESC LIMIT ?"
        };
        let mut stmt = match self.conn.prepare(sql) {
            Ok(s) => s,
            Err(_) => return Vec::new(),
        };
        let map_row = |r: &rusqlite::Row| -> rusqlite::Result<AvatarHistoryRecord> {
            Ok(AvatarHistoryRecord {
                id: r.get(0)?,
                timestamp: r.get(1)?,
                avatar_id: r.get(2)?,
                avatar_name: r.get(3)?,
                author_name: r.get(4)?,
                wearer_display_name: r.get(5)?,
                wearer_user_id: r.get(6)?,
                size_mb: r.get(7)?,
                particle_systems: r.get(8)?,
                audio_sources: r.get(9)?,
                colliders: r.get(10)?,
                perf_rank: r.get(11)?,
            })
        };
        if q.is_empty() {
            stmt.query_map(params![limit as i64], map_row)
                .map(|rows| rows.filter_map(|r| r.ok()).collect())
                .unwrap_or_default()
        } else {
            stmt.query_map(params![&like, &like, &like, limit as i64], map_row)
                .map(|rows| rows.filter_map(|r| r.ok()).collect())
                .unwrap_or_default()
        }
    }

    pub fn upsert_local_favorite(&self, fav: &LocalFavoriteItem) -> rusqlite::Result<()> {
        self.conn.execute(
            "INSERT INTO local_favorites (id, fav_type, target_id, name, author_name, folder, thumbnail_url, notes, created_at)
             VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?)
             ON CONFLICT(fav_type, target_id) DO UPDATE SET
               name = excluded.name,
               author_name = COALESCE(excluded.author_name, local_favorites.author_name),
               folder = excluded.folder,
               thumbnail_url = COALESCE(excluded.thumbnail_url, local_favorites.thumbnail_url),
               notes = excluded.notes",
            params![
                fav.id,
                fav.fav_type,
                fav.target_id,
                fav.name,
                fav.author_name,
                fav.folder,
                fav.thumbnail_url,
                fav.notes,
                fav.created_at
            ],
        )?;
        Ok(())
    }

    pub fn list_local_favorites(&self) -> Vec<LocalFavoriteItem> {
        let mut stmt = match self.conn.prepare(
            "SELECT id, fav_type, target_id, name, author_name, folder, thumbnail_url, notes, created_at
             FROM local_favorites ORDER BY created_at DESC LIMIT 600",
        ) {
            Ok(s) => s,
            Err(_) => return Vec::new(),
        };
        stmt.query_map([], |r| {
            Ok(LocalFavoriteItem {
                id: r.get(0)?,
                fav_type: r.get(1)?,
                target_id: r.get(2)?,
                name: r.get(3)?,
                author_name: r.get(4)?,
                folder: r.get(5)?,
                thumbnail_url: r.get(6)?,
                notes: r.get(7)?,
                created_at: r.get(8)?,
            })
        })
        .map(|rows| rows.filter_map(|r| r.ok()).collect())
        .unwrap_or_default()
    }

    pub fn delete_local_favorite(&self, id: &str) -> rusqlite::Result<()> {
        self.conn.execute("DELETE FROM local_favorites WHERE id = ?", params![id])?;
        Ok(())
    }

    pub fn record_crash_snapshot(&self, snap: &CrashSnapshot) -> rusqlite::Result<()> {
        let j_json = serde_json::to_string(&snap.recent_joiners).unwrap_or_else(|_| "[]".to_string());
        let t_json = serde_json::to_string(&snap.recent_telemetry).unwrap_or_else(|_| "[]".to_string());
        self.conn.execute(
            "INSERT OR REPLACE INTO crash_snapshots (id, timestamp, world_id, world_name, reason, recent_joiners_json, recent_telemetry_json)
             VALUES (?, ?, ?, ?, ?, ?, ?)",
            params![snap.id, snap.timestamp, snap.world_id, snap.world_name, snap.reason, j_json, t_json],
        )?;
        Ok(())
    }

    pub fn list_crash_snapshots(&self, limit: usize) -> Vec<CrashSnapshot> {
        let mut stmt = match self.conn.prepare(
            "SELECT id, timestamp, world_id, world_name, reason, recent_joiners_json, recent_telemetry_json
             FROM crash_snapshots ORDER BY timestamp DESC LIMIT ?",
        ) {
            Ok(s) => s,
            Err(_) => return Vec::new(),
        };
        stmt.query_map(params![limit as i64], |r| {
            let jj: String = r.get(5)?;
            let tj: String = r.get(6)?;
            Ok(CrashSnapshot {
                id: r.get(0)?,
                timestamp: r.get(1)?,
                world_id: r.get(2)?,
                world_name: r.get(3)?,
                reason: r.get(4)?,
                recent_joiners: serde_json::from_str(&jj).unwrap_or_default(),
                recent_telemetry: serde_json::from_str(&tj).unwrap_or_default(),
            })
        })
        .map(|rows| rows.filter_map(|r| r.ok()).collect())
        .unwrap_or_default()
    }

    pub fn list_all_known_groups(&self, query: &str) -> Vec<(PlayerGroupSummary, usize)> {
        let q = query.trim().to_ascii_lowercase();
        let mut stmt = match self.conn.prepare(
            "SELECT group_id, MAX(group_name), MAX(short_code), MAX(member_count), COUNT(DISTINCT user_id)
             FROM player_groups GROUP BY group_id ORDER BY COUNT(DISTINCT user_id) DESC LIMIT 400",
        ) {
            Ok(s) => s,
            Err(_) => return Vec::new(),
        };
        stmt.query_map([], |r| {
            Ok((
                PlayerGroupSummary {
                    id: r.get(0)?,
                    name: r.get(1)?,
                    short_code: r.get(2)?,
                    discriminator: None,
                    member_count: r.get(3)?,
                    icon_url: None,
                    is_representing: false,
                },
                r.get::<_, i64>(4)? as usize,
            ))
        })
        .map(|rows| {
            rows.filter_map(|r| r.ok())
                .filter(|(g, _)| {
                    q.is_empty()
                        || g.name.to_ascii_lowercase().contains(&q)
                        || g.id.to_ascii_lowercase().contains(&q)
                        || g.short_code.as_deref().unwrap_or("").to_ascii_lowercase().contains(&q)
                })
                .collect()
        })
        .unwrap_or_default()
    }

    pub fn list_cached_members_of_group(&self, group_id: &str) -> Vec<(String, String, Option<String>)> {
        let mut stmt = match self.conn.prepare(
            "SELECT pg.user_id, COALESCE(e.display_name, pg.user_id), e.last_world_name
             FROM player_groups pg LEFT JOIN encounters e ON e.user_id = pg.user_id OR e.user_key = pg.user_id
             WHERE pg.group_id = ? ORDER BY e.last_seen DESC LIMIT 200",
        ) {
            Ok(s) => s,
            Err(_) => return Vec::new(),
        };
        stmt.query_map(params![group_id], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))
            .map(|rows| rows.filter_map(|r| r.ok()).collect())
            .unwrap_or_default()
    }

    // ---------- .vrcwatch SHAREABLE EXPORT / IMPORT + FULL WIPE ----------

    pub fn export_vrcwatch(&mut self, title: &str, selected_ids: Option<&HashSet<String>>, author: Option<&str>) -> VrcwatchShareFile {
        let mut entries_raw = self.list_watchlist();
        if let Some(sel) = selected_ids {
            if !sel.is_empty() {
                entries_raw.retain(|w| sel.contains(&w.id));
            }
        }
        let entries_json: Vec<serde_json::Value> = entries_raw
            .iter()
            .map(|w| {
                serde_json::json!({
                    "id": w.id,
                    "entityType": w.entity_type,
                    "targetValue": w.target_value,
                    "displayName": w.display_name,
                    "severity": w.severity.as_str(),
                    "priority": w.priority,
                    "tags": w.tags,
                    "notes": w.notes,
                    "alertOnJoin": w.alert_on_join,
                    "alertOnOnline": w.alert_on_online,
                    "alertOnOffline": w.alert_on_offline,
                    "soundEnabled": w.sound_enabled,
                    "ttsEnabled": w.tts_enabled,
                    "silent": w.silent
                })
            })
            .collect();

        VrcwatchShareFile {
            schema: Some("vrc-sentinel-watchlist/v1".to_string()),
            format: "vrc-sentinel-watchlist".to_string(),
            version: 1,
            title: title.to_string(),
            author: author.map(|s| s.to_string()),
            exported_at: Some(now_ms()),
            custom_tags: self.list_custom_tags(),
            entries: entries_json,
            notes: self.list_all_notes_raw(600).unwrap_or_default(),
            encounters: Vec::new(),
        }
    }

    pub fn import_vrcwatch(&mut self, raw_json: &str, mode: &str) -> Result<(usize, usize), String> {
        let parsed: VrcwatchShareFile =
            serde_json::from_str(raw_json).map_err(|e| format!("Invalid .vrcwatch JSON: {}", e))?;
        let mut w_cnt = 0;
        let mut n_cnt = 0;

        for t in parsed.custom_tags {
            let _ = self.upsert_custom_tag(t);
        }

        let existing = self.list_watchlist();

        for val in parsed.entries {
            let entity_type = val.get("entityType").or_else(|| val.get("entity_type")).and_then(|v| v.as_str()).unwrap_or("user").to_string();
            let target_value = val.get("targetValue").or_else(|| val.get("target_value")).and_then(|v| v.as_str()).unwrap_or("").trim().to_string();
            if target_value.is_empty() { continue; }
            let display_name = val.get("displayName").or_else(|| val.get("display_name")).and_then(|v| v.as_str()).unwrap_or(&target_value).to_string();
            let severity = val.get("severity").and_then(|v| v.as_str()).map(Severity::from_str).unwrap_or(Severity::High);
            let priority = val.get("priority").and_then(|v| v.as_u64()).unwrap_or(3).clamp(1, 5) as u8;
            let tags: Vec<String> = val.get("tags").and_then(|v| v.as_array()).map(|a| a.iter().filter_map(|x| x.as_str().map(|s| s.to_string())).collect()).unwrap_or_default();
            let notes = val.get("notes").and_then(|v| v.as_str()).unwrap_or("").to_string();

            let match_existing = existing.iter().find(|e| e.entity_type == entity_type && e.target_value.eq_ignore_ascii_case(&target_value));
            if let Some(ex) = match_existing {
                if mode == "skip_existing" {
                    continue;
                }
                let mut updated = ex.clone();
                if mode == "overwrite" {
                    updated.display_name = display_name;
                    updated.severity = severity;
                    updated.priority = priority;
                    updated.tags = tags;
                    updated.notes = notes;
                } else {
                    for t in tags {
                        if !updated.tags.iter().any(|x| x.eq_ignore_ascii_case(&t)) {
                            updated.tags.push(t);
                        }
                    }
                    if !notes.is_empty() && !updated.notes.contains(&notes) {
                        updated.notes = if updated.notes.is_empty() { notes } else { format!("{} | {}", updated.notes, notes) };
                    }
                }
                if self.upsert_watchlist(updated).is_ok() {
                    w_cnt += 1;
                }
            } else {
                let entry = WatchlistEntry {
                    id: format!("vw-{}-{}", entity_type, norm_key(&target_value)),
                    entity_type,
                    target_value,
                    display_name,
                    severity,
                    priority,
                    tags,
                    notes,
                    alert_on_join: val.get("alertOnJoin").or_else(|| val.get("alert_on_join")).and_then(|v| v.as_bool()).unwrap_or(true),
                    alert_on_online: val.get("alertOnOnline").or_else(|| val.get("alert_on_online")).and_then(|v| v.as_bool()).unwrap_or(true),
                    alert_on_offline: val.get("alertOnOffline").or_else(|| val.get("alert_on_offline")).and_then(|v| v.as_bool()).unwrap_or(false),
                    sound_enabled: val.get("soundEnabled").or_else(|| val.get("sound_enabled")).and_then(|v| v.as_bool()).unwrap_or(true),
                    tts_enabled: val.get("ttsEnabled").or_else(|| val.get("tts_enabled")).and_then(|v| v.as_bool()).unwrap_or(true),
                    silent: val.get("silent").and_then(|v| v.as_bool()).unwrap_or(false),
                    auto_shield: val
                        .get("autoShield")
                        .and_then(|v| serde_json::from_value(v.clone()).ok())
                        .unwrap_or_default(),
                    last_known_state: "unknown".to_string(),
                    last_known_location: None,
                    last_status_change: None,
                    created_at: 0,
                    updated_at: 0,
                };
                if self.upsert_watchlist(entry).is_ok() {
                    w_cnt += 1;
                }
            }
        }

        for n in parsed.notes {
            if self.upsert_note(Some(&n.id), n.entity_type, &n.entity_id, &n.entity_name, &n.category_tag, n.severity, &n.content, n.pinned, n.show_on_join).is_ok() {
                n_cnt += 1;
            }
        }
        for enc in parsed.encounters {
            let uid = enc.get("userId").and_then(|v| v.as_str());
            let dn = enc.get("displayName").and_then(|v| v.as_str()).unwrap_or("");
            let uk = enc.get("userKey").and_then(|v| v.as_str()).or(uid).unwrap_or(dn);
            let note = enc.get("notes").and_then(|v| v.as_str()).unwrap_or("").trim();
            if !uk.is_empty() && !note.is_empty() {
                let _ = self.set_encounter_note(uk, uid, if dn.is_empty() { uk } else { dn }, note);
                n_cnt += 1;
            }
        }
        Ok((w_cnt, n_cnt))
    }

    pub fn clear_entire_database(&mut self, keep_auth: bool, keep_settings: bool) -> rusqlite::Result<usize> {
        let mut tables = vec![
            "persistent_notes",
            "entity_tags",
            "watchlist",
            "watchlist_subscriptions",
            "encounters",
            "alerts",
            "instance_history",
            "instance_participants",
            "instance_action_logs",
            "avatar_history",
            "local_favorites",
            "crash_snapshots",
            "player_groups",
            "player_mutuals",
            "player_profile_snapshots",
            "profile_changes",
            "social_feed",
            "friend_log",
            "friends_snapshot",
            "world_visits",
            "moderation_incidents",
            "chat_messages",
            "user_shield_overrides",
            "resource_loads",
        ];
        if !keep_settings {
            tables.push("settings");
            tables.push("automod_rules");
            tables.push("custom_tags");
        }
        if !keep_auth {
            tables.push("kv_secrets");
        }
        self.begin_batch()?;
        let count = tables.len();
        for t in &tables {
            let _ = self.conn.execute(&format!("DELETE FROM {}", t), []);
        }
        self.commit_batch()?;
        let _ = self.conn.execute_batch("VACUUM;");
        self.note_index_cache = None;
        self.watchlist_cache = None;
        self.settings_cache = None;
        self.custom_tags_cache = None;
        if !keep_settings {
            self.seed_default_custom_tags();
            self.seed_default_automod_rules();
        }
        Ok(count)
    }

    // ---------- READ-ONLY IMPORTERS (ELECTRON SENTINEL & VRCX) ----------

    pub fn import_from_electron_sentinel_readonly(&mut self, path: &Path) -> Result<ImportSummary, String> {
        if !path.exists() {
            return Err("Source sentinel.sqlite3 not found".to_string());
        }
        let src = Connection::open_with_flags(
            path,
            OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX,
        )
        .map_err(|e| format!("Failed to open source DB read-only: {}", e))?;

        let mut summary = ImportSummary::default();
        self.conn.execute_batch("BEGIN IMMEDIATE;").map_err(|e| e.to_string())?;
        let res = (|| -> Result<(), String> {
            // 0. custom_tags
            if let Ok(mut stmt) = src.prepare("SELECT id, name, color, description, default_priority, created_at FROM custom_tags") {
                if let Ok(rows) = stmt.query_map([], |r| {
                    Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?, r.get::<_, String>(2)?, r.get::<_, String>(3)?, r.get::<_, i64>(4)?, r.get::<_, i64>(5)?))
                }) {
                    for t in rows.flatten() {
                        let _ = self.conn.execute(
                            "INSERT OR IGNORE INTO custom_tags (id, name, color, description, default_priority, created_at) VALUES (?, ?, ?, ?, ?, ?)",
                            params![t.0, t.1, t.2, t.3, t.4, t.5],
                        );
                        summary.tags_imported += 1;
                    }
                }
            }

            // 1. entity_notes
            if let Ok(mut stmt) = src.prepare(
                "SELECT id, entity_type, entity_id, entity_name, category_tag, severity, content, created_at, updated_at FROM entity_notes",
            ) {
                if let Ok(rows) = stmt.query_map([], |r| {
                    Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?, r.get::<_, String>(2)?, r.get::<_, String>(3)?, r.get::<_, String>(4)?, r.get::<_, String>(5)?, r.get::<_, String>(6)?, r.get::<_, i64>(7)?, r.get::<_, i64>(8)?))
                }) {
                    for row in rows.flatten() {
                        if row.6.trim().is_empty() { continue; }
                        let _ = self.conn.execute(
                            "INSERT OR IGNORE INTO persistent_notes (id, entity_type, entity_id, entity_name, category_tag, severity, content, pinned, show_on_join, created_at, updated_at)
                             VALUES (?, ?, ?, ?, ?, ?, ?, 1, 1, ?, ?)",
                            params![row.0, row.1, row.2, row.3, row.4, row.5, row.6, row.7, row.8],
                        );
                        summary.notes_imported += 1;
                    }
                }
            }

            // 2. encounters + notes (compatible with both original Electron schema and extended schema)
            if let Ok(mut stmt) = src.prepare(
                "SELECT user_key, user_id, display_name, first_seen, last_seen, encounter_count, total_seconds, last_world_id, last_world_name, last_avatar_name, notes FROM encounters",
            ) {
                if let Ok(rows) = stmt.query_map([], |r| {
                    Ok(EncounterRecord {
                        user_key: r.get(0)?,
                        user_id: r.get(1)?,
                        display_name: r.get(2)?,
                        first_seen: r.get(3)?,
                        last_seen: r.get(4)?,
                        encounter_count: r.get(5)?,
                        total_seconds: r.get(6)?,
                        last_world_id: r.get(7)?,
                        last_world_name: r.get(8)?,
                        last_avatar_name: r.get(9)?,
                        notes: r.get(10)?,
                        trust_rank: None,
                        account_created_at: None,
                    })
                }) {
                    for enc in rows.flatten() {
                        let _ = self.conn.execute(
                            "INSERT OR IGNORE INTO encounters (user_key, user_id, display_name, first_seen, last_seen, encounter_count, total_seconds, last_world_id, last_world_name, last_avatar_name, notes, trust_rank, account_created_at)
                             VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?)",
                            params![enc.user_key, enc.user_id, enc.display_name, enc.first_seen, enc.last_seen, enc.encounter_count, enc.total_seconds, enc.last_world_id, enc.last_world_name, enc.last_avatar_name, enc.notes, enc.trust_rank, enc.account_created_at],
                        );
                        summary.encounters_imported += 1;
                        let n = enc.notes.trim();
                        if !n.is_empty() {
                            let target = enc.user_id.as_deref().unwrap_or(&enc.user_key);
                            let note_id = format!("enc-primary-{}", norm_key(target));
                            if self.conn.execute(
                                "INSERT OR IGNORE INTO persistent_notes (id, entity_type, entity_id, entity_name, category_tag, severity, content, pinned, show_on_join, created_at, updated_at)
                                 VALUES (?, 'user', ?, ?, 'Encounter Note', 'info', ?, 1, 1, ?, ?)",
                                params![note_id, target, enc.display_name, n, enc.first_seen, enc.last_seen],
                            ).unwrap_or(0) > 0 {
                                summary.notes_imported += 1;
                            }
                        }
                    }
                }
            }

            // 3. group_notes -> persistent_notes
            if let Ok(mut stmt) = src.prepare("SELECT group_id, group_name, note, updated_at FROM group_notes WHERE trim(note) != ''") {
                if let Ok(rows) = stmt.query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?, r.get::<_, String>(2)?, r.get::<_, i64>(3)?))) {
                    for g in rows.flatten() {
                        let note_id = format!("grp-note-{}", norm_key(&g.0));
                        let name = if g.1.trim().is_empty() { &g.0 } else { &g.1 };
                        if self.conn.execute(
                            "INSERT OR IGNORE INTO persistent_notes (id, entity_type, entity_id, entity_name, category_tag, severity, content, pinned, show_on_join, created_at, updated_at)
                             VALUES (?, 'group', ?, ?, 'Group Note', 'info', ?, 0, 1, ?, ?)",
                            params![note_id, g.0, name, g.2, g.3, g.3],
                        ).unwrap_or(0) > 0 {
                            summary.notes_imported += 1;
                        }
                    }
                }
            }

            // 4. watchlist (compatible with base Electron columns; extended columns optional)
            if let Ok(mut stmt) = src.prepare(
                "SELECT id, entity_type, target_value, display_name, severity, priority, tags_json, notes, alert_on_join, created_at, updated_at FROM watchlist",
            ) {
                if let Ok(rows) = stmt.query_map([], |r| {
                    Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?, r.get::<_, String>(2)?, r.get::<_, String>(3)?, r.get::<_, String>(4)?, r.get::<_, i64>(5)?, r.get::<_, String>(6)?, r.get::<_, String>(7)?, r.get::<_, i64>(8)?, r.get::<_, i64>(9)?, r.get::<_, i64>(10)?))
                }) {
                    for w in rows.flatten() {
                        let _ = self.conn.execute(
                            "INSERT OR IGNORE INTO watchlist (id, entity_type, target_value, display_name, severity, priority, tags_json, notes, alert_on_join, alert_on_online, alert_on_offline, sound_enabled, tts_enabled, silent, created_at, updated_at)
                             VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, 1, 0, 1, 1, 0, ?, ?)",
                            params![w.0, w.1, w.2, w.3, w.4, w.5, w.6, w.7, w.8, w.9, w.10],
                        );
                        summary.watchlist_imported += 1;
                        if !w.7.trim().is_empty() && (w.1 == "user" || w.1 == "group") {
                            let nid = format!("wl-note-{}", w.0);
                            let etype = if w.1 == "group" { "group" } else { "user" };
                            if self.conn.execute(
                                "INSERT OR IGNORE INTO persistent_notes (id, entity_type, entity_id, entity_name, category_tag, severity, content, pinned, show_on_join, created_at, updated_at)
                                 VALUES (?, ?, ?, ?, 'Watchlist Flag', ?, ?, 1, ?, ?, ?)",
                                params![nid, etype, w.2, w.3, w.4, w.7.trim(), w.8, w.9, w.10],
                            ).unwrap_or(0) > 0 {
                                summary.notes_imported += 1;
                            }
                        }
                    }
                }
            }

            // 5. player_groups & player_mutuals
            if let Ok(mut stmt) = src.prepare("SELECT user_id, group_id, group_name, short_code, discriminator, member_count, icon_url, is_representing, updated_at FROM player_groups") {
                if let Ok(rows) = stmt.query_map([], |r| {
                    Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?, r.get::<_, String>(2)?, r.get::<_, Option<String>>(3)?, r.get::<_, Option<String>>(4)?, r.get::<_, Option<i64>>(5)?, r.get::<_, Option<String>>(6)?, r.get::<_, i64>(7)?, r.get::<_, i64>(8)?))
                }) {
                    for pg in rows.flatten() {
                        let _ = self.conn.execute(
                            "INSERT OR IGNORE INTO player_groups (user_id, group_id, group_name, short_code, discriminator, member_count, icon_url, is_representing, updated_at) VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?)",
                            params![pg.0, pg.1, pg.2, pg.3, pg.4, pg.5, pg.6, pg.7, pg.8],
                        );
                        summary.other_imported += 1;
                    }
                }
            }

            // 6. instance_history, participants, action_logs, avatars, local_favorites, world_visits
            if let Ok(mut stmt) = src.prepare("SELECT id, location, world_id, world_name, joined_at, left_at, duration_seconds, peak_players FROM instance_history ORDER BY joined_at DESC LIMIT 500") {
                if let Ok(rows) = stmt.query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?, r.get::<_, String>(2)?, r.get::<_, String>(3)?, r.get::<_, i64>(4)?, r.get::<_, Option<i64>>(5)?, r.get::<_, i64>(6)?, r.get::<_, i64>(7)?))) {
                    for ih in rows.flatten() {
                        let _ = self.conn.execute("INSERT OR IGNORE INTO instance_history VALUES (?, ?, ?, ?, ?, ?, ?, ?)", params![ih.0, ih.1, ih.2, ih.3, ih.4, ih.5, ih.6, ih.7]);
                        summary.instances_imported += 1;
                    }
                }
            }
            if let Ok(mut stmt) = src.prepare("SELECT id, instance_history_id, location, world_id, world_name, user_key, user_id, display_name, joined_at, left_at, dwell_seconds, status, left_reason, last_avatar_name FROM instance_participants ORDER BY joined_at DESC LIMIT 8000") {
                if let Ok(rows) = stmt.query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?, r.get::<_, String>(2)?, r.get::<_, String>(3)?, r.get::<_, Option<String>>(4)?, r.get::<_, String>(5)?, r.get::<_, Option<String>>(6)?, r.get::<_, String>(7)?, r.get::<_, i64>(8)?, r.get::<_, Option<i64>>(9)?, r.get::<_, i64>(10)?, r.get::<_, String>(11)?, r.get::<_, Option<String>>(12)?, r.get::<_, Option<String>>(13)?))) {
                    for p in rows.flatten() {
                        let _ = self.conn.execute(
                            "INSERT OR IGNORE INTO instance_participants (id, instance_history_id, location, world_id, world_name, user_key, user_id, display_name, joined_at, left_at, dwell_seconds, status, left_reason, last_avatar_name, trust_rank) VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, NULL)",
                            params![p.0, p.1, p.2, p.3, p.4, p.5, p.6, p.7, p.8, p.9, p.10, p.11, p.12, p.13],
                        );
                        summary.participants_imported += 1;
                    }
                }
            }
            if let Ok(mut stmt) = src.prepare("SELECT id, instance_history_id, timestamp, category, action_type, world_name, location, actor_user_id, actor_display_name, target_user_id, target_display_name, detail, severity FROM instance_action_logs ORDER BY timestamp DESC LIMIT 4000") {
                if let Ok(rows) = stmt.query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, Option<String>>(1)?, r.get::<_, i64>(2)?, r.get::<_, String>(3)?, r.get::<_, String>(4)?, r.get::<_, Option<String>>(5)?, r.get::<_, Option<String>>(6)?, r.get::<_, Option<String>>(7)?, r.get::<_, Option<String>>(8)?, r.get::<_, Option<String>>(9)?, r.get::<_, Option<String>>(10)?, r.get::<_, String>(11)?, r.get::<_, String>(12)?))) {
                    for a in rows.flatten() {
                        let _ = self.conn.execute("INSERT OR IGNORE INTO instance_action_logs VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?)", params![a.0, a.1, a.2, a.3, a.4, a.5, a.6, a.7, a.8, a.9, a.10, a.11, a.12]);
                        summary.actions_imported += 1;
                    }
                }
            }
            if let Ok(mut stmt) = src.prepare("SELECT id, type, target_id, name, author_name, folder, notes, created_at FROM local_favorites") {
                if let Ok(rows) = stmt.query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?, r.get::<_, String>(2)?, r.get::<_, String>(3)?, r.get::<_, Option<String>>(4)?, r.get::<_, String>(5)?, r.get::<_, String>(6)?, r.get::<_, i64>(7)?))) {
                    for fav in rows.flatten() {
                        let _ = self.conn.execute(
                            "INSERT OR IGNORE INTO local_favorites (id, fav_type, target_id, name, author_name, folder, notes, created_at) VALUES (?, ?, ?, ?, ?, ?, ?, ?)",
                            params![fav.0, fav.1, fav.2, fav.3, fav.4, fav.5, fav.6, fav.7],
                        );
                        summary.favorites_imported += 1;
                    }
                }
            }
            if let Ok(mut stmt) = src.prepare("SELECT world_id, world_name, visit_count, total_seconds, last_visited FROM world_visits") {
                if let Ok(rows) = stmt.query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?, r.get::<_, i64>(2)?, r.get::<_, i64>(3)?, r.get::<_, i64>(4)?))) {
                    for w in rows.flatten() {
                        let _ = self.conn.execute("INSERT OR IGNORE INTO world_visits VALUES (?, ?, ?, ?, ?)", params![w.0, w.1, w.2, w.3, w.4]);
                    }
                }
            }

            Ok(())
        })();

        match res {
            Ok(_) => {
                self.conn.execute_batch("COMMIT;").map_err(|e| e.to_string())?;
                self.note_index_cache = None;
                self.watchlist_cache = None;
                self.custom_tags_cache = None;
                Ok(summary)
            }
            Err(e) => {
                let _ = self.conn.execute_batch("ROLLBACK;");
                Err(e)
            }
        }
    }

    pub fn import_from_vrcx_readonly(&mut self, path: &Path) -> Result<ImportSummary, String> {
        if !path.exists() {
            return Err("VRCX.sqlite3 not found".to_string());
        }
        let vdb = Connection::open_with_flags(path, OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX)
            .map_err(|e| format!("Failed to open VRCX DB read-only: {}", e))?;

        let mut summary = ImportSummary::default();
        self.conn.execute_batch("BEGIN IMMEDIATE;").map_err(|e| e.to_string())?;
        let now = now_ms();

        let _ = (|| -> Result<(), String> {
            if let Ok(mut stmt) = vdb.prepare(
                "SELECT display_name, user_id, MAX(created_at) as last_ts, COUNT(*) as cnt
                 FROM gamelog_join_leave WHERE type = 'OnPlayerJoined' AND display_name IS NOT NULL
                 GROUP BY COALESCE(user_id, display_name) LIMIT 5000",
            ) {
                if let Ok(rows) = stmt.query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, Option<String>>(1)?, r.get::<_, String>(2)?, r.get::<_, i64>(3)?))) {
                    for (name, uid, ts_str, cnt) in rows.flatten() {
                        let ts = chrono::DateTime::parse_from_rfc3339(&ts_str).map(|d| d.timestamp_millis()).unwrap_or(now);
                        let key = uid.clone().unwrap_or_else(|| format!("name:{}", norm_key(&name)));
                        let _ = self.conn.execute(
                            "INSERT OR IGNORE INTO encounters (user_key, user_id, display_name, first_seen, last_seen, encounter_count, total_seconds, notes) VALUES (?, ?, ?, ?, ?, ?, 0, '')",
                            params![key, uid, name, ts, ts, cnt],
                        );
                        summary.encounters_imported += 1;
                    }
                }
            }
            if let Ok(mut stmt) = vdb.prepare("SELECT user_id, memo FROM memos WHERE trim(memo) != ''") {
                if let Ok(rows) = stmt.query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?))) {
                    for (uid, memo) in rows.flatten() {
                        let nid = format!("vrcx-memo-{}", norm_key(&uid));
                        let _ = self.conn.execute(
                            "INSERT OR IGNORE INTO persistent_notes (id, entity_type, entity_id, entity_name, category_tag, severity, content, pinned, show_on_join, created_at, updated_at)
                             VALUES (?, 'user', ?, ?, 'VRCX Memo', 'info', ?, 1, 1, ?, ?)",
                            params![nid, uid, uid, memo.trim(), now, now],
                        );
                        summary.notes_imported += 1;
                    }
                }
            }
            if let Ok(mut stmt) = vdb.prepare("SELECT world_id, name, COALESCE(group_name,'VRCX') FROM favorite_world") {
                if let Ok(rows) = stmt.query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?, r.get::<_, String>(2)?))) {
                    for (wid, name, grp) in rows.flatten() {
                        let _ = self.conn.execute(
                            "INSERT OR IGNORE INTO local_favorites (id, fav_type, target_id, name, folder, notes, created_at) VALUES (?, 'world', ?, ?, ?, '', ?)",
                            params![Uuid::new_v4().to_string(), wid, name, grp, now],
                        );
                        summary.favorites_imported += 1;
                    }
                }
            }
            if let Ok(mut stmt) = vdb.prepare("SELECT avatar_id, name, COALESCE(group_name,'VRCX') FROM favorite_avatar") {
                if let Ok(rows) = stmt.query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?, r.get::<_, String>(2)?))) {
                    for (aid, name, grp) in rows.flatten() {
                        let _ = self.conn.execute(
                            "INSERT OR IGNORE INTO local_favorites (id, fav_type, target_id, name, folder, notes, created_at) VALUES (?, 'avatar', ?, ?, ?, '', ?)",
                            params![Uuid::new_v4().to_string(), aid, name, grp, now],
                        );
                        summary.favorites_imported += 1;
                    }
                }
            }
            Ok(())
        })();

        self.conn.execute_batch("COMMIT;").map_err(|e| e.to_string())?;
        self.note_index_cache = None;
        Ok(summary)
    }

    // ---------- HISTORICAL ONLINE PRESENCE, MULTI-PLACE LINKS & AI INTEL CACHE ----------

    pub fn record_online_presence(
        &self,
        user_id: &str,
        display_name: &str,
        state: &str,
        world_id: Option<&str>,
        world_name: Option<&str>,
        location: Option<&str>,
        timestamp_ms: i64,
    ) {
        let uid = user_id.trim();
        if uid.is_empty() {
            return;
        }
        // Avoid spamming identical presence rows within 10 minutes for the same user+state+location
        let recent_same: i64 = self
            .conn
            .query_row(
                "SELECT COUNT(*) FROM online_presence_logs
                 WHERE lower(user_id) = lower(?) AND state = ? AND COALESCE(location,'') = ? AND timestamp >= ?",
                params![uid, state, location.unwrap_or(""), timestamp_ms - 600_000],
                |r| r.get(0),
            )
            .unwrap_or(0);
        if recent_same > 0 {
            return;
        }

        let (hour, dow) = chrono::Local
            .timestamp_millis_opt(timestamp_ms)
            .single()
            .map(|dt| (dt.hour() as u8, dt.weekday().num_days_from_monday() as u8))
            .unwrap_or((0, 0));

        let _ = self.conn.execute(
            "INSERT INTO online_presence_logs (id, user_id, display_name, state, world_id, world_name, location, hour_of_day, day_of_week, timestamp)
             VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?)",
            params![
                Uuid::new_v4().to_string(),
                uid,
                display_name.trim(),
                state,
                world_id,
                world_name,
                location,
                hour as i64,
                dow as i64,
                timestamp_ms
            ],
        );
    }

    pub fn list_recent_online_presence(&self, query: &str, limit: usize) -> Vec<OnlinePresenceEntry> {
        let q = query.trim().to_ascii_lowercase();
        let sql = if q.is_empty() {
            "SELECT id, user_id, display_name, state, world_id, world_name, location, hour_of_day, day_of_week, timestamp
             FROM online_presence_logs ORDER BY timestamp DESC LIMIT ?"
        } else {
            "SELECT id, user_id, display_name, state, world_id, world_name, location, hour_of_day, day_of_week, timestamp
             FROM online_presence_logs
             WHERE lower(display_name) LIKE ? OR lower(user_id) LIKE ? OR lower(COALESCE(world_name,'')) LIKE ?
             ORDER BY timestamp DESC LIMIT ?"
        };
        let mut stmt = match self.conn.prepare(sql) {
            Ok(s) => s,
            Err(_) => return Vec::new(),
        };
        let map_row = |r: &rusqlite::Row| -> rusqlite::Result<OnlinePresenceEntry> {
            Ok(OnlinePresenceEntry {
                id: r.get(0)?,
                user_id: r.get(1)?,
                display_name: r.get(2)?,
                state: r.get(3)?,
                world_id: r.get(4)?,
                world_name: r.get(5)?,
                location: r.get(6)?,
                hour_of_day: (r.get::<_, i64>(7)? as u8).min(23),
                day_of_week: (r.get::<_, i64>(8)? as u8).min(6),
                timestamp: r.get(9)?,
            })
        };
        if q.is_empty() {
            stmt.query_map(params![limit as i64], map_row)
                .map(|rows| rows.flatten().collect())
                .unwrap_or_default()
        } else {
            let like = format!("%{}%", q);
            stmt.query_map(params![&like, &like, &like, limit as i64], map_row)
                .map(|rows| rows.flatten().collect())
                .unwrap_or_default()
        }
    }

    /// Finds users seen together with this user across multiple instances, tracking distinct worlds AND distinct days.
    pub fn get_multi_place_links(
        &self,
        user_key: &str,
        user_id: Option<&str>,
        limit: usize,
    ) -> Vec<MultiPlaceLink> {
        let uid = user_id.unwrap_or(user_key);
        let mut stmt = match self.conn.prepare(
            "SELECT
                p2.user_key,
                MAX(p2.user_id),
                MAX(p2.display_name),
                COUNT(DISTINCT p2.instance_history_id) AS shared_insts,
                COUNT(DISTINCT p2.world_id) AS distinct_worlds,
                COUNT(DISTINCT date(p2.joined_at / 1000, 'unixepoch', 'localtime')) AS distinct_days,
                MAX(p2.joined_at) AS last_ts,
                GROUP_CONCAT(DISTINCT COALESCE(p2.world_name, p2.world_id)) AS worlds_csv
             FROM instance_participants p1
             JOIN instance_participants p2
               ON p1.instance_history_id = p2.instance_history_id
              AND p2.user_key != p1.user_key
             WHERE (p1.user_key = ? OR (p1.user_id IS NOT NULL AND p1.user_id = ?))
             GROUP BY p2.user_key
             HAVING shared_insts >= 2 OR distinct_worlds >= 2
             ORDER BY distinct_worlds DESC, distinct_days DESC, shared_insts DESC, last_ts DESC
             LIMIT ?",
        ) {
            Ok(s) => s,
            Err(_) => return Vec::new(),
        };
        stmt.query_map(params![user_key, uid, limit as i64], |r| {
            let csv: Option<String> = r.get(7)?;
            let sample_worlds: Vec<String> = csv
                .unwrap_or_default()
                .split(',')
                .map(|s| s.trim().to_string())
                .filter(|s| !s.is_empty())
                .take(4)
                .collect();
            Ok(MultiPlaceLink {
                other_key: r.get(0)?,
                other_user_id: r.get(1)?,
                other_display_name: r.get(2)?,
                shared_instances: r.get(3)?,
                distinct_worlds: r.get(4)?,
                distinct_days: r.get(5)?,
                last_shared_at: r.get(6)?,
                sample_worlds,
            })
        })
        .map(|rows| rows.flatten().collect())
        .unwrap_or_default()
    }

    /// Computes a historical activity & online-schedule profile for a user (peak hours, peak days,
    /// distinct worlds/days, and peers who are repeatedly online at the exact same times).
    pub fn get_user_activity_profile(
        &self,
        user_key: &str,
        user_id: Option<&str>,
        display_name: &str,
    ) -> UserActivityProfile {
        let uid = user_id.unwrap_or(user_key);
        let mut hist = [0i64; 24];
        let mut dow_counts = [0i64; 7];
        let mut grid = [[0u32; 24]; 7];
        let mut worlds: HashSet<String> = HashSet::new();
        let mut days: HashSet<String> = HashSet::new();
        let mut last_online: Option<i64> = None;
        let mut total_samples = 0i64;

        // 1. Gather from online_presence_logs
        if let Ok(mut stmt) = self.conn.prepare(
            "SELECT hour_of_day, day_of_week, world_id, timestamp
             FROM online_presence_logs
             WHERE (lower(user_id) = lower(?) OR lower(user_id) = lower(?)) AND state != 'offline'
             ORDER BY timestamp DESC LIMIT 500",
        ) {
            if let Ok(rows) = stmt.query_map(params![uid, user_key], |r| {
                Ok((
                    r.get::<_, i64>(0)?,
                    r.get::<_, i64>(1)?,
                    r.get::<_, Option<String>>(2)?,
                    r.get::<_, i64>(3)?,
                ))
            }) {
                for (h, d, wid, ts) in rows.flatten() {
                    total_samples += 1;
                    let hu = (h.clamp(0, 23)) as usize;
                    let du = (d.clamp(0, 6)) as usize;
                    hist[hu] += 1;
                    dow_counts[du] += 1;
                    grid[du][hu] = grid[du][hu].saturating_add(1);
                    if let Some(w) = wid.filter(|s| !s.is_empty()) {
                        worlds.insert(w);
                    }
                    if let Some(dt) = chrono::Local.timestamp_millis_opt(ts).single() {
                        days.insert(dt.format("%Y-%m-%d").to_string());
                    }
                    if last_online.map(|prev| ts > prev).unwrap_or(true) {
                        last_online = Some(ts);
                    }
                }
            }
        }

        // 2. Also incorporate instance_participants timestamps so historical lobbies enrich the schedule
        if let Ok(mut stmt) = self.conn.prepare(
            "SELECT world_id, joined_at
             FROM instance_participants
             WHERE user_key = ? OR (user_id IS NOT NULL AND lower(user_id) = lower(?))
             ORDER BY joined_at DESC LIMIT 500",
        ) {
            if let Ok(rows) = stmt.query_map(params![user_key, uid], |r| {
                Ok((r.get::<_, String>(0)?, r.get::<_, i64>(1)?))
            }) {
                for (wid, ts) in rows.flatten() {
                    total_samples += 1;
                    if !wid.is_empty() {
                        worlds.insert(wid);
                    }
                    if let Some(dt) = chrono::Local.timestamp_millis_opt(ts).single() {
                        let hu = (dt.hour() as usize).min(23);
                        let du = (dt.weekday().num_days_from_monday() as usize).min(6);
                        hist[hu] += 1;
                        dow_counts[du] += 1;
                        grid[du][hu] = grid[du][hu].saturating_add(1);
                        days.insert(dt.format("%Y-%m-%d").to_string());
                    }
                    if last_online.map(|prev| ts > prev).unwrap_or(true) {
                        last_online = Some(ts);
                    }
                }
            }
        }

        // Top 3 peak hours
        let mut h_ranked: Vec<(u8, i64)> = hist
            .iter()
            .enumerate()
            .filter(|(_, &c)| c > 0)
            .map(|(h, &c)| (h as u8, c))
            .collect();
        h_ranked.sort_by(|a, b| b.1.cmp(&a.1));
        let peak_hours: Vec<u8> = h_ranked.into_iter().take(4).map(|(h, _)| h).collect();

        // Top 3 peak days
        const DOW_LABELS: [&str; 7] = ["Mon", "Tue", "Wed", "Thu", "Fri", "Sat", "Sun"];
        let mut d_ranked: Vec<(usize, i64)> = dow_counts
            .iter()
            .enumerate()
            .filter(|(_, &c)| c > 0)
            .map(|(d, &c)| (d, c))
            .collect();
        d_ranked.sort_by(|a, b| b.1.cmp(&a.1));
        let peak_days: Vec<String> = d_ranked
            .into_iter()
            .take(3)
            .map(|(d, _)| DOW_LABELS[d].to_string())
            .collect();

        // Co-online peers (other users recorded online/in_instance within ±15 min of this user's presence timestamps)
        let mut co_online_peers: Vec<(String, String, i64)> = Vec::new();
        if let Ok(mut stmt) = self.conn.prepare(
            "SELECT p2.user_id, MAX(p2.display_name), COUNT(DISTINCT (p1.timestamp / 900000)) AS co_slots
             FROM online_presence_logs p1
             JOIN online_presence_logs p2
               ON ABS(p1.timestamp - p2.timestamp) <= 900000
              AND lower(p2.user_id) != lower(p1.user_id)
              AND p2.state != 'offline'
             WHERE (lower(p1.user_id) = lower(?) OR lower(p1.user_id) = lower(?))
               AND p1.state != 'offline'
             GROUP BY lower(p2.user_id)
             HAVING co_slots >= 2
             ORDER BY co_slots DESC
             LIMIT 10",
        ) {
            if let Ok(rows) = stmt.query_map(params![uid, user_key], |r| {
                Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?, r.get::<_, i64>(2)?))
            }) {
                co_online_peers = rows.flatten().collect();
            }
        }

        UserActivityProfile {
            user_key: user_key.to_string(),
            display_name: display_name.to_string(),
            total_samples,
            distinct_worlds: worlds.len() as i64,
            distinct_days: days.len() as i64,
            peak_hours,
            peak_days,
            hourly_histogram: hist,
            weekday_hour_grid: grid,
            last_online_at: last_online,
            co_online_peers,
        }
    }

    /// Finds other accounts who have worn the exact same avatar name or avatar ID.
    pub fn find_users_who_wore_avatar(
        &self,
        avatar_name: Option<&str>,
        avatar_id: Option<&str>,
        exclude_user_id: Option<&str>,
        exclude_display_name: &str,
    ) -> Vec<(Option<String>, String, i64)> {
        let av_name = avatar_name.unwrap_or("").trim();
        let av_id = avatar_id.unwrap_or("").trim();
        if av_name.is_empty() && av_id.is_empty() {
            return Vec::new();
        }
        let mut stmt = match self.conn.prepare(
            "SELECT wearer_user_id, COALESCE(wearer_display_name, ''), COUNT(*) AS cnt
             FROM avatar_history
             WHERE ((? != '' AND lower(avatar_id) = lower(?)) OR (? != '' AND lower(avatar_name) = lower(?)))
               AND COALESCE(wearer_display_name, '') != ''
             GROUP BY COALESCE(wearer_user_id, lower(wearer_display_name))
             ORDER BY cnt DESC
             LIMIT 25",
        ) {
            Ok(s) => s,
            Err(_) => return Vec::new(),
        };
        let excl_uid = exclude_user_id.map(|s| s.to_ascii_lowercase());
        stmt.query_map(params![av_id, av_id, av_name, av_name], |r| {
            Ok((r.get::<_, Option<String>>(0)?, r.get::<_, String>(1)?, r.get::<_, i64>(2)?))
        })
        .map(|rows| {
            rows.flatten()
                .filter(|(uid, dn, _)| {
                    let same_uid = excl_uid.as_ref().is_some_and(|e| {
                        uid.as_deref().map(|u| u.to_ascii_lowercase()) == Some(e.clone())
                    });
                    let same_dn = dn.eq_ignore_ascii_case(exclude_display_name);
                    !same_uid && !same_dn
                })
                .collect()
        })
        .unwrap_or_default()
    }

    pub fn backfill_avatar_wearer(&self, avatar_name: &str, author_name: Option<&str>, wearer_uid: Option<&str>, wearer_dn: &str) {
        let av = avatar_name.trim();
        if av.is_empty() || av.eq_ignore_ascii_case("Unknown Avatar") || wearer_dn.trim().is_empty() {
            return;
        }
        let since = now_ms() - 120_000;
        let _ = self.conn.execute(
            "UPDATE avatar_history
             SET wearer_display_name = COALESCE(wearer_display_name, ?),
                 wearer_user_id = COALESCE(wearer_user_id, ?),
                 author_name = COALESCE(author_name, ?)
             WHERE lower(avatar_name) = lower(?) AND timestamp >= ? AND (wearer_display_name IS NULL OR author_name IS NULL)",
            params![wearer_dn, wearer_uid, author_name, av, since],
        );
    }

    /// Finds other accounts linked via exact avatar, shared avatar uploader (`author_name`),
    /// or normalized/fuzzy-similar avatar stem (`normalize_avatar_stem` / `avatars_are_similar`).
    pub fn find_avatar_cross_links(
        &self,
        avatar_name: Option<&str>,
        avatar_id: Option<&str>,
        avatar_author: Option<&str>,
        exclude_user_id: Option<&str>,
        exclude_display_name: &str,
    ) -> Vec<AvatarCrossLink> {
        let av_name = avatar_name.unwrap_or("").trim();
        let av_id = avatar_id.unwrap_or("").trim();
        let author = avatar_author.unwrap_or("").trim();
        if av_name.is_empty() && av_id.is_empty() && author.is_empty() {
            return Vec::new();
        }
        let excl_uid = exclude_user_id.map(|s| s.to_ascii_lowercase());
        let is_self = |uid: &Option<String>, dn: &str| -> bool {
            let same_uid = excl_uid.as_ref().is_some_and(|e| {
                uid.as_deref().map(|u| u.to_ascii_lowercase()) == Some(e.clone())
            });
            same_uid || dn.eq_ignore_ascii_case(exclude_display_name)
        };

        let mut out: Vec<AvatarCrossLink> = Vec::new();
        let mut seen: HashSet<String> = HashSet::new();

        for (uid, dn, cnt) in self.find_users_who_wore_avatar(avatar_name, avatar_id, exclude_user_id, exclude_display_name) {
            let dk = format!("exact:{}", uid.as_deref().unwrap_or(&dn).to_ascii_lowercase());
            if seen.insert(dk) {
                out.push(AvatarCrossLink {
                    user_id: uid,
                    display_name: dn,
                    avatar_name: av_name.to_string(),
                    author_name: if author.is_empty() { None } else { Some(author.to_string()) },
                    link_kind: "exact_avatar".to_string(),
                    count: cnt,
                });
            }
        }

        if !author.is_empty() && !author.eq_ignore_ascii_case("unknown") && !author.eq_ignore_ascii_case("vrchat") {
            if let Ok(mut stmt) = self.conn.prepare(
                "SELECT wearer_user_id, COALESCE(wearer_display_name, ''), MAX(avatar_name), COUNT(*) AS cnt
                 FROM avatar_history
                 WHERE lower(COALESCE(author_name, '')) = lower(?)
                   AND COALESCE(wearer_display_name, '') != ''
                 GROUP BY COALESCE(wearer_user_id, lower(wearer_display_name))
                 ORDER BY cnt DESC
                 LIMIT 30",
            ) {
                if let Ok(rows) = stmt.query_map(params![author], |r| {
                    Ok((
                        r.get::<_, Option<String>>(0)?,
                        r.get::<_, String>(1)?,
                        r.get::<_, String>(2)?,
                        r.get::<_, i64>(3)?,
                    ))
                }) {
                    for (uid, dn, other_av, cnt) in rows.flatten() {
                        if is_self(&uid, &dn) {
                            continue;
                        }
                        let uk = uid.as_deref().unwrap_or(&dn).to_ascii_lowercase();
                        if seen.insert(format!("auth:{}", uk)) {
                            out.push(AvatarCrossLink {
                                user_id: uid,
                                display_name: dn,
                                avatar_name: other_av,
                                author_name: Some(author.to_string()),
                                link_kind: "same_uploader".to_string(),
                                count: cnt,
                            });
                        }
                    }
                }
            }
        }

        let target_stem = crate::detection::normalize_avatar_stem(av_name);
        if target_stem.len() >= 4 {
            if let Ok(mut stmt) = self.conn.prepare(
                "SELECT wearer_user_id, COALESCE(wearer_display_name, ''), avatar_name, MAX(author_name), COUNT(*) AS cnt
                 FROM avatar_history
                 WHERE COALESCE(wearer_display_name, '') != ''
                   AND lower(avatar_name) != lower(?)
                 GROUP BY COALESCE(wearer_user_id, lower(wearer_display_name)), lower(avatar_name)
                 ORDER BY MAX(timestamp) DESC
                 LIMIT 400",
            ) {
                if let Ok(rows) = stmt.query_map(params![av_name], |r| {
                    Ok((
                        r.get::<_, Option<String>>(0)?,
                        r.get::<_, String>(1)?,
                        r.get::<_, String>(2)?,
                        r.get::<_, Option<String>>(3)?,
                        r.get::<_, i64>(4)?,
                    ))
                }) {
                    for (uid, dn, other_av, other_auth, cnt) in rows.flatten() {
                        if is_self(&uid, &dn) {
                            continue;
                        }
                        if crate::detection::avatars_are_similar(av_name, &other_av) {
                            let uk = uid.as_deref().unwrap_or(&dn).to_ascii_lowercase();
                            if seen.insert(format!("sim:{}", uk)) {
                                out.push(AvatarCrossLink {
                                    user_id: uid,
                                    display_name: dn,
                                    avatar_name: other_av,
                                    author_name: other_auth,
                                    link_kind: "similar_avatar".to_string(),
                                    count: cnt,
                                });
                            }
                        }
                    }
                }
            }
        }

        out
    }

    pub fn upsert_ai_intel_report(&self, rep: &AiIntelReport) {
        let findings_json = serde_json::to_string(&rep.findings).unwrap_or_else(|_| "[]".to_string());
        let variants_json = serde_json::to_string(&rep.matched_variants).unwrap_or_else(|_| "[]".to_string());
        let sources_json = serde_json::to_string(&rep.sources).unwrap_or_else(|_| "[]".to_string());
        let _ = self.conn.execute(
            "INSERT INTO ai_intel_reports (id, report_type, target_key, target_label, provider, model, verdict, summary, findings_json, matched_variants_json, sources_json, timestamp)
             VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?)
             ON CONFLICT(report_type, target_key) DO UPDATE SET
               target_label = excluded.target_label,
               provider = excluded.provider,
               model = excluded.model,
               verdict = excluded.verdict,
               summary = excluded.summary,
               findings_json = excluded.findings_json,
               matched_variants_json = excluded.matched_variants_json,
               sources_json = excluded.sources_json,
               timestamp = excluded.timestamp",
            params![
                rep.id,
                rep.report_type,
                rep.target_key.to_ascii_lowercase(),
                rep.target_label,
                rep.provider,
                rep.model,
                rep.verdict,
                rep.summary,
                findings_json,
                variants_json,
                sources_json,
                rep.timestamp
            ],
        );
    }

    pub fn get_ai_intel_report(&self, report_type: &str, target_key: &str) -> Option<AiIntelReport> {
        let key_low = target_key.trim().to_ascii_lowercase();
        if key_low.is_empty() {
            return None;
        }
        self.conn
            .query_row(
                "SELECT id, report_type, target_key, target_label, provider, model, verdict, summary, findings_json, matched_variants_json, sources_json, timestamp
                 FROM ai_intel_reports WHERE report_type = ? AND target_key = ?",
                params![report_type, key_low],
                |r| {
                    let fj: String = r.get(8)?;
                    let vj: String = r.get(9)?;
                    let sj: String = r.get(10)?;
                    Ok(AiIntelReport {
                        id: r.get(0)?,
                        report_type: r.get(1)?,
                        target_key: r.get(2)?,
                        target_label: r.get(3)?,
                        provider: r.get(4)?,
                        model: r.get(5)?,
                        verdict: r.get(6)?,
                        summary: r.get(7)?,
                        findings: serde_json::from_str(&fj).unwrap_or_default(),
                        matched_variants: serde_json::from_str(&vj).unwrap_or_default(),
                        sources: serde_json::from_str(&sj).unwrap_or_default(),
                        timestamp: r.get(11)?,
                    })
                },
            )
            .optional()
            .unwrap_or(None)
    }

    pub fn list_ai_intel_reports(&self, limit: usize) -> Vec<AiIntelReport> {
        let mut stmt = match self.conn.prepare(
            "SELECT id, report_type, target_key, target_label, provider, model, verdict, summary, findings_json, matched_variants_json, sources_json, timestamp
             FROM ai_intel_reports ORDER BY timestamp DESC LIMIT ?",
        ) {
            Ok(s) => s,
            Err(_) => return Vec::new(),
        };
        stmt.query_map(params![limit as i64], |r| {
            let fj: String = r.get(8)?;
            let vj: String = r.get(9)?;
            let sj: String = r.get(10)?;
            Ok(AiIntelReport {
                id: r.get(0)?,
                report_type: r.get(1)?,
                target_key: r.get(2)?,
                target_label: r.get(3)?,
                provider: r.get(4)?,
                model: r.get(5)?,
                verdict: r.get(6)?,
                summary: r.get(7)?,
                findings: serde_json::from_str(&fj).unwrap_or_default(),
                matched_variants: serde_json::from_str(&vj).unwrap_or_default(),
                sources: serde_json::from_str(&sj).unwrap_or_default(),
                timestamp: r.get(11)?,
            })
        })
        .map(|rows| rows.flatten().collect())
        .unwrap_or_default()
    }

    pub fn stats(&self) -> (i64, i64, i64, i64, i64, i64) {
        let notes: i64 = self.conn.query_row("SELECT COUNT(*) FROM persistent_notes", [], |r| r.get(0)).unwrap_or(0);
        let enc: i64 = self.conn.query_row("SELECT COUNT(*) FROM encounters", [], |r| r.get(0)).unwrap_or(0);
        let wl: i64 = self.conn.query_row("SELECT COUNT(*) FROM watchlist", [], |r| r.get(0)).unwrap_or(0);
        let alerts: i64 = self.conn.query_row("SELECT COUNT(*) FROM alerts WHERE acknowledged = 0", [], |r| r.get(0)).unwrap_or(0);
        let inst: i64 = self.conn.query_row("SELECT COUNT(*) FROM instance_history", [], |r| r.get(0)).unwrap_or(0);
        let avs: i64 = self.conn.query_row("SELECT COUNT(*) FROM avatar_history", [], |r| r.get(0)).unwrap_or(0);
        (notes, enc, wl, alerts, inst, avs)
    }

    pub fn clear_alerts_only(&self) -> rusqlite::Result<usize> {
        self.conn.execute("DELETE FROM alerts", [])
    }

    pub fn insert_field_mod_report(&self, r: &FieldModReport) -> rusqlite::Result<()> {
        let codes_json = serde_json::to_string(&r.codes).unwrap_or_else(|_| "[]".to_string());
        let tags_json = serde_json::to_string(&r.tags).unwrap_or_else(|_| "[]".to_string());
        self.conn.execute(
            "INSERT OR REPLACE INTO field_mod_reports
             (id, timestamp, day_key, instance_location, world_name, target_display_name, target_user_id, profile_url, codes_json, video_clip_link, comments, tags_json)
             VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?)",
            params![
                r.id,
                r.timestamp,
                r.day_key,
                r.instance_location,
                r.world_name,
                r.target_display_name,
                r.target_user_id,
                r.profile_url,
                codes_json,
                r.video_clip_link,
                r.comments,
                tags_json
            ],
        )?;
        Ok(())
    }

    pub fn list_field_mod_reports(&self, limit: usize) -> Vec<FieldModReport> {
        let mut stmt = match self.conn.prepare(
            "SELECT id, timestamp, day_key, instance_location, world_name, target_display_name, target_user_id, profile_url, codes_json, video_clip_link, comments, tags_json
             FROM field_mod_reports
             ORDER BY timestamp DESC
             LIMIT ?",
        ) {
            Ok(s) => s,
            Err(_) => return Vec::new(),
        };
        stmt.query_map(params![limit as i64], |r| {
            let cj: String = r.get(8)?;
            let tj: String = r.get(11)?;
            Ok(FieldModReport {
                id: r.get(0)?,
                timestamp: r.get(1)?,
                day_key: r.get(2)?,
                instance_location: r.get(3)?,
                world_name: r.get(4)?,
                target_display_name: r.get(5)?,
                target_user_id: r.get(6)?,
                profile_url: r.get(7)?,
                codes: serde_json::from_str(&cj).unwrap_or_default(),
                video_clip_link: r.get(9)?,
                comments: r.get(10)?,
                tags: serde_json::from_str(&tj).unwrap_or_default(),
            })
        })
        .map(|rows| rows.flatten().collect())
        .unwrap_or_default()
    }

    pub fn delete_field_mod_report(&self, id: &str) -> rusqlite::Result<()> {
        self.conn
            .execute("DELETE FROM field_mod_reports WHERE id = ?", params![id])?;
        Ok(())
    }

    pub fn insert_speaker_trace_incident(&self, inc: &SpeakerTraceIncident) -> rusqlite::Result<()> {
        let kw_json =
            serde_json::to_string(&inc.matched_keywords).unwrap_or_else(|_| "[]".to_string());
        let id_json =
            serde_json::to_string(&inc.identified_names).unwrap_or_else(|_| "[]".to_string());
        let tk_json =
            serde_json::to_string(&inc.talking_cue_names).unwrap_or_else(|_| "[]".to_string());
        self.conn.execute(
            "INSERT OR REPLACE INTO speaker_trace_incidents
             (id, timestamp, matched_keywords_json, snippet, screenshot_path, identified_names_json, talking_cue_names_json, ai_summary, provider, error, world_name, location)
             VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?)",
            params![
                inc.id,
                inc.timestamp,
                kw_json,
                inc.snippet,
                inc.screenshot_path,
                id_json,
                tk_json,
                inc.ai_summary,
                inc.provider,
                inc.error,
                inc.world_name,
                inc.location
            ],
        )?;
        Ok(())
    }

    pub fn list_speaker_trace_incidents(&self, limit: usize) -> Vec<SpeakerTraceIncident> {
        let mut stmt = match self.conn.prepare(
            "SELECT id, timestamp, matched_keywords_json, snippet, screenshot_path, identified_names_json, talking_cue_names_json, ai_summary, provider, error, world_name, location
             FROM speaker_trace_incidents
             ORDER BY timestamp DESC
             LIMIT ?",
        ) {
            Ok(s) => s,
            Err(_) => return Vec::new(),
        };
        stmt.query_map(params![limit as i64], |r| {
            let kj: String = r.get(2)?;
            let ij: String = r.get(5)?;
            let tj: String = r.get(6)?;
            Ok(SpeakerTraceIncident {
                id: r.get(0)?,
                timestamp: r.get(1)?,
                matched_keywords: serde_json::from_str(&kj).unwrap_or_default(),
                snippet: r.get(3)?,
                screenshot_path: r.get(4)?,
                identified_names: serde_json::from_str(&ij).unwrap_or_default(),
                talking_cue_names: serde_json::from_str(&tj).unwrap_or_default(),
                ai_summary: r.get(7)?,
                provider: r.get(8)?,
                error: r.get(9)?,
                world_name: r.get(10)?,
                location: r.get(11)?,
            })
        })
        .map(|rows| rows.flatten().collect())
        .unwrap_or_default()
    }

    pub fn clear_speaker_trace_incidents(&self) {
        let _ = self.conn.execute("DELETE FROM speaker_trace_incidents", []);
    }

    pub fn get_user_common_avatars(
        &self,
        user_key: &str,
        user_id: Option<&str>,
        display_name: &str,
        limit: usize,
    ) -> Vec<UserCommonAvatar> {
        let uid_low = user_id.unwrap_or("").trim().to_ascii_lowercase();
        let dn_low = display_name.trim().to_ascii_lowercase();
        let uk_low = user_key.trim().to_ascii_lowercase();
        let dn_match = if dn_low.is_empty() { uk_low.clone() } else { dn_low };
        let mut stmt = match self.conn.prepare(
            "SELECT avatar_name, MAX(author_name), MAX(avatar_id), COUNT(*) AS cnt, MAX(timestamp) AS last_ts
             FROM avatar_history
             WHERE (
                (? != '' AND lower(COALESCE(wearer_user_id, '')) = ?)
                OR (? != '' AND lower(COALESCE(wearer_display_name, '')) = ?)
             )
             GROUP BY lower(avatar_name)
             ORDER BY cnt DESC, last_ts DESC
             LIMIT ?",
        ) {
            Ok(s) => s,
            Err(_) => return Vec::new(),
        };
        stmt.query_map(
            params![uid_low, uid_low, dn_match, dn_match, limit as i64],
            |r| {
                Ok(UserCommonAvatar {
                    avatar_name: r.get(0)?,
                    author_name: r.get(1)?,
                    avatar_id: r.get(2)?,
                    wear_count: r.get(3)?,
                    last_seen_ms: r.get(4)?,
                })
            },
        )
        .map(|rows| rows.flatten().collect())
        .unwrap_or_default()
    }

    pub fn get_user_last_seen_detail(
        &self,
        user_key: &str,
        user_id: Option<&str>,
        display_name: &str,
    ) -> Option<UserLastSeenDetail> {
        let uk_low = user_key.trim().to_ascii_lowercase();
        let uid_low = user_id.unwrap_or("").trim().to_ascii_lowercase();
        let dn_low = display_name.trim().to_ascii_lowercase();

        let enc = self.get_encounter(user_key).ok().flatten().or_else(|| {
            if !uid_low.is_empty() {
                self.get_encounter(&uid_low).ok().flatten()
            } else {
                None
            }
        });

        let latest_part: Option<(String, String, Option<String>, i64)> = self
            .conn
            .query_row(
                "SELECT instance_history_id, location, world_name, COALESCE(left_at, joined_at) as ts
                 FROM instance_participants
                 WHERE lower(user_key) = ?
                    OR (? != '' AND lower(COALESCE(user_id, '')) = ?)
                    OR (? != '' AND lower(display_name) = ?)
                 ORDER BY ts DESC
                 LIMIT 1",
                params![uk_low, uid_low, uid_low, dn_low, dn_low],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)),
            )
            .optional()
            .unwrap_or(None);

        let mut co_players: Vec<(Option<String>, String, Option<String>)> = Vec::new();
        if let Some((ref inst_id, _, _, _)) = latest_part {
            if let Ok(mut stmt) = self.conn.prepare(
                "SELECT user_id, display_name, last_avatar_name
                 FROM instance_participants
                 WHERE instance_history_id = ?
                   AND lower(user_key) != ?
                   AND (? = '' OR lower(COALESCE(user_id, '')) != ?)
                 ORDER BY dwell_seconds DESC, joined_at ASC
                 LIMIT 30",
            ) {
                if let Ok(rows) = stmt.query_map(params![inst_id, uk_low, uid_low, uid_low], |r| {
                    Ok((r.get(0)?, r.get(1)?, r.get(2)?))
                }) {
                    co_players = rows.flatten().collect();
                }
            }
        }

        if enc.is_none() && latest_part.is_none() {
            return None;
        }
        let world_name = latest_part
            .as_ref()
            .and_then(|p| p.2.clone())
            .or_else(|| enc.as_ref().and_then(|e| e.last_world_name.clone()));
        let location = latest_part
            .as_ref()
            .map(|p| p.1.clone())
            .or_else(|| enc.as_ref().and_then(|e| e.last_world_id.clone()));
        let last_seen_ms = latest_part
            .as_ref()
            .map(|p| p.3)
            .unwrap_or_else(|| enc.as_ref().map(|e| e.last_seen).unwrap_or(0));
        Some(UserLastSeenDetail {
            world_name,
            location,
            last_seen_ms,
            first_seen_ms: enc.as_ref().map(|e| e.first_seen).unwrap_or(last_seen_ms),
            encounter_count: enc.as_ref().map(|e| e.encounter_count).unwrap_or(1),
            total_seconds: enc.as_ref().map(|e| e.total_seconds).unwrap_or(0),
            co_players,
        })
    }

    pub fn get_cached_profile_detail(&self, user_id: &str) -> Option<CachedUserProfileDetail> {
        self.conn
            .query_row(
                "SELECT display_name, bio, status_description, pronouns, trust_rank, account_created_at, last_platform, age_verified, is_vrc_plus, thumbnail_url, updated_at
                 FROM player_profile_snapshots
                 WHERE lower(user_id) = lower(?)",
                params![user_id],
                |r| {
                    Ok(CachedUserProfileDetail {
                        display_name: r.get(0)?,
                        bio: r.get(1)?,
                        status_description: r.get(2)?,
                        pronouns: r.get(3)?,
                        trust_rank: r.get(4)?,
                        account_created_at: r.get(5)?,
                        last_platform: r.get(6)?,
                        age_verified: r.get::<_, i64>(7).unwrap_or(0) != 0,
                        is_vrc_plus: r.get::<_, i64>(8).unwrap_or(0) != 0,
                        thumbnail_url: r.get(9)?,
                        updated_at: r.get(10)?,
                    })
                },
            )
            .optional()
            .unwrap_or(None)
    }
}
