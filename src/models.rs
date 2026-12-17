use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

fn default_true() -> bool {
    true
}
fn default_50() -> i32 {
    50
}
fn default_3() -> u8 {
    3
}
fn default_100() -> u8 {
    100
}
fn default_12() -> u64 {
    12
}
fn default_5() -> u64 {
    5
}
fn default_45() -> u64 {
    45
}
fn default_90() -> u64 {
    90
}
fn default_8() -> u64 {
    8
}
fn default_42069() -> u16 {
    42069
}
fn default_9000() -> u16 {
    9000
}
fn default_9002() -> u16 {
    9002
}
fn default_35() -> u8 {
    35
}
fn default_75_u8() -> u8 {
    75
}
fn default_45_u8() -> u8 {
    45
}
fn default_8_u8() -> u8 {
    8
}
fn default_40_u32() -> u32 {
    40
}
fn default_balanced_str() -> String {
    "balanced".to_string()
}
fn default_localhost() -> String {
    "127.0.0.1".to_string()
}
fn default_popup_pos() -> String {
    "top-right".to_string()
}
fn default_high_str() -> String {
    "high".to_string()
}
fn default_disabled_str() -> String {
    "disabled".to_string()
}
fn default_vrc_log_dir() -> String {
    if let Ok(user_profile) = std::env::var("USERPROFILE") {
        format!(r"{}\AppData\LocalLow\VRChat\VRChat", user_profile)
    } else if let Ok(local_app) = std::env::var("LOCALAPPDATA") {
        format!(r"{}\..\LocalLow\VRChat\VRChat", local_app)
    } else {
        String::new()
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum NoteEntityType {
    User,
    Group,
    Avatar,
    World,
}

impl NoteEntityType {
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::User => "user",
            Self::Group => "group",
            Self::Avatar => "avatar",
            Self::World => "world",
        }
    }

    pub fn from_str(s: &str) -> Self {
        match s.trim().to_ascii_lowercase().as_str() {
            "group" => Self::Group,
            "avatar" => Self::Avatar,
            "world" => Self::World,
            _ => Self::User,
        }
    }

    pub fn label(&self) -> &'static str {
        match self {
            Self::User => "User",
            Self::Group => "Group",
            Self::Avatar => "Avatar",
            Self::World => "World",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Severity {
    Trusted,
    Info,
    Warning,
    High,
    Critical,
}

impl Severity {
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::Critical => "critical",
            Self::High => "high",
            Self::Warning => "warning",
            Self::Info => "info",
            Self::Trusted => "trusted",
        }
    }

    pub fn from_str(s: &str) -> Self {
        match s.trim().to_ascii_lowercase().as_str() {
            "critical" | "danger" => Self::Critical,
            "high" => Self::High,
            "warning" | "elevated" => Self::Warning,
            "trusted" | "safe" | "vip" => Self::Trusted,
            _ => Self::Info,
        }
    }

    pub fn label(&self) -> &'static str {
        match self {
            Self::Critical => "Critical",
            Self::High => "High",
            Self::Warning => "Warning",
            Self::Info => "Info",
            Self::Trusted => "Trusted",
        }
    }

    pub fn weight(&self) -> i32 {
        match self {
            Self::Critical => 80,
            Self::High => 60,
            Self::Warning => 40,
            Self::Info => 20,
            Self::Trusted => 10,
        }
    }
}

pub fn compute_priority_score(priority: u8, severity: Severity, extra_score: i32) -> i32 {
    let prio = priority.clamp(1, 5) as i32;
    let base = (6 - prio) * 100;
    base + severity.weight() + extra_score.clamp(0, 99)
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AlertCategoryToggles {
    #[serde(default = "default_true")]
    pub watchlist: bool,
    #[serde(default = "default_true")]
    pub watchlist_online: bool,
    #[serde(default = "default_true")]
    pub flagged_group: bool,
    #[serde(default = "default_true")]
    pub associate_link: bool,
    #[serde(default = "default_true")]
    pub stalker: bool,
    #[serde(default = "default_true")]
    pub profile_change: bool,
    #[serde(default = "default_true")]
    pub moderation: bool,
    #[serde(default = "default_true")]
    pub automod: bool,
    #[serde(default = "default_true")]
    pub vtk: bool,
    #[serde(default = "default_true")]
    pub instance_guard: bool,
    #[serde(default = "default_true")]
    pub crash_forensic: bool,
    #[serde(default = "default_true")]
    pub notes_join: bool,
    #[serde(default = "default_true")]
    pub tag_join: bool,
    #[serde(default = "default_true")]
    pub keyword_alert: bool,
    #[serde(default = "default_true")]
    pub new_account: bool,
    #[serde(default = "default_true")]
    pub multi_account: bool,
    #[serde(default = "default_true")]
    pub ai_avatar_risk: bool,
    #[serde(default = "default_true")]
    pub bot_raid: bool,
    #[serde(default = "default_true")]
    pub concerning_profile: bool,
    #[serde(default = "default_true")]
    pub system: bool,
}

impl Default for AlertCategoryToggles {
    fn default() -> Self {
        Self {
            watchlist: true,
            watchlist_online: true,
            flagged_group: true,
            associate_link: true,
            stalker: true,
            profile_change: true,
            moderation: true,
            automod: true,
            vtk: true,
            instance_guard: true,
            crash_forensic: true,
            notes_join: true,
            tag_join: true,
            keyword_alert: true,
            new_account: true,
            multi_account: true,
            ai_avatar_risk: true,
            bot_raid: true,
            concerning_profile: true,
            system: true,
        }
    }
}

impl AlertCategoryToggles {
    pub fn is_enabled(&self, cat: &str) -> bool {
        match cat {
            "watchlist" => self.watchlist,
            "watchlist_online" => self.watchlist_online,
            "flagged_group" => self.flagged_group,
            "associate_link" => self.associate_link,
            "stalker" => self.stalker,
            "profile_change" => self.profile_change,
            "moderation" => self.moderation,
            "automod" => self.automod,
            "vtk" => self.vtk,
            "instance_guard" => self.instance_guard,
            "crash_forensic" => self.crash_forensic,
            "notes_join" => self.notes_join,
            "tag_join" => self.tag_join,
            "keyword_alert" => self.keyword_alert,
            "new_account" => self.new_account,
            "multi_account" => self.multi_account,
            "ai_avatar_risk" => self.ai_avatar_risk,
            "bot_raid" => self.bot_raid,
            "concerning_profile" => self.concerning_profile,
            "system" => self.system,
            _ => true,
        }
    }

    pub fn set_watchlist_only(&mut self) {
        self.watchlist = true;
        self.watchlist_online = true;
        self.notes_join = true;
        self.tag_join = true;
        self.keyword_alert = true;
        self.new_account = false;
        self.multi_account = true;
        self.ai_avatar_risk = true;
        self.bot_raid = true;
        self.concerning_profile = true;
        self.flagged_group = false;
        self.associate_link = false;
        self.stalker = false;
        self.profile_change = false;
        self.moderation = false;
        self.automod = false;
        self.vtk = false;
        self.instance_guard = false;
        self.crash_forensic = false;
        self.system = true;
    }

    pub fn set_all(&mut self, val: bool) {
        self.watchlist = val;
        self.watchlist_online = val;
        self.flagged_group = val;
        self.associate_link = val;
        self.stalker = val;
        self.profile_change = val;
        self.moderation = val;
        self.automod = val;
        self.vtk = val;
        self.instance_guard = val;
        self.crash_forensic = val;
        self.notes_join = val;
        self.tag_join = val;
        self.keyword_alert = val;
        self.new_account = val;
        self.multi_account = val;
        self.ai_avatar_risk = val;
        self.bot_raid = val;
        self.concerning_profile = val;
        self.system = true;
    }
}

/// Custom color-coded tag definition reusable across Watchlist, Notes, Users, Groups, Avatars, and Worlds.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CustomTag {
    pub id: String,
    pub name: String,
    pub color: String,
    #[serde(default)]
    pub description: String,
    #[serde(default = "default_3")]
    pub default_priority: u8,
    #[serde(default)]
    pub alert_on_join: bool,
    #[serde(default)]
    pub created_at: i64,
}

/// Direct entity tag attachment (lets you tag any User/Group/Avatar/World cleanly with Custom Tags).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct EntityTagRecord {
    pub id: String,
    pub entity_type: NoteEntityType,
    pub entity_id: String,
    pub entity_name: String,
    pub tag_name: String,
    pub color: String,
    pub created_at: i64,
}

/// Unified persistent note attachable to any user (usr_... or display name), group, avatar, or world.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PersistentNote {
    pub id: String,
    pub entity_type: NoteEntityType,
    pub entity_id: String,
    pub entity_name: String,
    pub category_tag: String,
    pub severity: Severity,
    pub content: String,
    pub pinned: bool,
    pub show_on_join: bool,
    pub created_at: i64,
    pub updated_at: i64,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct AutoShieldFlags {
    #[serde(default)]
    pub hide_avatar: bool,
    #[serde(default)]
    pub mute_voice: bool,
    #[serde(default)]
    pub mute_chat: bool,
    #[serde(default)]
    pub interact_off: bool,
    #[serde(default)]
    pub block_user: bool,
}

impl AutoShieldFlags {
    pub fn any_enabled(&self) -> bool {
        self.hide_avatar || self.mute_voice || self.mute_chat || self.interact_off || self.block_user
    }

    pub fn active_api_types(&self) -> Vec<&'static str> {
        let mut out = Vec::new();
        if self.block_user {
            out.push("block");
            return out;
        }
        if self.hide_avatar {
            out.push("hideAvatar");
        }
        if self.mute_voice {
            out.push("mute");
        }
        if self.mute_chat {
            out.push("muteChat");
        }
        if self.interact_off {
            out.push("interactOff");
        }
        out
    }

    pub fn summary_labels(&self) -> Vec<&'static str> {
        let mut out = Vec::new();
        if self.hide_avatar {
            out.push("Hide Avi");
        }
        if self.mute_voice {
            out.push("Mute Voice");
        }
        if self.mute_chat {
            out.push("Mute Chat");
        }
        if self.interact_off {
            out.push("No Interact");
        }
        if self.block_user {
            out.push("Block");
        }
        out
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct UserShieldOverride {
    pub user_id: String,
    pub display_name: String,
    pub flags: AutoShieldFlags,
    pub updated_at: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct WatchlistEntry {
    pub id: String,
    pub entity_type: String, // "user" | "group" | "keyword" | "avatar" | "world"
    pub target_value: String,
    pub display_name: String,
    pub severity: Severity,
    pub priority: u8, // 1..=5
    pub tags: Vec<String>,
    pub notes: String,
    #[serde(default = "default_true")]
    pub alert_on_join: bool,
    #[serde(default = "default_true")]
    pub alert_on_online: bool,
    #[serde(default)]
    pub alert_on_offline: bool,
    #[serde(default = "default_true")]
    pub sound_enabled: bool,
    #[serde(default = "default_true")]
    pub tts_enabled: bool,
    #[serde(default)]
    pub silent: bool,
    #[serde(default)]
    pub auto_shield: AutoShieldFlags,
    #[serde(default = "default_unknown")]
    pub last_known_state: String, // "in_instance" | "online" | "active" | "offline" | "unknown"
    #[serde(default)]
    pub last_known_location: Option<String>,
    #[serde(default)]
    pub last_status_change: Option<i64>,
    pub created_at: i64,
    pub updated_at: i64,
}

pub fn default_unknown() -> String {
    "unknown".to_string()
}

impl WatchlistEntry {
    pub fn is_ban_evader_branched(&self) -> bool {
        self.tags
            .iter()
            .any(|t| t.eq_ignore_ascii_case("BanEvaderBranch"))
    }

    pub fn set_ban_evader_branch(&mut self, enable: bool) {
        self.tags
            .retain(|t| !t.eq_ignore_ascii_case("BanEvaderBranch"));
        if enable {
            self.tags.push("BanEvaderBranch".to_string());
        }
    }

    pub fn branch_aliases(&self) -> Vec<String> {
        self.tags
            .iter()
            .filter_map(|t| t.strip_prefix("alias:").or_else(|| t.strip_prefix("ALIAS:")))
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty())
            .collect()
    }

    pub fn set_branch_aliases(&mut self, aliases: Vec<String>) {
        self.tags
            .retain(|t| !(t.starts_with("alias:") || t.starts_with("ALIAS:")));
        for a in aliases {
            let c = a.trim();
            if !c.is_empty() {
                let tag = format!("alias:{}", c);
                if !self.tags.iter().any(|x| x.eq_ignore_ascii_case(&tag)) {
                    self.tags.push(tag);
                }
            }
        }
    }

    pub fn visible_tags(&self) -> Vec<&str> {
        self.tags
            .iter()
            .map(|s| s.as_str())
            .filter(|t| {
                !(t.starts_with("alias:")
                    || t.starts_with("ALIAS:")
                    || t.eq_ignore_ascii_case("BanEvaderBranch"))
            })
            .collect()
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct WatchlistSubscription {
    pub id: String,
    pub name: String,
    pub source_url: String,
    pub mode: String, // "merge" | "skip_existing"
    pub enabled: bool,
    pub last_synced_at: Option<i64>,
    pub last_count: Option<i64>,
    pub last_error: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct EncounterRecord {
    pub user_key: String,
    pub user_id: Option<String>,
    pub display_name: String,
    pub first_seen: i64,
    pub last_seen: i64,
    pub encounter_count: i64,
    pub total_seconds: i64,
    pub last_world_id: Option<String>,
    pub last_world_name: Option<String>,
    pub last_avatar_name: Option<String>,
    pub notes: String,
    #[serde(default)]
    pub trust_rank: Option<String>,
    #[serde(default)]
    pub account_created_at: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CoInstanceLink {
    pub other_key: String,
    pub other_user_id: Option<String>,
    pub other_display_name: String,
    pub shared_instances: i64,
    pub last_shared_at: i64,
    pub last_world_name: Option<String>,
}

/// Multi-person recurring co-instance cluster (3+ people appearing together across multiple instances).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CoInstanceCluster {
    pub members: Vec<(String, String)>, // (user_id_or_key, display_name)
    pub shared_instances: i64,
    pub last_shared_at: i64,
    pub sample_worlds: Vec<String>,
}

/// Shared instance visit record showing who else was in the room with a user.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SharedInstanceRecord {
    pub instance_history_id: String,
    pub world_name: String,
    pub joined_at: i64,
    pub others: Vec<String>,
}

/// Multi-place & multi-day recurring co-traveler link built from historical instance database.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MultiPlaceLink {
    pub other_key: String,
    pub other_user_id: Option<String>,
    pub other_display_name: String,
    pub shared_instances: i64,
    pub distinct_worlds: i64,
    pub distinct_days: i64,
    pub last_shared_at: i64,
    pub sample_worlds: Vec<String>,
}

/// Historical online presence log row (tracks when users are online, in what worlds, and time-of-day).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct OnlinePresenceEntry {
    pub id: String,
    pub user_id: String,
    pub display_name: String,
    pub state: String, // "online" | "active" | "offline" | "in_instance"
    pub world_id: Option<String>,
    pub world_name: Option<String>,
    pub location: Option<String>,
    pub hour_of_day: u8,
    pub day_of_week: u8, // 0=Mon..6=Sun
    pub timestamp: i64,
}

/// Historical schedule & co-online profile for a user built from `online_presence_logs` & `instance_participants`.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct UserActivityProfile {
    pub user_key: String,
    pub display_name: String,
    pub total_samples: i64,
    pub distinct_worlds: i64,
    pub distinct_days: i64,
    pub peak_hours: Vec<u8>,
    pub peak_days: Vec<String>,
    pub hourly_histogram: [i64; 24],
    #[serde(default)]
    pub weekday_hour_grid: [[u32; 24]; 7],
    pub last_online_at: Option<i64>,
    pub co_online_peers: Vec<(String, String, i64)>, // (user_id, display_name, times_online_together)
}

/// Local deterministic multi-account / alt / repeat-offender pattern match.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AltPatternMatch {
    pub matched_user_id: Option<String>,
    pub matched_display_name: String,
    pub is_flagged_offender: bool,
    pub reasons: Vec<String>,
    pub confidence_level: String, // "High" | "Medium" | "Low"
}

/// Cross-account link via exact avatar, similar/variant avatar stem, or shared avatar uploader.
#[derive(Debug, Clone)]
pub struct AvatarCrossLink {
    pub user_id: Option<String>,
    pub display_name: String,
    pub avatar_name: String,
    pub author_name: Option<String>,
    pub link_kind: String, // "exact_avatar" | "same_uploader" | "similar_avatar"
    pub count: i64,
}

/// Cached SQLite profile snapshot used for sub-millisecond hydration on player join.
#[derive(Debug, Clone)]
pub struct CachedProfileSnapshot {
    pub bio: Option<String>,
    pub status_description: Option<String>,
    pub pronouns: Option<String>,
    pub trust_rank: Option<String>,
    pub account_created_at: Option<String>,
    pub last_platform: Option<String>,
    pub age_verified: bool,
    pub is_vrc_plus: bool,
    pub thumbnail_url: Option<String>,
    pub updated_at: i64,
}

#[derive(Debug, Clone)]
pub struct LastInstanceMemory {
    pub location: String,
    pub world_id: String,
    pub world_name: Option<String>,
    pub ended_at: i64,
    pub disconnect_reason: String,
    pub restored_from_db: bool,
    pub players: Vec<LivePlayer>,
}

/// Cached Gemini / Custom AI lookup report (Avatar check or New Account / Alt Pattern background check).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AiIntelReport {
    pub id: String,
    pub report_type: String, // "avatar_check" | "account_bg_check"
    pub target_key: String,
    pub target_label: String,
    pub provider: String, // "gemini" | "custom_openai"
    pub model: String,
    pub verdict: String, // "SAFE" | "HEAVY_FX" | "CRASHER_RISK" | "SUSPICIOUS" | "POSSIBLE_ALT" | "REPEAT_OFFENDER_PATTERN" | "UNKNOWN"
    pub summary: String,
    #[serde(default)]
    pub findings: Vec<String>,
    #[serde(default)]
    pub matched_variants: Vec<String>,
    #[serde(default)]
    pub sources: Vec<String>,
    pub timestamp: i64,
}

/// Enriched offline/online intelligence bundle for Watchlist cards & expanded details.
#[derive(Debug, Clone, Default)]
pub struct WatchlistCardIntel {
    pub user_id: Option<String>,
    pub display_name: String,
    pub is_online: bool,
    pub is_in_instance: bool,
    pub is_friend: bool,
    pub trust_rank: Option<String>,
    pub account_age_days: Option<i64>,
    pub encounter_count: i64,
    pub last_avatar_name: Option<String>,
    pub groups: Vec<PlayerGroupSummary>,
    pub mutual_friends: Vec<MutualEntityRef>,
    pub mutual_groups: Vec<MutualEntityRef>,
    pub associate_links: Vec<AssociateLink>,
    pub co_links: Vec<CoInstanceLink>,
    pub co_clusters: Vec<CoInstanceCluster>,
    pub shared_instances: Vec<SharedInstanceRecord>,
    pub notes: Vec<PersistentNote>,
    pub entity_tags: Vec<EntityTagRecord>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AlertRecord {
    pub id: String,
    pub timestamp: i64,
    pub category: String,
    pub severity: Severity,
    #[serde(default = "default_3")]
    pub priority: u8,
    #[serde(default = "default_50")]
    pub priority_score: i32,
    pub title: String,
    pub message: String,
    pub user_id: Option<String>,
    pub display_name: Option<String>,
    pub world_name: Option<String>,
    #[serde(default)]
    pub location: Option<String>,
    pub note_preview: Option<String>,
    #[serde(default)]
    pub tags: Vec<String>,
    #[serde(default)]
    pub evidence: Vec<String>,
    pub acknowledged: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct InstanceHistoryRecord {
    pub id: String,
    pub location: String,
    pub world_id: String,
    pub world_name: String,
    pub joined_at: i64,
    pub left_at: Option<i64>,
    pub duration_seconds: i64,
    pub peak_players: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct InstanceParticipantRecord {
    pub id: String,
    pub instance_history_id: String,
    pub location: String,
    pub world_id: String,
    pub world_name: Option<String>,
    pub user_key: String,
    pub user_id: Option<String>,
    pub display_name: String,
    pub joined_at: i64,
    pub left_at: Option<i64>,
    pub dwell_seconds: i64,
    pub status: String, // "present" | "left" | "kicked" | "banned" | "warned"
    pub left_reason: Option<String>,
    pub last_avatar_name: Option<String>,
    #[serde(default)]
    pub trust_rank: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct InstanceActionLog {
    pub id: String,
    pub instance_history_id: Option<String>,
    pub timestamp: i64,
    pub category: String,
    pub action_type: String,
    pub world_name: Option<String>,
    pub location: Option<String>,
    pub actor_user_id: Option<String>,
    pub actor_display_name: Option<String>,
    pub target_user_id: Option<String>,
    pub target_display_name: Option<String>,
    pub detail: String,
    pub severity: Severity,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AvatarHistoryRecord {
    pub id: String,
    pub timestamp: i64,
    pub avatar_id: Option<String>,
    pub avatar_name: String,
    pub author_name: Option<String>,
    pub wearer_display_name: Option<String>,
    pub wearer_user_id: Option<String>,
    pub size_mb: Option<f64>,
    pub particle_systems: Option<i64>,
    pub colliders: Option<i64>,
    #[serde(default)]
    pub audio_sources: Option<i64>,
    #[serde(default)]
    pub perf_rank: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LocalFavoriteItem {
    pub id: String,
    pub fav_type: String, // "avatar" | "world" | "player"
    pub target_id: String,
    pub name: String,
    pub author_name: Option<String>,
    pub folder: String,
    #[serde(default)]
    pub thumbnail_url: Option<String>,
    pub notes: String,
    pub created_at: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CrashSnapshot {
    pub id: String,
    pub timestamp: i64,
    pub world_id: Option<String>,
    pub world_name: Option<String>,
    pub reason: String,
    pub recent_joiners: Vec<String>,
    pub recent_telemetry: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum AuthStatus {
    LoggedOut,
    Requires2FA,
    Authenticated,
    Error,
}

impl Default for AuthStatus {
    fn default() -> Self {
        Self::LoggedOut
    }
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct AuthSessionState {
    pub status: AuthStatus,
    pub two_factor_methods: Vec<String>,
    pub error: Option<String>,
    pub user_id: Option<String>,
    pub display_name: Option<String>,
    pub username: Option<String>,
    pub status_text: Option<String>,
    pub status_description: Option<String>,
    pub bio: Option<String>,
    pub user_icon: Option<String>,
    pub is_vrc_plus: bool,
    pub pipeline_connected: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DeviceLoginInfo {
    pub device_code: String,
    pub user_code: String,
    pub verification_url: String,
    pub interval_secs: u64,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct VrcServerStatus {
    pub indicator: String, // "none" | "minor" | "major" | "critical"
    pub description: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct VrcWorldDetail {
    pub id: String,
    pub name: String,
    pub author_id: String,
    pub author_name: String,
    pub description: String,
    pub capacity: i64,
    pub recommended_capacity: i64,
    pub occupants: i64,
    pub visits: i64,
    pub favorites: i64,
    pub release_status: String,
    pub tags: Vec<String>,
    pub is_pc: bool,
    pub is_quest: bool,
    pub thumbnail_url: Option<String>,
    pub updated_at: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PlayerGroupSummary {
    pub id: String,
    pub name: String,
    pub short_code: Option<String>,
    pub discriminator: Option<String>,
    pub member_count: Option<i64>,
    pub icon_url: Option<String>,
    pub is_representing: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MutualEntityRef {
    pub id: String,
    pub name: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PlayerDetailProfile {
    pub user_id: String,
    pub display_name: String,
    pub bio: Option<String>,
    pub bio_links: Vec<String>,
    pub status: Option<String>,
    pub status_description: Option<String>,
    pub pronouns: Option<String>,
    pub trust_rank: String,
    pub account_created_at: Option<String>,
    pub account_age_days: Option<i64>,
    pub last_login: Option<String>,
    pub last_platform: Option<String>,
    pub is_vrc_plus: bool,
    pub age_verified: bool,
    pub is_friend: bool,
    pub user_icon: Option<String>,
    pub thumbnail_url: Option<String>,
    pub location: Option<String>,
    pub world_name: Option<String>,
    pub mutual_friends_count: Option<i64>,
    pub mutual_groups_count: Option<i64>,
    pub mutual_friends: Vec<MutualEntityRef>,
    pub mutual_groups: Vec<MutualEntityRef>,
    pub groups: Vec<PlayerGroupSummary>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AssociateLink {
    pub watchlist_entry_id: String,
    pub target_user_id: Option<String>,
    pub target_display_name: String,
    pub priority: u8,
    pub severity: Severity,
    pub relation_type: String, // "direct_friend" | "shared_group" | "shared_mutual_friend" | "shared_mutual_group" | "co_instance"
    pub detail: String,
    pub shared_items: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct InstanceGroupMemberSummary {
    pub user_key: String,
    pub user_id: Option<String>,
    pub display_name: String,
    pub is_friend: bool,
    pub is_representing: bool,
    pub flagged: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct InstanceGroupDigest {
    pub group_id: String,
    pub name: String,
    pub short_code: Option<String>,
    pub member_count: Option<i64>,
    pub note: String,
    pub watchlist_match: Option<WatchlistEntry>,
    pub tags: Vec<EntityTagRecord>,
    pub members_in_instance: Vec<InstanceGroupMemberSummary>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct VrcFriend {
    pub id: String,
    pub display_name: String,
    pub state: String, // "online" | "active" | "offline"
    pub status: Option<String>,
    pub status_description: Option<String>,
    pub location: Option<String>,
    pub world_id: Option<String>,
    pub instance_id: Option<String>,
    pub world_name: Option<String>,
    pub trust_rank: String,
    pub thumbnail_url: Option<String>,
    pub last_login: Option<String>,
    pub bio: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SocialFeedEntry {
    pub id: String,
    pub timestamp: i64,
    pub feed_type: String, // "gps" | "online" | "offline" | "active" | "status" | "avatar"
    pub user_id: String,
    pub display_name: String,
    pub world_name: Option<String>,
    pub location: Option<String>,
    pub detail: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct FriendLogEntry {
    pub id: String,
    pub timestamp: i64,
    pub log_type: String, // "friend-added" | "friend-removed" | "display-name-changed" | "trust-rank-changed"
    pub user_id: String,
    pub display_name: String,
    pub previous_value: Option<String>,
    pub new_value: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct VrcNotificationItem {
    pub id: String,
    pub created_at: String,
    pub notif_type: String,
    pub sender_user_id: Option<String>,
    pub sender_username: Option<String>,
    pub message: Option<String>,
    pub world_id: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct VrcFavoriteItem {
    pub id: String,
    pub fav_type: String,
    pub favorite_id: String,
    pub tags: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct VrcPlayerModeration {
    pub id: String,
    pub mod_type: String, // "block" | "mute" | "hideAvatar"
    pub target_user_id: String,
    pub target_display_name: String,
    pub created: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ManagedGroupSummary {
    pub id: String,
    pub name: String,
    pub short_code: Option<String>,
    pub discriminator: Option<String>,
    pub member_count: Option<i64>,
    pub owner_id: Option<String>,
    pub is_owner: bool,
    pub my_role_names: Vec<String>,
    pub my_permissions: Vec<String>,
    #[serde(default)]
    pub join_state: Option<String>,
}

impl ManagedGroupSummary {
    pub fn has_perm(&self, perm: &str) -> bool {
        self.is_owner
            || self
                .my_permissions
                .iter()
                .any(|p| p == "*" || p.eq_ignore_ascii_case(perm))
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct GroupInstanceItem {
    pub location: String,
    pub instance_id: String,
    pub world_id: String,
    pub world_name: Option<String>,
    pub user_count: Option<i64>,
    pub age_gate: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct GroupAuditEntry {
    pub id: String,
    pub created_at: String,
    pub event_type: String,
    pub actor_id: Option<String>,
    pub actor_display_name: Option<String>,
    pub target_id: Option<String>,
    pub target_display_name: Option<String>,
    pub description: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct GroupBanEntry {
    pub id: String,
    pub user_id: String,
    pub display_name: String,
    pub reason: Option<String>,
    pub created_at: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct GroupMemberScanRow {
    pub user_id: String,
    pub display_name: String,
    pub role_names: Vec<String>,
    pub joined_at: Option<String>,
    pub flagged_watchlist: bool,
    pub note_count: usize,
    pub tag_names: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct GroupJoinRequestItem {
    pub user_id: String,
    pub display_name: String,
    pub trust_rank: String,
    pub account_age_days: Option<i64>,
    pub account_created_at: Option<String>,
    pub created_at: Option<String>,
    pub has_4hex: bool,
    pub is_suspect_bot: bool,
    pub reasons: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SleeperBotCluster {
    pub window_label: String,
    pub count: usize,
    pub user_ids: Vec<String>,
    pub display_names: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SuggestedBanEntry {
    pub user_id: Option<String>,
    pub display_name: String,
    pub kick_count: usize,
    pub event_types: Vec<String>,
    pub latest_at: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ProfileChangeRecord {
    pub id: String,
    pub timestamp: i64,
    pub user_id: String,
    pub display_name: String,
    pub field: String,
    pub old_value: String,
    pub new_value: String,
}

fn default_1_u32() -> u32 {
    1
}
fn default_20_u64() -> u64 {
    20
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AutoModRule {
    pub id: String,
    pub name: String,
    pub enabled: bool,
    pub rule_type: String, // "CHAT_KEYWORD" | "KEYWORD_BLOCK" | "MIN_ACCOUNT_AGE" | "MIN_TRUST_RANK" | "AGE_VERIFIED_ONLY" | "WATCHLIST_TAG" | "BOT_RAID_SCORE"
    pub param: String,
    pub action: String, // "NOTIFY_ONLY" | "WARN" | "MUTE" | "HIDE_AVATAR" | "BLOCK" | "KICK" | "BAN"
    #[serde(default)]
    pub osc_reply_enabled: bool,
    #[serde(default)]
    pub osc_reply_template: String,
    #[serde(default = "default_1_u32")]
    pub min_strikes: u32,
    #[serde(default = "default_20_u64")]
    pub cooldown_secs: u64,
    #[serde(default)]
    pub sfx_hotkey_override: String,
    pub created_at: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ModerationIncident {
    pub id: String,
    pub timestamp: i64,
    pub category: String,
    pub category_label: String,
    pub severity: Severity,
    pub user_id: Option<String>,
    pub display_name: String,
    pub world_name: Option<String>,
    pub source: String,
    pub matched_term: String,
    pub snippet: String,
    pub acknowledged: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct KeywordSpeakerCandidate {
    pub user_key: String,
    pub user_id: Option<String>,
    pub display_name: String,
    pub reason: String,
    pub confidence_pct: u8,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct KeywordModerationHit {
    pub id: String,
    pub timestamp: i64,
    pub channel: String,      // "chatbox" | "audio"
    pub source_code: String,  // "ocr_bubble" | "ocr_short" | "ocr_long" | "osc_chatbox_in" | "speaker_audio" | "mic_voice"
    pub source_label: String,
    pub user_key: Option<String>,
    pub user_id: Option<String>,
    pub display_name: String,
    pub matched_keywords: Vec<String>,
    pub snippet: String,
    pub world_id: Option<String>,
    pub world_name: Option<String>,
    pub location: Option<String>,
    pub strike_count: u32,
    pub attribution_method: String,
    pub attribution_confidence: String, // "Confirmed" | "High" | "Likely" | "Unconfirmed"
    pub speaker_candidates: Vec<KeywordSpeakerCandidate>,
    pub acknowledged: bool,
    #[serde(default)]
    pub warned: bool,
    #[serde(default)]
    pub warned_at: Option<i64>,
    #[serde(default)]
    pub rule_names: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ChatMessageRecord {
    pub id: String,
    pub timestamp: i64,
    pub user_key: String,
    pub user_id: Option<String>,
    pub display_name: String,
    pub message: String,
    pub source: String, // "osc_chatbox_in" | "osc_chatbox_out" | "profile_status" | "vrc_notification"
    pub world_name: Option<String>,
    pub location: Option<String>,
    pub moderation_flagged: bool,
    pub outgoing: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct WorldVisitSummary {
    pub world_id: String,
    pub world_name: String,
    pub visit_count: i64,
    pub total_seconds: i64,
    pub last_visited: i64,
}

#[derive(Debug, Clone, Default)]
pub struct AnalyticsBundle {
    pub hourly_encounters: [i64; 24],
    pub hourly_alerts: [i64; 24],
    pub daily_activity: Vec<(String, i64, i64)>, // (YYYY-MM-DD, events, alerts)
    pub top_worlds: Vec<WorldVisitSummary>,
    pub top_encounters: Vec<EncounterRecord>,
}

#[derive(Debug, Clone)]
pub struct ScreenshotEntry {
    pub file_path: String,
    pub file_name: String,
    pub taken_at: i64,
    pub size_bytes: u64,
    pub world_id: Option<String>,
    pub world_name: Option<String>,
    pub author_id: Option<String>,
    pub author_name: Option<String>,
    pub note: Option<String>,
    pub metadata_source: String, // "vrcx" | "xmp" | "none"
    pub players: Vec<MutualEntityRef>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PersonaPreset {
    pub id: String,
    pub name: String,
    pub status: String, // "active" | "join me" | "ask me" | "busy"
    pub status_description: String,
    pub bio: String,
    pub user_icon_url: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CustomOscToggle {
    pub id: String,
    pub label: String,
    pub parameter: String,
    pub value_type: String, // "bool" | "int" | "float"
    pub value_bool: bool,
    pub value_num: f32,
}

/// Factual verifiable flag/signal attached to a player (never fabricated).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct FlagReason {
    pub code: String,
    pub label: String,
    pub severity: Severity,
    pub source_basis: String, // "Watchlist" | "VRChat API" | "VRChat Log" | "Local History"
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct AvatarBundleAnalysis {
    pub file_id: String,
    pub version: u32,
    pub qualifier: Option<String>,
    pub avatar_name: Option<String>,
    pub file_name: Option<String>,
    pub owner_id: Option<String>,
    pub performance_rating: Option<String>,
    pub file_size_bytes: Option<i64>,
    pub polygons: Option<i64>,
    pub particle_systems: Option<i64>,
    pub audio_sources: Option<i64>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LivePlayer {
    pub key: String,
    pub user_id: Option<String>,
    pub display_name: String,
    pub joined_at: i64,
    pub last_seen_at: i64,
    pub is_local_player: bool,
    pub current_avatar_name: Option<String>,
    pub current_avatar_id: Option<String>,
    pub current_avatar_author: Option<String>,
    pub last_avatar_size_mb: Option<f64>,
    pub last_avatar_particles: Option<i64>,
    pub last_avatar_audio_sources: Option<i64>,
    pub last_avatar_colliders: Option<i64>,
    pub avatar_switch_count: u32,
    pub recent_avatar_switches: Vec<i64>,
    pub encounter_count: i64,
    pub total_seen_seconds: i64,
    pub trusted_ignored: bool,
    pub notes: Vec<PersistentNote>,
    pub encounter_note: String,
    pub entity_tags: Vec<EntityTagRecord>,
    pub watchlist_matches: Vec<WatchlistEntry>,
    pub recent_avatar_notice: Option<String>,

    // VRCX / API enriched fields (populated only when authenticated / fetched cleanly)
    pub api_enriched: bool,
    pub trust_rank: Option<String>,
    pub account_created_at: Option<String>,
    pub account_age_days: Option<i64>,
    pub is_friend: bool,
    pub is_staff: bool,
    pub is_utility_bot: bool,
    pub age_verified: bool,
    pub is_vrc_plus: bool,
    pub last_platform: Option<String>,
    pub bio: Option<String>,
    pub status: Option<String>,
    pub status_description: Option<String>,
    pub pronouns: Option<String>,
    pub thumbnail_url: Option<String>,
    pub groups: Vec<PlayerGroupSummary>,
    pub mutual_friends: Vec<MutualEntityRef>,
    pub mutual_groups: Vec<MutualEntityRef>,
    pub mutual_friends_count: Option<i64>,
    pub mutual_groups_count: Option<i64>,
    pub associate_links: Vec<AssociateLink>,
    #[serde(default)]
    pub co_instance_links: Vec<CoInstanceLink>,
    #[serde(default)]
    pub co_clusters: Vec<CoInstanceCluster>,
    #[serde(default)]
    pub multi_place_links: Vec<MultiPlaceLink>,
    #[serde(default)]
    pub activity_profile: Option<UserActivityProfile>,
    #[serde(default)]
    pub alt_pattern_matches: Vec<AltPatternMatch>,
    #[serde(default)]
    pub avatar_ai_report: Option<AiIntelReport>,
    #[serde(default)]
    pub account_ai_report: Option<AiIntelReport>,
    pub flag_reasons: Vec<FlagReason>,
    pub followed_worlds_recent: i64,
    pub profile_change_count: usize,
    pub join_count_this_instance: u32,
    pub rapid_leave_count: u32,

    // Active Per-User VRChat Moderation / Shield Status + Local .vrcset override
    #[serde(default)]
    pub shield_hide_avatar: bool,
    #[serde(default)]
    pub shield_show_avatar: bool,
    #[serde(default)]
    pub shield_muted: bool,
    #[serde(default)]
    pub shield_mute_chat: bool,
    #[serde(default)]
    pub shield_interact_off: bool,
    #[serde(default)]
    pub shield_blocked: bool,
    #[serde(default)]
    pub auto_shield_rule: Option<AutoShieldFlags>,
    #[serde(default)]
    pub bot_risk_score: u8,
    #[serde(default)]
    pub bot_signals: Vec<String>,
    #[serde(default)]
    pub bot_cohort_key: Option<String>,
    #[serde(default)]
    pub bot_lead_score: u8,
    #[serde(default)]
    pub bot_lead_reasons: Vec<String>,
    #[serde(default)]
    pub photon_actor_id: Option<i64>,
}

impl LivePlayer {
    pub fn primary_note_text(&self) -> Option<&str> {
        if let Some(pinned) = self.notes.iter().find(|n| n.pinned && !n.content.trim().is_empty()) {
            return Some(pinned.content.trim());
        }
        if let Some(first) = self.notes.iter().find(|n| !n.content.trim().is_empty()) {
            return Some(first.content.trim());
        }
        let enc = self.encounter_note.trim();
        if !enc.is_empty() {
            return Some(enc);
        }
        if let Some(w) = self.watchlist_matches.iter().find(|w| !w.notes.trim().is_empty()) {
            return Some(w.notes.trim());
        }
        None
    }

    pub fn note_count(&self) -> usize {
        let mut count = self.notes.len();
        if !self.encounter_note.trim().is_empty()
            && !self
                .notes
                .iter()
                .any(|n| n.content.trim().eq_ignore_ascii_case(self.encounter_note.trim()))
        {
            count += 1;
        }
        count
    }

    pub fn highest_severity(&self) -> Option<Severity> {
        let mut max_sev: Option<Severity> = None;
        for w in &self.watchlist_matches {
            if w.severity == Severity::Trusted {
                continue;
            }
            max_sev = Some(max_sev.map_or(w.severity, |m| m.max(w.severity)));
        }
        for f in &self.flag_reasons {
            if f.severity == Severity::Trusted {
                continue;
            }
            max_sev = Some(max_sev.map_or(f.severity, |m| m.max(f.severity)));
        }
        for n in &self.notes {
            if n.severity != Severity::Trusted && n.severity >= Severity::Warning {
                max_sev = Some(max_sev.map_or(n.severity, |m| m.max(n.severity)));
            }
        }
        max_sev
    }
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct InstanceState {
    pub location: Option<String>,
    pub world_id: Option<String>,
    pub instance_id: Option<String>,
    pub world_name: Option<String>,
    pub joined_at: Option<i64>,
    pub local_user_id: Option<String>,
    pub local_display_name: Option<String>,
    pub is_instance_master: bool,
    pub master_name: Option<String>,
    pub active_group_id: Option<String>,
    pub is_age_gated: bool,
}

#[derive(Debug, Clone, Default)]
pub struct ProcessStatus {
    pub vrchat_running: bool,
    pub vrchat_responding: bool,
    pub vrchat_hung_seconds: u64,
    pub vrchat_pid: Option<u32>,
}

#[derive(Debug, Clone, Default)]
pub struct PendingReconnect {
    pub active: bool,
    pub reason: String,
    pub world_id: String,
    pub instance_id: Option<String>,
    pub world_name: String,
    pub location: String,
    pub trigger_at_ms: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct QuickChatPreset {
    pub id: String,
    pub label: String,
    pub category: String,
    pub message: String,
    #[serde(default)]
    pub color: Option<String>,
    #[serde(default)]
    pub hotkey_hint: Option<String>,
}

/// Inserts a new `QuickChatPreset` or updates an existing one in place by `edit_id`.
/// Returns `true` when `presets` was modified.
pub fn upsert_quick_chat_preset(
    presets: &mut Vec<QuickChatPreset>,
    edit_id: Option<&str>,
    label: &str,
    category: &str,
    message: &str,
    color: Option<&str>,
    hotkey_hint: Option<&str>,
) -> bool {
    let clean_label = label.trim();
    let clean_msg = message.trim();
    if clean_label.is_empty() || clean_msg.is_empty() {
        return false;
    }
    let clean_cat = {
        let c = category.trim();
        if c.is_empty() { "Custom" } else { c }
    };
    let eff_color = color
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string);
    let eff_hotkey = hotkey_hint
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string);

    if let Some(eid) = edit_id.map(str::trim).filter(|s| !s.is_empty()) {
        if let Some(existing) = presets.iter_mut().find(|p| p.id == eid) {
            existing.label = clean_label.to_string();
            existing.category = clean_cat.to_string();
            existing.message = clean_msg.to_string();
            existing.color = eff_color;
            if eff_hotkey.is_some() || hotkey_hint.is_some() {
                existing.hotkey_hint = eff_hotkey;
            }
            return true;
        }
    }

    let next_idx = presets.len() + 1;
    let fallback_hk = eff_hotkey.or_else(|| {
        if next_idx <= 9 {
            Some(format!("Key {}", next_idx))
        } else {
            None
        }
    });
    presets.push(QuickChatPreset {
        id: uuid::Uuid::new_v4().to_string(),
        label: clean_label.to_string(),
        category: clean_cat.to_string(),
        message: clean_msg.to_string(),
        color: eff_color,
        hotkey_hint: fallback_hk,
    });
    true
}

/// Deletes a `QuickChatPreset` by `id`, returning `true` if a preset was removed.
pub fn delete_quick_chat_preset(presets: &mut Vec<QuickChatPreset>, id: &str) -> bool {
    let before = presets.len();
    presets.retain(|p| p.id != id);
    presets.len() != before
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct VrcInviteMessage {
    pub id: String,
    pub slot: i32,
    pub message: String,
    pub message_type: String, // "message" | "request" | "response" | "requestResponse"
    pub can_be_updated: bool,
    #[serde(default)]
    pub remaining_cooldown_minutes: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct VrcAvatarModeration {
    pub moderation_type: String,
    pub target_avatar_id: String,
    pub created: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct VrcCalendarEvent {
    pub id: String,
    pub title: String,
    pub category: String,
    pub description: String,
    pub owner_id: String,
    pub starts_at: String,
    pub ends_at: String,
    pub user_followed: bool,
    pub featured: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct VrcBlockedGroup {
    pub id: String,
    pub group_id: String,
    pub name: String,
    pub short_code: Option<String>,
    pub member_count: Option<i64>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct VrcGroupInvite {
    pub id: String,
    pub group_id: String,
    pub name: String,
    pub short_code: Option<String>,
    pub member_count: Option<i64>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct VrcModerationReport {
    pub id: String,
    pub report_type: String,
    pub target_id: String,
    pub target_display_name: Option<String>,
    pub reason: String,
    pub created_at: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct VrcPrintItem {
    pub id: String,
    pub note: Option<String>,
    pub world_name: Option<String>,
    pub author_name: Option<String>,
    pub created_at: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct VrcOwnAvatarItem {
    pub id: String,
    pub name: String,
    pub release_status: String,
    pub tags: Vec<String>,
    pub version: i64,
    pub updated_at: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ResourceLoadEvent {
    pub id: String,
    pub timestamp: i64,
    pub kind: String, // "string_load" | "image_load" | "video_play" | "video_error" | "now_playing"
    pub url: String,
    pub detail: Option<String>,
    pub world_name: Option<String>,
}

fn default_ocr_mode() -> String {
    "vrct_bubble".to_string()
}
fn default_ocr_interval() -> u64 {
    2500
}
fn default_ocr_zoom() -> f32 {
    3.0
}
fn default_ocr_region() -> String {
    "upper_horizon".to_string()
}
fn default_en_us() -> String {
    "en-US".to_string()
}

fn default_stt_engine() -> String {
    "whisper".to_string()
}

fn default_whisper_model_id() -> String {
    "base.en-q5_1".to_string()
}

fn default_whisper_vad_threshold() -> u8 {
    7
}

fn default_whisper_silence_ms() -> u32 {
    850
}

fn default_whisper_threads() -> u8 {
    4
}

fn default_lang_en() -> String {
    "en".to_string()
}

fn default_lang_ja() -> String {
    "ja".to_string()
}

fn default_translate_fmt() -> String {
    "both".to_string()
}

fn default_translate_engine() -> String {
    "free_gtx".to_string()
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AudioDeviceItem {
    pub id: String,
    pub name: String,
    pub is_default: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct WhisperModelStatus {
    pub id: String,
    pub label: String,
    pub filename: String,
    pub language_scope: String, // "English" | "Multilingual (99 langs)"
    pub size_mb: u32,
    pub recommended: bool,
    pub description: String,
    pub installed: bool,
    pub installed_bytes: u64,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct WhisperDownloadProgress {
    pub active: bool,
    pub target_id: Option<String>,
    pub stage: String,
    pub bytes_done: u64,
    pub bytes_total: u64,
    pub percent: f32,
    pub error: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ChatboxSettings {
    #[serde(default = "default_true")]
    pub osc_chatbox_send_sfx: bool,
    #[serde(default = "default_true")]
    pub osc_chatbox_immediate: bool,
    #[serde(default)]
    pub allow_mic_capture: bool,
    #[serde(default)]
    pub stt_mic_enabled: bool,
    #[serde(default)]
    pub stt_speaker_enabled: bool,
    #[serde(default)]
    pub stt_auto_send_mic_osc: bool,
    #[serde(default)]
    pub stt_mic_prefix: String,
    #[serde(default)]
    pub stt_speaker_prefix: String,
    #[serde(default = "default_true")]
    pub stt_moderation_scan: bool,
    #[serde(default = "default_en_us")]
    pub stt_locale: String,
    #[serde(default = "default_stt_engine")]
    pub stt_engine: String, // "whisper" | "windows"
    #[serde(default = "default_whisper_model_id")]
    pub whisper_model_id: String,
    #[serde(default)]
    pub whisper_translate_to_en: bool,
    #[serde(default = "default_whisper_vad_threshold")]
    pub whisper_vad_threshold: u8,
    #[serde(default = "default_whisper_silence_ms")]
    pub whisper_silence_ms: u32,
    #[serde(default = "default_whisper_threads")]
    pub whisper_threads: u8,
    #[serde(default)]
    pub stt_mic_device_id: String, // Empty = Windows Default Mic
    #[serde(default)]
    pub stt_speaker_device_id: String, // Empty = Windows Default Speaker
    // Live Two-Way Translation (VRCT-Style)
    #[serde(default)]
    pub translate_inbound_enabled: bool,
    #[serde(default = "default_lang_en")]
    pub translate_inbound_target: String,
    #[serde(default)]
    pub translate_outbound_enabled: bool,
    #[serde(default = "default_lang_ja")]
    pub translate_outbound_target: String,
    #[serde(default = "default_translate_fmt")]
    pub translate_outbound_format: String, // "both" | "only"
    #[serde(default = "default_translate_engine")]
    pub translate_engine: String, // "free_gtx" | "gemini"
    #[serde(default)]
    pub stt_whisper_url: String,
    #[serde(default)]
    pub chatbox_blacklist_keywords: Vec<String>,
    #[serde(default)]
    pub chatbox_blacklist_users: Vec<(String, String)>,
    // Native Windows Chat OCR (Short-Range + Long-Range + VRCT Bubble Pickup)
    #[serde(default)]
    pub ocr_enabled: bool,
    #[serde(default = "default_ocr_mode")]
    pub ocr_mode: String, // "vrct_bubble" | "short_range" | "long_range"
    #[serde(default = "default_ocr_interval")]
    pub ocr_interval_ms: u64,
    #[serde(default = "default_ocr_zoom")]
    pub ocr_zoom_factor: f32,
    #[serde(default = "default_ocr_region")]
    pub ocr_scope_region: String, // "center" | "upper_horizon" | "wide_horizon" | "left_horizon" | "right_horizon"
    // Unified Keyword Alert Filters (matched across Chat OCR, Audio Hearing, Mic, OSC)
    #[serde(default = "default_true")]
    pub keyword_alerts_enabled: bool,
    #[serde(default)]
    pub keyword_alert_filters: Vec<String>,
    #[serde(default = "default_strike_threshold")]
    pub mod_strike_threshold: u32,
    #[serde(default = "default_strike_window")]
    pub mod_strike_window_secs: u64,
    #[serde(default)]
    pub mod_strike_auto_osc_warn: bool,
    #[serde(default)]
    pub mod_strike_auto_mute: bool,
    // Animated `>  >  > Angel Vision Running` Overhead MagicChatbox-Style OSC Bubble
    #[serde(default = "default_true")]
    pub osc_running_ticker_enabled: bool,
    #[serde(default = "default_running_ticker_text")]
    pub osc_running_ticker_text: String,
    #[serde(default = "default_4_u64")]
    pub osc_running_ticker_interval_secs: u64,
    #[serde(default)]
    pub osc_running_ticker_include_telemetry: bool,
    #[serde(default = "default_true")]
    pub osc_ticker_animate_chevrons: bool,
    #[serde(default = "default_true")]
    pub osc_ticker_show_username: bool,
    #[serde(default)]
    pub osc_ticker_custom_username: String,
    #[serde(default = "default_true")]
    pub osc_ticker_show_ear_icon: bool,
    #[serde(default = "default_true")]
    pub osc_ticker_show_chatbox_icon: bool,
    #[serde(default = "default_true")]
    pub osc_ticker_show_keyword_icon: bool,
    #[serde(default)]
    pub osc_ticker_show_osc_icon: bool,
    #[serde(default)]
    pub osc_ticker_compact_icons: bool,
    #[serde(default)]
    pub osc_ticker_only_when_listening: bool,
    #[serde(default)]
    pub osc_ticker_custom_status: String,
    #[serde(default)]
    pub osc_ticker_include_time: bool,
    #[serde(default)]
    pub osc_ticker_include_world: bool,
}

fn default_strike_threshold() -> u32 {
    3
}
fn default_strike_window() -> u64 {
    900
}
fn default_running_ticker_text() -> String {
    "Angel Vision Running".to_string()
}
fn default_4_u64() -> u64 {
    4
}

impl Default for ChatboxSettings {
    fn default() -> Self {
        Self {
            osc_chatbox_send_sfx: true,
            osc_chatbox_immediate: true,
            allow_mic_capture: false,
            stt_mic_enabled: false,
            stt_speaker_enabled: false,
            stt_auto_send_mic_osc: false,
            stt_mic_prefix: String::new(),
            stt_speaker_prefix: String::new(),
            stt_moderation_scan: true,
            stt_locale: "en-US".to_string(),
            stt_engine: "whisper".to_string(),
            whisper_model_id: "base.en-q5_1".to_string(),
            whisper_translate_to_en: false,
            whisper_vad_threshold: 7,
            whisper_silence_ms: 850,
            whisper_threads: 4,
            stt_mic_device_id: String::new(),
            stt_speaker_device_id: String::new(),
            translate_inbound_enabled: false,
            translate_inbound_target: "en".to_string(),
            translate_outbound_enabled: false,
            translate_outbound_target: "ja".to_string(),
            translate_outbound_format: "both".to_string(),
            translate_engine: "free_gtx".to_string(),
            stt_whisper_url: String::new(),
            chatbox_blacklist_keywords: Vec::new(),
            chatbox_blacklist_users: Vec::new(),
            ocr_enabled: false,
            ocr_mode: "vrct_bubble".to_string(),
            ocr_interval_ms: 2500,
            ocr_zoom_factor: 3.0,
            ocr_scope_region: "upper_horizon".to_string(),
            keyword_alerts_enabled: true,
            keyword_alert_filters: Vec::new(),
            mod_strike_threshold: 3,
            mod_strike_window_secs: 900,
            mod_strike_auto_osc_warn: false,
            mod_strike_auto_mute: false,
            osc_running_ticker_enabled: true,
            osc_running_ticker_text: "Angel Vision Running".to_string(),
            osc_running_ticker_interval_secs: 4,
            osc_running_ticker_include_telemetry: false,
            osc_ticker_animate_chevrons: true,
            osc_ticker_show_username: true,
            osc_ticker_custom_username: String::new(),
            osc_ticker_show_ear_icon: true,
            osc_ticker_show_chatbox_icon: true,
            osc_ticker_show_keyword_icon: true,
            osc_ticker_show_osc_icon: false,
            osc_ticker_compact_icons: false,
            osc_ticker_only_when_listening: false,
            osc_ticker_custom_status: String::new(),
            osc_ticker_include_time: false,
            osc_ticker_include_world: false,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AutoStatusSettings {
    #[serde(default)]
    pub enabled: bool,
    #[serde(default = "default_true")]
    pub no_friends_mode: bool,
    #[serde(default = "default_join_me")]
    pub alone_status: String,
    #[serde(default)]
    pub alone_description: String,
    #[serde(default = "default_active_str")]
    pub normal_status: String,
    #[serde(default)]
    pub normal_description: String,
}

fn default_join_me() -> String {
    "join me".to_string()
}
fn default_active_str() -> String {
    "active".to_string()
}

impl Default for AutoStatusSettings {
    fn default() -> Self {
        Self {
            enabled: false,
            no_friends_mode: true,
            alone_status: "join me".to_string(),
            alone_description: "Open / Solo Chilling".to_string(),
            normal_status: "active".to_string(),
            normal_description: String::new(),
        }
    }
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct VrcConfigSettings {
    pub cache_size_gb: Option<u32>,
    pub cache_expiry_delay_days: Option<u32>,
    pub cache_directory: String,
    pub picture_output_folder: String,
    pub fpv_steadycam_fov: Option<u32>,
    pub camera_res_width: Option<u32>,
    pub camera_res_height: Option<u32>,
    pub screenshot_res_width: Option<u32>,
    pub screenshot_res_height: Option<u32>,
    pub disable_rich_presence: bool,
    pub used_cache_bytes: u64,
    pub raw_exists: bool,
}

fn default_30_i64() -> i64 {
    30
}
fn default_gemini_provider() -> String {
    "gemini".to_string()
}
fn default_gemini_model() -> String {
    "gemini-2.5-flash".to_string()
}
fn default_hud_opacity() -> f32 {
    0.78
}
fn default_hud_size() -> f32 {
    275.0
}
fn default_5_u32() -> u32 {
    5
}
fn default_api_rate_limit_ms() -> u64 {
    100
}
fn default_api_max_req_per_min() -> u32 {
    600
}
fn default_ui_scale() -> f32 {
    1.0
}
fn default_flagged_pronoun_keywords() -> Vec<String> {
    vec![
        "nick/her".to_string(),
        "nick/him".to_string(),
        "call/me/daddy".to_string(),
        "nigger".to_string(),
        "faggot".to_string(),
        "tranny".to_string(),
        "retard".to_string(),
        "kike".to_string(),
        "chink".to_string(),
        "spic".to_string(),
        "crasher".to_string(),
        "ripper".to_string(),
    ]
}
fn default_flagged_status_keywords() -> Vec<String> {
    vec![
        "hexed.cc".to_string(),
        "hexxed.cc".to_string(),
        "crasher".to_string(),
        "ripper".to_string(),
        "nuker".to_string(),
        "ddos".to_string(),
        "doxx".to_string(),
        "doxing".to_string(),
        "kys".to_string(),
        "kms".to_string(),
        "kill yourself".to_string(),
        "nigger".to_string(),
        "faggot".to_string(),
        "pedophile".to_string(),
        "loli".to_string(),
        "zoophile".to_string(),
    ]
}
fn default_300() -> u64 {
    300
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AppSettings {
    #[serde(default = "default_vrc_log_dir")]
    pub vrc_log_dir: String,
    #[serde(default = "default_true")]
    pub low_impact_priority: bool,
    #[serde(default = "default_true")]
    pub alerts_master_enabled: bool,
    #[serde(default)]
    pub alert_categories: AlertCategoryToggles,
    #[serde(default = "default_true")]
    pub alert_on_note_join: bool,
    #[serde(default = "default_true")]
    pub alert_on_watchlist_join: bool,
    #[serde(default = "default_12")]
    pub join_banner_seconds: u64,
    #[serde(default = "default_true")]
    pub popup_enabled: bool,
    #[serde(default = "default_popup_pos")]
    pub popup_position: String,
    #[serde(default = "default_8")]
    pub popup_duration_seconds: u64,
    #[serde(default = "default_true")]
    pub sound_enabled: bool,
    #[serde(default)]
    pub tts_enabled: bool,
    #[serde(default = "default_high_str")]
    pub tts_min_severity: String,
    #[serde(default = "default_100")]
    pub tts_volume_percent: u8,
    #[serde(default)]
    pub tts_voice_name: String,
    #[serde(default)]
    pub discord_webhook_enabled: bool,
    #[serde(default)]
    pub discord_webhook_url: String,
    #[serde(default = "default_high_str")]
    pub discord_webhook_min_severity: String,
    #[serde(default)]
    pub discord_forward_audit_logs: bool,
    #[serde(default)]
    pub xsoverlay_enabled: bool,
    #[serde(default = "default_42069")]
    pub xsoverlay_port: u16,
    #[serde(default)]
    pub streamer_mode_enabled: bool,
    #[serde(default)]
    pub always_on_top: bool,
    #[serde(default = "default_true")]
    pub vrcx_social_enabled: bool,
    #[serde(default)]
    pub auto_scan_instance_intel: bool,
    #[serde(default)]
    pub online_poll_enabled: bool,
    #[serde(default = "default_300")]
    pub online_poll_interval_seconds: u64,
    #[serde(default = "default_45")]
    pub alert_cooldown_seconds: u64,
    #[serde(default = "default_true")]
    pub flagged_group_alerts_enabled: bool,
    #[serde(default = "default_true")]
    pub associate_link_alerts_enabled: bool,
    #[serde(default = "default_true")]
    pub stalker_detection_enabled: bool,
    #[serde(default = "default_true")]
    pub content_moderation_enabled: bool,
    #[serde(default)]
    pub moderation_custom_terms: Vec<String>,
    #[serde(default = "default_true")]
    pub auto_reconnect_enabled: bool,
    #[serde(default = "default_true")]
    pub auto_reconnect_on_hang: bool,
    #[serde(default = "default_12")]
    pub auto_reconnect_hang_seconds: u64,
    #[serde(default = "default_true")]
    pub auto_reconnect_kill_hung: bool,
    #[serde(default = "default_5")]
    pub auto_reconnect_delay_seconds: u64,
    #[serde(default = "default_true")]
    pub auto_reconnect_fallback_new_instance: bool,
    #[serde(default)]
    pub launch_sdk_debug_logs: bool,
    #[serde(default = "default_localhost")]
    pub osc_target_host: String,
    #[serde(default = "default_9000")]
    pub osc_target_port: u16,
    #[serde(default)]
    pub osc_chatbox_listener_enabled: bool,
    #[serde(default = "default_9002")]
    pub osc_chatbox_listener_port: u16,
    #[serde(default)]
    pub trusted_user_ids: Vec<String>,
    #[serde(default)]
    pub trusted_display_names: Vec<String>,
    #[serde(default)]
    pub ignored_alert_keys: Vec<String>,
    #[serde(default)]
    pub staff_user_ids: Vec<String>,
    #[serde(default)]
    pub utility_bot_user_ids: Vec<String>,
    #[serde(default)]
    pub selected_group_id: String,
    #[serde(default)]
    pub instance_guard_18_plus: bool,
    #[serde(default)]
    pub instance_guard_auto_close: bool,
    #[serde(default = "default_disabled_str")]
    pub instance_guard_world_mode: String,
    #[serde(default)]
    pub instance_guard_world_list: Vec<String>,
    #[serde(default)]
    pub auto_ban_groups_enabled: bool,
    #[serde(default)]
    pub auto_ban_group_ids: Vec<String>,
    #[serde(default)]
    pub instance_aliases: BTreeMap<String, String>,
    #[serde(default)]
    pub pinned_prints: Vec<String>,
    #[serde(default)]
    pub flagged_bio_keywords: Vec<String>,
    #[serde(default = "default_flagged_pronoun_keywords")]
    pub flagged_pronoun_keywords: Vec<String>,
    #[serde(default = "default_flagged_status_keywords")]
    pub flagged_status_keywords: Vec<String>,
    #[serde(default = "default_true")]
    pub scan_pronouns_and_status: bool,
    #[serde(default = "default_35")]
    pub ui_left_dim_percent: u8,
    #[serde(default)]
    pub quick_presets: Vec<QuickChatPreset>,
    #[serde(default)]
    pub persona_presets: Vec<PersonaPreset>,
    #[serde(default)]
    pub custom_osc_toggles: Vec<CustomOscToggle>,
    #[serde(default = "default_true")]
    pub mini_overlay_always_on_top: bool,
    #[serde(default = "default_true")]
    pub intel_overlay_always_on_top: bool,
    #[serde(default = "default_true")]
    pub chatpad_always_on_top: bool,
    #[serde(default = "default_true")]
    pub auto_shield_enabled: bool,
    #[serde(default)]
    pub chatbox: ChatboxSettings,
    #[serde(default)]
    pub auto_status: AutoStatusSettings,
    #[serde(default)]
    pub launch_fps: Option<u32>,
    #[serde(default)]
    pub launch_debug_gui: bool,
    #[serde(default)]
    pub launch_udon_debug: bool,
    #[serde(default)]
    pub launch_extra_args: String,
    #[serde(default)]
    pub ui_compact_cards: bool,
    #[serde(default)]
    pub show_friends_sidebar: bool,
    // Safe VRChat API Throttling, Local-Log-Only Mode & UI Zoom
    #[serde(default)]
    pub api_offline_mode: bool,
    #[serde(default = "default_api_rate_limit_ms")]
    pub api_rate_limit_ms: u64,
    #[serde(default = "default_api_max_req_per_min")]
    pub api_max_req_per_min: u32,
    #[serde(default = "default_ui_scale")]
    pub ui_scale: f32,
    #[serde(default)]
    pub settings_safe_api_migrated: bool,
    #[serde(default)]
    pub settings_fast_api_v2: bool,
    #[serde(default)]
    pub settings_celeste_speed_v1: bool,
    // New Account Flagging + AI Intel (Gemini Free API / Custom Endpoint) + Circular Transparent HUDs
    #[serde(default = "default_30_i64")]
    pub new_account_flag_days: i64,
    #[serde(default = "default_true")]
    pub alert_on_new_account_join: bool,
    #[serde(default = "default_gemini_provider")]
    pub ai_provider: String, // "gemini" | "custom_openai"
    #[serde(default = "default_gemini_model")]
    pub ai_gemini_model: String,
    #[serde(default)]
    pub ai_custom_endpoint: String,
    #[serde(default)]
    pub ai_custom_model: String,
    #[serde(default = "default_true")]
    pub ai_google_search_grounding: bool,
    #[serde(default)]
    pub ai_auto_check_new_accounts: bool,
    #[serde(default)]
    pub ai_auto_check_avatars: bool,
    #[serde(default = "default_hud_opacity")]
    pub circular_hud_opacity: f32,
    #[serde(default = "default_hud_size")]
    pub circular_hud_size: f32,
    #[serde(default)]
    pub circular_hud_passthrough: bool,
    #[serde(default = "default_true")]
    pub global_hotkeys_enabled: bool,
    // Bot & Raid Wave Auto-Detection + Suspect Auto-Probe & Prevention Settings
    #[serde(default = "default_true")]
    pub auto_bot_raid_detection: bool,
    #[serde(default = "default_true")]
    pub auto_probe_suspect_new_accounts: bool,
    #[serde(default = "default_true")]
    pub auto_watchlist_confirmed_bots: bool,
    #[serde(default = "default_5_u32")]
    pub bot_raid_burst_threshold: u32,
    #[serde(default = "default_75_u8")]
    pub bot_raid_action_threshold: u8,
    #[serde(default = "default_45_u8")]
    pub bot_investigate_threshold: u8,
    #[serde(default = "default_8_u8")]
    pub bot_4hex_weight: u8,
    #[serde(default = "default_true")]
    pub bot_ignore_public_avatars: bool,
    #[serde(default = "default_40_u32")]
    pub bot_suppress_entry_burst_secs: u32,
    #[serde(default = "default_true")]
    pub bot_require_corroboration: bool,
    #[serde(default = "default_balanced_str")]
    pub bot_sensitivity_mode: String,
    #[serde(default = "default_true")]
    pub telemetry_etw_enabled: bool,
    #[serde(default)]
    pub bot_raid_auto_shield: bool,
    #[serde(default)]
    pub bot_raid_auto_block: bool,
    #[serde(default)]
    pub bot_raid_auto_group_ban: bool,
    #[serde(default)]
    pub bot_raid_auto_warn_osc: bool,
    // Built-in Remote Web Monitor & Alerts Server
    #[serde(default)]
    pub remote_web_enabled: bool,
    #[serde(default)]
    pub remote_web_bind_all: bool,
    #[serde(default = "default_web_port")]
    pub remote_web_port: u16,
    #[serde(default)]
    pub remote_web_token: String,
    #[serde(default)]
    pub remote_web_allow_actions: bool,
    // Voicemod / Soundboard Simulated Hotkey on Rule Break
    #[serde(default)]
    pub rule_hotkey_sfx_enabled: bool,
    #[serde(default = "default_voicemod_hotkey")]
    pub rule_hotkey_sfx_combo: String,
    #[serde(default = "default_10_u64")]
    pub rule_hotkey_sfx_cooldown_secs: u64,
    #[serde(default = "default_true")]
    pub rule_hotkey_sfx_on_chat_rules: bool,
    #[serde(default = "default_true")]
    pub rule_hotkey_sfx_on_join_rules: bool,
    // Voice / Audio Violation -> Instant VRChat Screenshot -> AI Nametag Narrowing
    #[serde(default = "default_true")]
    pub voice_break_ai_screenshot_enabled: bool,
}

fn default_web_port() -> u16 {
    8787
}
fn default_voicemod_hotkey() -> String {
    "Ctrl+Alt+F9".to_string()
}
fn default_10_u64() -> u64 {
    10
}

impl Default for AppSettings {
    fn default() -> Self {
        Self {
            vrc_log_dir: default_vrc_log_dir(),
            low_impact_priority: true,
            alerts_master_enabled: true,
            alert_categories: AlertCategoryToggles::default(),
            alert_on_note_join: true,
            alert_on_watchlist_join: true,
            join_banner_seconds: 12,
            popup_enabled: true,
            popup_position: "top-right".to_string(),
            popup_duration_seconds: 8,
            sound_enabled: true,
            tts_enabled: false,
            tts_min_severity: "high".to_string(),
            tts_volume_percent: 100,
            tts_voice_name: String::new(),
            discord_webhook_enabled: false,
            discord_webhook_url: String::new(),
            discord_webhook_min_severity: "high".to_string(),
            discord_forward_audit_logs: false,
            xsoverlay_enabled: false,
            xsoverlay_port: 42069,
            streamer_mode_enabled: false,
            always_on_top: false,
            vrcx_social_enabled: true,
            auto_scan_instance_intel: true,
            online_poll_enabled: false,
            online_poll_interval_seconds: 300,
            alert_cooldown_seconds: 45,
            flagged_group_alerts_enabled: true,
            associate_link_alerts_enabled: true,
            stalker_detection_enabled: true,
            content_moderation_enabled: true,
            moderation_custom_terms: Vec::new(),
            auto_reconnect_enabled: true,
            auto_reconnect_on_hang: true,
            auto_reconnect_hang_seconds: 12,
            auto_reconnect_kill_hung: true,
            auto_reconnect_delay_seconds: 5,
            auto_reconnect_fallback_new_instance: true,
            launch_sdk_debug_logs: false,
            osc_target_host: "127.0.0.1".to_string(),
            osc_target_port: 9000,
            osc_chatbox_listener_enabled: false,
            osc_chatbox_listener_port: 9002,
            trusted_user_ids: Vec::new(),
            trusted_display_names: Vec::new(),
            ignored_alert_keys: Vec::new(),
            staff_user_ids: Vec::new(),
            utility_bot_user_ids: Vec::new(),
            selected_group_id: String::new(),
            instance_guard_18_plus: false,
            instance_guard_auto_close: false,
            instance_guard_world_mode: "disabled".to_string(),
            instance_guard_world_list: Vec::new(),
            auto_ban_groups_enabled: false,
            auto_ban_group_ids: Vec::new(),
            instance_aliases: BTreeMap::new(),
            pinned_prints: Vec::new(),
            flagged_bio_keywords: vec![
                "crasher".to_string(),
                "ripper".to_string(),
                "nuker".to_string(),
                "ddos".to_string(),
                "doxx".to_string(),
                "hexed.cc".to_string(),
                "hexxed.cc".to_string(),
            ],
            flagged_pronoun_keywords: default_flagged_pronoun_keywords(),
            flagged_status_keywords: default_flagged_status_keywords(),
            scan_pronouns_and_status: true,
            ui_left_dim_percent: 35,
            quick_presets: vec![
                QuickChatPreset {
                    id: "p-portal".to_string(),
                    label: "Mod Warn: Stay Clear of Portal".to_string(),
                    category: "Moderation Warnings".to_string(),
                    message: "[MOD WARNING] Please stay clear of the portal area so people can spawn cleanly.".to_string(),
                    color: Some("#fb923c".to_string()),
                    hotkey_hint: Some("Btn 1".to_string()),
                },
                QuickChatPreset {
                    id: "p-rules".to_string(),
                    label: "Mod Warn: Respect Rules".to_string(),
                    category: "Moderation Warnings".to_string(),
                    message: "[MOD WARNING] Please keep chat & avatars respectful of instance rules. Thank you!".to_string(),
                    color: Some("#fbbf24".to_string()),
                    hotkey_hint: Some("Btn 2".to_string()),
                },
                QuickChatPreset {
                    id: "p-greet".to_string(),
                    label: "Welcome to Lobby!".to_string(),
                    category: "Greetings & Social".to_string(),
                    message: "Hey everyone! Welcome in — feel free to vibe and say hi!".to_string(),
                    color: Some("#22d3ee".to_string()),
                    hotkey_hint: Some("Btn 3".to_string()),
                },
                QuickChatPreset {
                    id: "p-afk".to_string(),
                    label: "AFK / BRB Shortly".to_string(),
                    category: "AFK / Status".to_string(),
                    message: "Stepping away for a few minutes (AFK) — back soon!".to_string(),
                    color: Some("#a78bfa".to_string()),
                    hotkey_hint: Some("Btn 4".to_string()),
                },
            ],
            persona_presets: vec![
                PersonaPreset {
                    id: "preset-chilling".to_string(),
                    name: "Chilling / Open".to_string(),
                    status: "join me".to_string(),
                    status_description: "Hanging out in chill instances".to_string(),
                    bio: String::new(),
                    user_icon_url: None,
                },
                PersonaPreset {
                    id: "preset-hosting".to_string(),
                    name: "Hosting / Moderation".to_string(),
                    status: "active".to_string(),
                    status_description: "Hosting instance - ask before inviting".to_string(),
                    bio: String::new(),
                    user_icon_url: None,
                },
                PersonaPreset {
                    id: "preset-busy".to_string(),
                    name: "Busy / Focus Mode".to_string(),
                    status: "busy".to_string(),
                    status_description: "Recording / Focus Mode".to_string(),
                    bio: String::new(),
                    user_icon_url: None,
                },
            ],
            custom_osc_toggles: vec![
                CustomOscToggle {
                    id: "osc-afk".to_string(),
                    label: "AFK Parameter".to_string(),
                    parameter: "AFK".to_string(),
                    value_type: "bool".to_string(),
                    value_bool: false,
                    value_num: 0.0,
                },
                CustomOscToggle {
                    id: "osc-particles".to_string(),
                    label: "My Particles".to_string(),
                    parameter: "Particles".to_string(),
                    value_type: "bool".to_string(),
                    value_bool: true,
                    value_num: 1.0,
                },
            ],
            mini_overlay_always_on_top: true,
            intel_overlay_always_on_top: true,
            chatpad_always_on_top: true,
            auto_shield_enabled: false,
            chatbox: ChatboxSettings::default(),
            auto_status: AutoStatusSettings::default(),
            launch_fps: None,
            launch_debug_gui: false,
            launch_udon_debug: false,
            launch_extra_args: String::new(),
            ui_compact_cards: false,
            show_friends_sidebar: false,
            api_offline_mode: false,
            api_rate_limit_ms: 100,
            api_max_req_per_min: 600,
            ui_scale: 1.0,
            settings_safe_api_migrated: true,
            settings_fast_api_v2: true,
            settings_celeste_speed_v1: true,
            new_account_flag_days: 30,
            alert_on_new_account_join: true,
            ai_provider: "gemini".to_string(),
            ai_gemini_model: "gemini-2.5-flash".to_string(),
            ai_custom_endpoint: String::new(),
            ai_custom_model: String::new(),
            ai_google_search_grounding: true,
            ai_auto_check_new_accounts: false,
            ai_auto_check_avatars: false,
            circular_hud_opacity: 0.78,
            circular_hud_size: 275.0,
            circular_hud_passthrough: false,
            global_hotkeys_enabled: true,
            auto_bot_raid_detection: true,
            auto_probe_suspect_new_accounts: true,
            auto_watchlist_confirmed_bots: true,
            bot_raid_burst_threshold: 5,
            bot_raid_action_threshold: 75,
            bot_investigate_threshold: 45,
            bot_4hex_weight: 8,
            bot_ignore_public_avatars: true,
            bot_suppress_entry_burst_secs: 40,
            bot_require_corroboration: true,
            bot_sensitivity_mode: "balanced".to_string(),
            telemetry_etw_enabled: true,
            bot_raid_auto_shield: false,
            bot_raid_auto_block: false,
            bot_raid_auto_group_ban: false,
            bot_raid_auto_warn_osc: false,
            remote_web_enabled: false,
            remote_web_bind_all: false,
            remote_web_port: 8787,
            remote_web_token: String::new(),
            remote_web_allow_actions: false,
            rule_hotkey_sfx_enabled: false,
            rule_hotkey_sfx_combo: default_voicemod_hotkey(),
            rule_hotkey_sfx_cooldown_secs: 10,
            rule_hotkey_sfx_on_chat_rules: true,
            rule_hotkey_sfx_on_join_rules: true,
            voice_break_ai_screenshot_enabled: true,
        }
    }
}

#[derive(Debug, Clone)]
pub struct ParsedTelemetry {
    pub id: String,
    pub timestamp: i64,
    pub event_type: String,
    pub summary: String,
    pub severity: Severity,
    pub attributed_to_player: bool,
    pub user_id: Option<String>,
    pub display_name: Option<String>,
    pub world_id: Option<String>,
    pub world_name: Option<String>,
    pub location: Option<String>,
    pub avatar_id: Option<String>,
    pub avatar_name: Option<String>,
    pub author_name: Option<String>,
    pub file_id: Option<String>,
    pub size_mb: Option<f64>,
    pub particle_systems: Option<i64>,
    pub audio_sources: Option<i64>,
    pub colliders: Option<i64>,
    pub is_local: bool,
    pub detail: Option<String>,
    pub actor_name: Option<String>,
}

#[derive(Debug, Clone, Default)]
pub struct ImportSummary {
    pub notes_imported: usize,
    pub tags_imported: usize,
    pub encounters_imported: usize,
    pub watchlist_imported: usize,
    pub instances_imported: usize,
    pub participants_imported: usize,
    pub actions_imported: usize,
    pub avatars_imported: usize,
    pub favorites_imported: usize,
    pub other_imported: usize,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct VrcwatchShareFile {
    #[serde(default, rename = "$schema")]
    pub schema: Option<String>,
    #[serde(default)]
    pub format: String,
    #[serde(default)]
    pub version: u32,
    #[serde(default)]
    pub title: String,
    #[serde(default)]
    pub author: Option<String>,
    #[serde(default)]
    pub exported_at: Option<i64>,
    #[serde(default)]
    pub custom_tags: Vec<CustomTag>,
    #[serde(default)]
    pub entries: Vec<serde_json::Value>,
    #[serde(default)]
    pub notes: Vec<PersistentNote>,
    #[serde(default)]
    pub encounters: Vec<serde_json::Value>,
}

/// Live external VRChat performance & network latency telemetry (DXGI ETW + UDP/ICMP probes).
#[derive(Debug, Clone, Default)]
pub struct PerfTelemetrySnapshot {
    pub vrchat_running: bool,
    pub vrchat_pid: Option<u32>,
    pub fps: Option<f32>,
    pub fps_1pct_low: Option<f32>,
    pub frame_time_ms: Option<f32>,
    pub fps_history: Vec<f32>,
    pub fps_status: String,
    pub etw_active: bool,
    pub ping_ms: Option<u32>,
    pub jitter_ms: Option<u32>,
    pub ping_source: String,
    pub instance_region: Option<String>,
    pub udp_peer_ip: Option<String>,
    pub udp_peer_kbps: f32,
    pub udp_icmp_blocked: bool,
    pub region_ping_ms: Option<u32>,
    pub vrc_api_ping_ms: Option<u32>,
    pub ping_history: Vec<f32>,
}

/// Persistent visual highlight attached to a user's display name whenever any moderation
/// action (`kicked`, `banned`, `warned`, `blocked`, `muted`, etc.) has been taken on them.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct UserModHighlight {
    pub action_kind: String, // "banned" | "kicked" | "warned" | "blocked" | "muted" | "hidden_avi" | "no_interact"
    pub badge_label: String, // "BANNED" | "KICKED" | "WARNED" | "BLOCKED" | "MUTED" | "AVI HIDDEN" | "NO INTERACT"
    pub color_hex: String,
    pub detail: String,
    pub timestamp: i64,
}

/// Maps raw moderation action names / audit event types to `(normalized_kind, badge_label, hex_color, priority_rank)`.
pub fn resolve_mod_action_style(raw: &str) -> Option<(&'static str, &'static str, &'static str, u8)> {
    let low = raw.trim().to_ascii_lowercase();
    if low.is_empty()
        || low.contains("unban")
        || low.contains("unmute")
        || low.contains("unblock")
        || low.contains("showavatar")
        || low.contains("interacton")
        || low.contains("unmoderate")
    {
        return None;
    }
    if low == "ban"
        || low == "banned"
        || low == "group_ban"
        || low == "group_batch_ban"
        || low.ends_with(".ban")
        || low.contains("user.ban")
        || low.contains("auto_ban")
    {
        return Some(("banned", "BANNED", "#ff2e4c", 7));
    }
    if low == "kick"
        || low == "kicked"
        || low == "group_kick"
        || low == "instance_kick"
        || low.ends_with(".kick")
        || low.contains("user.kick")
        || low.contains("auto_kick")
    {
        return Some(("kicked", "KICKED", "#f472b6", 6));
    }
    if low == "warn"
        || low == "warned"
        || low == "mod_warn"
        || low == "keyword_warn"
        || low == "keyword_strike"
        || low == "keyword_assigned"
        || low == "automod_warn"
        || low.ends_with(".warn")
        || low.contains("user.warn")
        || low.contains("instance.warn")
    {
        return Some(("warned", "WARNED", "#facc15", 5));
    }
    if low == "block" || low == "blocked" || low == "player_block" || low.contains("shield_block") {
        return Some(("blocked", "BLOCKED", "#fb923c", 4));
    }
    if low == "mute"
        || low == "muted"
        || low == "mutechat"
        || low == "player_mute"
        || low == "player_mute_chat"
        || low == "keyword_auto_mute"
    {
        return Some(("muted", "MUTED", "#2dd4bf", 3));
    }
    if low == "hideavatar" || low == "player_hide_avatar" || low == "hidden_avi" {
        return Some(("hidden_avi", "AVI HIDDEN", "#c084fc", 2));
    }
    if low == "interactoff" || low == "player_interact_off" || low == "no_interact" {
        return Some(("no_interact", "NO INTERACT", "#818cf8", 1));
    }
    None
}

fn mod_unaction_clears_kind(raw: &str) -> Option<&'static str> {
    let low = raw.trim().to_ascii_lowercase();
    if low.contains("unban") {
        Some("banned")
    } else if low.contains("unblock") {
        Some("blocked")
    } else if low.contains("unmute") {
        Some("muted")
    } else if low.contains("showavatar") {
        Some("hidden_avi")
    } else if low.contains("interacton") {
        Some("no_interact")
    } else {
        None
    }
}

fn insert_mod_highlight_key(
    map: &mut std::collections::HashMap<String, UserModHighlight>,
    keys: &[&str],
    cand: &UserModHighlight,
) {
    let cand_rank = resolve_mod_action_style(&cand.action_kind)
        .map(|(_, _, _, r)| r)
        .unwrap_or(0);
    for raw_k in keys {
        let k = raw_k.trim().to_ascii_lowercase();
        if k.is_empty() {
            continue;
        }
        let replace = match map.get(&k) {
            None => true,
            Some(cur) => {
                let cur_rank = resolve_mod_action_style(&cur.action_kind)
                    .map(|(_, _, _, r)| r)
                    .unwrap_or(0);
                cand_rank > cur_rank || (cand_rank == cur_rank && cand.timestamp >= cur.timestamp)
            }
        };
        if replace {
            map.insert(k, cand.clone());
        }
    }
}

/// Builds a fast lookup index mapping lowercase `user_id`, `user_key`, and `display_name`
/// to the highest-priority / latest active moderation highlight for each moderated user.
pub fn build_user_mod_highlights(
    actions: &[InstanceActionLog],
    incidents: &[ModerationIncident],
    player_mods: &[VrcPlayerModeration],
    group_audits: &[GroupAuditEntry],
) -> std::collections::HashMap<String, UserModHighlight> {
    use std::collections::HashMap;

    // 1. Collect chronological events per canonical user key so unban/unblock/unmute accurately clears
    // active shield/ban states while preserving permanent kick/warn history.
    #[derive(Clone)]
    struct Ev {
        ts: i64,
        uid: String,
        dn: String,
        raw_action: String,
        detail: String,
    }
    let mut events: Vec<Ev> = Vec::with_capacity(
        actions.len() + incidents.len() + player_mods.len() + group_audits.len(),
    );

    for a in actions {
        let uid = a.target_user_id.as_deref().unwrap_or("").trim().to_string();
        let dn = a.target_display_name.as_deref().unwrap_or("").trim().to_string();
        if uid.is_empty() && dn.is_empty() {
            continue;
        }
        if resolve_mod_action_style(&a.action_type).is_some()
            || mod_unaction_clears_kind(&a.action_type).is_some()
        {
            events.push(Ev {
                ts: a.timestamp,
                uid,
                dn,
                raw_action: a.action_type.clone(),
                detail: a.detail.clone(),
            });
        }
    }

    for inc in incidents {
        let uid = inc.user_id.as_deref().unwrap_or("").trim().to_string();
        let dn = inc.display_name.trim().to_string();
        if uid.is_empty() && dn.is_empty() {
            continue;
        }
        let act = if inc.category == "keyword_assigned" || inc.snippet.contains("WARN") {
            "warn"
        } else if inc.snippet.contains("KICK") {
            "kick"
        } else if inc.snippet.contains("BAN") {
            "ban"
        } else if inc.snippet.contains("BLOCK") {
            "block"
        } else if inc.snippet.contains("HIDE_AVATAR") {
            "hideAvatar"
        } else {
            &inc.category
        };
        if resolve_mod_action_style(act).is_some() {
            events.push(Ev {
                ts: inc.timestamp,
                uid,
                dn,
                raw_action: act.to_string(),
                detail: format!("{}: {}", inc.category_label, inc.matched_term),
            });
        }
    }

    for ga in group_audits {
        if resolve_mod_action_style(&ga.event_type).is_some()
            || mod_unaction_clears_kind(&ga.event_type).is_some()
        {
            let uid = ga.target_id.as_deref().unwrap_or("").trim().to_string();
            let dn = ga.target_display_name.as_deref().unwrap_or("").trim().to_string();
            if uid.is_empty() && dn.is_empty() {
                continue;
            }
            let ts = chrono::DateTime::parse_from_rfc3339(&ga.created_at)
                .map(|dt| dt.timestamp_millis())
                .unwrap_or(0);
            events.push(Ev {
                ts,
                uid,
                dn,
                raw_action: ga.event_type.clone(),
                detail: ga
                    .description
                    .clone()
                    .unwrap_or_else(|| format!("Group Audit: {}", ga.event_type)),
            });
        }
    }

    for pm in player_mods {
        if resolve_mod_action_style(&pm.mod_type).is_some() {
            let ts = chrono::DateTime::parse_from_rfc3339(pm.created.trim())
                .ok()
                .map(|dt| dt.timestamp_millis())
                .unwrap_or(1);
            events.push(Ev {
                ts,
                uid: pm.target_user_id.trim().to_string(),
                dn: pm.target_display_name.trim().to_string(),
                raw_action: pm.mod_type.clone(),
                detail: format!("VRChat Shield: {}", pm.mod_type),
            });
        }
    }

    events.sort_by_key(|e| e.ts);

    // Track per-entity active action kinds sorted chronologically
    let mut per_entity: HashMap<String, HashMap<&'static str, UserModHighlight>> = HashMap::new();
    let mut entity_aliases: HashMap<String, (String, String)> = HashMap::new();
    for ev in events {
        let canon = if !ev.uid.is_empty() {
            ev.uid.to_ascii_lowercase()
        } else {
            ev.dn.to_ascii_lowercase()
        };
        if canon.is_empty() {
            continue;
        }
        let alias_entry = entity_aliases.entry(canon.clone()).or_insert_with(|| (ev.uid.clone(), ev.dn.clone()));
        if alias_entry.0.is_empty() && !ev.uid.is_empty() {
            alias_entry.0 = ev.uid.clone();
        }
        if alias_entry.1.is_empty() && !ev.dn.is_empty() {
            alias_entry.1 = ev.dn.clone();
        }

        if let Some(clear_kind) = mod_unaction_clears_kind(&ev.raw_action) {
            if let Some(kinds) = per_entity.get_mut(&canon) {
                kinds.remove(clear_kind);
            }
            continue;
        }
        if let Some((kind, badge, hex, _rank)) = resolve_mod_action_style(&ev.raw_action) {
            let entry = UserModHighlight {
                action_kind: kind.to_string(),
                badge_label: badge.to_string(),
                color_hex: hex.to_string(),
                detail: ev.detail,
                timestamp: ev.ts,
            };
            per_entity.entry(canon).or_default().insert(kind, entry);
        }
    }

    let mut out: HashMap<String, UserModHighlight> = HashMap::new();
    for (canon, kinds) in per_entity {
        let (uid, dn) = entity_aliases.get(&canon).cloned().unwrap_or_default();
        for (_kind, hl) in kinds {
            insert_mod_highlight_key(&mut out, &[&canon, &uid, &dn], &hl);
        }
    }
    out
}

/// Standard behavior selector options shown on a user's profile / dossier to classify observed activity
/// and generate shareable `AV1:` behavior codes.
pub const BEHAVIOR_CATALOG: &[(&str, &str, &str, Severity)] = &[
    ("CRASH", "Crasher / Exploits", "#ef4444", Severity::Critical),
    ("HEAVY_FX", "Heavy Particles / Audio", "#f97316", Severity::High),
    ("MOD_CLIENT", "Modified Client", "#fb7185", Severity::Critical),
    ("BOT_LEAD", "Bot / Raid Leader", "#ff2e4c", Severity::Critical),
    ("BOT_DRONE", "Bot / Raid Account", "#fb7185", Severity::Critical),
    ("TOXIC", "Toxic / Harassment", "#facc15", Severity::High),
    ("HATE", "Hate Speech / Slurs", "#ef4444", Severity::Critical),
    ("PORTAL", "Portal Spammer", "#fb923c", Severity::High),
    ("MIC_SPAM", "Mic Spam / Earrape", "#eab308", Severity::Warning),
    ("RIPPER", "Asset / Avi Ripper", "#c084fc", Severity::High),
    ("ALT_EVADE", "Ban Evasion / Alt", "#f472b6", Severity::High),
    ("GRIEF", "Lobby Trolling / Griefing", "#fb923c", Severity::Warning),
    ("SAFE", "Helpful / Friendly", "#10b981", Severity::Trusted),
    ("STAFF", "World / Group Staff", "#22d3ee", Severity::Trusted),
];

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct UserBehaviorReportCode {
    pub v: u8,
    #[serde(default)]
    pub user_id: Option<String>,
    pub display_name: String,
    pub behaviors: Vec<String>,
    pub severity: Severity,
    #[serde(default)]
    pub note: String,
    #[serde(default)]
    pub created_at: i64,
}

fn fnv1a_32(data: &[u8]) -> u32 {
    let mut h: u32 = 0x811c_9dc5;
    for &b in data {
        h ^= b as u32;
        h = h.wrapping_mul(0x0100_0193);
    }
    h
}

const B64URL: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789-_";

fn b64url_encode(input: &[u8]) -> String {
    let mut out = String::with_capacity((input.len() * 4 + 2) / 3);
    let mut i = 0usize;
    while i < input.len() {
        let b0 = input[i];
        let b1 = if i + 1 < input.len() { input[i + 1] } else { 0 };
        let b2 = if i + 2 < input.len() { input[i + 2] } else { 0 };
        out.push(B64URL[((b0 >> 2) & 0x3f) as usize] as char);
        out.push(B64URL[(((b0 & 0x03) << 4) | ((b1 >> 4) & 0x0f)) as usize] as char);
        if i + 1 < input.len() {
            out.push(B64URL[(((b1 & 0x0f) << 2) | ((b2 >> 6) & 0x03)) as usize] as char);
        }
        if i + 2 < input.len() {
            out.push(B64URL[(b2 & 0x3f) as usize] as char);
        }
        i += 3;
    }
    out
}

fn b64url_val(c: u8) -> Option<u8> {
    match c {
        b'A'..=b'Z' => Some(c - b'A'),
        b'a'..=b'z' => Some(c - b'a' + 26),
        b'0'..=b'9' => Some(c - b'0' + 52),
        b'-' => Some(62),
        b'_' => Some(63),
        _ => None,
    }
}

fn b64url_decode(s: &str) -> Result<Vec<u8>, String> {
    let bytes = s.trim().trim_end_matches('=').as_bytes();
    let mut out = Vec::with_capacity((bytes.len() * 3) / 4);
    let mut i = 0usize;
    while i < bytes.len() {
        let rem = bytes.len() - i;
        if rem == 1 {
            return Err("Invalid base64url trailing byte".to_string());
        }
        let v0 = b64url_val(bytes[i]).ok_or_else(|| "Invalid code character".to_string())?;
        let v1 = b64url_val(bytes[i + 1]).ok_or_else(|| "Invalid code character".to_string())?;
        out.push((v0 << 2) | (v1 >> 4));
        if rem >= 3 {
            let v2 = b64url_val(bytes[i + 2]).ok_or_else(|| "Invalid code character".to_string())?;
            out.push(((v1 & 0x0f) << 4) | (v2 >> 2));
            if rem >= 4 {
                let v3 = b64url_val(bytes[i + 3]).ok_or_else(|| "Invalid code character".to_string())?;
                out.push(((v2 & 0x03) << 6) | v3);
            }
        }
        i += 4;
    }
    Ok(out)
}

/// Encodes a user behavior selection into a compact, checksummed `AV1:<b64>.<crc>` share code.
pub fn encode_behavior_code(report: &UserBehaviorReportCode) -> Result<String, String> {
    if report.behaviors.is_empty() && report.note.trim().is_empty() {
        return Err("Select at least one behavior (or enter a short note) first.".to_string());
    }
    let json = serde_json::to_vec(report).map_err(|e| e.to_string())?;
    let payload = b64url_encode(&json);
    let chk = fnv1a_32(payload.as_bytes());
    Ok(format!("AV1:{}.{:08X}", payload, chk))
}

/// Decodes and validates a shareable `AV1:<b64>.<crc>` user behavior code.
pub fn decode_behavior_code(code: &str) -> Result<UserBehaviorReportCode, String> {
    let clean = code.trim();
    let body = clean
        .strip_prefix("AV1:")
        .ok_or_else(|| "Behavior code must start with 'AV1:'.".to_string())?;
    let (payload, chk_hex) = body
        .split_once('.')
        .ok_or_else(|| "Malformed behavior code (missing checksum separator '.').".to_string())?;
    let expected = u32::from_str_radix(chk_hex.trim(), 16)
        .map_err(|_| "Malformed checksum in behavior code.".to_string())?;
    let actual = fnv1a_32(payload.as_bytes());
    if actual != expected {
        return Err("Behavior code checksum mismatch (code may be incomplete or altered).".to_string());
    }
    let raw = b64url_decode(payload)?;
    serde_json::from_slice::<UserBehaviorReportCode>(&raw)
        .map_err(|e| format!("Failed to parse behavior payload: {}", e))
}

pub const MODERATION_REASON_CODES: &[(&str, &str)] = &[
    ("01", "General harassing of guests"),
    ("02", "Non PG-13 acts in public world"),
    ("03", "Offensive avatars"),
    ("04", "LGBT+ Hate/Discrimination"),
    ("05", "Racism"),
    ("06", "Threatening or engaging in Doxing activities"),
    ("07", "Impersonating a staff member"),
    ("08", "Threatening crashing events"),
    ("09", "Engaging in a crashing activity/being part of it"),
    ("10", "Threatening staff"),
    ("11", "Refusal to remove oversized avatar"),
    ("12", "Identifiable Zoophile"),
    ("13", "Underage player"),
    ("14", "Identifiable grooming activity"),
    ("15", "Avatar/Mic Abuse (Audio, Particle, and/or Shader abuse)"),
    ("16", "Abuse of ticketing system"),
    ("17", "Death threats"),
    ("18", "BOS guest in world"),
    ("19", "Using an alt account whilst on BOS"),
    ("20", "Unwanted advances towards guest"),
    ("21", "Client bypassed the EAC system (Client use)"),
    ("22", "Anti Furry Hate"),
    ("23", "World Raid"),
    ("24", "Avatar ripping"),
    ("25", "Overly intoxicated/High"),
    ("26", "Sexism"),
    ("27", "Disrespect surrounding suicide"),
    ("28", "Bad user bio, username, and/or representing/affiliated groups"),
    ("29", "Bad or Inappropriate illustrations (Includes VRChat)"),
    ("30", "Staff abusing their position"),
    ("31", "Black listed in lobby"),
    ("32", "User spamming portal in world"),
    ("33", "User taking over event issue"),
    ("34", "Other community conflict issue"),
    ("35", "User causing a disturbance or being overly annoying"),
    ("36", "User in a blacklisted avatar and refusing to remove it"),
    ("37", "Reports made but user blocked / unreachable"),
    ("38", "Sovereign user (persistent arguing / scene causing)"),
    ("39", "Crasher avatar"),
    ("40", "Poaching / Advertising group or product"),
];

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct FieldModReport {
    pub id: String,
    pub timestamp: i64,
    pub day_key: String, // YYYY-MM-DD
    pub instance_location: Option<String>,
    pub world_name: Option<String>,
    pub target_display_name: String,
    pub target_user_id: Option<String>,
    pub profile_url: String,
    pub codes: Vec<String>, // ["05", "15"]
    pub video_clip_link: String,
    pub comments: String,
    pub tags: Vec<String>,
}

impl FieldModReport {
    pub fn format_codes_only(&self) -> String {
        self.codes
            .iter()
            .map(|c| {
                MODERATION_REASON_CODES
                    .iter()
                    .find(|(num, _)| *num == c.as_str())
                    .map(|(num, desc)| format!("{} | {}", num, desc))
                    .unwrap_or_else(|| c.clone())
            })
            .collect::<Vec<_>>()
            .join(", ")
    }

    pub fn format_structured_report(&self) -> String {
        let link = if self.profile_url.trim().is_empty() {
            self.target_user_id
                .as_deref()
                .filter(|s| s.starts_with("usr_"))
                .map(|u| format!("https://vrchat.com/home/user/{}", u))
                .unwrap_or_else(|| "(No usr_ ID resolved)".to_string())
        } else {
            self.profile_url.trim().to_string()
        };
        let codes_str = self.format_codes_only();
        let mut out = format!(
            "User name vrc: {}  {}\nCode: {}\n\nVideo Clip Link: {}\n\nComments: {}",
            self.target_display_name,
            link,
            codes_str,
            self.video_clip_link.trim(),
            self.comments.trim()
        );
        if !self.tags.is_empty() {
            out.push_str(&format!("\nTags: {}", self.tags.join(", ")));
        }
        out
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SpeakerTraceIncident {
    pub id: String,
    pub timestamp: i64,
    pub matched_keywords: Vec<String>,
    pub snippet: String,
    pub screenshot_path: Option<String>,
    pub identified_names: Vec<String>,
    pub talking_cue_names: Vec<String>,
    pub ai_summary: String,
    pub provider: String,
    pub error: Option<String>,
    pub world_name: Option<String>,
    pub location: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SpeakerSuspectTally {
    pub user_key: String,
    pub user_id: Option<String>,
    pub display_name: String,
    pub hit_count: u32,
    pub talking_badge_hits: u32,
    pub last_seen_ms: i64,
    pub matched_keywords: Vec<String>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct UserCommonAvatar {
    pub avatar_name: String,
    pub author_name: Option<String>,
    pub avatar_id: Option<String>,
    pub wear_count: i64,
    pub last_seen_ms: i64,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct UserLastSeenDetail {
    pub world_name: Option<String>,
    pub location: Option<String>,
    pub last_seen_ms: i64,
    pub first_seen_ms: i64,
    pub encounter_count: i64,
    pub total_seconds: i64,
    pub co_players: Vec<(Option<String>, String, Option<String>)>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct CachedUserProfileDetail {
    pub display_name: String,
    pub bio: String,
    pub status_description: String,
    pub pronouns: String,
    pub trust_rank: Option<String>,
    pub account_created_at: Option<String>,
    pub last_platform: Option<String>,
    pub age_verified: bool,
    pub is_vrc_plus: bool,
    pub thumbnail_url: Option<String>,
    pub updated_at: i64,
}
