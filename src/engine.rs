use crate::ai_intel;
use crate::alerts::{AlertDispatcher, FloatingPopupItem};
use crate::db::{norm_key, Database};
use crate::detection::{
    self, apply_bot_raid_flags, build_raid_lobby_context_ex, compute_outstanding_moderations,
    compute_suggested_bans, detect_alt_and_repeat_offender_patterns, detect_associate_links,
    detect_associate_links_from_intel, enrich_alt_patterns_with_avatar_links,
    evaluate_factual_flags, format_rule_osc_reply, is_suspect_for_bot_probe, match_keyword_filters,
    match_rule_keyword_batch, match_watchlist_for_player, scan_text_for_moderation,
    to_leet_skeleton, WatchlistAssociateTarget,
};
use crate::log_watcher::LogWatcher;
use crate::models::{
    compute_priority_score, resolve_mod_action_style, build_user_mod_highlights, AiIntelReport, AlertRecord, AnalyticsBundle, AppSettings,
    AudioDeviceItem, AuthSessionState, AuthStatus, AutoModRule, AutoShieldFlags,
    AvatarHistoryRecord,
    CachedUserProfileDetail, ChatMessageRecord, CoInstanceCluster, CoInstanceLink, CrashSnapshot, CustomTag,
    DeviceLoginInfo, EncounterRecord, EntityTagRecord, FieldModReport, FlagReason, FriendLogEntry,
    GroupAuditEntry, GroupBanEntry, GroupInstanceItem, GroupJoinRequestItem, GroupMemberScanRow,
    ImportSummary,
    InstanceActionLog, InstanceGroupDigest, InstanceGroupMemberSummary, InstanceHistoryRecord,
    InstanceParticipantRecord, InstanceState, KeywordModerationHit, KeywordSpeakerCandidate,
    LastInstanceMemory, LivePlayer, LocalFavoriteItem, ManagedGroupSummary,
    ModerationIncident, MultiPlaceLink, MutualEntityRef, NoteEntityType, OnlinePresenceEntry,
    ParsedTelemetry, PendingReconnect, PerfTelemetrySnapshot, PersistentNote, PlayerDetailProfile,
    PlayerGroupSummary,
    ProcessStatus, ProfileChangeRecord, ResourceLoadEvent, ScreenshotEntry, Severity,
    SharedInstanceRecord, SleeperBotCluster, SocialFeedEntry, SpeakerSuspectTally, SpeakerTraceIncident, SuggestedBanEntry,
    UserActivityProfile, UserCommonAvatar, UserLastSeenDetail, UserModHighlight,
    UserShieldOverride, VrcAvatarModeration, VrcBlockedGroup, VrcCalendarEvent, VrcConfigSettings,
    VrcFavoriteItem, VrcFriend, VrcGroupInvite, VrcInviteMessage, VrcModerationReport,
    VrcNotificationItem, VrcOwnAvatarItem, VrcPlayerModeration, VrcPrintItem, VrcServerStatus,
    VrcWorldDetail, WatchlistCardIntel, WatchlistEntry, WatchlistSubscription,
    WhisperDownloadProgress, WhisperModelStatus,
};
use crate::ocr::{self, OcrEvent, OcrHub};
use crate::osc::{self, OscChatboxListener};
use crate::screenshots;
use crate::speech::{
    self, SpeechEngineHub, SpeechRunConfig, SpeechWorkerEvent, WhisperDownloadManager,
};
use crate::vrc_api::{
    AvtrDbHit, GroupSearchHit, PipelineMsg, UserIconItem, UserSearchHit, VrcApiClient,
    WorldSearchHit,
};
use crate::vrc_system;
use crate::win32;
use std::collections::{HashMap, HashSet, VecDeque};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use uuid::Uuid;

#[derive(Debug, Clone)]
pub struct JoinBannerItem {
    pub id: String,
    pub display_name: String,
    pub user_id: Option<String>,
    pub user_key: String,
    pub notes: Vec<PersistentNote>,
    pub watchlist_tags: Vec<String>,
    pub entity_tags: Vec<EntityTagRecord>,
    pub flag_summary: Vec<String>,
    pub severity: Severity,
    pub expires_at_ms: i64,
}

#[derive(Debug, Clone)]
pub struct InstanceTelemetryLog {
    pub timestamp: i64,
    pub event_type: String,
    pub summary: String,
    pub severity: Severity,
    pub attributed_to_player: bool,
    pub player_name: Option<String>,
}

#[derive(Debug, Clone)]
pub struct Snapshot {
    pub app_version: String,
    pub process: ProcessStatus,
    pub active_log_file: Option<String>,
    pub instance: InstanceState,
    pub world_notes: Vec<PersistentNote>,
    pub players: Vec<LivePlayer>,
    pub recent_left: Vec<LivePlayer>,
    pub instance_groups: Vec<InstanceGroupDigest>,
    pub active_join_banners: Vec<JoinBannerItem>,
    pub active_popups: Vec<FloatingPopupItem>,
    pub alerts: Vec<AlertRecord>,
    pub recent_telemetry: Vec<InstanceTelemetryLog>,
    pub watchlist: Vec<WatchlistEntry>,
    pub watchlist_subscriptions: Vec<WatchlistSubscription>,
    pub custom_tags: Vec<CustomTag>,
    pub crash_snapshots: Vec<CrashSnapshot>,
    pub pending_reconnect: Option<PendingReconnect>,
    pub last_joinable_location: Option<String>,
    pub last_joinable_world_name: Option<String>,
    pub last_disconnected_instance: Option<LastInstanceMemory>,
    pub settings: AppSettings,
    pub stats: (i64, i64, i64, i64, i64, i64),
    pub auth: AuthSessionState,
    pub friends: Vec<VrcFriend>,
    pub notifications: Vec<VrcNotificationItem>,
    pub vrc_favorites: Vec<VrcFavoriteItem>,
    pub player_moderations: Vec<VrcPlayerModeration>,
    pub social_feed: Vec<SocialFeedEntry>,
    pub friend_log: Vec<FriendLogEntry>,
    pub profile_changes: Vec<ProfileChangeRecord>,
    pub chat_messages: Vec<ChatMessageRecord>,
    pub moderation_incidents: Vec<ModerationIncident>,
    pub automod_rules: Vec<AutoModRule>,
    pub my_groups: Vec<ManagedGroupSummary>,
    pub selected_group_instances: Vec<GroupInstanceItem>,
    pub selected_group_audits: Vec<GroupAuditEntry>,
    pub selected_group_bans: Vec<GroupBanEntry>,
    pub selected_group_scan_rows: Vec<GroupMemberScanRow>,
    pub selected_group_requests: Vec<GroupJoinRequestItem>,
    pub sleeper_bot_clusters: Vec<SleeperBotCluster>,
    pub suggested_bans: Vec<SuggestedBanEntry>,
    pub outstanding_moderations: Vec<GroupAuditEntry>,
    pub group_scan_status: Option<String>,
    pub user_search_results: Vec<UserSearchHit>,
    pub world_search_results: Vec<WorldSearchHit>,
    pub group_search_results: Vec<GroupSearchHit>,
    pub avtrdb_results: Vec<AvtrDbHit>,
    pub user_icons: Vec<UserIconItem>,
    pub screenshots: Vec<ScreenshotEntry>,
    pub analytics: AnalyticsBundle,
    pub osc_listener_active: bool,
    pub tts_voices: Vec<String>,
    pub status_message: Option<String>,
    // Voice / Speech & Chatbox Blacklist
    pub speech_mic_active: bool,
    pub speech_speaker_active: bool,
    pub speech_mic_level: u8,
    pub speech_speaker_level: u8,
    pub speech_mic_hypothesis: String,
    pub speech_speaker_hypothesis: String,
    pub speech_status: String,
    // Downloadable Local Whisper.cpp Models
    pub whisper_models: Vec<WhisperModelStatus>,
    pub whisper_runtime_installed: bool,
    pub whisper_download: WhisperDownloadProgress,
    pub audio_input_devices: Vec<AudioDeviceItem>,
    pub audio_output_devices: Vec<AudioDeviceItem>,
    // Chat OCR (Short-Range / Long-Range / VRCT Bubble Pickup)
    pub ocr_active: bool,
    pub ocr_status: String,
    // Local .vrcset
    pub shield_overrides: Vec<UserShieldOverride>,
    pub local_vrcset_moderations: HashMap<String, i16>,
    // VRCX Rich Data Views
    pub invite_messages: Vec<VrcInviteMessage>,
    pub avatar_moderations: Vec<VrcAvatarModeration>,
    pub calendar_events: Vec<VrcCalendarEvent>,
    pub blocked_groups: Vec<VrcBlockedGroup>,
    pub group_invites: Vec<VrcGroupInvite>,
    pub moderation_reports: Vec<VrcModerationReport>,
    pub user_prints: Vec<VrcPrintItem>,
    pub own_avatars: Vec<VrcOwnAvatarItem>,
    pub vrc_config: VrcConfigSettings,
    pub resource_loads: Vec<ResourceLoadEvent>,
    pub now_playing_text: Option<String>,
    pub device_login: Option<DeviceLoginInfo>,
    pub device_login_status: Option<String>,
    pub server_status: Option<VrcServerStatus>,
    pub current_world_detail: Option<VrcWorldDetail>,
    pub inspected_world: Option<VrcWorldDetail>,
    // AI Intel, Online Presence Tracker & Current Instance Actions (for Circular HUDs)
    pub ai_reports: Vec<AiIntelReport>,
    pub ai_api_key_configured: bool,
    pub ai_busy_status: Option<String>,
    pub recent_presence: Vec<OnlinePresenceEntry>,
    pub recent_instance_actions: Vec<InstanceActionLog>,
    pub all_moderation_actions: Vec<InstanceActionLog>,
    pub keyword_mod_hits: Vec<KeywordModerationHit>,
    pub last_sfx_hotkey_event: Option<(i64, String, String)>,
    pub user_mod_highlights: HashMap<String, UserModHighlight>,
    pub field_mod_reports: Vec<FieldModReport>,
    pub speaker_trace_incidents: Vec<SpeakerTraceIncident>,
    pub speaker_suspect_tallies: Vec<SpeakerSuspectTally>,
    pub watchlist_ai_investigation: Option<AiIntelReport>,
    // VRChat API Safety / Rate-Limit Telemetry & Full Lobby Batch Scanner
    pub api_offline_mode: bool,
    pub api_cooldown_secs: u64,
    pub api_req_per_min: usize,
    pub api_max_req_per_min: usize,
    pub lobby_scan_active: bool,
    pub lobby_scan_done: usize,
    pub lobby_scan_total: usize,
    pub watchlist_card_intel: HashMap<String, WatchlistCardIntel>,
    // Real-time DXGI FPS & Photon/Network Ping Telemetry
    pub perf: PerfTelemetrySnapshot,
}

impl Snapshot {
    /// Looks up the highest-priority active moderation highlight (`BANNED`, `KICKED`, `WARNED`,
    /// `BLOCKED`, `MUTED`, `AVI HIDDEN`, `NO INTERACT`) for a user by ID, key, or display name.
    pub fn mod_highlight_for(
        &self,
        user_id: Option<&str>,
        user_key: Option<&str>,
        display_name: &str,
    ) -> Option<&UserModHighlight> {
        if let Some(uid) = user_id.map(str::trim).filter(|s| !s.is_empty()) {
            if let Some(hl) = self.user_mod_highlights.get(&uid.to_ascii_lowercase()) {
                return Some(hl);
            }
        }
        if let Some(uk) = user_key.map(str::trim).filter(|s| !s.is_empty()) {
            if let Some(hl) = self.user_mod_highlights.get(&uk.to_ascii_lowercase()) {
                return Some(hl);
            }
        }
        let dn = display_name.trim().to_ascii_lowercase();
        if !dn.is_empty() {
            if let Some(hl) = self.user_mod_highlights.get(&dn) {
                return Some(hl);
            }
        }
        None
    }
}

enum BgCmd {
    RestoreSession,
    Login(String, String),
    Verify2FA(String, String),
    Logout,
    ResolveWorldName(String),
    EnrichPlayer {
        user_id: String,
        display_name: String,
        force: bool,
    },
    ScanLobbyProfiles,
    PollWatchlistOnline,
    SyncSocialLite,
    SyncSocialNow,
    RefreshAudioDevices,
    TranslateAndSendOsc {
        raw_text: String,
    },
    TranslateInboundMessage {
        source: String,
        user_key: String,
        user_id: Option<String>,
        display_name: String,
        text: String,
    },
    SendDiscordReport {
        title: String,
        markdown: String,
    },
    SyncGroupIntel(String),
    ScanGroupMembers(String, usize),
    GroupKick(String, String, String),
    GroupBan(String, String, String),
    GroupUnban(String, String, String),
    GroupAnnouncement(String, String, String, bool),
    CloseInstance(String, String),
    SetGroupJoinState(String, String),
    RefreshGroupJoinRequests(String),
    RespondGroupJoinRequestsBatch {
        group_id: String,
        targets: Vec<(String, String)>,
        accept: bool,
    },
    BatchBanGroupMembers {
        group_id: String,
        targets: Vec<(String, String)>,
    },
    EmergencyCloseAndReopenSafeInstance {
        group_id: String,
        world_id: String,
        old_instance_id: Option<String>,
        group_access: String,
        region: String,
        age_gate: bool,
        lock_group: bool,
        announce: bool,
    },
    SearchUsers(String),
    SearchWorlds(String),
    SearchGroups(String),
    SearchAvtrDb(String),
    RefreshNotifications,
    AcceptFriendReq(String),
    HideNotification(String),
    SendInvite(String, String),
    RequestInvite(String),
    SelfInvite(String, String),
    SendFriendReq(String),
    UnfriendUser(String),
    ModeratePlayer(String, String),
    UnmoderatePlayer(String, String),
    BulkTagGroupMembers {
        group_id: String,
        group_name: String,
        tag_name: String,
        tag_color: String,
        limit: usize,
    },
    BulkWatchlistGroupMembers {
        group_id: String,
        group_name: String,
        priority: u8,
        severity: Severity,
        tag_name: String,
        limit: usize,
    },
    UpdateSelfStatus(String, String, Option<String>, Option<String>),
    SelectAvatar(String),
    RefreshUserIcons,
    RefreshScreenshots,
    SyncSubscription(String),
    // VRCX Companion Commands
    RefreshInviteMessages(String),
    EditInviteMessage(String, i32, String),
    RefreshAvatarModerations,
    SendAvatarModeration(String, String),
    DeleteAvatarModeration(String, String),
    RefreshGroupInvitesAndBlocked,
    AcceptGroupInvite(String),
    DeclineOrUnblockGroup(String),
    BlockGroup(String),
    RefreshCalendarEvents(String),
    FollowCalendarEvent(String, String, bool),
    RefreshModerationReports,
    SubmitModerationReport(String, String, String, String),
    RefreshUserPrints,
    DeletePrint(String),
    RefreshOwnAvatars,
    StartDeviceLogin,
    CancelDeviceLogin,
    FetchWorldDetail {
        world_id: String,
        for_current_instance: bool,
    },
    RefreshServerStatus,
    AddVrcFavorite(String, String, String),
    DeleteVrcFavorite(String),
    SetVrcUserNote(String, String),
    RunAvatarAiCheck {
        avatar_name: String,
        avatar_author: Option<String>,
        avatar_id: Option<String>,
        wearer_name: String,
        wearer_uid: Option<String>,
        size_mb: Option<f64>,
        perf_rank: Option<String>,
    },
    RunAccountBackgroundCheck {
        user_key: String,
        user_id: Option<String>,
        display_name: String,
        account_age_days: Option<i64>,
        trust_rank: Option<String>,
        current_avatar: Option<String>,
        local_evidence: Vec<String>,
    },
    ProbeBotSuspect {
        player_key: String,
        user_id: Option<String>,
        display_name: String,
    },
    RunSpeakerTraceCapture {
        matched_keywords: Vec<String>,
        snippet: String,
        world_name: Option<String>,
        location: Option<String>,
        lobby_names: Vec<String>,
    },
    RunWatchlistNameInvestigation {
        username: String,
    },
    RefreshStartupEnv,
    FetchFileAnalysis {
        file_id: String,
        version: u32,
        qualifier: Option<String>,
    },
    FetchMutualsOnly {
        user_key: String,
        user_id: String,
        display_name: String,
    },
}

struct EngineCore {
    app_data_dir: PathBuf,
    db: Database,
    watcher: LogWatcher,
    settings: AppSettings,
    process: ProcessStatus,
    hung_since: Option<Instant>,
    hang_recovery_triggered: bool,
    last_priority_below_normal: bool,
    instance: InstanceState,
    current_instance_history_id: Option<String>,
    last_joinable_location: Option<String>,
    last_joinable_world_name: Option<String>,
    last_disconnected_instance: Option<LastInstanceMemory>,
    saw_clean_quit: bool,
    auto_close_dead_catchup: bool,
    players: HashMap<String, LivePlayer>,
    recent_left: VecDeque<LivePlayer>,
    recent_telemetry: VecDeque<InstanceTelemetryLog>,
    join_banners: Vec<JoinBannerItem>,
    dispatcher: AlertDispatcher,
    pending_reconnect: Option<PendingReconnect>,
    reconnect_history: Vec<(String, i64)>,
    last_reconnect_trigger_ms: i64,
    last_join_alert_ms: HashMap<String, i64>,
    recent_leave_times: HashMap<String, Vec<i64>>,
    profile_fetched_uids: HashSet<String>,
    lobby_scan_in_flight: HashSet<String>,
    lobby_scan_tx: Sender<bool>,
    lobby_scan_failed_uids: Arc<Mutex<HashSet<String>>>,
    recent_arrival_burst: VecDeque<(i64, String, String, Option<i64>)>,
    active_raid_wave_keys: HashSet<String>,
    pre_wave_arrivals: VecDeque<(i64, String, String)>,
    pre_wave_anchor_keys: HashSet<String>,
    last_portal_spawn_ms: Option<i64>,
    portal_anchor_keys: HashSet<String>,
    prior_raid_exposures: HashMap<String, usize>,
    last_configuring_actor: Option<(i64, i64)>,
    bot_probe_attempted_keys: HashSet<String>,
    bot_raid_wave_alerted_at_ms: i64,
    recent_unpacked_avatars: HashMap<String, (Option<String>, Option<String>, i64)>,
    auth: AuthSessionState,
    friends: Vec<VrcFriend>,
    notifications: Vec<VrcNotificationItem>,
    vrc_favorites: Vec<VrcFavoriteItem>,
    player_moderations: Vec<VrcPlayerModeration>,
    my_groups: Vec<ManagedGroupSummary>,
    selected_group_instances: Vec<GroupInstanceItem>,
    selected_group_audits: Vec<GroupAuditEntry>,
    selected_group_bans: Vec<GroupBanEntry>,
    selected_group_scan_rows: Vec<GroupMemberScanRow>,
    selected_group_requests: Vec<GroupJoinRequestItem>,
    sleeper_bot_clusters: Vec<SleeperBotCluster>,
    suggested_bans: Vec<SuggestedBanEntry>,
    outstanding_moderations: Vec<GroupAuditEntry>,
    seen_audit_ids: HashSet<String>,
    group_scan_status: Option<String>,
    user_search_results: Vec<UserSearchHit>,
    world_search_results: Vec<WorldSearchHit>,
    group_search_results: Vec<GroupSearchHit>,
    avtrdb_results: Vec<AvtrDbHit>,
    user_icons: Vec<UserIconItem>,
    screenshots: Vec<ScreenshotEntry>,
    analytics_cache: AnalyticsBundle,
    last_analytics_refresh_ms: i64,
    osc_listener: Option<OscChatboxListener>,
    osc_rx: Option<Receiver<String>>,
    last_manual_osc_sent_ms: i64,
    osc_ticker_last_sent_ms: i64,
    osc_ticker_phase: usize,
    osc_ticker_was_showing: bool,
    pipeline_rx: Receiver<PipelineMsg>,
    pipeline_tx: Sender<PipelineMsg>,
    tts_voices: Vec<String>,
    status_message: Option<String>,
    // Speech, Auto-Shield, VRCX data & DB snapshot cache
    speech_hub: SpeechEngineHub,
    speech_mic_level: u8,
    speech_speaker_level: u8,
    speech_mic_hypothesis: String,
    speech_speaker_hypothesis: String,
    speech_status: String,
    whisper_dl: WhisperDownloadManager,
    whisper_models_cache: Vec<WhisperModelStatus>,
    whisper_runtime_cache: bool,
    audio_input_devices: Vec<AudioDeviceItem>,
    audio_output_devices: Vec<AudioDeviceItem>,
    ocr_hub: OcrHub,
    ocr_status: String,
    ocr_last_scan_ms: i64,
    ocr_recent_dedup: HashMap<String, i64>,
    local_vrcset_moderations: HashMap<String, i16>,
    last_vrcset_refresh_ms: i64,
    invite_messages: Vec<VrcInviteMessage>,
    avatar_moderations: Vec<VrcAvatarModeration>,
    calendar_events: Vec<VrcCalendarEvent>,
    blocked_groups: Vec<VrcBlockedGroup>,
    group_invites: Vec<VrcGroupInvite>,
    moderation_reports: Vec<VrcModerationReport>,
    user_prints: Vec<VrcPrintItem>,
    own_avatars: Vec<VrcOwnAvatarItem>,
    vrc_config: VrcConfigSettings,
    last_vrc_config_refresh_ms: i64,
    now_playing_text: Option<String>,
    device_login: Option<DeviceLoginInfo>,
    device_login_status: Option<String>,
    device_login_cancel: Option<Arc<std::sync::atomic::AtomicBool>>,
    server_status: Option<VrcServerStatus>,
    current_world_detail: Option<VrcWorldDetail>,
    inspected_world: Option<VrcWorldDetail>,
    auto_status_current_mode: String,
    db_cache_dirty: bool,
    last_db_cache_ms: i64,
    groups_digest_ms: i64,
    cached_instance_groups: Vec<InstanceGroupDigest>,
    cached_world_notes: Vec<PersistentNote>,
    cached_world_notes_id: Option<String>,
    cached_alerts: Vec<AlertRecord>,
    cached_watchlist: Vec<WatchlistEntry>,
    cached_subs: Vec<WatchlistSubscription>,
    cached_tags: Vec<CustomTag>,
    cached_crash_snapshots: Vec<CrashSnapshot>,
    cached_social_feed: Vec<SocialFeedEntry>,
    cached_friend_log: Vec<FriendLogEntry>,
    cached_profile_changes: Vec<ProfileChangeRecord>,
    cached_chat_messages: Vec<ChatMessageRecord>,
    cached_incidents: Vec<ModerationIncident>,
    cached_automod_rules: Vec<AutoModRule>,
    cached_shield_overrides: Vec<UserShieldOverride>,
    cached_resource_loads: Vec<ResourceLoadEvent>,
    cached_ai_reports: Vec<AiIntelReport>,
    cached_presence: Vec<OnlinePresenceEntry>,
    cached_instance_actions: Vec<InstanceActionLog>,
    cached_all_mod_actions: Vec<InstanceActionLog>,
    cached_mod_highlights: HashMap<String, UserModHighlight>,
    cached_field_mod_reports: Vec<FieldModReport>,
    cached_speaker_incidents: Vec<SpeakerTraceIncident>,
    cached_speaker_suspects: Vec<SpeakerSuspectTally>,
    watchlist_ai_investigation: Option<AiIntelReport>,
    last_sfx_hotkey_event: Option<(i64, String, String)>,
    isolated_test_mode: bool,
    keyword_mod_hits: VecDeque<KeywordModerationHit>,
    keyword_strikes: HashMap<String, Vec<(i64, String)>>,
    visible_nametags_recent: HashMap<String, i64>,
    recent_ocr_keyword_overlap: VecDeque<(i64, String, Option<String>, String, Vec<String>)>,
    ai_busy_status: Option<String>,
    ai_in_flight_keys: HashSet<String>,
    cached_stats: (i64, i64, i64, i64, i64, i64),
    cached_watchlist_intel: HashMap<String, WatchlistCardIntel>,
}

impl EngineCore {
    fn now_ms() -> i64 {
        chrono::Utc::now().timestamp_millis()
    }

    fn sync_priority(&mut self) {
        let want = self.process.vrchat_running && self.settings.low_impact_priority;
        if want != self.last_priority_below_normal {
            win32::set_self_below_normal(want);
            self.last_priority_below_normal = want;
        }
    }

    fn is_self_user(&self, user_id: Option<&str>, display_name: &str) -> bool {
        if let (Some(uid), Some(local_uid)) = (user_id, self.instance.local_user_id.as_deref()) {
            if !local_uid.is_empty() && uid.eq_ignore_ascii_case(local_uid) {
                return true;
            }
        }
        if let (Some(uid), Some(auth_uid)) = (user_id, self.auth.user_id.as_deref()) {
            if !auth_uid.is_empty() && uid.eq_ignore_ascii_case(auth_uid) {
                return true;
            }
        }
        if let Some(local_name) = self.instance.local_display_name.as_deref() {
            if !local_name.is_empty() && display_name.eq_ignore_ascii_case(local_name) {
                return true;
            }
        }
        false
    }

    fn is_user_trusted_or_muted(
        &self,
        user_id: Option<&str>,
        display_name: &str,
        watchlist: &[WatchlistEntry],
    ) -> bool {
        if self.settings.trusted_user_ids.iter().any(|id| {
            user_id
                .map(|u| u.eq_ignore_ascii_case(id))
                .unwrap_or(false)
        }) {
            return true;
        }
        if self
            .settings
            .trusted_display_names
            .iter()
            .any(|n| n.eq_ignore_ascii_case(display_name))
        {
            return true;
        }
        watchlist.iter().any(|w| w.severity == Severity::Trusted)
    }

    fn push_telemetry(&mut self, item: InstanceTelemetryLog) {
        self.recent_telemetry.push_front(item);
        while self.recent_telemetry.len() > 250 {
            self.recent_telemetry.pop_back();
        }
    }

    fn emit_alert(&mut self, alert: AlertRecord, force_popup: bool, sound_ov: Option<bool>, tts_ov: Option<bool>) {
        if !self.settings.alerts_master_enabled && !force_popup && alert.category != "system" {
            return;
        }
        if !self.settings.alert_categories.is_enabled(&alert.category) && !force_popup {
            return;
        }
        if let Some(uid) = &alert.user_id {
            if self
                .settings
                .ignored_alert_keys
                .iter()
                .any(|k| k.eq_ignore_ascii_case(uid))
            {
                return;
            }
        }
        let _ = self.db.record_alert(&alert);
        self.db_cache_dirty = true;
        self.dispatcher
            .dispatch(&alert, &self.settings, force_popup, sound_ov, tts_ov);
    }

    fn sort_preserved_players(players: &mut [LivePlayer]) {
        players.sort_by(|a, b| {
            a.is_local_player
                .cmp(&b.is_local_player)
                .then_with(|| b.watchlist_matches.is_empty().cmp(&a.watchlist_matches.is_empty()))
                .then_with(|| b.bot_risk_score.cmp(&a.bot_risk_score))
                .then_with(|| (!b.flag_reasons.is_empty()).cmp(&(!a.flag_reasons.is_empty())))
                .then_with(|| b.notes.is_empty().cmp(&a.notes.is_empty()))
                .then_with(|| {
                    a.display_name
                        .to_ascii_lowercase()
                        .cmp(&b.display_name.to_ascii_lowercase())
                })
        });
    }

    /// Captures all active players plus same-instance recent departures into `last_disconnected_instance`
    /// without clearing `self.players` (used on crash/disconnect telemetry before room teardown completes).
    fn capture_last_disconnected_snapshot(&mut self, reason: &str, extra: &[LivePlayer]) {
        let Some(wid) = self.instance.world_id.clone().filter(|w| !w.trim().is_empty()) else {
            return;
        };
        let now = Self::now_ms();
        let inst_joined_at = self.instance.joined_at.unwrap_or(0);
        let min_ts = inst_joined_at.saturating_sub(2_000);
        let loc_val = self
            .instance
            .location
            .clone()
            .filter(|l| !l.trim().is_empty())
            .unwrap_or_else(|| wid.clone());

        let mut preserved: Vec<LivePlayer> = Vec::with_capacity(self.players.len() + extra.len());
        for p in extra {
            if !preserved.iter().any(|x| x.key == p.key) {
                preserved.push(p.clone());
            }
        }
        for p in self.players.values() {
            if !preserved.iter().any(|x| x.key == p.key) {
                preserved.push(p.clone());
            }
        }
        for r in &self.recent_left {
            if (inst_joined_at == 0 || r.last_seen_at >= min_ts)
                && !preserved.iter().any(|x| x.key == r.key)
            {
                preserved.push(r.clone());
            }
        }
        if preserved.is_empty() {
            return;
        }
        Self::sort_preserved_players(&mut preserved);
        self.last_disconnected_instance = Some(LastInstanceMemory {
            location: loc_val,
            world_id: wid,
            world_name: self.instance.world_name.clone(),
            ended_at: now,
            disconnect_reason: reason.to_string(),
            restored_from_db: false,
            players: preserved,
        });
    }

    fn refresh_player_record_from_db(
        &mut self,
        p: &mut LivePlayer,
        wl_all: &[WatchlistEntry],
        all_players: &[LivePlayer],
        world_id: Option<&str>,
    ) {
        let notes = self.db.notes_for_user(
            p.user_id.as_deref(),
            Some(&p.key),
            Some(&p.display_name),
        );
        let enc = self
            .db
            .get_encounter_by_user_id_or_name(p.user_id.as_deref(), &p.display_name)
            .or_else(|| self.db.get_encounter(&p.key).ok().flatten());
        let tags = self.db.list_entity_tags(
            Some(NoteEntityType::User),
            p.user_id.as_deref().or(Some(&p.key)),
            Some(&p.display_name),
        );

        p.notes = notes;
        p.entity_tags = tags;
        if let Some(e) = enc {
            p.encounter_count = p.encounter_count.max(e.encounter_count);
            p.total_seen_seconds = p.total_seen_seconds.max(e.total_seconds);
            if p.encounter_note.is_empty() {
                p.encounter_note = e.notes;
            }
            if p.trust_rank.is_none() {
                p.trust_rank = e.trust_rank;
            }
            if p.account_created_at.is_none() {
                p.account_created_at = e.account_created_at;
            }
            if p.current_avatar_name.is_none() {
                p.current_avatar_name = e.last_avatar_name;
            }
        }
        if let Some(uid) = p.user_id.as_deref() {
            if let Some(snap) = self.db.load_cached_profile_snapshot(uid, 0) {
                if p.bio.is_none() {
                    p.bio = snap.bio;
                }
                if p.status_description.is_none() {
                    p.status_description = snap.status_description;
                }
                if p.pronouns.is_none() {
                    p.pronouns = snap.pronouns;
                }
                if p.trust_rank.is_none() {
                    p.trust_rank = snap.trust_rank;
                }
                if p.account_created_at.is_none() {
                    p.account_created_at = snap.account_created_at;
                }
                if p.last_platform.is_none() {
                    p.last_platform = snap.last_platform;
                }
                p.age_verified = p.age_verified || snap.age_verified;
                p.is_vrc_plus = p.is_vrc_plus || snap.is_vrc_plus;
                if p.thumbnail_url.is_none() {
                    p.thumbnail_url = snap.thumbnail_url;
                }
                p.api_enriched = true;
            }
            if p.groups.is_empty() || p.mutual_friends.is_empty() || p.mutual_groups.is_empty() {
                let (groups, m_friends, m_groups) = self.db.get_cached_player_intel(uid);
                if p.groups.is_empty() {
                    p.groups = groups;
                }
                if p.mutual_friends.is_empty() {
                    p.mutual_friends = m_friends;
                }
                if p.mutual_groups.is_empty() {
                    p.mutual_groups = m_groups;
                }
            }
            p.profile_change_count = self.db.list_profile_changes(Some(uid), 30).len();
        }
        if p.account_age_days.is_none() {
            p.account_age_days = detection::compute_account_age_days(p.account_created_at.as_deref());
        }
        p.is_friend = p
            .user_id
            .as_deref()
            .map(|uid| self.friends.iter().any(|f| f.id.eq_ignore_ascii_case(uid)))
            .unwrap_or(p.is_friend);
        p.is_staff = p
            .user_id
            .as_deref()
            .map(|uid| {
                self.settings
                    .staff_user_ids
                    .iter()
                    .any(|s| s.eq_ignore_ascii_case(uid))
            })
            .unwrap_or(false);
        p.is_utility_bot = p
            .user_id
            .as_deref()
            .map(|uid| {
                self.settings
                    .utility_bot_user_ids
                    .iter()
                    .any(|s| s.eq_ignore_ascii_case(uid))
            })
            .unwrap_or(false);
        p.watchlist_matches = match_watchlist_for_player(p, wl_all, world_id);
        p.trusted_ignored = self.is_user_trusted_or_muted(
            p.user_id.as_deref(),
            &p.display_name,
            &p.watchlist_matches,
        );
        Self::populate_player_shield_state(p, &self.player_moderations, &self.local_vrcset_moderations);
        let av_notes = if p.current_avatar_name.is_some() || p.current_avatar_id.is_some() {
            self.db.notes_for_entity(
                NoteEntityType::Avatar,
                p.current_avatar_id.as_deref(),
                p.current_avatar_name.as_deref(),
            )
        } else {
            Vec::new()
        };
        p.recent_avatar_notice = av_notes
            .iter()
            .find(|n| !n.content.trim().is_empty())
            .map(|n| n.content.trim().to_string());
        let mut flags = evaluate_factual_flags(p, all_players, &self.settings);
        if !p.is_local_player && !p.is_staff && !p.trusted_ignored {
            for n in av_notes.iter().filter(|n| n.severity >= Severity::Warning) {
                let preview: String = n.content.trim().chars().take(72).collect();
                flags.push(FlagReason {
                    code: "avatar_note_flag".to_string(),
                    label: format!(
                        "Avatar Note [{}]: {} — {}",
                        n.severity.label(),
                        p.current_avatar_name.as_deref().unwrap_or(&n.entity_name),
                        preview
                    ),
                    severity: n.severity,
                    source_basis: "Avatar Note".to_string(),
                });
            }
        }
        flags.retain(|f| f.code != "bot_raid");
        p.flag_reasons = flags;
    }

    fn refresh_disconnected_memory_intel(&mut self) {
        let wl_all = self.db.list_watchlist();
        if let Some(mut mem) = self.last_disconnected_instance.take() {
            let wid = Some(mem.world_id.clone());
            let base_all = mem.players.clone();
            for p in &mut mem.players {
                self.refresh_player_record_from_db(p, &wl_all, &base_all, wid.as_deref());
            }
            let raid_ctx = build_raid_lobby_context_ex(
                &mem.players,
                &self.active_raid_wave_keys,
                &[],
                &self.pre_wave_anchor_keys,
                &self.portal_anchor_keys,
                &self.prior_raid_exposures,
            );
            for p in &mut mem.players {
                apply_bot_raid_flags(p, &raid_ctx, &self.settings);
            }
            Self::sort_preserved_players(&mut mem.players);
            self.last_disconnected_instance = Some(mem);
        }

        if !self.recent_left.is_empty() {
            let wid = self.instance.world_id.clone();
            let mut left_vec: Vec<LivePlayer> = self.recent_left.iter().cloned().collect();
            let base_all = left_vec.clone();
            for p in &mut left_vec {
                self.refresh_player_record_from_db(p, &wl_all, &base_all, wid.as_deref());
            }
            let raid_ctx = build_raid_lobby_context_ex(
                &left_vec,
                &self.active_raid_wave_keys,
                &[],
                &self.pre_wave_anchor_keys,
                &self.portal_anchor_keys,
                &self.prior_raid_exposures,
            );
            for p in &mut left_vec {
                apply_bot_raid_flags(p, &raid_ctx, &self.settings);
            }
            self.recent_left = VecDeque::from(left_vec);
        }
    }

    fn restore_last_disconnected_instance(&mut self) {
        let histories = self.db.list_instance_history(8);
        for hist in histories {
            if hist.location.trim().is_empty() || hist.world_id.trim().is_empty() {
                continue;
            }
            let parts = self.db.list_instance_participants(&hist.id, 200);
            if parts.is_empty() {
                continue;
            }
            if self.last_joinable_location.is_none() {
                self.last_joinable_location = Some(hist.location.clone());
                self.last_joinable_world_name =
                    (!hist.world_name.trim().is_empty()).then(|| hist.world_name.clone());
            }
            let mut players = Vec::with_capacity(parts.len());
            for pt in parts {
                let mut lp = LivePlayer {
                    key: pt.user_key.clone(),
                    user_id: pt.user_id.clone(),
                    display_name: pt.display_name.clone(),
                    joined_at: pt.joined_at,
                    last_seen_at: pt.left_at.unwrap_or(pt.joined_at),
                    is_local_player: false,
                    current_avatar_name: pt.last_avatar_name.clone(),
                    current_avatar_id: None,
                    current_avatar_author: None,
                    last_avatar_size_mb: None,
                    last_avatar_particles: None,
                    last_avatar_audio_sources: None,
                    last_avatar_colliders: None,
                    avatar_switch_count: 0,
                    recent_avatar_switches: Vec::new(),
                    encounter_count: 1,
                    total_seen_seconds: pt.dwell_seconds.max(0),
                    trusted_ignored: false,
                    notes: Vec::new(),
                    encounter_note: String::new(),
                    entity_tags: Vec::new(),
                    watchlist_matches: Vec::new(),
                    recent_avatar_notice: None,
                    api_enriched: false,
                    trust_rank: pt.trust_rank.clone(),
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
                if lp.user_id.as_deref().is_some_and(|u| {
                    self.instance
                        .local_user_id
                        .as_deref()
                        .is_some_and(|l| l.eq_ignore_ascii_case(u))
                }) {
                    lp.is_local_player = true;
                }
                players.push(lp);
            }
            let reason = if hist.left_at.is_some() {
                "Restored from SQLite session history".to_string()
            } else {
                "Restored from unclosed SQLite lobby (prior crash/exit)".to_string()
            };
            self.last_disconnected_instance = Some(LastInstanceMemory {
                location: hist.location,
                world_id: hist.world_id,
                world_name: (!hist.world_name.trim().is_empty()).then_some(hist.world_name),
                ended_at: hist.left_at.unwrap_or(hist.joined_at),
                disconnect_reason: reason,
                restored_from_db: true,
                players,
            });
            self.refresh_disconnected_memory_intel();
            break;
        }
    }

    fn close_current_instance(&mut self, reason: &str) {
        let now = Self::now_ms();
        let active_keys: Vec<String> = self.players.keys().cloned().collect();
        let mut closed_players: Vec<LivePlayer> = Vec::with_capacity(active_keys.len());
        for k in active_keys {
            if let Some(mut p) = self.players.remove(&k) {
                let dwell = ((now - p.joined_at) / 1000).max(0);
                p.last_seen_at = now;
                p.total_seen_seconds += dwell;
                let _ = self.db.add_encounter_seconds(&p.key, dwell);
                if let Some(hist_id) = &self.current_instance_history_id {
                    let _ = self.db.upsert_participant(
                        hist_id,
                        self.instance.location.as_deref().unwrap_or(""),
                        self.instance.world_id.as_deref().unwrap_or(""),
                        self.instance.world_name.as_deref(),
                        &p.key,
                        p.user_id.as_deref(),
                        &p.display_name,
                        p.joined_at,
                        Some(now),
                        dwell,
                        "left",
                        Some(reason),
                        p.current_avatar_name.as_deref(),
                    );
                }
                self.recent_left.retain(|r| r.key != p.key);
                self.recent_left.push_front(p.clone());
                closed_players.push(p);
            }
        }
        while self.recent_left.len() > 120 {
            self.recent_left.pop_back();
        }
        self.capture_last_disconnected_snapshot(reason, &closed_players);
        if let Some(hist_id) = self.current_instance_history_id.take() {
            let _ = self
                .db
                .update_instance_history(&hist_id, None, Some(now), None);
        }
        if let (Some(wid), Some(wname), Some(joined)) = (
            self.instance.world_id.as_deref(),
            self.instance.world_name.as_deref(),
            self.instance.joined_at,
        ) {
            let dwell = ((now - joined) / 1000).max(0);
            self.db.record_world_visit(wid, wname, dwell, now, false);
        }
        self.instance.location = None;
        self.instance.world_id = None;
        self.instance.instance_id = None;
        self.instance.world_name = None;
        self.instance.joined_at = None;
        self.instance.is_instance_master = false;
        self.instance.master_name = None;
        self.instance.active_group_id = None;
        self.instance.is_age_gated = false;
        self.now_playing_text = None;
        self.db_cache_dirty = true;
    }

    fn build_watchlist_associate_targets(
        &self,
        wl_all: &[WatchlistEntry],
        candidate_for_uid: Option<&str>,
    ) -> Vec<WatchlistAssociateTarget> {
        let target_uids: Vec<String> = wl_all
            .iter()
            .filter(|w| w.severity != Severity::Trusted && w.entity_type == "user" && w.target_value.starts_with("usr_"))
            .map(|w| w.target_value.clone())
            .collect();
        let co_counts = candidate_for_uid
            .filter(|u| !u.is_empty())
            .map(|u| self.db.get_co_instance_counts_map(u, &target_uids))
            .unwrap_or_default();

        wl_all
            .iter()
            .filter(|w| w.severity != Severity::Trusted && w.entity_type == "user")
            .map(|w| {
                let tuid = if w.target_value.starts_with("usr_") {
                    Some(w.target_value.clone())
                } else {
                    None
                };
                let (groups, mf, mg) = if let Some(u) = &tuid {
                    self.db.get_cached_player_intel(u)
                } else {
                    (Vec::new(), Vec::new(), Vec::new())
                };
                WatchlistAssociateTarget {
                    entry: w.clone(),
                    target_user_id: tuid,
                    groups,
                    mutual_friend_ids: mf.into_iter().map(|m| m.id.to_ascii_lowercase()).collect(),
                    mutual_group_ids: mg.into_iter().map(|m| m.id.to_ascii_lowercase()).collect(),
                    co_instance_counts: co_counts.clone(),
                }
            })
            .collect()
    }

    fn refresh_live_player_intel(&mut self, key: &str) {
        let wl_all = self.db.list_watchlist();
        let Some(p) = self.players.get(key).cloned() else {
            return;
        };
        let assoc_targets = self.build_watchlist_associate_targets(&wl_all, p.user_id.as_deref());

        let notes = self.db.notes_for_user(
            p.user_id.as_deref(),
            Some(&p.key),
            Some(&p.display_name),
        );
        let enc = self.db.get_encounter(&p.key).ok().flatten();
        let mut tags = Vec::new();
        if let Some(uid) = &p.user_id {
            tags.extend(self.db.list_entity_tags(
                Some(NoteEntityType::User),
                Some(uid),
                Some(&p.display_name),
            ));
        } else {
            tags.extend(self.db.list_entity_tags(
                Some(NoteEntityType::User),
                Some(&p.key),
                Some(&p.display_name),
            ));
        }

        let profile_changes_cnt = p
            .user_id
            .as_deref()
            .map(|uid| self.db.list_profile_changes(Some(uid), 30).len())
            .unwrap_or(0);

        let friend_ids: Vec<String> = self.friends.iter().map(|f| f.id.clone()).collect();
        let mut updated = p;
        updated.notes = notes;
        if let Some(e) = enc {
            updated.encounter_count = e.encounter_count;
            updated.total_seen_seconds = e.total_seconds;
            updated.encounter_note = e.notes;
            if updated.trust_rank.is_none() {
                updated.trust_rank = e.trust_rank;
            }
            if updated.account_created_at.is_none() {
                updated.account_created_at = e.account_created_at;
            }
        }
        updated.entity_tags = tags;
        updated.profile_change_count = profile_changes_cnt;
        updated.is_friend = updated
            .user_id
            .as_deref()
            .map(|uid| friend_ids.iter().any(|f| f.eq_ignore_ascii_case(uid)))
            .unwrap_or(updated.is_friend);
        updated.is_staff = updated
            .user_id
            .as_deref()
            .map(|uid| self.settings.staff_user_ids.iter().any(|s| s.eq_ignore_ascii_case(uid)))
            .unwrap_or(false);
        updated.is_utility_bot = updated
            .user_id
            .as_deref()
            .map(|uid| self.settings.utility_bot_user_ids.iter().any(|s| s.eq_ignore_ascii_case(uid)))
            .unwrap_or(false);

        let wl_matches =
            match_watchlist_for_player(&updated, &wl_all, self.instance.world_id.as_deref());
        updated.trusted_ignored = self.is_user_trusted_or_muted(
            updated.user_id.as_deref(),
            &updated.display_name,
            &wl_matches,
        );
        updated.watchlist_matches = wl_matches;
        updated.associate_links = detect_associate_links(&updated, &assoc_targets);
        updated.co_instance_links = self
            .db
            .get_co_instance_links(&updated.key, updated.user_id.as_deref(), 20);
        let local_uid = self
            .instance
            .local_user_id
            .clone()
            .or_else(|| self.auth.user_id.clone());
        updated.co_clusters = self.db.get_co_instance_clusters_for_user(
            &updated.key,
            updated.user_id.as_deref(),
            2,
            local_uid.as_deref(),
        );
        updated.multi_place_links = self
            .db
            .get_multi_place_links(&updated.key, updated.user_id.as_deref(), 15);
        let act_prof = self.db.get_user_activity_profile(
            &updated.key,
            updated.user_id.as_deref(),
            &updated.display_name,
        );
        let same_avi_wearers = self.db.find_users_who_wore_avatar(
            updated.current_avatar_name.as_deref(),
            updated.current_avatar_id.as_deref(),
            updated.user_id.as_deref(),
            &updated.display_name,
        );
        // Only query activity schedules for watchlisted users who already show a name/leet or same-avatar link!
        let mut flagged_acts: HashMap<String, UserActivityProfile> = HashMap::new();
        for w in wl_all
            .iter()
            .filter(|w| w.entity_type == "user" && w.severity != Severity::Trusted)
        {
            let is_var = detection::are_name_variants(&updated.display_name, &w.display_name).is_some();
            let is_same_avi = same_avi_wearers.iter().any(|(u, dn, _)| {
                u.as_deref()
                    .map(|uid| uid.eq_ignore_ascii_case(&w.target_value))
                    .unwrap_or(false)
                    || dn.eq_ignore_ascii_case(&w.display_name)
            });
            if !is_var && !is_same_avi {
                continue;
            }
            let wuid = if w.target_value.starts_with("usr_") {
                Some(w.target_value.as_str())
            } else {
                None
            };
            let wkey = wuid.unwrap_or(&w.display_name).to_ascii_lowercase();
            flagged_acts.insert(
                wkey,
                self.db
                    .get_user_activity_profile(&w.target_value.to_ascii_lowercase(), wuid, &w.display_name),
            );
        }
        let recent_encs = self.db.search_encounters("", 250);
        let mut alt_matches = detect_alt_and_repeat_offender_patterns(
            &updated,
            &wl_all,
            &recent_encs,
            &same_avi_wearers,
            Some(&act_prof),
            &flagged_acts,
        );
        let all_players_vec: Vec<LivePlayer> = self.players.values().cloned().collect();
        let avatar_cross_links = self.db.find_avatar_cross_links(
            updated.current_avatar_name.as_deref(),
            updated.current_avatar_id.as_deref(),
            updated.current_avatar_author.as_deref(),
            updated.user_id.as_deref(),
            &updated.display_name,
        );
        enrich_alt_patterns_with_avatar_links(
            &mut alt_matches,
            &updated,
            &avatar_cross_links,
            &wl_all,
            &all_players_vec,
        );
        updated.alt_pattern_matches = alt_matches;
        updated.activity_profile = Some(act_prof);

        // Attach cached Gemini/AI reports for this player's avatar and account (if any)
        let av_key = updated
            .current_avatar_id
            .as_deref()
            .filter(|s| !s.trim().is_empty())
            .or(updated.current_avatar_name.as_deref())
            .unwrap_or("");
        updated.avatar_ai_report = if !av_key.is_empty() {
            self.db.get_ai_intel_report("avatar_check", av_key)
        } else {
            None
        };
        let acct_key = updated
            .user_id
            .as_deref()
            .unwrap_or(&updated.display_name);
        updated.account_ai_report = self.db.get_ai_intel_report("account_bg_check", acct_key);

        let av_notes = if updated.current_avatar_name.is_some() || updated.current_avatar_id.is_some() {
            self.db.notes_for_entity(
                NoteEntityType::Avatar,
                updated.current_avatar_id.as_deref(),
                updated.current_avatar_name.as_deref(),
            )
        } else {
            Vec::new()
        };
        updated.recent_avatar_notice = av_notes
            .iter()
            .find(|n| !n.content.trim().is_empty())
            .map(|n| n.content.trim().to_string());

        let recent_left_vec: Vec<LivePlayer> = self.recent_left.iter().cloned().collect();
        updated.flag_reasons = evaluate_factual_flags(&updated, &all_players_vec, &self.settings);
        if !updated.is_local_player && !updated.is_staff && !updated.trusted_ignored {
            for n in av_notes.iter().filter(|n| n.severity >= Severity::Warning) {
                let preview: String = n.content.trim().chars().take(72).collect();
                updated.flag_reasons.push(FlagReason {
                    code: "avatar_note_flag".to_string(),
                    label: format!(
                        "Avatar Note [{}]: {} — {}",
                        n.severity.label(),
                        updated.current_avatar_name.as_deref().unwrap_or(&n.entity_name),
                        preview
                    ),
                    severity: n.severity,
                    source_basis: "Avatar Note".to_string(),
                });
            }
        }
        let raid_ctx = build_raid_lobby_context_ex(
            &all_players_vec,
            &self.active_raid_wave_keys,
            &recent_left_vec,
            &self.pre_wave_anchor_keys,
            &self.portal_anchor_keys,
            &self.prior_raid_exposures,
        );
        apply_bot_raid_flags(&mut updated, &raid_ctx, &self.settings);

        Self::populate_player_shield_state(
            &mut updated,
            &self.player_moderations,
            &self.local_vrcset_moderations,
        );

        self.players.insert(key.to_string(), updated);
        self.db_cache_dirty = true;
    }

    fn ensure_bot_raid_custom_tag(&mut self) {
        if !self
            .cached_tags
            .iter()
            .any(|t| t.name.eq_ignore_ascii_case("BotRaid"))
        {
            let _ = self.db.upsert_custom_tag(CustomTag {
                id: "tag-botraid".to_string(),
                name: "BotRaid".to_string(),
                color: "#ef4444".to_string(),
                description: "Confirmed or suspected automated raid bot account".to_string(),
                default_priority: 1,
                alert_on_join: true,
                created_at: Self::now_ms(),
            });
            self.db_cache_dirty = true;
        }
    }

    fn upsert_bot_watchlist_account(
        &mut self,
        user_id: Option<&str>,
        display_name: &str,
        signals: &[String],
        score: u8,
        extra_tags: &[&str],
    ) {
        self.ensure_bot_raid_custom_tag();
        let target = user_id
            .filter(|u| !u.trim().is_empty())
            .unwrap_or(display_name)
            .to_string();
        let wl_id = format!("wl-{}", norm_key(&target));
        let mut tags = vec!["BotRaid".to_string()];
        for t in extra_tags {
            if !tags.iter().any(|x| x.eq_ignore_ascii_case(t)) {
                tags.push((*t).to_string());
            }
        }
        let loc = self.instance.location.clone();
        let note = if signals.is_empty() {
            format!("Auto-flagged suspected Bot/Raid account (score {}).", score)
        } else {
            format!("Bot/Raid score {}: {}", score, signals.join(" | "))
        };
        let _ = self.db.upsert_watchlist(WatchlistEntry {
            id: wl_id,
            entity_type: "user".to_string(),
            target_value: target.clone(),
            display_name: display_name.to_string(),
            severity: if score >= 75 { Severity::Critical } else { Severity::High },
            priority: if score >= 75 { 1 } else { 2 },
            tags,
            notes: note,
            alert_on_join: true,
            alert_on_online: user_id.is_some(),
            alert_on_offline: false,
            sound_enabled: true,
            tts_enabled: true,
            silent: false,
            auto_shield: AutoShieldFlags::default(),
            last_known_state: "in_instance".to_string(),
            last_known_location: loc,
            last_status_change: None,
            created_at: 0,
            updated_at: 0,
        });
        let _ = self.db.add_entity_tag(
            NoteEntityType::User,
            &target,
            display_name,
            "BotRaid",
            "#ef4444",
        );
        self.db_cache_dirty = true;
    }

    fn record_arrival_signal(
        &mut self,
        ts_ms: i64,
        key: String,
        user_id: Option<String>,
        display_name: String,
        actor_id: Option<i64>,
        is_catchup: bool,
        bg_tx: &Sender<BgCmd>,
    ) {
        if is_catchup || !self.settings.auto_bot_raid_detection {
            return;
        }
        if self.is_self_user(user_id.as_deref(), &display_name) {
            return;
        }
        if let Some(uid) = user_id.as_deref() {
            if self.friends.iter().any(|f| f.id.eq_ignore_ascii_case(uid)) {
                return;
            }
        }
        let wl = self.db.list_watchlist();
        let matched_wl: Vec<WatchlistEntry> = wl
            .into_iter()
            .filter(|w| {
                w.entity_type == "user"
                    && (w.display_name.eq_ignore_ascii_case(&display_name)
                        || user_id
                            .as_deref()
                            .map(|u| w.target_value.eq_ignore_ascii_case(u))
                            .unwrap_or(false))
            })
            .collect();
        if self.is_user_trusted_or_muted(user_id.as_deref(), &display_name, &matched_wl) {
            return;
        }

        // Track 180-second pre-wave rolling buffer so Lead Accounts arriving 5s–180s before a bot swarm are anchored.
        while let Some((front_ts, _, _)) = self.pre_wave_arrivals.front() {
            if ts_ms - *front_ts > 180_000 {
                self.pre_wave_arrivals.pop_front();
            } else {
                break;
            }
        }
        let norm_dn = norm_key(&display_name);
        if !self.pre_wave_arrivals.iter().any(|(_, ek, edn)| ek == &key || norm_key(edn) == norm_dn) {
            self.pre_wave_arrivals.push_back((ts_ms, key.clone(), display_name.clone()));
        }
        if let Some(pt_ts) = self.last_portal_spawn_ms {
            if (ts_ms - pt_ts).abs() <= 45_000 {
                self.portal_anchor_keys.insert(key.clone());
                self.portal_anchor_keys.insert(norm_dn.clone());
            }
        }

        while let Some((front_ts, _, _, _)) = self.recent_arrival_burst.front() {
            if ts_ms - *front_ts > 25_000 {
                self.recent_arrival_burst.pop_front();
            } else {
                break;
            }
        }

        if let Some(existing) = self
            .recent_arrival_burst
            .iter_mut()
            .find(|(_, ek, edn, _)| ek == &key || norm_key(edn) == norm_dn)
        {
            if user_id.is_some() {
                existing.1 = key.clone();
            }
            if existing.3.is_none() {
                existing.3 = actor_id;
            }
        } else {
            self.recent_arrival_burst
                .push_back((ts_ms, key.clone(), display_name.clone(), actor_id));
        }

        let thresh = self.settings.bot_raid_burst_threshold.max(3) as usize;
        let wave_len = self.recent_arrival_burst.len();
        if wave_len < thresh {
            return;
        }

        let hex4_count = self
            .recent_arrival_burst
            .iter()
            .filter(|(_, _, dn, _)| detection::extract_trailing_4hex(dn).is_some())
            .count();
        let actors: Vec<i64> = self
            .recent_arrival_burst
            .iter()
            .filter_map(|(_, _, _, a)| *a)
            .collect();
        let dense_actor_run = if actors.len() >= 4 {
            let min_a = *actors.iter().min().unwrap_or(&0);
            let max_a = *actors.iter().max().unwrap_or(&0);
            (max_a - min_a) <= (actors.len() as i64 * 3 + 4)
        } else {
            false
        };

        // Suppress normal crowded-room entry hydrate bursts during initial room load unless
        // overwhelming bot-farm evidence matches (prevents Quest/Steam crowd hydration false positives).
        let grace_ms = (self.settings.bot_suppress_entry_burst_secs as i64) * 1000;
        let since_join_ms = self
            .instance
            .joined_at
            .map(|j| ts_ms - j)
            .unwrap_or(60_000);
        if since_join_ms <= grace_ms
            && !(hex4_count >= thresh + 3 || (dense_actor_run && hex4_count >= 4))
        {
            return;
        }

        let mut names_sample: Vec<String> = Vec::new();
        for (_, ek, edn, _) in &self.recent_arrival_burst {
            self.active_raid_wave_keys.insert(ek.clone());
            self.active_raid_wave_keys.insert(norm_key(edn));
            if names_sample.len() < 10 {
                names_sample.push(edn.clone());
            }
        }
        for (ats, ak, adn) in &self.pre_wave_arrivals {
            let gap = ts_ms - *ats;
            if gap >= 5_000 && !self.active_raid_wave_keys.contains(ak) {
                self.pre_wave_anchor_keys.insert(ak.clone());
                self.pre_wave_anchor_keys.insert(norm_key(adn));
            }
        }
        let wave_newly_alerted = Self::now_ms() - self.bot_raid_wave_alerted_at_ms >= 45_000;
        if wave_newly_alerted {
            for (_, ak, adn) in &self.pre_wave_arrivals {
                *self.prior_raid_exposures.entry(ak.clone()).or_insert(0) += 1;
                *self.prior_raid_exposures.entry(norm_key(adn)).or_insert(0) += 1;
            }
        }

        let now = Self::now_ms();
        if now - self.bot_raid_wave_alerted_at_ms >= 45_000 && self.settings.alert_categories.bot_raid {
            self.bot_raid_wave_alerted_at_ms = now;
            let wn = self.instance.world_name.clone();
            let loc = self.instance.location.clone();
            let summary = format!(
                "{} synchronized arrivals in 25s ({} <4-hex> accounts, dense Photon run: {}) — Sample: {}",
                wave_len,
                hex4_count,
                if dense_actor_run { "YES" } else { "no" },
                names_sample.join(", ")
            );
            let _ = self.db.record_action_log(&InstanceActionLog {
                id: Uuid::new_v4().to_string(),
                instance_history_id: self.current_instance_history_id.clone(),
                timestamp: now,
                category: "moderation".to_string(),
                action_type: "bot_raid_wave".to_string(),
                world_name: wn.clone(),
                location: loc.clone(),
                actor_user_id: None,
                actor_display_name: None,
                target_user_id: None,
                target_display_name: None,
                detail: summary.clone(),
                severity: Severity::Critical,
            });
            self.emit_alert(
                AlertRecord {
                    id: Uuid::new_v4().to_string(),
                    timestamp: now,
                    category: "bot_raid".to_string(),
                    severity: Severity::Critical,
                    priority: 1,
                    priority_score: compute_priority_score(1, Severity::Critical, 40),
                    title: format!("BOT RAID WAVE DETECTED ({} accounts)", wave_len),
                    message: summary,
                    user_id: None,
                    display_name: Some(format!("{} raid arrivals", wave_len)),
                    world_name: wn,
                    location: loc,
                    note_preview: Some("Auto-probing suspect new accounts & checking shared groups...".to_string()),
                    tags: vec!["BotRaid".to_string(), "BurstWave".to_string()],
                    evidence: names_sample,
                    acknowledged: false,
                },
                true,
                None,
                None,
            );
            if self.settings.bot_raid_auto_warn_osc
                && !self.dispatcher.should_throttle("bot:osc_warn", 90)
            {
                let msg = format!(
                    "[SENTINEL] Automated bot/raid wave detected ({} arrivals) — shielding & moderation triage active.",
                    wave_len
                );
                let _ = osc::send_chatbox_osc_ex(
                    &self.settings.osc_target_host,
                    self.settings.osc_target_port,
                    &msg,
                    true,
                    false,
                );
            }
        }

        if self.settings.auto_probe_suspect_new_accounts
            && self.auth.status == AuthStatus::Authenticated
            && !self.settings.api_offline_mode
        {
            let burst_items: Vec<(String, String)> = self
                .recent_arrival_burst
                .iter()
                .map(|(_, k, dn, _)| (k.clone(), dn.clone()))
                .collect();
            for (k, dn) in burst_items {
                if self.bot_probe_attempted_keys.len() >= 25 {
                    break;
                }
                let p_uid = self.players.get(&k).and_then(|p| p.user_id.clone());
                let already_cached = self
                    .players
                    .get(&k)
                    .map(|p| p.account_created_at.is_some())
                    .unwrap_or(false);
                if !already_cached && self.bot_probe_attempted_keys.insert(k.clone()) {
                    let _ = bg_tx.send(BgCmd::ProbeBotSuspect {
                        player_key: k,
                        user_id: p_uid,
                        display_name: dn,
                    });
                }
            }
        }
    }

    fn recompute_bot_raid_scores(&mut self, bg_tx: Option<&Sender<BgCmd>>, is_catchup: bool) {
        let all_players_vec: Vec<LivePlayer> = self.players.values().cloned().collect();
        let recent_left_vec: Vec<LivePlayer> = self.recent_left.iter().cloned().collect();
        let ctx = build_raid_lobby_context_ex(
            &all_players_vec,
            &self.active_raid_wave_keys,
            &recent_left_vec,
            &self.pre_wave_anchor_keys,
            &self.portal_anchor_keys,
            &self.prior_raid_exposures,
        );
        let keys: Vec<String> = self.players.keys().cloned().collect();
        let mut auto_wl_queue: Vec<(Option<String>, String, Vec<String>, u8)> = Vec::new();
        let mut bot_alerts: Vec<(String, Option<String>, String, u8, Vec<String>)> = Vec::new();
        let mut lead_alerts: Vec<(String, Option<String>, String, u8, Vec<String>)> = Vec::new();
        let mut probe_queue: Vec<(String, Option<String>, String)> = Vec::new();
        let mut automod_candidates: Vec<LivePlayer> = Vec::new();
        let mut prevent_candidates: Vec<(String, Option<String>, String, u8, Vec<String>)> = Vec::new();
        let action_thresh = self.settings.bot_raid_action_threshold.clamp(55, 98);
        let inv_thresh = self
            .settings
            .bot_investigate_threshold
            .min(action_thresh.saturating_sub(5))
            .clamp(25, 80);

        for k in keys {
            if let Some(p) = self.players.get_mut(&k) {
                let preserved_av_note_flags: Vec<FlagReason> = if !p.is_local_player && !p.is_staff && !p.trusted_ignored {
                    p.flag_reasons
                        .iter()
                        .filter(|f| f.code == "avatar_note_flag")
                        .cloned()
                        .collect()
                } else {
                    Vec::new()
                };
                let mut rebuilt = evaluate_factual_flags(p, &all_players_vec, &self.settings);
                p.flag_reasons.clear();
                p.flag_reasons.append(&mut rebuilt);
                p.flag_reasons.extend(preserved_av_note_flags);
                apply_bot_raid_flags(p, &ctx, &self.settings);

                if !is_catchup && self.settings.auto_bot_raid_detection && p.bot_lead_score >= 60 {
                    lead_alerts.push((
                        p.key.clone(),
                        p.user_id.clone(),
                        p.display_name.clone(),
                        p.bot_lead_score,
                        p.bot_lead_reasons.clone(),
                    ));
                }

                if !is_catchup && self.settings.auto_bot_raid_detection && p.bot_risk_score >= action_thresh {
                    bot_alerts.push((
                        p.key.clone(),
                        p.user_id.clone(),
                        p.display_name.clone(),
                        p.bot_risk_score,
                        p.bot_signals.clone(),
                    ));
                    if self.settings.auto_watchlist_confirmed_bots && p.watchlist_matches.is_empty() {
                        auto_wl_queue.push((
                            p.user_id.clone(),
                            p.display_name.clone(),
                            p.bot_signals.clone(),
                            p.bot_risk_score,
                        ));
                    }
                }
                if !is_catchup && self.settings.auto_bot_raid_detection && !p.trusted_ignored {
                    if p.bot_risk_score >= action_thresh {
                        prevent_candidates.push((
                            p.key.clone(),
                            p.user_id.clone(),
                            p.display_name.clone(),
                            p.bot_risk_score,
                            p.bot_signals.clone(),
                        ));
                    }
                    if p.bot_risk_score >= inv_thresh || p.bot_cohort_key.is_some() {
                        automod_candidates.push(p.clone());
                    }
                }

                if !is_catchup
                    && self.settings.auto_probe_suspect_new_accounts
                    && self.auth.status == AuthStatus::Authenticated
                    && !self.settings.api_offline_mode
                    && p.account_created_at.is_none()
                    && is_suspect_for_bot_probe(p, &ctx)
                    && self.bot_probe_attempted_keys.len() < 25
                    && self.bot_probe_attempted_keys.insert(p.key.clone())
                {
                    probe_queue.push((p.key.clone(), p.user_id.clone(), p.display_name.clone()));
                }
            }
        }

        if let Some(tx) = bg_tx {
            for (player_key, user_id, display_name) in probe_queue {
                let _ = tx.send(BgCmd::ProbeBotSuspect {
                    player_key,
                    user_id,
                    display_name,
                });
            }
        }

        let now = Self::now_ms();
        let wn = self.instance.world_name.clone();
        let loc = self.instance.location.clone();
        for (k, uid, dn, score, reasons) in lead_alerts {
            if self.settings.alert_categories.bot_raid
                && !self.dispatcher.should_throttle(&format!("bot:lead:{}", k), 240)
            {
                self.emit_alert(
                    AlertRecord {
                        id: Uuid::new_v4().to_string(),
                        timestamp: now,
                        category: "bot_raid".to_string(),
                        severity: Severity::Critical,
                        priority: 1,
                        priority_score: compute_priority_score(1, Severity::Critical, score as i32 + 15),
                        title: format!("Suspected Raid Lead / Anchor: {} (Score {})", dn, score),
                        message: reasons.join(" | "),
                        user_id: uid,
                        display_name: Some(dn),
                        world_name: wn.clone(),
                        location: loc.clone(),
                        note_preview: Some("Temporal + relational anchor ahead of/linked to bot wave".to_string()),
                        tags: vec!["BotRaid".to_string(), "RaidLead".to_string()],
                        evidence: reasons,
                        acknowledged: false,
                    },
                    true,
                    None,
                    None,
                );
            }
        }
        for (k, uid, dn, score, sigs) in bot_alerts {
            if self.settings.alert_categories.bot_raid
                && !self.dispatcher.should_throttle(&format!("bot:acct:{}", k), 180)
            {
                self.emit_alert(
                    AlertRecord {
                        id: Uuid::new_v4().to_string(),
                        timestamp: now,
                        category: "bot_raid".to_string(),
                        severity: Severity::Critical,
                        priority: 1,
                        priority_score: compute_priority_score(1, Severity::Critical, score as i32),
                        title: format!("Raid Bot Confirmed: {} (Score {})", dn, score),
                        message: sigs.join(" | "),
                        user_id: uid,
                        display_name: Some(dn),
                        world_name: wn.clone(),
                        location: loc.clone(),
                        note_preview: None,
                        tags: vec!["BotRaid".to_string(), "AutoDetected".to_string()],
                        evidence: sigs,
                        acknowledged: false,
                    },
                    false,
                    None,
                    None,
                );
            }
        }

        if !is_catchup && self.settings.auto_bot_raid_detection && self.settings.alert_categories.bot_raid {
            for (gid, (gname, cnt)) in &ctx.raid_shared_group_ids {
                if !self.dispatcher.should_throttle(&format!("bot:grp:{}", gid), 300) {
                    self.emit_alert(
                        AlertRecord {
                            id: Uuid::new_v4().to_string(),
                            timestamp: now,
                            category: "bot_raid".to_string(),
                            severity: Severity::Critical,
                            priority: 1,
                            priority_score: compute_priority_score(1, Severity::Critical, 35),
                            title: format!("Suspected Raid Group Cohort: {} ({})", gname, cnt),
                            message: format!(
                                "{} suspect/new accounts share VRChat group \"{}\" ({}).",
                                cnt, gname, gid
                            ),
                            user_id: None,
                            display_name: Some(gname.clone()),
                            world_name: wn.clone(),
                            location: loc.clone(),
                            note_preview: None,
                            tags: vec!["BotRaid".to_string(), "RaidGroup".to_string()],
                            evidence: vec![format!("Group ID: {}", gid)],
                            acknowledged: false,
                        },
                        true,
                        None,
                        None,
                    );
                }
            }
            for (day, cnt) in &ctx.date_joined_counts {
                if *cnt >= 3 && !self.dispatcher.should_throttle(&format!("bot:batch:{}", day), 300) {
                    self.emit_alert(
                        AlertRecord {
                            id: Uuid::new_v4().to_string(),
                            timestamp: now,
                            category: "bot_raid".to_string(),
                            severity: Severity::High,
                            priority: 1,
                            priority_score: compute_priority_score(1, Severity::High, 25),
                            title: format!("Same-Day New-Account Swarm: {} from {}", cnt, day),
                            message: format!(
                                "{} non-friend Visitor/new accounts in/near this lobby were created on exact date {}.",
                                cnt, day
                            ),
                            user_id: None,
                            display_name: Some(format!("{} accounts ({})", cnt, day)),
                            world_name: wn.clone(),
                            location: loc.clone(),
                            note_preview: None,
                            tags: vec!["BotRaid".to_string(), "BatchAccounts".to_string()],
                            evidence: vec![format!("Creation date: {}", day)],
                            acknowledged: false,
                        },
                        false,
                        None,
                        None,
                    );
                }
            }
        }

        if !auto_wl_queue.is_empty() {
            for (uid, dn, sigs, score) in auto_wl_queue {
                self.upsert_bot_watchlist_account(uid.as_deref(), &dn, &sigs, score, &["AutoWatchlist"]);
            }
            self.refresh_all_live_notes();
        }
        if !automod_candidates.is_empty() {
            for cand in &automod_candidates {
                self.evaluate_automod_rules_for_player(cand, bg_tx);
            }
        }
        if let Some(tx) = bg_tx {
            if !prevent_candidates.is_empty()
                && (self.settings.bot_raid_auto_shield
                    || self.settings.bot_raid_auto_block
                    || self.settings.bot_raid_auto_group_ban)
            {
                self.apply_bot_prevention_actions(
                    &prevent_candidates,
                    self.settings.bot_raid_auto_shield,
                    self.settings.bot_raid_auto_block,
                    self.settings.bot_raid_auto_group_ban,
                    tx,
                    true,
                );
            }
        }
    }

    fn apply_bot_prevention_actions(
        &mut self,
        targets: &[(String, Option<String>, String, u8, Vec<String>)],
        do_shield: bool,
        do_block: bool,
        do_group_ban: bool,
        tx: &Sender<BgCmd>,
        auto_mode: bool,
    ) -> usize {
        if self.auth.status != AuthStatus::Authenticated || self.settings.api_offline_mode {
            return 0;
        }
        let ban_gid = if do_group_ban {
            self.instance.active_group_id.clone().filter(|gid| {
                self.my_groups
                    .iter()
                    .any(|g| &g.id == gid && g.has_perm("group-bans-manage"))
            })
        } else {
            None
        };

        let mut acted = 0usize;
        let now = Self::now_ms();
        let wn = self.instance.world_name.clone();
        let loc = self.instance.location.clone();
        let hist_id = self.current_instance_history_id.clone();

        for (pkey, uid_opt, dn, score, sigs) in targets.iter().take(10) {
            if auto_mode && self.dispatcher.should_throttle(&format!("bot:prev:{}", pkey), 600) {
                continue;
            }
            let Some(uid) = uid_opt.clone().filter(|u| !u.trim().is_empty()) else {
                continue;
            };
            let live_snap = self.players.get(pkey);
            if live_snap
                .map(|p| {
                    p.is_local_player || p.is_friend || p.trusted_ignored || p.is_staff || p.is_utility_bot
                })
                .unwrap_or(false)
            {
                continue;
            }
            let mut ops: Vec<&'static str> = Vec::new();
            if do_block {
                if !live_snap.map(|p| p.shield_blocked).unwrap_or(false) {
                    let _ = tx.send(BgCmd::ModeratePlayer(uid.clone(), "block".to_string()));
                    ops.push("Blocked");
                }
            } else if do_shield {
                if !live_snap.map(|p| p.shield_hide_avatar).unwrap_or(false) {
                    let _ = tx.send(BgCmd::ModeratePlayer(uid.clone(), "hideAvatar".to_string()));
                    ops.push("Hid Avatar");
                }
                if !live_snap.map(|p| p.shield_muted).unwrap_or(false) {
                    let _ = tx.send(BgCmd::ModeratePlayer(uid.clone(), "mute".to_string()));
                    ops.push("Muted");
                }
            }
            if let Some(ref gid) = ban_gid {
                let _ = tx.send(BgCmd::GroupBan(gid.clone(), uid.clone(), dn.clone()));
                ops.push("Group Banned");
                self.upsert_bot_watchlist_account(
                    Some(&uid),
                    dn,
                    sigs,
                    *score,
                    if auto_mode { &["AutoGroupBanned"] } else { &["GroupBanned"] },
                );
            }
            if !ops.is_empty() {
                acted += 1;
                let _ = self.db.record_action_log(&InstanceActionLog {
                    id: Uuid::new_v4().to_string(),
                    instance_history_id: hist_id.clone(),
                    timestamp: now,
                    category: "moderation".to_string(),
                    action_type: if auto_mode {
                        "bot_raid_auto_prevent".to_string()
                    } else {
                        "bot_raid_prevent".to_string()
                    },
                    world_name: wn.clone(),
                    location: loc.clone(),
                    actor_user_id: self.instance.local_user_id.clone(),
                    actor_display_name: self.instance.local_display_name.clone(),
                    target_user_id: Some(uid),
                    target_display_name: Some(dn.clone()),
                    detail: format!(
                        "{} (Bot score {}): {}",
                        dn,
                        score,
                        ops.join(" + ")
                    ),
                    severity: Severity::High,
                });
            }
        }
        if acted > 0 {
            self.db_cache_dirty = true;
        }
        acted
    }

    fn populate_player_shield_state(
        p: &mut LivePlayer,
        api_mods: &[VrcPlayerModeration],
        local_vrcset: &HashMap<String, i16>,
    ) {
        p.shield_hide_avatar = false;
        p.shield_show_avatar = false;
        p.shield_muted = false;
        p.shield_mute_chat = false;
        p.shield_interact_off = false;
        p.shield_blocked = false;
        p.auto_shield_rule = None;

        if let Some(uid) = p.user_id.as_deref() {
            for m in api_mods.iter().filter(|m| m.target_user_id.eq_ignore_ascii_case(uid)) {
                match m.mod_type.as_str() {
                    "hideAvatar" => p.shield_hide_avatar = true,
                    "showAvatar" => p.shield_show_avatar = true,
                    "mute" => p.shield_muted = true,
                    "muteChat" => p.shield_mute_chat = true,
                    "interactOff" => p.shield_interact_off = true,
                    "block" => p.shield_blocked = true,
                    _ => {}
                }
            }
            if let Some(&code) = local_vrcset.get(uid) {
                if code == 4 {
                    p.shield_hide_avatar = true;
                    p.shield_show_avatar = false;
                } else if code == 5 {
                    p.shield_show_avatar = true;
                    p.shield_hide_avatar = false;
                }
            }
        }
    }

    fn refresh_all_live_notes(&mut self) {
        let keys: Vec<String> = self.players.keys().cloned().collect();
        for k in keys {
            self.refresh_live_player_intel(&k);
        }
        self.refresh_disconnected_memory_intel();
    }

    fn maybe_process_player_join_alerts(&mut self, key: &str, is_catchup: bool) {
        let Some(player) = self.players.get(key).cloned() else {
            return;
        };
        if player.is_local_player || player.trusted_ignored {
            return;
        }
        let now = Self::now_ms();
        let cooldown_ms = (self.settings.alert_cooldown_seconds.max(5) as i64) * 1000;
        if let Some(&last) = self.last_join_alert_ms.get(&player.key) {
            if now - last < cooldown_ms && !player.watchlist_matches.is_empty() {
                // Still show/refresh banner locally on join, just suppress duplicate desktop alert spam
                return;
            }
        }

        let join_notes: Vec<PersistentNote> = player
            .notes
            .iter()
            .filter(|n| n.show_on_join && !n.content.trim().is_empty())
            .cloned()
            .collect();
        let has_enc_note = !player.encounter_note.trim().is_empty() && join_notes.is_empty();
        let has_wl = self.settings.alert_on_watchlist_join
            && player
                .watchlist_matches
                .iter()
                .any(|w| w.alert_on_join && !w.silent);
        let want_note = self.settings.alert_on_note_join && (!join_notes.is_empty() || has_enc_note);
        let has_serious_flag = player
            .flag_reasons
            .iter()
            .any(|f| f.severity >= Severity::Warning);

        // Tag / Category Join Alerts: alert when a player carries a Custom Tag marked `alert_on_join`
        let all_custom_tags = self.db.list_custom_tags();
        let mut alerted_tag_names: Vec<String> = Vec::new();
        let mut max_tag_prio: u8 = 5;
        for ct in all_custom_tags.iter().filter(|t| t.alert_on_join) {
            let has_tag = player
                .entity_tags
                .iter()
                .any(|et| et.tag_name.eq_ignore_ascii_case(&ct.name))
                || player.watchlist_matches.iter().any(|w| {
                    w.tags
                        .iter()
                        .any(|wt| wt.eq_ignore_ascii_case(&ct.name))
                });
            if has_tag {
                if !alerted_tag_names.iter().any(|x| x.eq_ignore_ascii_case(&ct.name)) {
                    alerted_tag_names.push(ct.name.clone());
                }
                max_tag_prio = max_tag_prio.min(ct.default_priority);
            }
        }
        let has_alerted_tag = !alerted_tag_names.is_empty() && self.settings.alert_categories.tag_join;

        if !want_note && !has_wl && !has_serious_flag && !has_alerted_tag {
            return;
        }

        self.last_join_alert_ms.insert(player.key.clone(), now);

        let mut banner_notes = join_notes.clone();
        if has_enc_note {
            banner_notes.push(PersistentNote {
                id: format!("enc-preview-{}", player.key),
                entity_type: NoteEntityType::User,
                entity_id: player.user_id.clone().unwrap_or_else(|| player.key.clone()),
                entity_name: player.display_name.clone(),
                category_tag: "Encounter Note".to_string(),
                severity: Severity::Info,
                content: player.encounter_note.clone(),
                pinned: true,
                show_on_join: true,
                created_at: now,
                updated_at: now,
            });
        }

        let max_wl_sev = player
            .watchlist_matches
            .iter()
            .map(|w| w.severity)
            .max()
            .unwrap_or(Severity::Info);
        let max_note_sev = banner_notes
            .iter()
            .map(|n| n.severity)
            .max()
            .unwrap_or(Severity::Info);
        let max_flag_sev = player
            .flag_reasons
            .iter()
            .map(|f| f.severity)
            .max()
            .unwrap_or(Severity::Info);
        let max_tag_sev = if has_alerted_tag {
            if max_tag_prio <= 1 {
                Severity::Critical
            } else if max_tag_prio == 2 {
                Severity::High
            } else {
                Severity::Warning
            }
        } else {
            Severity::Info
        };
        let severity = max_wl_sev.max(max_note_sev).max(max_flag_sev).max(max_tag_sev);

        let mut wl_tags: Vec<String> = player
            .watchlist_matches
            .iter()
            .flat_map(|w| w.tags.clone())
            .collect();
        for tn in &alerted_tag_names {
            if !wl_tags.iter().any(|x| x.eq_ignore_ascii_case(tn)) {
                wl_tags.push(tn.clone());
            }
        }
        let mut flag_summary: Vec<String> = player
            .flag_reasons
            .iter()
            .map(|f| format!("[{}] {}", f.source_basis, f.label))
            .collect();
        if has_alerted_tag {
            flag_summary.insert(
                0,
                format!("[Tag Alert] Categories: {}", alerted_tag_names.join(", ")),
            );
        }

        let duration_ms = (self.settings.join_banner_seconds.max(4) as i64) * 1000;
        self.join_banners.retain(|b| b.user_key != player.key);
        self.join_banners.insert(
            0,
            JoinBannerItem {
                id: Uuid::new_v4().to_string(),
                display_name: player.display_name.clone(),
                user_id: player.user_id.clone(),
                user_key: player.key.clone(),
                notes: banner_notes.clone(),
                watchlist_tags: wl_tags.clone(),
                entity_tags: player.entity_tags.clone(),
                flag_summary: flag_summary.clone(),
                severity,
                expires_at_ms: now + duration_ms,
            },
        );
        if self.join_banners.len() > 8 {
            self.join_banners.truncate(8);
        }

        if !is_catchup {
            let note_text = banner_notes
                .iter()
                .map(|n| format!("[{}] {}", n.category_tag, n.content))
                .collect::<Vec<_>>()
                .join(" | ");
            let top_prio = player
                .watchlist_matches
                .iter()
                .map(|w| w.priority)
                .min()
                .unwrap_or(3);
            let category = if has_wl {
                "watchlist"
            } else if has_alerted_tag {
                "tag_join"
            } else if want_note {
                "notes_join"
            } else if player.associate_links.iter().any(|_| true)
                && player.flag_reasons.iter().any(|f| f.code == "ASSOCIATE_LINK")
            {
                "associate_link"
            } else if player.flag_reasons.iter().any(|f| f.code == "STALKER_FOLLOW") {
                "stalker"
            } else if player.flag_reasons.iter().any(|f| f.code == "FLAGGED_GROUP") {
                "flagged_group"
            } else {
                "watchlist"
            };
            let title = if has_wl && !note_text.is_empty() {
                format!("Watchlist + Note Joined: {}", player.display_name)
            } else if has_wl {
                format!(
                    "Watchlist P{} Joined: {} ({})",
                    top_prio,
                    player.display_name,
                    if wl_tags.is_empty() {
                        "Watchlisted".to_string()
                    } else {
                        wl_tags.join(", ")
                    }
                )
            } else if has_alerted_tag {
                format!(
                    "Tagged User Joined [{}]: {}",
                    alerted_tag_names.join(", "),
                    player.display_name
                )
            } else if want_note {
                format!("Noted User Joined: {}", player.display_name)
            } else {
                format!("Flagged User Joined: {}", player.display_name)
            };

            let message = if !note_text.is_empty() {
                note_text.clone()
            } else if !flag_summary.is_empty() {
                flag_summary.join(" • ")
            } else {
                format!("{} entered your instance.", player.display_name)
            };

            let wl_sound = player
                .watchlist_matches
                .first()
                .map(|w| w.sound_enabled);
            let wl_tts = player.watchlist_matches.first().map(|w| w.tts_enabled);

            self.emit_alert(
                AlertRecord {
                    id: Uuid::new_v4().to_string(),
                    timestamp: now,
                    category: category.to_string(),
                    severity,
                    priority: top_prio,
                    priority_score: compute_priority_score(top_prio, severity, 0),
                    title,
                    message,
                    user_id: player.user_id.clone(),
                    display_name: Some(player.display_name.clone()),
                    world_name: self.instance.world_name.clone(),
                    location: self.instance.location.clone(),
                    note_preview: if note_text.is_empty() {
                        None
                    } else {
                        Some(note_text)
                    },
                    tags: wl_tags,
                    evidence: flag_summary,
                    acknowledged: false,
                },
                false,
                wl_sound,
                wl_tts,
            );
        }
    }

    fn apply_enriched_profile(&mut self, prof: PlayerDetailProfile, tx: &Sender<BgCmd>) {
        let now = Self::now_ms();
        let uid = prof.user_id.clone();

        // Store profile groups + mutuals + diff changes against previous snapshot
        let _ = self.db.save_player_groups_and_mutuals(
            &uid,
            &prof.groups,
            &prof.mutual_friends,
            &prof.mutual_groups,
        );
        let group_ids_str = prof
            .groups
            .iter()
            .map(|g| format!("{} ({})", g.name, g.id))
            .collect::<Vec<_>>()
            .join(", ");
        let changes = self.db.track_and_diff_player_profile(
            &uid,
            &prof.display_name,
            Some(prof.bio.as_deref().unwrap_or("")),
            Some(prof.status_description.as_deref().unwrap_or("")),
            Some(&group_ids_str),
        );
        self.db.save_full_profile_snapshot(&prof);
        if !changes.is_empty() && self.settings.alert_categories.profile_change {
            let summary = changes
                .iter()
                .map(|c| format!("{} updated", c.field))
                .collect::<Vec<_>>()
                .join(", ");
            self.emit_alert(
                AlertRecord {
                    id: Uuid::new_v4().to_string(),
                    timestamp: now,
                    category: "profile_change".to_string(),
                    severity: Severity::Info,
                    priority: 4,
                    priority_score: compute_priority_score(4, Severity::Info, 0),
                    title: format!("Profile Change: {}", prof.display_name),
                    message: summary,
                    user_id: Some(uid.clone()),
                    display_name: Some(prof.display_name.clone()),
                    world_name: self.instance.world_name.clone(),
                    location: self.instance.location.clone(),
                    note_preview: None,
                    tags: Vec::new(),
                    evidence: changes
                        .iter()
                        .map(|c| format!("{}: {} -> {}", c.field, c.old_value, c.new_value))
                        .collect(),
                    acknowledged: false,
                },
                false,
                None,
                None,
            );
        }

        // Update encounters meta
        self.db.update_encounter_meta(
            &uid,
            Some(&prof.trust_rank),
            prof.account_created_at.as_deref(),
        );

        // Find matching live player by user_id or display_name
        let key_opt = self
            .players
            .iter()
            .find(|(_, p)| {
                p.user_id
                    .as_deref()
                    .map(|u| u.eq_ignore_ascii_case(&uid))
                    .unwrap_or(false)
                    || p.display_name.eq_ignore_ascii_case(&prof.display_name)
            })
            .map(|(k, _)| k.clone());

        if let Some(k) = key_opt {
            self.lobby_scan_in_flight.remove(&uid);
            self.profile_fetched_uids.insert(uid.clone());
            if let Some(p) = self.players.get_mut(&k) {
                p.api_enriched = true;
                p.user_id = Some(prof.user_id.clone());
                p.trust_rank = Some(prof.trust_rank.clone());
                p.account_created_at = prof.account_created_at.clone();
                p.account_age_days = prof.account_age_days;
                p.is_friend = prof.is_friend;
                p.age_verified = prof.age_verified;
                p.is_vrc_plus = prof.is_vrc_plus;
                p.last_platform = prof.last_platform.clone();
                p.bio = prof.bio.clone();
                p.status = prof.status.clone();
                p.status_description = prof.status_description.clone();
                p.pronouns = prof.pronouns.clone();
                p.thumbnail_url = prof.thumbnail_url.clone();
                p.groups = prof.groups.clone();
                p.mutual_friends = prof.mutual_friends.clone();
                p.mutual_groups = prof.mutual_groups.clone();
                p.mutual_friends_count = prof.mutual_friends_count;
                p.mutual_groups_count = prof.mutual_groups_count;
            }
            self.refresh_live_player_intel(&k);

            if let Some(p_after) = self.players.get(&k).cloned() {
                if !p_after.is_local_player && !p_after.trusted_ignored {
                    // Check group / associate alerts if newly discovered via API
                    if !p_after.associate_links.is_empty()
                        && self.settings.associate_link_alerts_enabled
                        && !self.dispatcher.should_throttle(&format!("assoc:{}", k), 300)
                    {
                        let top = &p_after.associate_links[0];
                        self.emit_alert(
                            AlertRecord {
                                id: Uuid::new_v4().to_string(),
                                timestamp: now,
                                category: "associate_link".to_string(),
                                severity: top.severity,
                                priority: top.priority,
                                priority_score: compute_priority_score(top.priority, top.severity, 5),
                                title: format!("Associate Detected: {}", p_after.display_name),
                                message: format!("Linked to watchlisted {} ({})", top.target_display_name, top.detail),
                                user_id: p_after.user_id.clone(),
                                display_name: Some(p_after.display_name.clone()),
                                world_name: self.instance.world_name.clone(),
                                location: self.instance.location.clone(),
                                note_preview: None,
                                tags: vec!["Associate".to_string()],
                                evidence: p_after.associate_links.iter().map(|a| a.detail.clone()).collect(),
                                acknowledged: false,
                            },
                            false,
                            None,
                            None,
                        );
                    }

                    // Check flagged group alerts
                    if self.settings.flagged_group_alerts_enabled {
                        let flagged_g_flags: Vec<&FlagReason> = p_after
                            .flag_reasons
                            .iter()
                            .filter(|f| f.code == "FLAGGED_GROUP")
                            .collect();
                        if !flagged_g_flags.is_empty()
                            && !self.dispatcher.should_throttle(&format!("grp:{}", k), 300)
                        {
                            self.emit_alert(
                                AlertRecord {
                                    id: Uuid::new_v4().to_string(),
                                    timestamp: now,
                                    category: "flagged_group".to_string(),
                                    severity: flagged_g_flags.iter().map(|f| f.severity).max().unwrap_or(Severity::High),
                                    priority: 2,
                                    priority_score: compute_priority_score(2, Severity::High, 0),
                                    title: format!("Flagged Group Member: {}", p_after.display_name),
                                    message: flagged_g_flags.iter().map(|f| f.label.clone()).collect::<Vec<_>>().join(" | "),
                                    user_id: p_after.user_id.clone(),
                                    display_name: Some(p_after.display_name.clone()),
                                    world_name: self.instance.world_name.clone(),
                                    location: self.instance.location.clone(),
                                    note_preview: None,
                                    tags: vec!["Group".to_string()],
                                    evidence: flagged_g_flags.iter().map(|f| f.label.clone()).collect(),
                                    acknowledged: false,
                                },
                                false,
                                None,
                                None,
                            );
                        }
                    }

                    // Auto-ban groups check (only if user is in a managed group instance with ban perms)
                    if self.settings.auto_ban_groups_enabled
                        && !self.settings.auto_ban_group_ids.is_empty()
                    {
                        if let Some(active_gid) = self.instance.active_group_id.clone() {
                            if self.my_groups.iter().any(|mg| mg.id == active_gid && mg.has_perm("group-bans-manage")) {
                                if let Some(bad_g) = p_after.groups.iter().find(|g| self.settings.auto_ban_group_ids.iter().any(|ab| ab == &g.id)) {
                                    let _ = tx.send(BgCmd::GroupBan(
                                        active_gid,
                                        uid.clone(),
                                        p_after.display_name.clone(),
                                    ));
                                    self.emit_alert(
                                        AlertRecord {
                                            id: Uuid::new_v4().to_string(),
                                            timestamp: now,
                                            category: "automod".to_string(),
                                            severity: Severity::Critical,
                                            priority: 1,
                                            priority_score: compute_priority_score(1, Severity::Critical, 10),
                                            title: format!("Auto-Ban Triggered: {}", p_after.display_name),
                                            message: format!("Matched auto-ban group {} ({})", bad_g.name, bad_g.id),
                                            user_id: Some(uid.clone()),
                                            display_name: Some(p_after.display_name.clone()),
                                            world_name: self.instance.world_name.clone(),
                                            location: self.instance.location.clone(),
                                            note_preview: None,
                                            tags: vec!["AutoBan".to_string()],
                                            evidence: vec![bad_g.id.clone()],
                                            acknowledged: false,
                                        },
                                        false,
                                        None,
                                        None,
                                    );
                                }
                            }
                        }
                    }

                    // New Account Flagging Alert + Optional Automatic AI Background Check
                    let new_thresh = self.settings.new_account_flag_days.max(1);
                    if let Some(age) = p_after.account_age_days {
                        if age <= new_thresh
                            && self.settings.alert_on_new_account_join
                            && self.settings.alert_categories.new_account
                            && !self.dispatcher.should_throttle(&format!("newacct:{}", k), 300)
                        {
                            let sev = if age <= 7 { Severity::High } else { Severity::Warning };
                            self.emit_alert(
                                AlertRecord {
                                    id: Uuid::new_v4().to_string(),
                                    timestamp: now,
                                    category: "new_account".to_string(),
                                    severity: sev,
                                    priority: if age <= 7 { 2 } else { 3 },
                                    priority_score: compute_priority_score(if age <= 7 { 2 } else { 3 }, sev, 0),
                                    title: format!("New Account Joined: {} ({}d old)", p_after.display_name, age),
                                    message: format!(
                                        "Account created {} day(s) ago (Trust: {}, threshold <= {}d)",
                                        age,
                                        p_after.trust_rank.as_deref().unwrap_or("Visitor"),
                                        new_thresh
                                    ),
                                    user_id: p_after.user_id.clone(),
                                    display_name: Some(p_after.display_name.clone()),
                                    world_name: self.instance.world_name.clone(),
                                    location: self.instance.location.clone(),
                                    note_preview: None,
                                    tags: vec![format!("{}d old", age), "NewAccount".to_string()],
                                    evidence: p_after
                                        .alt_pattern_matches
                                        .iter()
                                        .flat_map(|m| m.reasons.clone())
                                        .collect(),
                                    acknowledged: false,
                                },
                                false,
                                None,
                                None,
                            );
                        }
                        if age <= new_thresh
                            && self.settings.ai_auto_check_new_accounts
                            && p_after.account_ai_report.is_none()
                        {
                            let flight_key = format!("bg:{}", uid.to_ascii_lowercase());
                            if self.ai_in_flight_keys.insert(flight_key) {
                                let local_ev: Vec<String> = p_after
                                    .alt_pattern_matches
                                    .iter()
                                    .flat_map(|m| m.reasons.clone())
                                    .collect();
                                let _ = tx.send(BgCmd::RunAccountBackgroundCheck {
                                    user_key: p_after.key.clone(),
                                    user_id: p_after.user_id.clone(),
                                    display_name: p_after.display_name.clone(),
                                    account_age_days: p_after.account_age_days,
                                    trust_rank: p_after.trust_rank.clone(),
                                    current_avatar: p_after.current_avatar_name.clone(),
                                    local_evidence: local_ev,
                                });
                            }
                        }
                    }

                    // Multi-Account / Repeat Offender Pattern Alert
                    if let Some(top_alt) = p_after
                        .alt_pattern_matches
                        .iter()
                        .find(|m| m.is_flagged_offender || m.confidence_level == "High")
                    {
                        if self.settings.alert_categories.multi_account
                            && !self.dispatcher.should_throttle(&format!("altpat:{}", k), 300)
                        {
                            self.emit_alert(
                                AlertRecord {
                                    id: Uuid::new_v4().to_string(),
                                    timestamp: now,
                                    category: "multi_account".to_string(),
                                    severity: Severity::High,
                                    priority: 1,
                                    priority_score: compute_priority_score(1, Severity::High, 5),
                                    title: format!(
                                        "Multi-Account Pattern: {} -> {}",
                                        p_after.display_name, top_alt.matched_display_name
                                    ),
                                    message: top_alt.reasons.join(" • "),
                                    user_id: p_after.user_id.clone(),
                                    display_name: Some(p_after.display_name.clone()),
                                    world_name: self.instance.world_name.clone(),
                                    location: self.instance.location.clone(),
                                    note_preview: None,
                                    tags: vec!["MultiAccount".to_string(), "AltPattern".to_string()],
                                    evidence: top_alt.reasons.clone(),
                                    acknowledged: false,
                                },
                                false,
                                None,
                                None,
                            );
                        }
                    }

                    // Concerning Pronouns / Status / Bio Profile Alert
                    if self.settings.scan_pronouns_and_status
                        && self.settings.alert_categories.concerning_profile
                    {
                        let prof_flags: Vec<&FlagReason> = p_after
                            .flag_reasons
                            .iter()
                            .filter(|f| {
                                f.code == "pronoun_flagged"
                                    || f.code == "status_flagged"
                                    || f.code == "bio_keyword"
                            })
                            .collect();
                        if !prof_flags.is_empty()
                            && !self.dispatcher.should_throttle(&format!("profscan:{}", k), 300)
                        {
                            let max_sev = prof_flags
                                .iter()
                                .map(|f| f.severity)
                                .max()
                                .unwrap_or(Severity::Warning);
                            let mut evidence: Vec<String> =
                                prof_flags.iter().map(|f| f.label.clone()).collect();
                            if let Some(pn) = p_after.pronouns.as_deref().filter(|s| !s.trim().is_empty()) {
                                evidence.push(format!("Pronouns: {}", pn.trim()));
                            }
                            if let Some(st) = p_after.status_description.as_deref().filter(|s| !s.trim().is_empty()) {
                                evidence.push(format!("Status: {}", st.trim()));
                            }
                            self.emit_alert(
                                AlertRecord {
                                    id: Uuid::new_v4().to_string(),
                                    timestamp: now,
                                    category: "concerning_profile".to_string(),
                                    severity: max_sev,
                                    priority: if max_sev >= Severity::High { 1 } else { 2 },
                                    priority_score: compute_priority_score(
                                        if max_sev >= Severity::High { 1 } else { 2 },
                                        max_sev,
                                        0,
                                    ),
                                    title: format!("Concerning Profile: {}", p_after.display_name),
                                    message: prof_flags
                                        .iter()
                                        .map(|f| f.label.clone())
                                        .collect::<Vec<_>>()
                                        .join(" • "),
                                    user_id: p_after.user_id.clone(),
                                    display_name: Some(p_after.display_name.clone()),
                                    world_name: self.instance.world_name.clone(),
                                    location: self.instance.location.clone(),
                                    note_preview: None,
                                    tags: vec!["ProfileScan".to_string()],
                                    evidence,
                                    acknowledged: false,
                                },
                                false,
                                None,
                                None,
                            );
                        }
                    }

                    // Check enabled AutoMod rules against enriched user
                    self.evaluate_automod_rules_for_player(&p_after, Some(tx));

                    // Stage-2 enrichment (Celeste pattern): defer slow /mutuals* calls to users
                    // who are watched, linked, flagged, or exceed investigate threshold.
                    let need_stage2_mutuals = p_after.mutual_friends_count.is_none()
                        && (!p_after.watchlist_matches.is_empty()
                            || !p_after.associate_links.is_empty()
                            || !p_after.flag_reasons.is_empty()
                            || p_after.bot_risk_score >= self.settings.bot_investigate_threshold);
                    if need_stage2_mutuals
                        && !self.settings.api_offline_mode
                        && self.lobby_scan_in_flight.insert(format!("mut:{}", uid))
                    {
                        let _ = tx.send(BgCmd::FetchMutualsOnly {
                            user_key: k.clone(),
                            user_id: uid.clone(),
                            display_name: p_after.display_name.clone(),
                        });
                    }
                }
            }
        }
        self.recompute_bot_raid_scores(Some(tx), false);
    }

    /// Fires the configured Windows Voicemod / Soundboard hotkey when an AutoMod/language rule breaks,
    /// provided `rule_hotkey_sfx_enabled` is turned ON in Settings and cooldown elapsed.
    fn maybe_trigger_rule_sfx_hotkey(
        &mut self,
        override_combo: Option<&str>,
        is_chat_rule: bool,
        reason: &str,
    ) -> bool {
        if !self.settings.rule_hotkey_sfx_enabled {
            return false;
        }
        if is_chat_rule && !self.settings.rule_hotkey_sfx_on_chat_rules {
            return false;
        }
        if !is_chat_rule && !self.settings.rule_hotkey_sfx_on_join_rules {
            return false;
        }
        let combo = override_combo
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .unwrap_or(self.settings.rule_hotkey_sfx_combo.trim());
        let Ok(parsed) = win32::parse_hotkey_combo(combo) else {
            return false;
        };
        let cd = self.settings.rule_hotkey_sfx_cooldown_secs.clamp(2, 120);
        if self.dispatcher.should_throttle("sfx:rule_hotkey", cd) {
            return false;
        }
        let now = Self::now_ms();
        self.last_sfx_hotkey_event = Some((now, parsed.canonical.clone(), reason.to_string()));
        if !self.isolated_test_mode {
            let _ = win32::simulate_hotkey_press(&parsed.canonical);
        }
        true
    }

    fn evaluate_automod_rules_for_player(&mut self, p: &LivePlayer, tx: Option<&Sender<BgCmd>>) {
        if p.is_friend || p.is_local_player || p.trusted_ignored || p.is_staff || p.is_utility_bot {
            return;
        }
        let rules = self.db.list_automod_rules();
        let now = Self::now_ms();
        for rule in rules.into_iter().filter(|r| r.enabled) {
            let triggered = match rule.rule_type.as_str() {
                "KEYWORD_BLOCK" => {
                    let bio_low = p.bio.as_deref().unwrap_or("").to_ascii_lowercase();
                    let status_low = p.status_description.as_deref().unwrap_or("").to_ascii_lowercase();
                    let dn_low = p.display_name.to_ascii_lowercase();
                    rule.param
                        .split(',')
                        .map(|s| s.trim().to_ascii_lowercase())
                        .filter(|s| !s.is_empty())
                        .any(|needle| {
                            bio_low.contains(&needle)
                                || status_low.contains(&needle)
                                || dn_low.contains(&needle)
                        })
                }
                "MIN_ACCOUNT_AGE" => {
                    if let (Ok(min_days), Some(age)) = (rule.param.trim().parse::<i64>(), p.account_age_days) {
                        age < min_days
                    } else {
                        false
                    }
                }
                "MIN_TRUST_RANK" => {
                    let rank_order = |r: &str| -> u8 {
                        match r.to_ascii_lowercase().as_str() {
                            "visitor" => 0,
                            "new user" => 1,
                            "user" => 2,
                            "known user" => 3,
                            "trusted user" => 4,
                            "vrchat team" => 5,
                            _ => 0,
                        }
                    };
                    if let Some(tr) = p.trust_rank.as_deref() {
                        rank_order(tr) < rank_order(&rule.param)
                    } else {
                        false
                    }
                }
                "AGE_VERIFIED_ONLY" => !p.age_verified,
                "WATCHLIST_TAG" => {
                    let t = rule.param.trim().to_ascii_lowercase();
                    !t.is_empty()
                        && (p.watchlist_matches.iter().any(|w| w.tags.iter().any(|wt| wt.eq_ignore_ascii_case(&t)))
                            || p.entity_tags.iter().any(|et| et.tag_name.eq_ignore_ascii_case(&t)))
                }
                "BOT_RAID_SCORE" => {
                    let min_score = rule.param.trim().parse::<u8>().unwrap_or(75).clamp(25, 100);
                    p.bot_risk_score >= min_score
                }
                _ => false,
            };

            if triggered {
                if self.dispatcher.should_throttle(&format!("am:{}:{}", rule.id, p.key), 300) {
                    continue;
                }
                self.maybe_trigger_rule_sfx_hotkey(
                    Some(&rule.sfx_hotkey_override),
                    false,
                    &format!("AutoMod rule [{}] triggered on {}", rule.name, p.display_name),
                );
                let inc = ModerationIncident {
                    id: Uuid::new_v4().to_string(),
                    timestamp: now,
                    category: "automod_rule".to_string(),
                    category_label: rule.name.clone(),
                    severity: match rule.action.as_str() {
                        "BAN" | "BLOCK" | "KICK" => Severity::Critical,
                        "HIDE_AVATAR" | "WARN" => Severity::High,
                        _ => Severity::Warning,
                    },
                    user_id: p.user_id.clone(),
                    display_name: p.display_name.clone(),
                    world_name: self.instance.world_name.clone(),
                    source: "automod_rule".to_string(),
                    matched_term: format!("{} ({})", rule.rule_type, rule.param),
                    snippet: format!("Action configured: {}", rule.action),
                    acknowledged: false,
                };
                self.db.record_moderation_incident(&inc);

                if let (Some(tx_s), Some(uid)) = (tx, p.user_id.clone()) {
                    if self.auth.status == AuthStatus::Authenticated && !self.settings.api_offline_mode {
                        match rule.action.as_str() {
                            "HIDE_AVATAR" => {
                                let _ = tx_s.send(BgCmd::ModeratePlayer(uid.clone(), "hideAvatar".to_string()));
                            }
                            "BLOCK" => {
                                let _ = tx_s.send(BgCmd::ModeratePlayer(uid.clone(), "block".to_string()));
                            }
                            "KICK" => {
                                if let Some(active_gid) = self.instance.active_group_id.clone() {
                                    if self.my_groups.iter().any(|g| g.id == active_gid && g.has_perm("group-bans-manage")) {
                                        let _ = tx_s.send(BgCmd::GroupBan(active_gid, uid.clone(), p.display_name.clone()));
                                    } else if self.my_groups.iter().any(|g| g.id == active_gid && g.has_perm("group-members-remove")) {
                                        let _ = tx_s.send(BgCmd::GroupKick(active_gid, uid.clone(), p.display_name.clone()));
                                    }
                                }
                            }
                            "BAN" => {
                                if let Some(active_gid) = self.instance.active_group_id.clone() {
                                    if self.my_groups.iter().any(|g| g.id == active_gid && g.has_perm("group-bans-manage")) {
                                        let _ = tx_s.send(BgCmd::GroupBan(active_gid, uid.clone(), p.display_name.clone()));
                                    }
                                }
                            }
                            _ => {}
                        }
                    }
                }

                self.emit_alert(
                    AlertRecord {
                        id: Uuid::new_v4().to_string(),
                        timestamp: now,
                        category: "automod".to_string(),
                        severity: inc.severity,
                        priority: 2,
                        priority_score: compute_priority_score(2, inc.severity, 0),
                        title: format!("AutoMod [{}]: {}", rule.name, p.display_name),
                        message: format!("Rule triggered ({}) -> {}", inc.matched_term, rule.action),
                        user_id: p.user_id.clone(),
                        display_name: Some(p.display_name.clone()),
                        world_name: self.instance.world_name.clone(),
                        location: self.instance.location.clone(),
                        note_preview: None,
                        tags: vec!["AutoMod".to_string()],
                        evidence: vec![inc.snippet],
                        acknowledged: false,
                    },
                    false,
                    None,
                    None,
                );
            }
        }
    }

    fn handle_log_events(&mut self, events: Vec<ParsedTelemetry>, is_catchup: bool, bg_tx: &Sender<BgCmd>) {
        let mut need_lobby_batch_scan = false;
        for ev in events {
            let sev = ev.severity;
            match ev.event_type.as_str() {
                "user-authenticated" => {
                    if let Some(uid) = ev.user_id {
                        self.instance.local_user_id = Some(uid);
                    }
                    if let Some(ref name) = ev.display_name {
                        self.instance.local_display_name = Some(name.clone());
                    }
                }
                "location" => {
                    let pending_room = if self.instance.world_id.is_none() {
                        self.instance.world_name.clone()
                    } else {
                        None
                    };
                    if self.instance.world_id.is_some() {
                        self.close_current_instance("World transition");
                    }
                    self.saw_clean_quit = false;
                    self.players.clear();
                    self.recent_left.clear();
                    self.visible_nametags_recent.clear();
                    self.recent_ocr_keyword_overlap.clear();
                    self.profile_fetched_uids.clear();
                    self.lobby_scan_in_flight.clear();
                    self.lobby_scan_failed_uids.lock().unwrap().clear();
                    self.recent_arrival_burst.clear();
                    self.active_raid_wave_keys.clear();
                    self.pre_wave_arrivals.clear();
                    self.pre_wave_anchor_keys.clear();
                    self.last_portal_spawn_ms = None;
                    self.portal_anchor_keys.clear();
                    self.last_configuring_actor = None;
                    self.bot_probe_attempted_keys.clear();

                    let loc = ev.location.clone().unwrap_or_default();
                    let wid = ev.world_id.clone().unwrap_or_default();
                    let iid = loc.splitn(2, ':').nth(1).map(|s| s.to_string());
                    let resolved_name = pending_room
                        .unwrap_or_else(|| format!("World {}", wid.chars().take(12).collect::<String>()));
                    self.instance.location = Some(loc.clone());
                    self.instance.world_id = Some(wid.clone());
                    self.instance.instance_id = iid;
                    self.instance.world_name = Some(resolved_name.clone());
                    self.instance.joined_at = Some(ev.timestamp);
                    self.instance.is_age_gated = loc.contains("~ageGate");
                    self.instance.active_group_id = loc
                        .split("~group(")
                        .nth(1)
                        .and_then(|s| s.split(')').next())
                        .filter(|s| s.starts_with("grp_"))
                        .map(|s| s.to_string());

                    if !loc.is_empty() && loc.starts_with("wrld_") {
                        self.last_joinable_location = Some(loc.clone());
                    }
                    let hist_id = format!("inst-{}-{}", ev.timestamp, &wid.chars().take(8).collect::<String>());
                    self.current_instance_history_id = Some(hist_id.clone());
                    let _ = self.db.start_instance_history(&hist_id, &loc, &wid, &resolved_name, ev.timestamp);
                    self.db.record_world_visit(&wid, &resolved_name, 0, ev.timestamp, true);

                    let _ = self.db.record_action_log(&InstanceActionLog {
                        id: Uuid::new_v4().to_string(),
                        instance_history_id: Some(hist_id),
                        timestamp: ev.timestamp,
                        category: "instance".to_string(),
                        action_type: "world_join".to_string(),
                        world_name: self.instance.world_name.clone(),
                        location: Some(loc.clone()),
                        actor_user_id: self.instance.local_user_id.clone(),
                        actor_display_name: self.instance.local_display_name.clone(),
                        target_user_id: None,
                        target_display_name: None,
                        detail: format!("Joining {}", loc),
                        severity: Severity::Info,
                    });

                    if !is_catchup && self.auth.status == AuthStatus::Authenticated && !wid.is_empty() {
                        let _ = bg_tx.send(BgCmd::ResolveWorldName(wid.clone()));
                    }

                    // Instance Guards (18+ & World Policy)
                    if !is_catchup {
                        if self.settings.instance_guard_18_plus
                            && self.instance.active_group_id.is_some()
                            && !self.instance.is_age_gated
                        {
                            self.emit_alert(
                                AlertRecord {
                                    id: Uuid::new_v4().to_string(),
                                    timestamp: ev.timestamp,
                                    category: "instance_guard".to_string(),
                                    severity: Severity::Warning,
                                    priority: 2,
                                    priority_score: compute_priority_score(2, Severity::Warning, 0),
                                    title: "18+ Instance Guard Warning".to_string(),
                                    message: format!("Group instance {} is NOT Age-Gated (~ageGate missing).", loc),
                                    user_id: None,
                                    display_name: None,
                                    world_name: self.instance.world_name.clone(),
                                    location: Some(loc.clone()),
                                    note_preview: None,
                                    tags: vec!["18+Guard".to_string()],
                                    evidence: vec![loc.clone()],
                                    acknowledged: false,
                                },
                                false,
                                None,
                                None,
                            );
                        }
                        if self.settings.instance_guard_world_mode != "disabled" && !wid.is_empty() {
                            let in_list = self
                                .settings
                                .instance_guard_world_list
                                .iter()
                                .any(|w| w.eq_ignore_ascii_case(&wid));
                            let violated = (self.settings.instance_guard_world_mode == "blacklist" && in_list)
                                || (self.settings.instance_guard_world_mode == "whitelist" && !in_list);
                            if violated {
                                self.emit_alert(
                                    AlertRecord {
                                        id: Uuid::new_v4().to_string(),
                                        timestamp: ev.timestamp,
                                        category: "instance_guard".to_string(),
                                        severity: Severity::High,
                                        priority: 2,
                                        priority_score: compute_priority_score(2, Severity::High, 0),
                                        title: "World Policy Guard Triggered".to_string(),
                                        message: format!(
                                            "World {} violated policy mode ({}).",
                                            wid, self.settings.instance_guard_world_mode
                                        ),
                                        user_id: None,
                                        display_name: None,
                                        world_name: self.instance.world_name.clone(),
                                        location: Some(loc.clone()),
                                        note_preview: None,
                                        tags: vec!["WorldGuard".to_string()],
                                        evidence: vec![wid],
                                        acknowledged: false,
                                    },
                                    false,
                                    None,
                                    None,
                                );
                            }
                        }
                    }
                }
                "world-name" => {
                    if let Some(wname) = ev.world_name.clone() {
                        self.instance.world_name = Some(wname.clone());
                        self.last_joinable_world_name = Some(wname.clone());
                        if let Some(hist_id) = &self.current_instance_history_id {
                            let _ = self.db.update_instance_history(hist_id, Some(&wname), None, None);
                        }
                        if let Some(wid) = self.instance.world_id.as_deref() {
                            self.db.record_world_visit(wid, &wname, 0, ev.timestamp, false);
                        }
                    }
                }
                "left-room" => {
                    let _ = self.db.record_action_log(&InstanceActionLog {
                        id: Uuid::new_v4().to_string(),
                        instance_history_id: self.current_instance_history_id.clone(),
                        timestamp: ev.timestamp,
                        category: "instance".to_string(),
                        action_type: "world_leave".to_string(),
                        world_name: self.instance.world_name.clone(),
                        location: self.instance.location.clone(),
                        actor_user_id: self.instance.local_user_id.clone(),
                        actor_display_name: self.instance.local_display_name.clone(),
                        target_user_id: None,
                        target_display_name: None,
                        detail: "Left current instance".to_string(),
                        severity: Severity::Info,
                    });
                    self.close_current_instance("Left room");
                }
                "instance-master" => {
                    if ev.is_local {
                        self.instance.is_instance_master = true;
                        self.instance.master_name = self.instance.local_display_name.clone();
                    } else if let Some(master_name) = ev.display_name.clone() {
                        self.instance.master_name = Some(master_name.clone());
                        self.instance.is_instance_master = self
                            .instance
                            .local_display_name
                            .as_deref()
                            .map(|ln| ln.eq_ignore_ascii_case(&master_name))
                            .unwrap_or(false);
                    }
                }
                "player-joined" => {
                    let dname = ev.display_name.clone().unwrap_or_else(|| "Unknown".to_string());
                    let uid = ev.user_id.clone();
                    let ukey = uid.as_deref().map(norm_key).unwrap_or_else(|| norm_key(&dname));
                    let is_local = self.is_self_user(uid.as_deref(), &dname);

                    // Record encounter
                    let enc = self
                        .db
                        .record_encounter(
                            &ukey,
                            uid.as_deref(),
                            &dname,
                            ev.timestamp,
                            !is_catchup,
                            self.instance.world_id.as_deref(),
                            self.instance.world_name.as_deref(),
                            None,
                        )
                        .ok();

                    // Rapid rejoin tracking
                    let leave_hist = self.recent_leave_times.entry(ukey.clone()).or_default();
                    leave_hist.retain(|ts| ev.timestamp - *ts <= 300_000);
                    let rapid_leave_count = leave_hist.len() as u32;

                    let followed_recent = uid
                        .as_deref()
                        .map(|u| self.db.get_cross_world_follow_count(u, ev.timestamp - 5_400_000))
                        .unwrap_or(0);

                    // Pull cached groups/mutuals + profile snapshot from SQLite for instant 0ms hydration!
                    let (cached_groups, cached_mf, cached_mg) = if let Some(u) = &uid {
                        self.db.get_cached_player_intel(u)
                    } else {
                        (Vec::new(), Vec::new(), Vec::new())
                    };
                    let cached_prof = uid
                        .as_deref()
                        .and_then(|u| self.db.load_cached_profile_snapshot(u, 0));
                    let fresh_cached_2h = cached_prof
                        .as_ref()
                        .map(|cp| ev.timestamp - cp.updated_at <= 7_200_000)
                        .unwrap_or(false);

                    let prev_join_count = self
                        .players
                        .get(&ukey)
                        .map(|p| p.join_count_this_instance)
                        .unwrap_or(0);

                    let trust_rank = cached_prof
                        .as_ref()
                        .and_then(|cp| cp.trust_rank.clone())
                        .or_else(|| enc.as_ref().and_then(|e| e.trust_rank.clone()));
                    let account_created_at = cached_prof
                        .as_ref()
                        .and_then(|cp| cp.account_created_at.clone())
                        .or_else(|| enc.as_ref().and_then(|e| e.account_created_at.clone()));
                    let account_age_days = account_created_at
                        .as_deref()
                        .and_then(|d| detection::compute_account_age_days(Some(d)));

                    let live = LivePlayer {
                        key: ukey.clone(),
                        user_id: uid.clone(),
                        display_name: dname.clone(),
                        joined_at: ev.timestamp,
                        last_seen_at: ev.timestamp,
                        is_local_player: is_local,
                        current_avatar_name: None,
                        current_avatar_id: None,
                        current_avatar_author: None,
                        last_avatar_size_mb: None,
                        last_avatar_particles: None,
                        last_avatar_audio_sources: None,
                        last_avatar_colliders: None,
                        avatar_switch_count: 0,
                        recent_avatar_switches: Vec::new(),
                        encounter_count: enc.as_ref().map(|e| e.encounter_count).unwrap_or(1),
                        total_seen_seconds: enc.as_ref().map(|e| e.total_seconds).unwrap_or(0),
                        trusted_ignored: false,
                        notes: Vec::new(),
                        encounter_note: enc.as_ref().map(|e| e.notes.clone()).unwrap_or_default(),
                        entity_tags: Vec::new(),
                        watchlist_matches: Vec::new(),
                        recent_avatar_notice: None,
                        api_enriched: fresh_cached_2h,
                        trust_rank,
                        account_created_at,
                        account_age_days,
                        is_friend: false,
                        is_staff: false,
                        is_utility_bot: false,
                        age_verified: cached_prof.as_ref().map(|cp| cp.age_verified).unwrap_or(false),
                        is_vrc_plus: cached_prof.as_ref().map(|cp| cp.is_vrc_plus).unwrap_or(false),
                        last_platform: cached_prof.as_ref().and_then(|cp| cp.last_platform.clone()),
                        bio: cached_prof.as_ref().and_then(|cp| cp.bio.clone()),
                        status: None,
                        status_description: cached_prof.as_ref().and_then(|cp| cp.status_description.clone()),
                        pronouns: cached_prof.as_ref().and_then(|cp| cp.pronouns.clone()),
                        thumbnail_url: cached_prof.as_ref().and_then(|cp| cp.thumbnail_url.clone()),
                        groups: cached_groups,
                        mutual_friends: cached_mf,
                        mutual_groups: cached_mg,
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
                        followed_worlds_recent: followed_recent,
                        profile_change_count: 0,
                        join_count_this_instance: prev_join_count + 1,
                        rapid_leave_count,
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

                    self.recent_left.retain(|r| r.key != ukey);
                    self.players.insert(ukey.clone(), live);
                    if fresh_cached_2h {
                        if let Some(ref u) = uid {
                            self.profile_fetched_uids.insert(u.clone());
                        }
                    }
                    if !is_local {
                        self.db.record_online_presence(
                            uid.as_deref().unwrap_or(&ukey),
                            &dname,
                            "in_instance",
                            self.instance.world_id.as_deref(),
                            self.instance.world_name.as_deref(),
                            self.instance.location.as_deref(),
                            ev.timestamp,
                        );
                    }
                    if !is_catchup {
                        self.refresh_live_player_intel(&ukey);
                    }

                    if let Some(hist_id) = &self.current_instance_history_id {
                        let _ = self.db.upsert_participant(
                            hist_id,
                            self.instance.location.as_deref().unwrap_or(""),
                            self.instance.world_id.as_deref().unwrap_or(""),
                            self.instance.world_name.as_deref(),
                            &ukey,
                            uid.as_deref(),
                            &dname,
                            ev.timestamp,
                            None,
                            0,
                            "present",
                            None,
                            None,
                        );
                        let _ = self.db.update_instance_history(
                            hist_id,
                            None,
                            None,
                            Some(self.players.len() as i64),
                        );
                    }

                    let _ = self.db.record_action_log(&InstanceActionLog {
                        id: Uuid::new_v4().to_string(),
                        instance_history_id: self.current_instance_history_id.clone(),
                        timestamp: ev.timestamp,
                        category: "player".to_string(),
                        action_type: "player_joined".to_string(),
                        world_name: self.instance.world_name.clone(),
                        location: self.instance.location.clone(),
                        actor_user_id: uid.clone(),
                        actor_display_name: Some(dname.clone()),
                        target_user_id: None,
                        target_display_name: None,
                        detail: format!("{} joined the instance", dname),
                        severity: Severity::Info,
                    });

                    self.maybe_process_player_join_alerts(&ukey, is_catchup);

                    // Queue batch full-lobby enrichment without saturating interactive API worker
                    if !is_catchup
                        && !is_local
                        && !self.settings.api_offline_mode
                        && self.settings.auto_scan_instance_intel
                        && self.auth.status == AuthStatus::Authenticated
                    {
                        if let Some(ref u) = uid {
                            if !self.profile_fetched_uids.contains(u)
                                && !self.lobby_scan_in_flight.contains(u)
                            {
                                need_lobby_batch_scan = true;
                            }
                        } else {
                            need_lobby_batch_scan = true;
                        }
                    }
                    let actor_match = self
                        .recent_arrival_burst
                        .iter()
                        .rev()
                        .find(|(ts, _, edn, aid)| {
                            ev.timestamp - *ts <= 20_000
                                && aid.is_some()
                                && edn.eq_ignore_ascii_case(&dname)
                        })
                        .and_then(|(_, _, _, aid)| *aid);
                    if let Some(aid) = actor_match {
                        if let Some(p) = self.players.get_mut(&ukey) {
                            p.photon_actor_id = Some(aid);
                        }
                    }
                    self.record_arrival_signal(
                        ev.timestamp,
                        ukey.clone(),
                        uid.clone(),
                        dname,
                        actor_match,
                        is_catchup,
                        bg_tx,
                    );
                    if !is_catchup {
                        self.recompute_bot_raid_scores(Some(bg_tx), false);
                    }
                }
                "user-quit" => {
                    self.saw_clean_quit = true;
                    if !self.players.is_empty() || self.instance.world_id.is_some() {
                        self.close_current_instance("VRChat closed cleanly");
                    }
                }
                "player-left" => {
                    let dname = ev.display_name.clone().unwrap_or_default();
                    let uid = ev.user_id.clone();
                    let key_by_id = uid.as_deref().map(norm_key);
                    let key_by_name = norm_key(&dname);
                    let found_key = key_by_id
                        .filter(|k| self.players.contains_key(k))
                        .or_else(|| {
                            if self.players.contains_key(&key_by_name) {
                                Some(key_by_name.clone())
                            } else {
                                self.players
                                    .iter()
                                    .find(|(_, p)| p.display_name.eq_ignore_ascii_case(&dname))
                                    .map(|(k, _)| k.clone())
                            }
                        });

                    if let Some(k) = found_key {
                        if let Some(mut p) = self.players.remove(&k) {
                            let dwell = ((ev.timestamp - p.joined_at) / 1000).max(0);
                            p.last_seen_at = ev.timestamp;
                            p.total_seen_seconds += dwell;
                            let _ = self.db.add_encounter_seconds(&p.key, dwell);
                            self.recent_leave_times.entry(p.key.clone()).or_default().push(ev.timestamp);

                            if let Some(hist_id) = &self.current_instance_history_id {
                                let _ = self.db.upsert_participant(
                                    hist_id,
                                    self.instance.location.as_deref().unwrap_or(""),
                                    self.instance.world_id.as_deref().unwrap_or(""),
                                    self.instance.world_name.as_deref(),
                                    &p.key,
                                    p.user_id.as_deref(),
                                    &p.display_name,
                                    p.joined_at,
                                    Some(ev.timestamp),
                                    dwell,
                                    "left",
                                    Some(if ev.event_type == "user-quit" {
                                        "Disconnected"
                                    } else {
                                        "Left instance"
                                    }),
                                    p.current_avatar_name.as_deref(),
                                );
                            }
                            self.recent_left.retain(|r| r.key != p.key);
                            self.recent_left.push_front(p.clone());
                            while self.recent_left.len() > 120 {
                                self.recent_left.pop_back();
                            }
                        }
                    }

                    let _ = self.db.record_action_log(&InstanceActionLog {
                        id: Uuid::new_v4().to_string(),
                        instance_history_id: self.current_instance_history_id.clone(),
                        timestamp: ev.timestamp,
                        category: "player".to_string(),
                        action_type: "player_left".to_string(),
                        world_name: self.instance.world_name.clone(),
                        location: self.instance.location.clone(),
                        actor_user_id: uid,
                        actor_display_name: Some(dname.clone()),
                        target_user_id: None,
                        target_display_name: None,
                        detail: format!("{} {}", dname, if ev.event_type == "user-quit" { "disconnected" } else { "left instance" }),
                        severity: Severity::Info,
                    });
                }
                "avatar-analysis-request" => {
                    if !is_catchup {
                        if let Some(detail) = ev.detail.as_deref() {
                            let parts: Vec<&str> = detail.split('/').collect();
                            if let Some(fid) = parts.first().copied().filter(|s| s.starts_with("file_")) {
                                let version = parts.get(1).and_then(|s| s.parse::<u32>().ok()).unwrap_or(1);
                                let qualifier = parts.get(2).map(|s| s.to_string());
                                if !self
                                    .dispatcher
                                    .should_throttle(&format!("avbundle:{}:{}", fid, version), 180)
                                {
                                    let _ = bg_tx.send(BgCmd::FetchFileAnalysis {
                                        file_id: fid.to_string(),
                                        version,
                                        qualifier,
                                    });
                                }
                            }
                        }
                    }
                }
                "avatar-switch" | "avatar-unpack" | "avatar-id" => {
                    let av_name = ev
                        .avatar_name
                        .clone()
                        .unwrap_or_else(|| ev.avatar_id.clone().unwrap_or_else(|| "Unknown Avatar".to_string()));
                    let mut av_id = ev.avatar_id.clone();
                    let mut av_author = ev.author_name.clone();
                    let mut wearer_name = ev.display_name.clone();
                    let av_norm = av_name.trim().to_ascii_lowercase();

                    self.recent_unpacked_avatars
                        .retain(|_, (_, _, ts)| ev.timestamp - *ts <= 600_000);

                    if ev.event_type == "avatar-unpack" && (av_author.is_some() || av_id.is_some()) {
                        self.recent_unpacked_avatars.insert(
                            av_norm.clone(),
                            (av_author.clone(), av_id.clone(), ev.timestamp),
                        );
                    } else if ev.event_type == "avatar-switch" && av_author.is_none() {
                        if let Some((cached_auth, cached_id, _)) = self.recent_unpacked_avatars.get(&av_norm) {
                            if av_author.is_none() {
                                av_author = cached_auth.clone();
                            }
                            if av_id.is_none() {
                                av_id = cached_id.clone();
                            }
                        }
                    }

                    // Match player(s) in live instance by wearer_name, avatar_id, or (on avatar-unpack) currently worn avatar_name!
                    let mut matched_keys: Vec<String> = Vec::new();
                    if let Some(dn) = wearer_name.as_deref() {
                        if let Some((k, _)) = self.players.iter().find(|(_, p)| p.display_name.eq_ignore_ascii_case(dn)) {
                            matched_keys.push(k.clone());
                        }
                    } else if let Some(ref aid) = av_id {
                        for (k, p) in &self.players {
                            if p.current_avatar_id
                                .as_deref()
                                .map(|cid| cid.eq_ignore_ascii_case(aid))
                                .unwrap_or(false)
                            {
                                matched_keys.push(k.clone());
                                if wearer_name.is_none() {
                                    wearer_name = Some(p.display_name.clone());
                                }
                            }
                        }
                    }
                    if matched_keys.is_empty() && ev.event_type == "avatar-unpack" && !av_norm.is_empty() && av_norm != "unknown avatar" {
                        for (k, p) in &self.players {
                            if p.current_avatar_name
                                .as_deref()
                                .map(|cn| cn.trim().to_ascii_lowercase() == av_norm)
                                .unwrap_or(false)
                            {
                                matched_keys.push(k.clone());
                                if wearer_name.is_none() {
                                    wearer_name = Some(p.display_name.clone());
                                }
                            }
                        }
                    }

                    // Even before attribution, alert immediately if an unattributed `avtr_...` ID or avatar name matches an Avatar Watchlist target
                    if matched_keys.is_empty() && !is_catchup {
                        let aid_low = av_id.as_deref().unwrap_or("").to_ascii_lowercase();
                        let valid_av_name = !av_norm.is_empty() && av_norm != "unknown avatar";
                        if !aid_low.is_empty() || valid_av_name {
                            let wl_all = self.db.list_watchlist();
                            let raw_hits: Vec<WatchlistEntry> = wl_all
                                .into_iter()
                                .filter(|w| {
                                    if w.entity_type != "avatar" || w.silent || !w.alert_on_join {
                                        return false;
                                    }
                                    let t = w.target_value.trim().to_ascii_lowercase();
                                    let d = w.display_name.trim().to_ascii_lowercase();
                                    let id_hit = !aid_low.is_empty() && !t.is_empty() && t == aid_low;
                                    let name_hit = valid_av_name
                                        && ((!t.is_empty() && (av_norm == t || (t.len() >= 3 && av_norm.contains(&t))))
                                            || (!d.is_empty() && (av_norm == d || (d.len() >= 3 && av_norm.contains(&d)))));
                                    id_hit || name_hit
                                })
                                .collect();
                            let th_key = if !aid_low.is_empty() { aid_low.clone() } else { av_norm.clone() };
                            if !raw_hits.is_empty()
                                && !self.dispatcher.should_throttle(&format!("avwl_raw:{}", th_key), 120)
                            {
                                let best_sev = raw_hits.iter().map(|w| w.severity).max().unwrap_or(Severity::High);
                                let best_prio = raw_hits.iter().map(|w| w.priority).min().unwrap_or(2);
                                let snd = raw_hits.iter().any(|w| w.sound_enabled);
                                let tts = raw_hits.iter().any(|w| w.tts_enabled);
                                let lbl = if raw_hits[0].display_name.trim().is_empty() {
                                    av_name.clone()
                                } else {
                                    raw_hits[0].display_name.clone()
                                };
                                let ev_label = av_id.clone().unwrap_or_else(|| av_name.clone());
                                self.emit_alert(
                                    AlertRecord {
                                        id: Uuid::new_v4().to_string(),
                                        timestamp: ev.timestamp,
                                        category: "watchlist".to_string(),
                                        severity: best_sev,
                                        priority: best_prio,
                                        priority_score: compute_priority_score(best_prio, best_sev, 5),
                                        title: format!("Watchlisted Avatar Loading: {}", lbl),
                                        message: format!(
                                            "Avatar \"{}\" ({}) detected loading in current lobby",
                                            av_name,
                                            av_id.as_deref().unwrap_or("by name")
                                        ),
                                        user_id: None,
                                        display_name: None,
                                        world_name: self.instance.world_name.clone(),
                                        location: self.instance.location.clone(),
                                        note_preview: raw_hits.iter().find(|w| !w.notes.trim().is_empty()).map(|w| w.notes.clone()),
                                        tags: vec!["AvatarWatch".to_string()],
                                        evidence: vec![ev_label],
                                        acknowledged: false,
                                    },
                                    false,
                                    Some(snd),
                                    Some(tts),
                                );
                            }
                        }
                    }

                    let matched_key = matched_keys.first().cloned();
                    for k in &matched_keys {
                        if let Some(p) = self.players.get_mut(k) {
                            if ev.event_type == "avatar-switch" {
                                p.avatar_switch_count += 1;
                                p.recent_avatar_switches.push(ev.timestamp);
                                p.recent_avatar_switches
                                    .retain(|ts| ev.timestamp - *ts <= 60_000);
                            }
                            if ev.event_type != "avatar-id" {
                                p.current_avatar_name = Some(av_name.clone());
                            }
                            if av_id.is_some() {
                                p.current_avatar_id = av_id.clone();
                            }
                            if av_author.is_some() {
                                p.current_avatar_author = av_author.clone();
                            }
                        }
                        if ev.event_type != "avatar-id" {
                            self.db.update_encounter_avatar(k, &av_name);
                        }
                        if !is_catchup {
                            self.refresh_live_player_intel(k);
                        }
                        if let Some(p) = self.players.get(k).cloned() {
                            if ev.event_type != "avatar-id" {
                                self.db.backfill_avatar_wearer(
                                    &av_name,
                                    av_author.as_deref(),
                                    p.user_id.as_deref(),
                                    &p.display_name,
                                );
                            }
                        }

                        if !is_catchup {
                            if let Some(p) = self.players.get(k).cloned() {
                                let av_wl: Vec<&WatchlistEntry> = p
                                    .watchlist_matches
                                    .iter()
                                    .filter(|w| w.entity_type == "avatar" && !w.silent && w.alert_on_join)
                                    .collect();
                                if !av_wl.is_empty()
                                    && !p.trusted_ignored
                                    && !self.dispatcher.should_throttle(&format!("avwl:{}:{}", k, av_name), 120)
                                {
                                    let best_sev = av_wl.iter().map(|w| w.severity).max().unwrap_or(Severity::High);
                                    let best_prio = av_wl.iter().map(|w| w.priority).min().unwrap_or(2);
                                    let snd = av_wl.iter().any(|w| w.sound_enabled);
                                    let tts = av_wl.iter().any(|w| w.tts_enabled);
                                    let watch_note = av_wl
                                        .iter()
                                        .find(|w| !w.notes.trim().is_empty())
                                        .map(|w| w.notes.clone());
                                    self.emit_alert(
                                        AlertRecord {
                                            id: Uuid::new_v4().to_string(),
                                            timestamp: ev.timestamp,
                                            category: "watchlist".to_string(),
                                            severity: best_sev,
                                            priority: best_prio,
                                            priority_score: compute_priority_score(best_prio, best_sev, 5),
                                            title: format!("Watchlisted Avatar: {}", av_name),
                                            message: format!(
                                                "Worn by {} ({}{})",
                                                p.display_name,
                                                av_author.as_deref().unwrap_or("unknown author"),
                                                av_id.as_deref().map(|id| format!(", {}", id)).unwrap_or_default()
                                            ),
                                            user_id: p.user_id.clone(),
                                            display_name: Some(p.display_name.clone()),
                                            world_name: self.instance.world_name.clone(),
                                            location: self.instance.location.clone(),
                                            note_preview: watch_note,
                                            tags: vec!["AvatarWatch".to_string()],
                                            evidence: vec![av_name.clone()],
                                            acknowledged: false,
                                        },
                                        false,
                                        Some(snd),
                                        Some(tts),
                                    );
                                }

                                // Immediate pre-profile Offender Link Alert if avatar / uploader matches a watchlisted Bot, Crasher, or Client offender
                                if !p.is_local_player && !p.trusted_ignored {
                                    if let Some(flagged_av) = p.alt_pattern_matches.iter().find(|m| {
                                        m.is_flagged_offender
                                            && m.reasons.iter().any(|r| {
                                                r.contains("uploader") || r.contains("Same avatar") || r.contains("Similar avatar")
                                            })
                                    }) {
                                        if self.settings.alert_categories.multi_account
                                            && !self.dispatcher.should_throttle(&format!("avlink:{}:{}", k, flagged_av.matched_display_name), 300)
                                        {
                                            self.emit_alert(
                                                AlertRecord {
                                                    id: Uuid::new_v4().to_string(),
                                                    timestamp: ev.timestamp,
                                                    category: "multi_account".to_string(),
                                                    severity: Severity::High,
                                                    priority: 1,
                                                    priority_score: compute_priority_score(1, Severity::High, 15),
                                                    title: format!(
                                                        "Avatar / Uploader Offender Link: {} -> {}",
                                                        p.display_name, flagged_av.matched_display_name
                                                    ),
                                                    message: flagged_av.reasons.join(" • "),
                                                    user_id: p.user_id.clone(),
                                                    display_name: Some(p.display_name.clone()),
                                                    world_name: self.instance.world_name.clone(),
                                                    location: self.instance.location.clone(),
                                                    note_preview: None,
                                                    tags: vec!["AvatarLink".to_string(), "AltPattern".to_string()],
                                                    evidence: flagged_av.reasons.clone(),
                                                    acknowledged: false,
                                                },
                                                false,
                                                None,
                                                None,
                                            );
                                        }
                                        if self.settings.auto_probe_suspect_new_accounts
                                            && self.auth.status == AuthStatus::Authenticated
                                            && !self.settings.api_offline_mode
                                            && p.account_created_at.is_none()
                                            && self.bot_probe_attempted_keys.len() < 30
                                            && self.bot_probe_attempted_keys.insert(k.clone())
                                        {
                                            let _ = bg_tx.send(BgCmd::ProbeBotSuspect {
                                                player_key: k.clone(),
                                                user_id: p.user_id.clone(),
                                                display_name: p.display_name.clone(),
                                            });
                                        }
                                    }
                                }
                            }
                        }
                    }

                    let wearer_uid_resolved = matched_key
                        .as_deref()
                        .and_then(|k| self.players.get(k))
                        .and_then(|p| p.user_id.clone());

                    let _ = self.db.record_avatar(&AvatarHistoryRecord {
                        id: Uuid::new_v4().to_string(),
                        timestamp: ev.timestamp,
                        avatar_id: av_id.clone(),
                        avatar_name: av_name.clone(),
                        author_name: av_author.clone(),
                        wearer_display_name: wearer_name.clone(),
                        wearer_user_id: wearer_uid_resolved.clone(),
                        size_mb: ev.size_mb,
                        particle_systems: ev.particle_systems,
                        colliders: ev.colliders,
                        audio_sources: ev.audio_sources,
                        perf_rank: None,
                    });

                    // Optional automatic AI Avatar Check when enabled & not yet cached
                    if !is_catchup && self.settings.ai_auto_check_avatars {
                        let av_cache_key = av_id
                            .as_deref()
                            .filter(|s| !s.trim().is_empty())
                            .unwrap_or(&av_name)
                            .to_ascii_lowercase();
                        if !av_cache_key.is_empty()
                            && self.db.get_ai_intel_report("avatar_check", &av_cache_key).is_none()
                        {
                            let flight = format!("av:{}", av_cache_key);
                            if self.ai_in_flight_keys.insert(flight) {
                                let _ = bg_tx.send(BgCmd::RunAvatarAiCheck {
                                    avatar_name: av_name.clone(),
                                    avatar_author: av_author.clone(),
                                    avatar_id: av_id.clone(),
                                    wearer_name: wearer_name.clone().unwrap_or_else(|| "Unknown".to_string()),
                                    wearer_uid: wearer_uid_resolved,
                                    size_mb: ev.size_mb,
                                    perf_rank: None,
                                });
                            }
                        }
                    }

                    // Check attached notes on this avatar
                    let av_notes = self.db.notes_for_entity(
                        NoteEntityType::Avatar,
                        av_id.as_deref(),
                        Some(&av_name),
                    );
                    if !is_catchup && !av_notes.is_empty() {
                        if let Some(k) = wearer_name.as_deref().and_then(|dn| {
                            self.players
                                .iter()
                                .find(|(_, p)| p.display_name.eq_ignore_ascii_case(dn))
                                .map(|(k, _)| k.clone())
                        }) {
                            let p_clone = self.players.get(&k).cloned();
                            if let Some(p) = self.players.get_mut(&k) {
                                p.recent_avatar_notice = av_notes
                                    .iter()
                                    .find(|n| !n.content.trim().is_empty())
                                    .map(|n| n.content.trim().to_string());
                            }
                            if let Some(p) = p_clone {
                                if !p.is_local_player && !p.trusted_ignored && !p.is_staff {
                                    if let Some(warn_note) = av_notes.iter().find(|n| n.show_on_join && n.severity >= Severity::Warning) {
                                        let already_wl = p.watchlist_matches.iter().any(|w| w.entity_type == "avatar");
                                        if !already_wl
                                            && !self.dispatcher.should_throttle(&format!("avnote:{}:{}", k, av_norm), 120)
                                        {
                                            let best_prio = if warn_note.severity >= Severity::Critical { 1 } else { 2 };
                                            self.emit_alert(
                                                AlertRecord {
                                                    id: Uuid::new_v4().to_string(),
                                                    timestamp: ev.timestamp,
                                                    category: "watchlist".to_string(),
                                                    severity: warn_note.severity,
                                                    priority: best_prio,
                                                    priority_score: compute_priority_score(best_prio, warn_note.severity, 5),
                                                    title: format!("Noted Avatar [{}]: {}", warn_note.severity.label(), av_name),
                                                    message: format!("Worn by {} — {}", p.display_name, warn_note.content.trim()),
                                                    user_id: p.user_id.clone(),
                                                    display_name: Some(p.display_name.clone()),
                                                    world_name: self.instance.world_name.clone(),
                                                    location: self.instance.location.clone(),
                                                    note_preview: Some(warn_note.content.trim().to_string()),
                                                    tags: vec![warn_note.category_tag.clone(), "AvatarNote".to_string()],
                                                    evidence: vec![av_name.clone()],
                                                    acknowledged: false,
                                                },
                                                false,
                                                Some(warn_note.severity >= Severity::High),
                                                Some(warn_note.severity >= Severity::Critical),
                                            );
                                        }
                                    }
                                }
                            }
                        }
                    }
                    if !is_catchup {
                        self.recompute_bot_raid_scores(Some(bg_tx), false);
                    }
                }
                "player-configuring" => {
                    self.last_configuring_actor = ev
                        .detail
                        .as_deref()
                        .and_then(|s| s.parse::<i64>().ok())
                        .map(|aid| (ev.timestamp, aid));
                }
                "avatar-loading" => {
                    if !is_catchup {
                        if let Some(dn) = ev.display_name.clone() {
                            let actor_id = self
                                .last_configuring_actor
                                .and_then(|(ts, aid)| if ev.timestamp - ts <= 2_500 { Some(aid) } else { None });
                            self.record_arrival_signal(
                                ev.timestamp,
                                norm_key(&dn),
                                None,
                                dn,
                                actor_id,
                                is_catchup,
                                bg_tx,
                            );
                        }
                    }
                }
                "vote-kick" | "vote-kick-succeeded" | "moderation-kick" | "moderation-ban" | "moderation-warn" => {
                    let target_name = ev.display_name.clone().unwrap_or_else(|| "Unknown".to_string());
                    let cat = if ev.event_type.starts_with("vote-kick") { "vtk" } else { "moderation" };
                    let _ = self.db.record_action_log(&InstanceActionLog {
                        id: Uuid::new_v4().to_string(),
                        instance_history_id: self.current_instance_history_id.clone(),
                        timestamp: ev.timestamp,
                        category: "moderation".to_string(),
                        action_type: ev.event_type.replace('-', "_"),
                        world_name: self.instance.world_name.clone(),
                        location: self.instance.location.clone(),
                        actor_user_id: None,
                        actor_display_name: ev.actor_name.clone(),
                        target_user_id: ev.user_id.clone(),
                        target_display_name: Some(target_name.clone()),
                        detail: ev.summary.clone(),
                        severity: sev,
                    });
                    self.db_cache_dirty = true;
                    if !is_catchup {
                        self.emit_alert(
                            AlertRecord {
                                id: Uuid::new_v4().to_string(),
                                timestamp: ev.timestamp,
                                category: cat.to_string(),
                                severity: sev,
                                priority: 2,
                                priority_score: compute_priority_score(2, sev, 0),
                                title: format!("{}: {}", ev.event_type.to_uppercase(), target_name),
                                message: ev.summary.clone(),
                                user_id: ev.user_id.clone(),
                                display_name: Some(target_name),
                                world_name: self.instance.world_name.clone(),
                                location: self.instance.location.clone(),
                                note_preview: None,
                                tags: vec![ev.event_type.clone()],
                                evidence: vec![ev.summary.clone()],
                                acknowledged: false,
                            },
                            false,
                            None,
                            None,
                        );
                    }
                }
                "screenshot" => {
                    if !is_catchup {
                        let _ = bg_tx.send(BgCmd::RefreshScreenshots);
                    }
                }
                "nowplaying" => {
                    self.now_playing_text = ev.detail.clone().or_else(|| Some(ev.summary.clone()));
                    if let Some(track) = ev.detail.clone() {
                        self.db.record_resource_load(&ResourceLoadEvent {
                            id: Uuid::new_v4().to_string(),
                            timestamp: ev.timestamp,
                            kind: "now_playing".to_string(),
                            url: track,
                            detail: Some(ev.summary.clone()),
                            world_name: self.instance.world_name.clone(),
                        });
                    }
                }
                "resource-load-string" | "resource-load-image" | "video-error" => {
                    let url = ev.detail.clone().unwrap_or_else(|| ev.summary.clone());
                    let kind = match ev.event_type.as_str() {
                        "resource-load-string" => "string_load",
                        "resource-load-image" => "image_load",
                        _ => "video_error",
                    };
                    self.db.record_resource_load(&ResourceLoadEvent {
                        id: Uuid::new_v4().to_string(),
                        timestamp: ev.timestamp,
                        kind: kind.to_string(),
                        url,
                        detail: Some(ev.summary.clone()),
                        world_name: self.instance.world_name.clone(),
                    });
                    self.db_cache_dirty = true;
                }
                "portal-spawn" | "sticker-spawn" | "pedestal-spawn" | "prop-spawn" | "video-play"
                | "join-blocked" | "instance-reset-warning" | "shader-keywords-limit"
                | "osc-bind-error" | "openvr-init" | "desktop-mode" => {
                    if ev.event_type == "portal-spawn" && !is_catchup {
                        self.last_portal_spawn_ms = Some(ev.timestamp);
                        // Snapshot any player who entered shortly before this portal drop as a potential anchor
                        for (ats, ak, adn) in &self.pre_wave_arrivals {
                            if (ev.timestamp - *ats).abs() <= 45_000 {
                                self.portal_anchor_keys.insert(ak.clone());
                                self.portal_anchor_keys.insert(norm_key(adn));
                            }
                        }
                    }
                    if ev.event_type == "video-play" {
                        if let Some(url) = ev.detail.clone() {
                            self.db.record_resource_load(&ResourceLoadEvent {
                                id: Uuid::new_v4().to_string(),
                                timestamp: ev.timestamp,
                                kind: "video_play".to_string(),
                                url,
                                detail: None,
                                world_name: self.instance.world_name.clone(),
                            });
                        }
                    }
                    let _ = self.db.record_action_log(&InstanceActionLog {
                        id: Uuid::new_v4().to_string(),
                        instance_history_id: self.current_instance_history_id.clone(),
                        timestamp: ev.timestamp,
                        category: "instance".to_string(),
                        action_type: ev.event_type.replace('-', "_"),
                        world_name: self.instance.world_name.clone(),
                        location: self.instance.location.clone(),
                        actor_user_id: ev.user_id.clone(),
                        actor_display_name: ev.display_name.clone(),
                        target_user_id: None,
                        target_display_name: None,
                        detail: ev.summary.clone(),
                        severity: sev,
                    });
                    if !is_catchup
                        && matches!(
                            ev.event_type.as_str(),
                            "instance-reset-warning" | "osc-bind-error"
                        )
                    {
                        self.emit_alert(
                            AlertRecord {
                                id: Uuid::new_v4().to_string(),
                                timestamp: ev.timestamp,
                                category: "system".to_string(),
                                severity: sev,
                                priority: 2,
                                priority_score: compute_priority_score(2, sev, 0),
                                title: format!("VRChat Notice: {}", ev.event_type.replace('-', " ")),
                                message: ev.summary.clone(),
                                user_id: None,
                                display_name: None,
                                world_name: self.instance.world_name.clone(),
                                location: self.instance.location.clone(),
                                note_preview: None,
                                tags: vec![ev.event_type.clone()],
                                evidence: Vec::new(),
                                acknowledged: false,
                            },
                            false,
                            None,
                            None,
                        );
                    }
                }
                "instance-crash" | "oom-crash" | "gpu-driver-crash" | "disconnected" => {
                    if !self.players.is_empty() {
                        self.capture_last_disconnected_snapshot(&ev.summary, &[]);
                    }
                    if !is_catchup {
                        self.capture_crash_snapshot(&ev.summary);
                        self.emit_alert(
                            AlertRecord {
                                id: Uuid::new_v4().to_string(),
                                timestamp: ev.timestamp,
                                category: "crash_forensic".to_string(),
                                severity: Severity::Critical,
                                priority: 1,
                                priority_score: compute_priority_score(1, Severity::Critical, 10),
                                title: "Client Crash / Disconnect Signal".to_string(),
                                message: ev.summary.clone(),
                                user_id: None,
                                display_name: None,
                                world_name: self.instance.world_name.clone(),
                                location: self.instance.location.clone(),
                                note_preview: None,
                                tags: vec!["Crash".to_string()],
                                evidence: vec![ev.summary.clone()],
                                acknowledged: false,
                            },
                            false,
                            None,
                            None,
                        );
                        if self.settings.auto_reconnect_enabled {
                            self.schedule_reconnect(&ev.summary, true);
                        }
                    }
                }
                _ => {}
            }

            self.push_telemetry(InstanceTelemetryLog {
                timestamp: ev.timestamp,
                event_type: ev.event_type,
                summary: ev.summary,
                severity: sev,
                attributed_to_player: ev.attributed_to_player,
                player_name: ev.display_name,
            });
        }
        if is_catchup && !self.players.is_empty() {
            self.refresh_all_live_notes();
        }
        if is_catchup
            && self.auto_close_dead_catchup
            && (!self.players.is_empty() || self.instance.world_id.is_some())
        {
            let proc_state = win32::poll_vrchat_process();
            self.process = proc_state.clone();
            if !proc_state.vrchat_running {
                if !self.saw_clean_quit {
                    self.capture_crash_snapshot("Previous VRChat session ended without clean leave");
                    self.close_current_instance("Previous session crash / disconnect");
                } else {
                    self.close_current_instance("Previous VRChat session closed");
                }
            }
        }
        if self.settings.auto_scan_instance_intel
            && !self.settings.api_offline_mode
            && self.auth.status == AuthStatus::Authenticated
            && (need_lobby_batch_scan || (is_catchup && !self.players.is_empty()))
        {
            let _ = self.lobby_scan_tx.send(false);
        }
    }

    fn handle_pipeline_messages(&mut self) {
        let msgs: Vec<PipelineMsg> = self.pipeline_rx.try_iter().collect();
        let now = Self::now_ms();
        for msg in msgs {
            let content = &msg.content;
            let uid = content
                .get("userId")
                .and_then(|x| x.as_str())
                .map(|s| s.to_string());
            let user_obj = content.get("user");
            let dname = user_obj
                .and_then(|u| u.get("displayName"))
                .and_then(|x| x.as_str())
                .map(|s| s.to_string())
                .or_else(|| uid.clone());
            let loc = content
                .get("location")
                .and_then(|x| x.as_str())
                .map(|s| s.to_string());
            let world_name = content
                .get("world")
                .and_then(|w| w.get("name"))
                .and_then(|x| x.as_str())
                .map(|s| s.to_string());

            match msg.msg_type.as_str() {
                "friend-online" | "friend-offline" | "friend-active" | "friend-location"
                | "friend-update" => {
                    let Some(u) = uid.clone() else { continue };
                    let dn = dname.clone().unwrap_or_else(|| u.clone());
                    let new_state = match msg.msg_type.as_str() {
                        "friend-online" => "online",
                        "friend-offline" => "offline",
                        "friend-active" => "active",
                        _ => "online",
                    };
                    let detail = match msg.msg_type.as_str() {
                        "friend-online" => format!(
                            "Came online ({})",
                            world_name.as_deref().or(loc.as_deref()).unwrap_or("VRChat")
                        ),
                        "friend-offline" => "Went offline".to_string(),
                        "friend-active" => "Active on web/mobile".to_string(),
                        "friend-location" => format!(
                            "Moved to {}",
                            world_name.as_deref().or(loc.as_deref()).unwrap_or("private world")
                        ),
                        _ => user_obj
                            .and_then(|uo| uo.get("statusDescription"))
                            .and_then(|s| s.as_str())
                            .map(|s| format!("Status: {}", s))
                            .unwrap_or_else(|| "Updated profile".to_string()),
                    };

                    if self.settings.vrcx_social_enabled {
                        self.db.record_social_feed(&SocialFeedEntry {
                            id: Uuid::new_v4().to_string(),
                            timestamp: now,
                            feed_type: msg.msg_type.trim_start_matches("friend-").to_string(),
                            user_id: u.clone(),
                            display_name: dn.clone(),
                            world_name: world_name.clone(),
                            location: loc.clone(),
                            detail: detail.clone(),
                        });
                    }

                    // Update live friends vec
                    if let Some(fr) = self.friends.iter_mut().find(|f| f.id == u) {
                        fr.state = new_state.to_string();
                        if let Some(l) = &loc {
                            fr.location = Some(l.clone());
                        }
                        if let Some(w) = &world_name {
                            fr.world_name = Some(w.clone());
                        }
                        fr.display_name = dn.clone();
                    }

                    // Record into historical online presence database for schedule & co-online tracking
                    let wid_from_loc = loc.as_deref().and_then(|l| l.split(':').next()).filter(|s| s.starts_with("wrld_"));
                    self.db.record_online_presence(
                        &u,
                        &dn,
                        new_state,
                        wid_from_loc,
                        world_name.as_deref(),
                        loc.as_deref(),
                        now,
                    );

                    // Check Watchlist online transition alert
                    self.process_watchlist_status_change(&u, &dn, new_state, loc.as_deref(), world_name.as_deref());
                }
                "friend-add" => {
                    if let (Some(u), Some(dn)) = (uid.clone(), dname.clone()) {
                        self.db.record_friend_log_direct(&FriendLogEntry {
                            id: Uuid::new_v4().to_string(),
                            timestamp: now,
                            log_type: "friend-added".to_string(),
                            user_id: u,
                            display_name: dn,
                            previous_value: None,
                            new_value: None,
                        });
                    }
                }
                "friend-delete" => {
                    if let Some(u) = uid.clone() {
                        let dn = dname
                            .clone()
                            .or_else(|| self.friends.iter().find(|f| f.id == u).map(|f| f.display_name.clone()))
                            .unwrap_or_else(|| u.clone());
                        self.friends.retain(|f| f.id != u);
                        self.db.record_friend_log_direct(&FriendLogEntry {
                            id: Uuid::new_v4().to_string(),
                            timestamp: now,
                            log_type: "friend-removed".to_string(),
                            user_id: u,
                            display_name: dn,
                            previous_value: None,
                            new_value: None,
                        });
                    }
                }
                "notification" => {
                    let item = VrcNotificationItem {
                        id: content
                            .get("id")
                            .and_then(|x| x.as_str())
                            .unwrap_or(&Uuid::new_v4().to_string())
                            .to_string(),
                        created_at: content
                            .get("created_at")
                            .and_then(|x| x.as_str())
                            .unwrap_or("")
                            .to_string(),
                        notif_type: content
                            .get("type")
                            .and_then(|x| x.as_str())
                            .unwrap_or("notification")
                            .to_string(),
                        sender_user_id: content
                            .get("senderUserId")
                            .and_then(|x| x.as_str())
                            .map(|s| s.to_string()),
                        sender_username: content
                            .get("senderUsername")
                            .and_then(|x| x.as_str())
                            .map(|s| s.to_string()),
                        message: content
                            .get("message")
                            .and_then(|x| x.as_str())
                            .map(|s| s.to_string()),
                        world_id: None,
                    };
                    if !self.notifications.iter().any(|n| n.id == item.id) {
                        self.notifications.insert(0, item);
                    }
                }
                _ => {}
            }
        }
    }

    fn process_watchlist_status_change(
        &mut self,
        user_id: &str,
        display_name: &str,
        new_state: &str,
        loc: Option<&str>,
        world_name: Option<&str>,
    ) {
        let wl = self.db.list_watchlist();
        let now = Self::now_ms();
        let wid_from_loc = loc.and_then(|l| l.split(':').next()).filter(|s| s.starts_with("wrld_"));
        self.db.record_online_presence(
            user_id,
            display_name,
            new_state,
            wid_from_loc,
            world_name,
            loc,
            now,
        );
        for entry in wl {
            if entry.entity_type != "user" {
                continue;
            }
            let matches = entry.target_value.eq_ignore_ascii_case(user_id)
                || entry.display_name.eq_ignore_ascii_case(display_name);
            if !matches || entry.severity == Severity::Trusted || entry.silent {
                continue;
            }
            let prev = entry.last_known_state.as_str();
            let transitioned_online = (prev == "offline" || prev == "unknown")
                && (new_state == "online" || new_state == "active");
            let transitioned_offline =
                (prev == "online" || prev == "active") && new_state == "offline";
            self.db.update_watchlist_presence(&entry.id, new_state, loc);

            if transitioned_online && entry.alert_on_online && self.settings.alert_categories.watchlist_online {
                if !self.dispatcher.should_throttle(&format!("wlon:{}", entry.id), 120) {
                    self.emit_alert(
                        AlertRecord {
                            id: Uuid::new_v4().to_string(),
                            timestamp: now,
                            category: "watchlist_online".to_string(),
                            severity: entry.severity,
                            priority: entry.priority,
                            priority_score: compute_priority_score(entry.priority, entry.severity, 0),
                            title: format!("Watchlist Came Online: {}", display_name),
                            message: format!(
                                "State: {} | {}",
                                new_state,
                                world_name.or(loc).unwrap_or("Location private/unknown")
                            ),
                            user_id: Some(user_id.to_string()),
                            display_name: Some(display_name.to_string()),
                            world_name: world_name.map(|s| s.to_string()),
                            location: loc.map(|s| s.to_string()),
                            note_preview: if entry.notes.is_empty() {
                                None
                            } else {
                                Some(entry.notes.clone())
                            },
                            tags: entry.tags.clone(),
                            evidence: vec![format!("Previous: {} -> {}", prev, new_state)],
                            acknowledged: false,
                        },
                        false,
                        Some(entry.sound_enabled),
                        Some(entry.tts_enabled),
                    );
                }
            } else if transitioned_offline && entry.alert_on_offline && self.settings.alert_categories.watchlist_online {
                if !self.dispatcher.should_throttle(&format!("wloff:{}", entry.id), 120) {
                    self.emit_alert(
                        AlertRecord {
                            id: Uuid::new_v4().to_string(),
                            timestamp: now,
                            category: "watchlist_online".to_string(),
                            severity: Severity::Info,
                            priority: entry.priority,
                            priority_score: compute_priority_score(entry.priority, Severity::Info, 0),
                            title: format!("Watchlist Went Offline: {}", display_name),
                            message: "Transitioned to offline.".to_string(),
                            user_id: Some(user_id.to_string()),
                            display_name: Some(display_name.to_string()),
                            world_name: None,
                            location: None,
                            note_preview: None,
                            tags: entry.tags.clone(),
                            evidence: Vec::new(),
                            acknowledged: false,
                        },
                        false,
                        None,
                        None,
                    );
                }
            }
        }
    }

    fn is_chatbox_blacklisted(&self, sender_id: Option<&str>, sender_name: &str, text: &str) -> bool {
        if self.settings.chatbox.chatbox_blacklist_users.iter().any(|(uid, dn)| {
            (!uid.is_empty() && sender_id.map(|s| s.eq_ignore_ascii_case(uid)).unwrap_or(false))
                || (!dn.is_empty() && sender_name.eq_ignore_ascii_case(dn))
        }) {
            return true;
        }
        let lower = text.to_ascii_lowercase();
        self.settings
            .chatbox
            .chatbox_blacklist_keywords
            .iter()
            .filter(|k| !k.trim().is_empty())
            .any(|k| lower.contains(&k.trim().to_ascii_lowercase()))
    }

    fn attribute_speaker_candidates(
        &self,
        channel: &str,
        matched_terms: &[String],
        now: i64,
    ) -> (Option<String>, Option<String>, String, String, String, Vec<KeywordSpeakerCandidate>) {
        let non_local: Vec<&LivePlayer> = self
            .players
            .values()
            .filter(|p| !p.is_local_player)
            .collect();

        if non_local.len() == 1 {
            let sole = non_local[0];
            return (
                Some(sole.key.clone()),
                sole.user_id.clone(),
                sole.display_name.clone(),
                "1v1 Lobby Confirmed".to_string(),
                "Confirmed".to_string(),
                vec![KeywordSpeakerCandidate {
                    user_key: sole.key.clone(),
                    user_id: sole.user_id.clone(),
                    display_name: sole.display_name.clone(),
                    reason: "Sole non-local player in instance".to_string(),
                    confidence_pct: 98,
                }],
            );
        }

        // For audio, cross-check if OCR attributed a chatbox hit with overlapping keyword(s) within 14s
        if channel == "audio" && !matched_terms.is_empty() {
            for (ts, uk, uid, dn, ocr_terms) in self.recent_ocr_keyword_overlap.iter().rev() {
                if now - *ts > 14_000 {
                    continue;
                }
                let overlap = matched_terms.iter().any(|mt| {
                    ocr_terms.iter().any(|ot| ot.eq_ignore_ascii_case(mt))
                });
                if overlap {
                    return (
                        Some(uk.clone()),
                        uid.clone(),
                        dn.clone(),
                        "OCR Chatbox Keyword Overlap".to_string(),
                        "High".to_string(),
                        vec![KeywordSpeakerCandidate {
                            user_key: uk.clone(),
                            user_id: uid.clone(),
                            display_name: dn.clone(),
                            reason: format!("Same keyword read on chatbox {}s ago", ((now - *ts) / 1000).max(0)),
                            confidence_pct: 88,
                        }],
                    );
                }
            }
        }

        // Build ranked best-effort candidates using visible OCR nametags in camera view + recent joiners + flags
        let mut candidates: Vec<KeywordSpeakerCandidate> = Vec::new();
        for p in &non_local {
            let mut score: u16 = 20;
            let mut reasons: Vec<String> = Vec::new();
            if let Some(vis_ts) = self.visible_nametags_recent.get(&p.key) {
                let age_s = (now - *vis_ts) / 1000;
                if age_s <= 15 {
                    score += 42;
                    reasons.push(format!("OCR nametag in view {}s ago", age_s.max(0)));
                }
            }
            let joined_ago_s = (now - p.joined_at) / 1000;
            if (0..=60).contains(&joined_ago_s) {
                score += 18;
                reasons.push(format!("Joined {}s ago", joined_ago_s));
            }
            if !p.watchlist_matches.is_empty() || !p.flag_reasons.is_empty() || p.bot_risk_score >= 45 {
                score += 14;
                reasons.push("Watchlisted / Flagged".to_string());
            }
            if p.note_count() > 0 {
                score += 6;
            }
            if !reasons.is_empty() {
                candidates.push(KeywordSpeakerCandidate {
                    user_key: p.key.clone(),
                    user_id: p.user_id.clone(),
                    display_name: p.display_name.clone(),
                    reason: reasons.join(" · "),
                    confidence_pct: (score.min(82)) as u8,
                });
            }
        }
        candidates.sort_by(|a, b| {
            b.confidence_pct
                .cmp(&a.confidence_pct)
                .then_with(|| a.display_name.to_ascii_lowercase().cmp(&b.display_name.to_ascii_lowercase()))
        });
        candidates.truncate(6);

        let visible_cnt = non_local
            .iter()
            .filter(|p| {
                self.visible_nametags_recent
                    .get(&p.key)
                    .map(|ts| now - *ts <= 15_000)
                    .unwrap_or(false)
            })
            .count();

        if visible_cnt == 1 && !candidates.is_empty() {
            let top = &candidates[0];
            return (
                None,
                None,
                format!("~{}? ({} in room)", top.display_name, non_local.len()),
                "OCR Nametag In View (Single Visible)".to_string(),
                "Likely".to_string(),
                candidates,
            );
        }

        let fallback_name = if channel == "audio" {
            if !candidates.is_empty() {
                format!("Unattributed Voice ({} nearby / {} in room)", candidates.len(), non_local.len())
            } else {
                format!("Unattributed Voice ({} in room)", non_local.len())
            }
        } else if !candidates.is_empty() {
            format!("Unattributed Chatbox ({} in view)", candidates.len())
        } else {
            format!("Unattributed Chatbox ({} in room)", non_local.len())
        };
        let method = if visible_cnt > 1 {
            format!("Mixed Lobby ({} nametags in camera view)", visible_cnt)
        } else if non_local.is_empty() {
            "Local / Empty Lobby".to_string()
        } else {
            format!("Mixed Lobby Audio ({} users)", non_local.len())
        };
        (
            None,
            None,
            fallback_name,
            method,
            "Unconfirmed".to_string(),
            candidates,
        )
    }

    fn record_keyword_strike(&mut self, user_key: &str, text: &str, now: i64) -> u32 {
        let win_ms = (self.settings.chatbox.mod_strike_window_secs.clamp(60, 7200) * 1000) as i64;
        let norm_sig: String = text
            .trim()
            .to_ascii_lowercase()
            .chars()
            .take(48)
            .collect();
        let entry = self.keyword_strikes.entry(user_key.to_string()).or_default();
        entry.retain(|(ts, _)| now - *ts <= win_ms);
        let duplicate_frame = entry
            .iter()
            .rev()
            .take(4)
            .any(|(ts, sig)| now - *ts < 20_000 && sig == &norm_sig);
        if !duplicate_frame {
            entry.push((now, norm_sig));
        }
        entry.len() as u32
    }

    /// Unified keyword filter + content moderation scanner across OCR (short/long/VRCT bubble),
    /// English audio hearing, mic voice, and OSC chatbox. Returns true if flagged.
    fn evaluate_text_for_keyword_and_mod_alerts(
        &mut self,
        text: &str,
        source_code: &str,
        source_label: &str,
        user_id: Option<&str>,
        display_name: &str,
        bg_tx: Option<&Sender<BgCmd>>,
    ) -> bool {
        let now = Self::now_ms();
        let mut flagged = false;
        let mut all_matched_terms: Vec<String> = Vec::new();
        let mut highest_sev = Severity::Warning;

        // 1. User Keyword Alert Filter list (always flags + alerts on exact matched keyword(s))
        if self.settings.chatbox.keyword_alerts_enabled
            && !self.settings.chatbox.keyword_alert_filters.is_empty()
        {
            let matched_kws = match_keyword_filters(text, &self.settings.chatbox.keyword_alert_filters);
            if !matched_kws.is_empty() {
                flagged = true;
                highest_sev = highest_sev.max(Severity::High);
                for kw in &matched_kws {
                    if !all_matched_terms.iter().any(|x| x.eq_ignore_ascii_case(kw)) {
                        all_matched_terms.push(kw.clone());
                    }
                }
                let joined_kws = matched_kws.join(", ");
                let snippet: String = text.chars().take(200).collect();
                let inc = ModerationIncident {
                    id: Uuid::new_v4().to_string(),
                    timestamp: now,
                    category: "keyword_filter".to_string(),
                    category_label: format!("Keyword Filter ({})", source_label),
                    severity: Severity::High,
                    user_id: user_id.map(|s| s.to_string()),
                    display_name: display_name.to_string(),
                    world_name: self.instance.world_name.clone(),
                    source: source_code.to_string(),
                    matched_term: joined_kws.clone(),
                    snippet: snippet.clone(),
                    acknowledged: false,
                };
                self.db.record_moderation_incident(&inc);

                let throttle_key = format!("kw:{}:{}", source_code, joined_kws.to_ascii_lowercase());
                if self.settings.alert_categories.keyword_alert
                    && !self.dispatcher.should_throttle(&throttle_key, 8)
                {
                    let mut tags = matched_kws.clone();
                    tags.push(source_label.to_string());
                    let wn = self.instance.world_name.clone();
                    let loc = self.instance.location.clone();
                    self.emit_alert(
                        AlertRecord {
                            id: Uuid::new_v4().to_string(),
                            timestamp: now,
                            category: "keyword_alert".to_string(),
                            severity: Severity::High,
                            priority: 1,
                            priority_score: compute_priority_score(1, Severity::High, 10),
                            title: format!("Keyword Alert [{}]: {}", source_label, joined_kws),
                            message: format!("{}: \"{}\"", display_name, snippet),
                            user_id: user_id.map(|s| s.to_string()),
                            display_name: Some(display_name.to_string()),
                            world_name: wn,
                            location: loc,
                            note_preview: None,
                            tags,
                            evidence: vec![format!("Matched filter keyword(s): {}", joined_kws)],
                            acknowledged: false,
                        },
                        false,
                        None,
                        None,
                    );
                }
            }
        }

        // 2. Built-in + Custom Content Moderation Scanner
        let is_audio_src = source_code.contains("speaker")
            || source_code.contains("audio")
            || source_code.contains("mic");
        if self.settings.content_moderation_enabled
            && (!is_audio_src || self.settings.chatbox.stt_moderation_scan)
        {
            let incidents = scan_text_for_moderation(
                text,
                source_code,
                user_id,
                display_name,
                self.instance.world_name.as_deref(),
                &self.settings.moderation_custom_terms,
            );
            if !incidents.is_empty() {
                flagged = true;
            }
            for inc in incidents {
                highest_sev = highest_sev.max(inc.severity);
                if !all_matched_terms
                    .iter()
                    .any(|x| x.eq_ignore_ascii_case(&inc.matched_term))
                {
                    all_matched_terms.push(inc.matched_term.clone());
                }
                self.db.record_moderation_incident(&inc);
                if self.settings.alert_categories.automod {
                    let wn = self.instance.world_name.clone();
                    let loc = self.instance.location.clone();
                    self.emit_alert(
                        AlertRecord {
                            id: Uuid::new_v4().to_string(),
                            timestamp: now,
                            category: "automod".to_string(),
                            severity: inc.severity,
                            priority: 2,
                            priority_score: compute_priority_score(2, inc.severity, 0),
                            title: format!("{} Flag [{}]", source_label, inc.category_label),
                            message: inc.snippet,
                            user_id: user_id.map(|s| s.to_string()),
                            display_name: Some(display_name.to_string()),
                            world_name: wn,
                            location: loc,
                            note_preview: None,
                            tags: vec![inc.matched_term, source_label.to_string()],
                            evidence: Vec::new(),
                            acknowledged: false,
                        },
                        false,
                        None,
                        None,
                    );
                }
            }
        }

        // 2b. Per-Keyword / Batch AutoMod Chat & Voice Rules (with optional OSC Chatbox Discourage Reply)
        let active_chat_rules: Vec<AutoModRule> = self
            .db
            .list_automod_rules()
            .into_iter()
            .filter(|r| {
                r.enabled
                    && (r.rule_type == "CHAT_KEYWORD"
                        || (r.rule_type == "KEYWORD_BLOCK" && r.id != "rule-def-bio"))
            })
            .collect();
        let mut matched_chat_rules: Vec<(AutoModRule, Vec<String>)> = Vec::new();
        for rule in active_chat_rules {
            let kws = match_rule_keyword_batch(text, &rule.param);
            if !kws.is_empty() {
                flagged = true;
                highest_sev = highest_sev.max(match rule.action.as_str() {
                    "BAN" | "KICK" | "BLOCK" => Severity::Critical,
                    _ => Severity::High,
                });
                for kw in &kws {
                    if !all_matched_terms.iter().any(|x| x.eq_ignore_ascii_case(kw)) {
                        all_matched_terms.push(kw.clone());
                    }
                }
                let joined_rkws = kws.join(", ");
                let snippet: String = text.chars().take(200).collect();
                let inc = ModerationIncident {
                    id: Uuid::new_v4().to_string(),
                    timestamp: now,
                    category: "automod_chat_keyword".to_string(),
                    category_label: format!("Rule: {} ({})", rule.name, source_label),
                    severity: highest_sev,
                    user_id: user_id.map(|s| s.to_string()),
                    display_name: display_name.to_string(),
                    world_name: self.instance.world_name.clone(),
                    source: source_code.to_string(),
                    matched_term: joined_rkws.clone(),
                    snippet: snippet.clone(),
                    acknowledged: false,
                };
                self.db.record_moderation_incident(&inc);
                matched_chat_rules.push((rule, kws));
            }
        }

        // 3. Record structured hit into Chatbox / Audio Moderation HUD feeds + Multi-Strike Tracker
        if flagged && !all_matched_terms.is_empty() {
            let is_audio = source_code.contains("speaker")
                || source_code.contains("audio")
                || source_code.contains("mic");
            let channel = if is_audio { "audio" } else { "chatbox" };
            let snippet: String = text.chars().take(200).collect();

            let is_explicit_user = user_id.is_some()
                || (!display_name.starts_with("VRChat Chatbox")
                    && !display_name.starts_with("OSC Chatbox")
                    && !display_name.starts_with("Lobby Audio"));

            let (eff_key, eff_uid, eff_name, attr_method, attr_conf, candidates) =
                if source_code == "mic_voice" {
                    let uk = user_id
                        .map(norm_key)
                        .unwrap_or_else(|| "local_self".to_string());
                    (
                        Some(uk),
                        user_id.map(|s| s.to_string()),
                        display_name.to_string(),
                        "Local Microphone".to_string(),
                        "Confirmed".to_string(),
                        Vec::new(),
                    )
                } else if !is_audio && is_explicit_user {
                    let uk = user_id
                        .map(norm_key)
                        .unwrap_or_else(|| norm_key(display_name));
                    self.recent_ocr_keyword_overlap.push_back((
                        now,
                        uk.clone(),
                        user_id.map(|s| s.to_string()),
                        display_name.to_string(),
                        all_matched_terms.clone(),
                    ));
                    while self.recent_ocr_keyword_overlap.len() > 40 {
                        self.recent_ocr_keyword_overlap.pop_front();
                    }
                    (
                        Some(uk),
                        user_id.map(|s| s.to_string()),
                        display_name.to_string(),
                        if source_code.starts_with("ocr") {
                            "Chatbox OCR Nametag".to_string()
                        } else {
                            "Named Chatbox / Translation".to_string()
                        },
                        "Confirmed".to_string(),
                        Vec::new(),
                    )
                } else {
                    self.attribute_speaker_candidates(channel, &all_matched_terms, now)
                };

            let mut hit_warned = false;
            let matched_rule_names: Vec<String> = matched_chat_rules
                .iter()
                .map(|(r, _)| r.name.clone())
                .collect();

            let strike_count = if (attr_conf == "Confirmed" || attr_conf == "High")
                && eff_key.as_deref().is_some_and(|k| k != "local_self")
                && source_code != "mic_voice"
            {
                let uk = eff_key.as_deref().unwrap();
                let sc = self.record_keyword_strike(uk, &snippet, now);
                let thresh = self.settings.chatbox.mod_strike_threshold.clamp(1, 10);
                let live_p = self.players.get(uk).cloned();
                let protected = live_p
                    .as_ref()
                    .map(|p| p.is_local_player || p.is_friend || p.trusted_ignored || p.is_staff)
                    .unwrap_or(false);
                if sc >= thresh && !protected {
                    let terms_str = all_matched_terms.join(", ");
                    if self.settings.chatbox.mod_strike_auto_osc_warn
                        && !self.settings.osc_target_host.trim().is_empty()
                        && !self.dispatcher.should_throttle(&format!("kwoscwarn:{}", uk), 25)
                    {
                        let notice = format!(
                            "[Mod Notice {}/{}] {} — please avoid flagged keywords ({})",
                            sc, thresh, eff_name, terms_str
                        );
                        self.last_manual_osc_sent_ms = now;
                        let _ = osc::send_chatbox_osc_ex(
                            &self.settings.osc_target_host,
                            self.settings.osc_target_port,
                            &notice,
                            self.settings.chatbox.osc_chatbox_immediate,
                            false,
                        );
                        let _ = self.db.record_action_log(&InstanceActionLog {
                            id: Uuid::new_v4().to_string(),
                            instance_history_id: self.current_instance_history_id.clone(),
                            timestamp: now,
                            category: "moderation".to_string(),
                            action_type: "mod_warn".to_string(),
                            world_name: self.instance.world_name.clone(),
                            location: self.instance.location.clone(),
                            actor_user_id: self.instance.local_user_id.clone(),
                            actor_display_name: self.instance.local_display_name.clone(),
                            target_user_id: eff_uid.clone(),
                            target_display_name: Some(eff_name.clone()),
                            detail: format!("OSC Warning sent ({}x strike): {}", sc, notice),
                            severity: Severity::High,
                        });
                        hit_warned = true;
                    }
                    if self.settings.chatbox.mod_strike_auto_mute
                        && self.auth.status == AuthStatus::Authenticated
                        && !self.settings.api_offline_mode
                    {
                        if let (Some(tx), Some(uid)) = (bg_tx, eff_uid.as_ref()) {
                            if !self.dispatcher.should_throttle(&format!("kwautomute:{}", uid), 60) {
                                let _ = tx.send(BgCmd::ModeratePlayer(uid.clone(), "mute".to_string()));
                            }
                        }
                    }
                    if !self.dispatcher.should_throttle(&format!("kwstrikealert:{}", uk), 15) {
                        self.emit_alert(
                            AlertRecord {
                                id: Uuid::new_v4().to_string(),
                                timestamp: now,
                                category: "keyword_alert".to_string(),
                                severity: Severity::Critical,
                                priority: 0,
                                priority_score: compute_priority_score(1, Severity::Critical, 25),
                                title: format!("Multi-Strike ({}x) Keyword Offender: {}", sc, eff_name),
                                message: format!("Triggered [{}] via {}: \"{}\"", terms_str, source_label, snippet),
                                user_id: eff_uid.clone(),
                                display_name: Some(eff_name.clone()),
                                world_name: self.instance.world_name.clone(),
                                location: self.instance.location.clone(),
                                note_preview: None,
                                tags: vec!["MultiStrike".to_string(), terms_str],
                                evidence: vec![format!("{} strikes within window (threshold {})", sc, thresh)],
                                acknowledged: false,
                            },
                            false,
                            None,
                            None,
                        );
                    }
                }
                sc
            } else {
                1
            };

            // Evaluate per-keyword / batch AutoMod chat rules (discouraging OSC response + actions + SFX hotkey)
            let mut sfx_fired_for_chat = false;
            if !matched_chat_rules.is_empty() && source_code != "mic_voice" {
                let is_self_protected = eff_key
                    .as_deref()
                    .and_then(|uk| self.players.get(uk))
                    .map(|p| p.is_local_player || p.is_friend || p.trusted_ignored || p.is_staff)
                    .unwrap_or(false)
                    || eff_key.as_deref() == Some("local_self");
                if !is_self_protected {
                    let target_for_tpl = if eff_name.starts_with("VRChat Chatbox")
                        || eff_name.starts_with("OSC Chatbox")
                        || eff_name.starts_with("Lobby Audio")
                    {
                        "chat"
                    } else {
                        eff_name.as_str()
                    };
                    let throttle_entity = eff_key
                        .as_deref()
                        .unwrap_or(target_for_tpl);
                    for (rule, r_kws) in &matched_chat_rules {
                        if strike_count < rule.min_strikes.max(1) {
                            continue;
                        }
                        if self.maybe_trigger_rule_sfx_hotkey(
                            Some(&rule.sfx_hotkey_override),
                            true,
                            &format!("Chat rule [{}] matched ({})", rule.name, r_kws.join(", ")),
                        ) {
                            sfx_fired_for_chat = true;
                        }
                        if rule.osc_reply_enabled
                            && !self.settings.osc_target_host.trim().is_empty()
                            && !self.dispatcher.should_throttle(
                                &format!("amosc:{}:{}", rule.id, throttle_entity),
                                rule.cooldown_secs.clamp(3, 300),
                            )
                        {
                            let reply_msg = format_rule_osc_reply(
                                &rule.osc_reply_template,
                                target_for_tpl,
                                r_kws,
                                &rule.name,
                                strike_count,
                            );
                            self.last_manual_osc_sent_ms = now;
                            let _ = osc::send_chatbox_osc_ex(
                                &self.settings.osc_target_host,
                                self.settings.osc_target_port,
                                &reply_msg,
                                self.settings.chatbox.osc_chatbox_immediate,
                                self.settings.chatbox.osc_chatbox_send_sfx,
                            );
                            let _ = self.db.record_action_log(&InstanceActionLog {
                                id: Uuid::new_v4().to_string(),
                                instance_history_id: self.current_instance_history_id.clone(),
                                timestamp: now,
                                category: "moderation".to_string(),
                                action_type: "mod_warn".to_string(),
                                world_name: self.instance.world_name.clone(),
                                location: self.instance.location.clone(),
                                actor_user_id: self.instance.local_user_id.clone(),
                                actor_display_name: self.instance.local_display_name.clone(),
                                target_user_id: eff_uid.clone(),
                                target_display_name: (target_for_tpl != "chat").then(|| eff_name.clone()),
                                detail: format!(
                                    "OSC Rule Reply [{}] ({}): {}",
                                    rule.name,
                                    r_kws.join(", "),
                                    reply_msg
                                ),
                                severity: Severity::High,
                            });
                            hit_warned = true;
                        } else if rule.action == "WARN" {
                            let _ = self.db.record_action_log(&InstanceActionLog {
                                id: Uuid::new_v4().to_string(),
                                instance_history_id: self.current_instance_history_id.clone(),
                                timestamp: now,
                                category: "moderation".to_string(),
                                action_type: "automod_warn".to_string(),
                                world_name: self.instance.world_name.clone(),
                                location: self.instance.location.clone(),
                                actor_user_id: self.instance.local_user_id.clone(),
                                actor_display_name: self.instance.local_display_name.clone(),
                                target_user_id: eff_uid.clone(),
                                target_display_name: (target_for_tpl != "chat").then(|| eff_name.clone()),
                                detail: format!("AutoMod Rule [{}] flagged: {}", rule.name, r_kws.join(", ")),
                                severity: Severity::High,
                            });
                            hit_warned = true;
                        }

                        if let (Some(tx), Some(uid)) = (bg_tx, eff_uid.as_ref()) {
                            if self.auth.status == AuthStatus::Authenticated
                                && !self.settings.api_offline_mode
                                && !self.dispatcher.should_throttle(
                                    &format!("amact:{}:{}", rule.id, uid),
                                    rule.cooldown_secs.clamp(10, 300),
                                )
                            {
                                match rule.action.as_str() {
                                    "MUTE" => {
                                        let _ = tx.send(BgCmd::ModeratePlayer(uid.clone(), "mute".to_string()));
                                    }
                                    "HIDE_AVATAR" => {
                                        let _ = tx.send(BgCmd::ModeratePlayer(uid.clone(), "hideAvatar".to_string()));
                                    }
                                    "BLOCK" => {
                                        let _ = tx.send(BgCmd::ModeratePlayer(uid.clone(), "block".to_string()));
                                    }
                                    "KICK" => {
                                        if let Some(active_gid) = self.instance.active_group_id.clone() {
                                            if self.my_groups.iter().any(|g| g.id == active_gid && g.has_perm("group-members-remove")) {
                                                let _ = tx.send(BgCmd::GroupKick(active_gid, uid.clone(), eff_name.clone()));
                                            }
                                        }
                                    }
                                    "BAN" => {
                                        if let Some(active_gid) = self.instance.active_group_id.clone() {
                                            if self.my_groups.iter().any(|g| g.id == active_gid && g.has_perm("group-bans-manage")) {
                                                let _ = tx.send(BgCmd::GroupBan(active_gid, uid.clone(), eff_name.clone()));
                                            }
                                        }
                                    }
                                    _ => {}
                                }
                            }
                        }
                    }
                }
            }

            if !sfx_fired_for_chat && source_code != "mic_voice" {
                let is_self_protected = eff_key
                    .as_deref()
                    .and_then(|uk| self.players.get(uk))
                    .map(|p| p.is_local_player || p.is_friend || p.trusted_ignored || p.is_staff)
                    .unwrap_or(false)
                    || eff_key.as_deref() == Some("local_self");
                if !is_self_protected {
                    if self.maybe_trigger_rule_sfx_hotkey(
                        None,
                        true,
                        &format!("Blocked keyword / moderation match ({})", all_matched_terms.join(", ")),
                    ) {
                        sfx_fired_for_chat = true;
                    }
                }
            }

            if self.settings.voice_break_ai_screenshot_enabled
                && source_code != "mic_voice"
                && (source_code == "speaker_audio" || sfx_fired_for_chat)
                && !self.dispatcher.should_throttle("speaker_trace_ai", 6)
            {
                if let Some(tx) = bg_tx {
                    let lobby_names: Vec<String> = self
                        .players
                        .values()
                        .filter(|p| !p.is_local_player)
                        .map(|p| p.display_name.clone())
                        .collect();
                    let _ = tx.send(BgCmd::RunSpeakerTraceCapture {
                        matched_keywords: all_matched_terms.clone(),
                        snippet: snippet.clone(),
                        world_name: self.instance.world_name.clone(),
                        location: self.instance.location.clone(),
                        lobby_names,
                    });
                }
            }

            self.keyword_mod_hits.push_front(KeywordModerationHit {
                id: Uuid::new_v4().to_string(),
                timestamp: now,
                channel: channel.to_string(),
                source_code: source_code.to_string(),
                source_label: source_label.to_string(),
                user_key: eff_key,
                user_id: eff_uid,
                display_name: eff_name,
                matched_keywords: all_matched_terms,
                snippet,
                world_id: self.instance.world_id.clone(),
                world_name: self.instance.world_name.clone(),
                location: self.instance.location.clone(),
                strike_count,
                attribution_method: attr_method,
                attribution_confidence: attr_conf,
                speaker_candidates: candidates,
                acknowledged: false,
                warned: hit_warned,
                warned_at: hit_warned.then_some(now),
                rule_names: matched_rule_names,
            });
            while self.keyword_mod_hits.len() > 250 {
                self.keyword_mod_hits.pop_back();
            }
            self.db_cache_dirty = true;
        }

        flagged
    }

    fn handle_ocr_events(&mut self, bg_tx: &Sender<BgCmd>) {
        let events = self.ocr_hub.poll_events();
        let now = Self::now_ms();
        // Prune dedup entries older than 25 seconds
        self.ocr_recent_dedup.retain(|_, ts| now - *ts < 25_000);

        for ev in events {
            match ev {
                OcrEvent::Status(msg) => {
                    self.ocr_status = msg;
                }
                OcrEvent::ScanResult {
                    mode,
                    lines,
                    skipped_reason,
                } => {
                    if let Some(reason) = skipped_reason {
                        match reason.as_str() {
                            "occluded_privacy_guard" => {
                                self.ocr_status = "Paused (VRChat covered by external window — move or lower covering window)".to_string();
                            }
                            "minimized" => {
                                self.ocr_status = "Paused (VRChat window minimized)".to_string();
                            }
                            "vrchat_not_running" | "no_window" => {
                                self.ocr_status = "Waiting for VRChat window...".to_string();
                            }
                            "unchanged_frame" => {
                                // Keep last active status if already scanning; otherwise show clear idle state.
                                if self.ocr_status.starts_with("Idle") || self.ocr_status.starts_with("Waiting") {
                                    self.ocr_status = "Active (Monitoring chatbox frames)".to_string();
                                }
                            }
                            _ => {}
                        }
                        continue;
                    }
                    let mode_label = match mode.as_str() {
                        "long_range" => "Long-Range OCR",
                        "short_range" => "Short-Range OCR",
                        _ => "Text Bubble OCR",
                    };
                    let source_code = match mode.as_str() {
                        "long_range" => "ocr_long",
                        "short_range" => "ocr_short",
                        _ => "ocr_bubble",
                    };
                    self.ocr_status = format!("Active ({}) — {} raw line(s)", mode_label, lines.len());

                    if lines.is_empty() {
                        continue;
                    }
                    let live_players: Vec<LivePlayer> = self.players.values().cloned().collect();
                    self.visible_nametags_recent.retain(|_, ts| now - *ts <= 20_000);
                    for nk in ocr::extract_visible_nametag_keys(&lines, &live_players) {
                        self.visible_nametags_recent.insert(nk, now);
                    }
                    let extracted = ocr::attribute_ocr_lines_to_players(&lines, &live_players);
                    let mut recorded_any = false;
                    for msg in extracted {
                        let clean = msg.message.trim();
                        if clean.is_empty()
                            || self.is_chatbox_blacklisted(msg.user_id.as_deref(), &msg.display_name, clean)
                        {
                            continue;
                        }
                        let dedup_key = format!(
                            "{}::{}",
                            msg.user_key.to_ascii_lowercase(),
                            clean.to_ascii_lowercase()
                        );
                        if self.ocr_recent_dedup.contains_key(&dedup_key) {
                            continue;
                        }
                        self.ocr_recent_dedup.insert(dedup_key, now);

                        let pass_label = if msg.pass.starts_with("tele_") {
                            format!("{} ({})", mode_label, msg.pass)
                        } else {
                            mode_label.to_string()
                        };
                        let flagged = self.evaluate_text_for_keyword_and_mod_alerts(
                            clean,
                            source_code,
                            &pass_label,
                            msg.user_id.as_deref(),
                            &msg.display_name,
                            Some(bg_tx),
                        );
                        let msg_ukey = msg.user_key.clone();
                        let msg_uid = msg.user_id.clone();
                        let msg_dn = msg.display_name.clone();
                        self.db.record_chat_message(&ChatMessageRecord {
                            id: Uuid::new_v4().to_string(),
                            timestamp: now,
                            user_key: msg.user_key,
                            user_id: msg.user_id,
                            display_name: msg.display_name,
                            message: clean.to_string(),
                            source: source_code.to_string(),
                            world_name: self.instance.world_name.clone(),
                            location: self.instance.location.clone(),
                            moderation_flagged: flagged,
                            outgoing: false,
                        });
                        if self.settings.chatbox.translate_inbound_enabled {
                            let _ = bg_tx.send(BgCmd::TranslateInboundMessage {
                                source: source_code.to_string(),
                                user_key: msg_ukey,
                                user_id: msg_uid,
                                display_name: msg_dn,
                                text: clean.to_string(),
                            });
                        }
                        recorded_any = true;
                    }
                    if recorded_any {
                        self.db_cache_dirty = true;
                    }
                }
            }
        }

        // Trigger periodic scan when OCR is enabled
        if self.settings.chatbox.ocr_enabled {
            if !self.ocr_hub.is_running() {
                self.ocr_hub.start();
            }
            let interval_ms = self.settings.chatbox.ocr_interval_ms.clamp(800, 15_000) as i64;
            if now - self.ocr_last_scan_ms >= interval_ms {
                self.ocr_last_scan_ms = now;
                let mode = self.settings.chatbox.ocr_mode.clone();
                let region = self.settings.chatbox.ocr_scope_region.clone();
                let zoom = self.settings.chatbox.ocr_zoom_factor;
                self.ocr_hub.request_scan(&mode, &region, zoom);
            }
        }
    }

    fn handle_speech_events(&mut self, bg_tx: &Sender<BgCmd>) {
        let events = self.speech_hub.poll_events();
        if events.is_empty() {
            return;
        }
        let now = Self::now_ms();
        for ev in events {
            match ev {
                SpeechWorkerEvent::Status { source, message } => {
                    self.speech_status = format!("[{}] {}", source, message);
                }
                SpeechWorkerEvent::AudioLevel { source, level } => {
                    if source == "mic" {
                        self.speech_mic_level = level;
                    } else {
                        self.speech_speaker_level = level;
                    }
                }
                SpeechWorkerEvent::Hypothesis { source, text } => {
                    if source == "mic" {
                        self.speech_mic_hypothesis = text;
                    } else {
                        self.speech_speaker_hypothesis = text;
                    }
                }
                SpeechWorkerEvent::Final { source, text } => {
                    let clean = text.trim();
                    if clean.is_empty() {
                        continue;
                    }
                    if source == "mic" {
                        self.speech_mic_hypothesis.clear();
                    } else {
                        self.speech_speaker_hypothesis.clear();
                    }
                    if self.is_chatbox_blacklisted(None, &source, clean) {
                        continue;
                    }
                    if source == "mic" {
                        let msg = if self.settings.chatbox.stt_mic_prefix.trim().is_empty() {
                            clean.to_string()
                        } else {
                            format!("{} {}", self.settings.chatbox.stt_mic_prefix.trim(), clean)
                        };
                        if self.settings.chatbox.stt_mic_enabled
                            && self.settings.chatbox.stt_auto_send_mic_osc
                        {
                            self.last_manual_osc_sent_ms = Self::now_ms();
                            if self.settings.chatbox.translate_outbound_enabled {
                                let _ = bg_tx.send(BgCmd::TranslateAndSendOsc {
                                    raw_text: msg.clone(),
                                });
                            } else {
                                let _ = osc::send_chatbox_osc_ex(
                                    &self.settings.osc_target_host,
                                    self.settings.osc_target_port,
                                    &msg,
                                    self.settings.chatbox.osc_chatbox_immediate,
                                    self.settings.chatbox.osc_chatbox_send_sfx,
                                );
                            }
                        }
                        let local_uid = self.instance.local_user_id.clone();
                        let local_dn = self
                            .instance
                            .local_display_name
                            .clone()
                            .unwrap_or_else(|| "You (Mic)".to_string());
                        let flagged = self.evaluate_text_for_keyword_and_mod_alerts(
                            clean,
                            "mic_voice",
                            "Mic Voice",
                            local_uid.as_deref(),
                            &local_dn,
                            Some(bg_tx),
                        );
                        self.db.record_chat_message(&ChatMessageRecord {
                            id: Uuid::new_v4().to_string(),
                            timestamp: now,
                            user_key: "mic_voice".to_string(),
                            user_id: local_uid,
                            display_name: local_dn,
                            message: msg,
                            source: "mic_voice".to_string(),
                            world_name: self.instance.world_name.clone(),
                            location: self.instance.location.clone(),
                            moderation_flagged: flagged,
                            outgoing: true,
                        });
                    } else {
                        let msg = if self.settings.chatbox.stt_speaker_prefix.trim().is_empty() {
                            clean.to_string()
                        } else {
                            format!("{} {}", self.settings.chatbox.stt_speaker_prefix.trim(), clean)
                        };
                        let flagged = self.evaluate_text_for_keyword_and_mod_alerts(
                            clean,
                            "speaker_audio",
                            "Audio Hearing",
                            None,
                            "Lobby Audio Hearing",
                            Some(bg_tx),
                        );
                        if self.settings.chatbox.translate_inbound_enabled {
                            let _ = bg_tx.send(BgCmd::TranslateInboundMessage {
                                source: "speaker_audio".to_string(),
                                user_key: "speaker_audio".to_string(),
                                user_id: None,
                                display_name: "Lobby Audio".to_string(),
                                text: clean.to_string(),
                            });
                        }
                        self.db.record_chat_message(&ChatMessageRecord {
                            id: Uuid::new_v4().to_string(),
                            timestamp: now,
                            user_key: "speaker_audio".to_string(),
                            user_id: None,
                            display_name: "Lobby Audio Hearing".to_string(),
                            message: msg,
                            source: "speaker_audio".to_string(),
                            world_name: self.instance.world_name.clone(),
                            location: self.instance.location.clone(),
                            moderation_flagged: flagged,
                            outgoing: false,
                        });
                    }
                    self.db_cache_dirty = true;
                }
            }
        }
    }

    fn handle_incoming_osc_chatbox(&mut self, bg_tx: &Sender<BgCmd>) {
        let msgs: Vec<String> = if let Some(rx) = &self.osc_rx {
            rx.try_iter().collect()
        } else {
            return;
        };
        let now = Self::now_ms();
        for text in msgs {
            let trimmed = text.trim();
            if trimmed.is_empty() || self.is_chatbox_blacklisted(None, "OSC Chatbox Feed", trimmed) {
                continue;
            }
            let flagged = self.evaluate_text_for_keyword_and_mod_alerts(
                trimmed,
                "osc_chatbox_in",
                "OSC Chatbox",
                None,
                "OSC Chatbox Feed",
                Some(bg_tx),
            );
            self.db.record_chat_message(&ChatMessageRecord {
                id: Uuid::new_v4().to_string(),
                timestamp: now,
                user_key: "osc_chatbox".to_string(),
                user_id: None,
                display_name: "OSC Chatbox Feed".to_string(),
                message: trimmed.to_string(),
                source: "osc_chatbox_in".to_string(),
                world_name: self.instance.world_name.clone(),
                location: self.instance.location.clone(),
                moderation_flagged: flagged,
                outgoing: false,
            });
            self.db_cache_dirty = true;
        }
    }

    fn compute_instance_group_digests(&mut self) -> Vec<InstanceGroupDigest> {
        let mut by_group: HashMap<String, (PlayerGroupSummary, Vec<InstanceGroupMemberSummary>)> =
            HashMap::new();
        for p in self.players.values() {
            for g in &p.groups {
                let entry = by_group
                    .entry(g.id.clone())
                    .or_insert_with(|| (g.clone(), Vec::new()));
                entry.1.push(InstanceGroupMemberSummary {
                    user_key: p.key.clone(),
                    user_id: p.user_id.clone(),
                    display_name: p.display_name.clone(),
                    is_friend: p.is_friend,
                    is_representing: g.is_representing,
                    flagged: p.highest_severity().map(|s| s >= Severity::Warning).unwrap_or(false),
                });
            }
        }
        let wl = self.db.list_watchlist();
        let mut digests: Vec<InstanceGroupDigest> = by_group
            .into_iter()
            .map(|(gid, (g, members))| {
                let g_notes = self
                    .db
                    .notes_for_entity(NoteEntityType::Group, Some(&gid), Some(&g.name));
                let note = g_notes
                    .first()
                    .map(|n| n.content.clone())
                    .unwrap_or_default();
                let wl_match = wl
                    .iter()
                    .find(|w| w.entity_type == "group" && detection::does_group_match_target(&g, &w.target_value))
                    .cloned();
                let tags = self
                    .db
                    .list_entity_tags(Some(NoteEntityType::Group), Some(&gid), Some(&g.name));
                InstanceGroupDigest {
                    group_id: gid,
                    name: g.name,
                    short_code: g.short_code,
                    member_count: g.member_count,
                    note,
                    watchlist_match: wl_match,
                    tags,
                    members_in_instance: members,
                }
            })
            .collect();

        digests.sort_by(|a, b| {
            let a_flag = a.watchlist_match.is_some();
            let b_flag = b.watchlist_match.is_some();
            b_flag
                .cmp(&a_flag)
                .then_with(|| b.members_in_instance.len().cmp(&a.members_in_instance.len()))
                .then_with(|| a.name.to_lowercase().cmp(&b.name.to_lowercase()))
        });
        digests
    }

    fn capture_crash_snapshot(&self, reason: &str) {
        let now = Self::now_ms();
        let mut recent_joiners: Vec<String> = self
            .players
            .values()
            .filter(|p| !p.is_local_player)
            .map(|p| {
                let note_s = p
                    .primary_note_text()
                    .map(|n| format!(" [Note: {}]", n))
                    .unwrap_or_default();
                format!(
                    "{} ({}){}",
                    p.display_name,
                    p.current_avatar_name.as_deref().unwrap_or("avatar unknown"),
                    note_s
                )
            })
            .take(15)
            .collect();
        if recent_joiners.is_empty() {
            recent_joiners.push("No remote players recorded".to_string());
        }
        let recent_telemetry: Vec<String> = self
            .recent_telemetry
            .iter()
            .take(12)
            .map(|t| t.summary.clone())
            .collect();

        let _ = self.db.record_crash_snapshot(&CrashSnapshot {
            id: Uuid::new_v4().to_string(),
            timestamp: now,
            world_id: self.instance.world_id.clone(),
            world_name: self.instance.world_name.clone(),
            reason: reason.to_string(),
            recent_joiners,
            recent_telemetry,
        });
    }

    fn schedule_reconnect(&mut self, reason: &str, prefer_fresh_instance: bool) {
        let Some(raw_loc) = self.last_joinable_location.clone() else {
            return;
        };
        if !raw_loc.starts_with("wrld_") {
            return;
        }
        let now = Self::now_ms();
        if self.pending_reconnect.is_some() || now - self.last_reconnect_trigger_ms < 6000 {
            return;
        }

        self.reconnect_history.retain(|(_, ts)| now - *ts <= 300_000);
        let same_count = self.reconnect_history.iter().filter(|(l, _)| l == &raw_loc).count();
        let mut parts = raw_loc.splitn(2, ':');
        let world_id = parts.next().unwrap_or("").to_string();
        let mut inst_id = parts.next().map(|s| s.to_string());

        if (prefer_fresh_instance || same_count >= 2) && self.settings.auto_reconnect_fallback_new_instance {
            inst_id = None;
        } else if same_count >= 2 {
            let _ = self.db.record_alert(&AlertRecord {
                id: Uuid::new_v4().to_string(),
                timestamp: now,
                category: "crash_forensic".to_string(),
                severity: Severity::High,
                priority: 2,
                priority_score: compute_priority_score(2, Severity::High, 0),
                title: "Auto-Reconnect Paused (Loop Guard)".to_string(),
                message: format!("Paused auto-relaunch after {} crashes within 5 minutes.", same_count),
                user_id: None,
                display_name: None,
                world_name: self.last_joinable_world_name.clone(),
                location: None,
                note_preview: None,
                tags: Vec::new(),
                evidence: Vec::new(),
                acknowledged: false,
            });
            return;
        }

        let delay_sec = self.settings.auto_reconnect_delay_seconds.clamp(2, 30);
        let loc = match &inst_id {
            Some(i) => format!("{}:{}", world_id, i),
            None => world_id.clone(),
        };
        self.last_reconnect_trigger_ms = now;
        self.reconnect_history.push((raw_loc, now));
        self.pending_reconnect = Some(PendingReconnect {
            active: true,
            reason: reason.to_string(),
            world_id,
            instance_id: inst_id,
            world_name: self
                .last_joinable_world_name
                .clone()
                .unwrap_or_else(|| "Previous World".to_string()),
            location: loc,
            trigger_at_ms: now + (delay_sec as i64) * 1000,
        });
    }

    fn execute_reconnect_if_due(&mut self) {
        let now = Self::now_ms();
        let Some(pending) = &self.pending_reconnect else {
            return;
        };
        if !pending.active || now < pending.trigger_at_ms {
            return;
        }
        let target = self.pending_reconnect.take().unwrap();
        let _ = win32::launch_vrchat_uri_with_args(
            &target.world_id,
            target.instance_id.as_deref(),
            &self.settings,
        );
    }

    fn poll_process_once(&mut self) {
        let mut p = win32::poll_vrchat_process();
        let was_running = self.process.vrchat_running;

        if p.vrchat_running && !p.vrchat_responding {
            let since = *self.hung_since.get_or_insert_with(Instant::now);
            p.vrchat_hung_seconds = since.elapsed().as_secs().max(1);
        } else {
            self.hung_since = None;
            self.hang_recovery_triggered = false;
        }

        if !was_running && p.vrchat_running {
            self.saw_clean_quit = false;
        }

        if was_running && !p.vrchat_running {
            if !self.saw_clean_quit && (!self.players.is_empty() || self.instance.world_id.is_some()) {
                self.capture_crash_snapshot("VRChat exited unexpectedly (crash or forced disconnect)");
                self.close_current_instance("VRChat exited unexpectedly");
            } else {
                self.close_current_instance("VRChat exited");
            }
            self.saw_clean_quit = false;
        }

        if p.vrchat_running
            && !p.vrchat_responding
            && self.settings.auto_reconnect_on_hang
            && p.vrchat_hung_seconds >= self.settings.auto_reconnect_hang_seconds.max(5)
            && !self.hang_recovery_triggered
        {
            self.hang_recovery_triggered = true;
            let msg = format!("VRChat Not Responding for {}s", p.vrchat_hung_seconds);
            self.capture_crash_snapshot(&msg);
            if self.settings.auto_reconnect_kill_hung {
                if let Some(pid) = p.vrchat_pid {
                    win32::kill_pid(pid);
                }
            }
            if self.settings.auto_reconnect_enabled {
                self.schedule_reconnect(&msg, true);
            }
        }

        self.process = p;
        self.sync_priority();
    }

    fn build_watchlist_card_intel_inner(
        &mut self,
        entry: &WatchlistEntry,
        wl_all: &[WatchlistEntry],
        local_uid: Option<&str>,
    ) -> WatchlistCardIntel {
        let uid_opt = if entry.target_value.starts_with("usr_") {
            Some(entry.target_value.clone())
        } else {
            self.db
                .get_encounter_by_user_id_or_name(None, &entry.display_name)
                .and_then(|e| e.user_id)
        };
        let ukey = uid_opt
            .as_deref()
            .map(norm_key)
            .unwrap_or_else(|| norm_key(&entry.display_name));

        let live_match = self
            .players
            .values()
            .find(|p| {
                uid_opt
                    .as_deref()
                    .and_then(|u| p.user_id.as_deref().map(|pu| pu.eq_ignore_ascii_case(u)))
                    .unwrap_or(false)
                    || p.display_name.eq_ignore_ascii_case(&entry.display_name)
            })
            .cloned();

        let (groups, mf, mg) = if let Some(ref lp) = live_match {
            (lp.groups.clone(), lp.mutual_friends.clone(), lp.mutual_groups.clone())
        } else if let Some(ref u) = uid_opt {
            self.db.get_cached_player_intel(u)
        } else {
            (Vec::new(), Vec::new(), Vec::new())
        };

        let enc = self
            .db
            .get_encounter_by_user_id_or_name(uid_opt.as_deref(), &entry.display_name);
        let assoc_targets = self.build_watchlist_associate_targets(wl_all, uid_opt.as_deref());
        let associate_links = detect_associate_links_from_intel(
            uid_opt.as_deref(),
            &entry.display_name,
            &groups,
            &mf,
            &mg,
            &assoc_targets,
        );
        let co_links = self.db.get_co_instance_links(&ukey, uid_opt.as_deref(), 20);
        let co_clusters =
            self.db
                .get_co_instance_clusters_for_user(&ukey, uid_opt.as_deref(), 2, local_uid);
        let shared_instances = self.db.list_user_shared_instances(&ukey, uid_opt.as_deref(), 15);
        let notes = self
            .db
            .notes_for_user(uid_opt.as_deref(), Some(&ukey), Some(&entry.display_name));
        let entity_tags = self.db.list_entity_tags(
            Some(NoteEntityType::User),
            uid_opt.as_deref().or(Some(&ukey)),
            Some(&entry.display_name),
        );
        let is_friend = live_match.as_ref().map(|p| p.is_friend).unwrap_or_else(|| {
            uid_opt
                .as_deref()
                .map(|u| self.friends.iter().any(|f| f.id.eq_ignore_ascii_case(u)))
                .unwrap_or(false)
        });
        let trust_rank = live_match
            .as_ref()
            .and_then(|p| p.trust_rank.clone())
            .or_else(|| enc.as_ref().and_then(|e| e.trust_rank.clone()));
        let account_age_days = live_match
            .as_ref()
            .and_then(|p| p.account_age_days)
            .or_else(|| {
                enc.as_ref()
                    .and_then(|e| e.account_created_at.as_deref())
                    .and_then(|d| detection::compute_account_age_days(Some(d)))
            });

        WatchlistCardIntel {
            user_id: uid_opt,
            display_name: entry.display_name.clone(),
            is_online: live_match.is_some()
                || matches!(entry.last_known_state.as_str(), "online" | "active" | "in_instance"),
            is_in_instance: live_match.is_some(),
            is_friend,
            trust_rank,
            account_age_days,
            encounter_count: live_match
                .as_ref()
                .map(|p| p.encounter_count)
                .or_else(|| enc.as_ref().map(|e| e.encounter_count))
                .unwrap_or(0),
            last_avatar_name: live_match
                .as_ref()
                .and_then(|p| p.current_avatar_name.clone())
                .or_else(|| enc.as_ref().and_then(|e| e.last_avatar_name.clone())),
            groups,
            mutual_friends: mf,
            mutual_groups: mg,
            associate_links,
            co_links,
            co_clusters,
            shared_instances,
            notes,
            entity_tags,
        }
    }

    fn snapshot(&mut self) -> Snapshot {
        let now = Self::now_ms();
        self.join_banners.retain(|b| b.expires_at_ms > now);
        self.dispatcher.prune_popups();

        let mut players: Vec<LivePlayer> = self.players.values().cloned().collect();
        players.sort_by(|a, b| {
            let a_wl = a.watchlist_matches.iter().map(|w| w.priority).min().unwrap_or(9);
            let b_wl = b.watchlist_matches.iter().map(|w| w.priority).min().unwrap_or(9);
            a_wl.cmp(&b_wl)
                .then_with(|| b.highest_severity().cmp(&a.highest_severity()))
                .then_with(|| (b.note_count() > 0).cmp(&(a.note_count() > 0)))
                .then_with(|| b.joined_at.cmp(&a.joined_at))
        });

        if self.db_cache_dirty
            || self.cached_world_notes_id != self.instance.world_id
            || now - self.groups_digest_ms >= 2_500
        {
            self.cached_instance_groups = self.compute_instance_group_digests();
            self.groups_digest_ms = now;
        }
        let instance_groups = self.cached_instance_groups.clone();

        if self.db_cache_dirty || self.cached_world_notes_id != self.instance.world_id || now - self.last_db_cache_ms >= 2_500 {
            self.cached_world_notes = if self.instance.world_id.is_some() || self.instance.world_name.is_some() {
                self.db.notes_for_entity(
                    NoteEntityType::World,
                    self.instance.world_id.as_deref(),
                    self.instance.world_name.as_deref(),
                )
            } else {
                Vec::new()
            };
            self.cached_world_notes_id = self.instance.world_id.clone();
        }
        let world_notes = self.cached_world_notes.clone();

        if now - self.last_vrcset_refresh_ms > 20_000 {
            if let Some(uid) = self.instance.local_user_id.as_deref().or(self.auth.user_id.as_deref()) {
                let parsed = vrc_system::read_local_vrcset_moderations(uid);
                if parsed != self.local_vrcset_moderations {
                    self.local_vrcset_moderations = parsed;
                    self.refresh_all_live_notes();
                }
            }
            self.last_vrcset_refresh_ms = now;
        }

        if now - self.last_vrc_config_refresh_ms > 30_000 {
            self.vrc_config = vrc_system::read_vrc_config_and_cache();
            self.last_vrc_config_refresh_ms = now;
        }

        if now - self.last_analytics_refresh_ms > 15_000 {
            self.analytics_cache = self.db.get_analytics_bundle();
            self.last_analytics_refresh_ms = now;
        }

        if self.db_cache_dirty || now - self.last_db_cache_ms >= 2_500 {
            self.cached_alerts = self.db.list_alerts(150);
            self.cached_watchlist = self.db.list_watchlist();
            self.cached_subs = self.db.list_watchlist_subscriptions();
            self.cached_tags = self.db.list_custom_tags();
            self.cached_crash_snapshots = self.db.list_crash_snapshots(40);
            self.cached_social_feed = self.db.list_social_feed(200);
            self.cached_friend_log = self.db.list_friend_logs(200);
            self.cached_profile_changes = self.db.list_profile_changes(None, 120);
            self.cached_chat_messages = self.db.list_chat_messages("", None, 200);
            self.cached_incidents = self.db.list_moderation_incidents(150);
            self.cached_automod_rules = self.db.list_automod_rules();
            self.cached_shield_overrides = self.db.list_shield_overrides();
            self.cached_resource_loads = self.db.list_resource_loads(150);
            self.cached_ai_reports = self.db.list_ai_intel_reports(100);
            self.cached_presence = self.db.list_recent_online_presence("", 200);
            self.cached_instance_actions = self
                .db
                .list_action_logs(self.current_instance_history_id.as_deref(), 200);
            let mod_logs = self.db.list_moderation_action_logs(1000);
            self.cached_mod_highlights = build_user_mod_highlights(
                &mod_logs,
                &self.cached_incidents,
                &self.player_moderations,
                &self.selected_group_audits,
            );
            let mut rev_mods = mod_logs;
            rev_mods.reverse();
            self.cached_all_mod_actions = rev_mods;
            self.cached_field_mod_reports = self.db.list_field_mod_reports(300);
            self.cached_speaker_incidents = self.db.list_speaker_trace_incidents(120);
            let cur_players: Vec<LivePlayer> = self.players.values().cloned().collect();
            self.cached_speaker_suspects =
                compute_speaker_suspect_tallies(&self.cached_speaker_incidents, &cur_players);
            let local_uid_snap = self
                .instance
                .local_user_id
                .clone()
                .or_else(|| self.auth.user_id.clone());
            let mut next_wl_intel = HashMap::new();
            let wl_snapshot = self.cached_watchlist.clone();
            for w in &wl_snapshot {
                if w.entity_type == "user" {
                    next_wl_intel.insert(
                        w.id.clone(),
                        self.build_watchlist_card_intel_inner(
                            w,
                            &wl_snapshot,
                            local_uid_snap.as_deref(),
                        ),
                    );
                }
            }
            self.cached_watchlist_intel = next_wl_intel;
            self.cached_stats = self.db.stats();
            self.db_cache_dirty = false;
            self.last_db_cache_ms = now;
        }

        let ai_key_ok = self
            .db
            .get_secret("ai_api_key")
            .map(|s| !s.trim().is_empty())
            .unwrap_or(false)
            || (self.settings.ai_provider == "custom_openai"
                && !self.settings.ai_custom_endpoint.trim().is_empty());

        Snapshot {
            app_version: env!("CARGO_PKG_VERSION").to_string(),
            process: self.process.clone(),
            active_log_file: self.watcher.active_file().map(|p| p.display().to_string()),
            instance: self.instance.clone(),
            world_notes,
            players,
            recent_left: self.recent_left.iter().cloned().collect(),
            instance_groups,
            active_join_banners: self.join_banners.clone(),
            active_popups: self.dispatcher.active_popups.clone(),
            alerts: self.cached_alerts.clone(),
            recent_telemetry: self.recent_telemetry.iter().cloned().collect(),
            watchlist: self.cached_watchlist.clone(),
            watchlist_subscriptions: self.cached_subs.clone(),
            custom_tags: self.cached_tags.clone(),
            crash_snapshots: self.cached_crash_snapshots.clone(),
            pending_reconnect: self.pending_reconnect.clone(),
            last_joinable_location: self.last_joinable_location.clone(),
            last_joinable_world_name: self.last_joinable_world_name.clone(),
            last_disconnected_instance: self.last_disconnected_instance.clone(),
            settings: self.settings.clone(),
            stats: self.cached_stats,
            auth: self.auth.clone(),
            friends: self.friends.clone(),
            notifications: self.notifications.clone(),
            vrc_favorites: self.vrc_favorites.clone(),
            player_moderations: self.player_moderations.clone(),
            social_feed: self.cached_social_feed.clone(),
            friend_log: self.cached_friend_log.clone(),
            profile_changes: self.cached_profile_changes.clone(),
            chat_messages: self.cached_chat_messages.clone(),
            moderation_incidents: self.cached_incidents.clone(),
            automod_rules: self.cached_automod_rules.clone(),
            my_groups: self.my_groups.clone(),
            selected_group_instances: self.selected_group_instances.clone(),
            selected_group_audits: self.selected_group_audits.clone(),
            selected_group_bans: self.selected_group_bans.clone(),
            selected_group_scan_rows: self.selected_group_scan_rows.clone(),
            selected_group_requests: self.selected_group_requests.clone(),
            sleeper_bot_clusters: self.sleeper_bot_clusters.clone(),
            suggested_bans: self.suggested_bans.clone(),
            outstanding_moderations: self.outstanding_moderations.clone(),
            group_scan_status: self.group_scan_status.clone(),
            user_search_results: self.user_search_results.clone(),
            world_search_results: self.world_search_results.clone(),
            group_search_results: self.group_search_results.clone(),
            avtrdb_results: self.avtrdb_results.clone(),
            user_icons: self.user_icons.clone(),
            screenshots: self.screenshots.clone(),
            analytics: self.analytics_cache.clone(),
            osc_listener_active: self.osc_listener.is_some(),
            tts_voices: self.tts_voices.clone(),
            status_message: self.status_message.clone(),
            speech_mic_active: self.speech_hub.is_mic_running(),
            speech_speaker_active: self.speech_hub.is_speaker_running(),
            speech_mic_level: self.speech_mic_level,
            speech_speaker_level: self.speech_speaker_level,
            speech_mic_hypothesis: self.speech_mic_hypothesis.clone(),
            speech_speaker_hypothesis: self.speech_speaker_hypothesis.clone(),
            speech_status: self.speech_status.clone(),
            whisper_models: self.whisper_models_cache.clone(),
            whisper_runtime_installed: self.whisper_runtime_cache,
            whisper_download: self.whisper_dl.snapshot(),
            audio_input_devices: self.audio_input_devices.clone(),
            audio_output_devices: self.audio_output_devices.clone(),
            ocr_active: self.ocr_hub.is_running() || self.settings.chatbox.ocr_enabled,
            ocr_status: self.ocr_status.clone(),
            shield_overrides: self.cached_shield_overrides.clone(),
            local_vrcset_moderations: self.local_vrcset_moderations.clone(),
            invite_messages: self.invite_messages.clone(),
            avatar_moderations: self.avatar_moderations.clone(),
            calendar_events: self.calendar_events.clone(),
            blocked_groups: self.blocked_groups.clone(),
            group_invites: self.group_invites.clone(),
            moderation_reports: self.moderation_reports.clone(),
            user_prints: self.user_prints.clone(),
            own_avatars: self.own_avatars.clone(),
            vrc_config: self.vrc_config.clone(),
            resource_loads: self.cached_resource_loads.clone(),
            now_playing_text: self.now_playing_text.clone(),
            device_login: self.device_login.clone(),
            device_login_status: self.device_login_status.clone(),
            server_status: self.server_status.clone(),
            current_world_detail: self.current_world_detail.clone(),
            inspected_world: self.inspected_world.clone(),
            ai_reports: self.cached_ai_reports.clone(),
            ai_api_key_configured: ai_key_ok,
            ai_busy_status: self.ai_busy_status.clone(),
            recent_presence: self.cached_presence.clone(),
            recent_instance_actions: self.cached_instance_actions.clone(),
            all_moderation_actions: self.cached_all_mod_actions.clone(),
            keyword_mod_hits: self.keyword_mod_hits.iter().cloned().collect(),
            last_sfx_hotkey_event: self.last_sfx_hotkey_event.clone(),
            user_mod_highlights: self.cached_mod_highlights.clone(),
            field_mod_reports: self.cached_field_mod_reports.clone(),
            speaker_trace_incidents: self.cached_speaker_incidents.clone(),
            speaker_suspect_tallies: self.cached_speaker_suspects.clone(),
            watchlist_ai_investigation: self.watchlist_ai_investigation.clone(),
            api_offline_mode: self.settings.api_offline_mode,
            api_cooldown_secs: 0,
            api_req_per_min: 0,
            api_max_req_per_min: self.settings.api_max_req_per_min as usize,
            lobby_scan_active: false,
            lobby_scan_done: 0,
            lobby_scan_total: 0,
            watchlist_card_intel: self.cached_watchlist_intel.clone(),
            perf: PerfTelemetrySnapshot::default(),
        }
    }
}

#[derive(Clone)]
struct SnapshotPublisher {
    api: Arc<VrcApiClient>,
    lobby_scan_active: Arc<AtomicBool>,
    lobby_scan_done: Arc<AtomicUsize>,
    lobby_scan_total: Arc<AtomicUsize>,
    telemetry: Arc<crate::telemetry::TelemetryMonitor>,
    latest_snapshot: Arc<Mutex<Arc<Snapshot>>>,
}

impl SnapshotPublisher {
    fn publish(&self, c: &mut EngineCore) -> Arc<Snapshot> {
        let mut snap = c.snapshot();
        snap.api_offline_mode = self.api.is_offline_mode();
        snap.api_cooldown_secs = self.api.cooldown_remaining_secs();
        snap.api_req_per_min = self.api.requests_in_last_minute();
        snap.api_max_req_per_min = self.api.max_requests_per_minute();
        snap.lobby_scan_active = self.lobby_scan_active.load(Ordering::Relaxed);
        snap.lobby_scan_done = self.lobby_scan_done.load(Ordering::Relaxed);
        snap.lobby_scan_total = self.lobby_scan_total.load(Ordering::Relaxed);
        snap.perf = self.telemetry.snapshot();
        let arc = Arc::new(snap);
        *self.latest_snapshot.lock().unwrap() = Arc::clone(&arc);
        arc
    }
}

#[derive(Clone)]
pub struct SentinelEngine {
    core: Arc<Mutex<EngineCore>>,
    api: Arc<VrcApiClient>,
    bg_tx: Sender<BgCmd>,
    lobby_scan_tx: Sender<bool>,
    lobby_scan_active: Arc<AtomicBool>,
    lobby_scan_rescan: Arc<AtomicBool>,
    lobby_scan_done: Arc<AtomicUsize>,
    lobby_scan_total: Arc<AtomicUsize>,
    lobby_scan_failed_uids: Arc<Mutex<HashSet<String>>>,
    web_server: Arc<Mutex<Option<crate::web_server::RemoteWebServerHandle>>>,
    telemetry: Arc<crate::telemetry::TelemetryMonitor>,
    latest_snapshot: Arc<Mutex<Arc<Snapshot>>>,
}

impl SentinelEngine {
    pub fn open_default(db_path: PathBuf) -> Result<Self, String> {
        Self::open_with_options(db_path, None, true)
    }

    #[cfg(test)]
    pub fn open_isolated(db_path: PathBuf, log_dir: PathBuf) -> Result<Self, String> {
        Self::open_with_options(db_path, Some(log_dir), false)
    }

    fn open_with_options(
        db_path: PathBuf,
        override_log_dir: Option<PathBuf>,
        auto_import_legacy: bool,
    ) -> Result<Self, String> {
        let app_data_dir = db_path
            .parent()
            .filter(|p| !p.as_os_str().is_empty())
            .map(|p| p.to_path_buf())
            .unwrap_or_else(|| PathBuf::from("."));
        let mut db = Database::open(&db_path).map_err(|e| format!("Failed to open SQLite: {}", e))?;
        let mut settings = db.get_settings();
        if let Some(dir) = &override_log_dir {
            settings.vrc_log_dir = dir.display().to_string();
        }

        if auto_import_legacy && db.get_meta_flag("reset_accidental_streamer_mode_v1").is_none() {
            if settings.streamer_mode_enabled {
                settings.streamer_mode_enabled = false;
                let _ = db.save_settings(&settings);
            }
            let _ = db.set_meta_flag("reset_accidental_streamer_mode_v1", "\"done\"");
        }

        // One-time safety reset so previously persisted mic->chatbox settings do not unexpectedly
        // capture or transcribe the user's microphone into VRChat chat when they only want game audio hearing.
        if db.get_meta_flag("disable_mic_capture_v2").is_none() {
            if settings.chatbox.allow_mic_capture
                || settings.chatbox.stt_mic_enabled
                || settings.chatbox.stt_auto_send_mic_osc
            {
                settings.chatbox.allow_mic_capture = false;
                settings.chatbox.stt_mic_enabled = false;
                settings.chatbox.stt_auto_send_mic_osc = false;
                let _ = db.save_settings(&settings);
            }
            let _ = db.set_meta_flag("disable_mic_capture_v2", "\"done\"");
        }

        // Legacy v1 safe migration + v2 fast concurrent lobby scanning upgrade
        if auto_import_legacy && !settings.settings_fast_api_v2 {
            settings.auto_scan_instance_intel = true;
            if settings.api_rate_limit_ms >= 1000 || settings.api_rate_limit_ms == 0 {
                settings.api_rate_limit_ms = 420;
            }
            if settings.api_max_req_per_min <= 32 {
                settings.api_max_req_per_min = 55;
            }
            settings.settings_safe_api_migrated = true;
            settings.settings_fast_api_v2 = true;
            let _ = db.save_settings(&settings);
        }

        // One-time Celeste-speed upgrade & startup scale repair
        if auto_import_legacy && !settings.settings_celeste_speed_v1 {
            settings.api_rate_limit_ms = 100;
            settings.api_max_req_per_min = 600;
            settings.ui_scale = 1.0;
            settings.scan_pronouns_and_status = true;
            settings.settings_celeste_speed_v1 = true;
            let _ = db.save_settings(&settings);
        }

        let mut startup_msg = None;
        if auto_import_legacy && db.get_meta_flag("auto_imported_electron_v1").is_none() {
            if let Ok(appdata) = std::env::var("APPDATA") {
                let legacy = PathBuf::from(&appdata).join("vrc-sentinel").join("sentinel.sqlite3");
                if legacy.exists() {
                    if let Ok(sum) = db.import_from_electron_sentinel_readonly(&legacy) {
                        startup_msg = Some(format!(
                            "Imported {} notes, {} encounters, {} watchlists read-only from legacy Electron DB.",
                            sum.notes_imported, sum.encounters_imported, sum.watchlist_imported
                        ));
                    }
                }
            }
            let _ = db.set_meta_flag("auto_imported_electron_v1", "\"done\"");
        }

        let stored_cookies = db.get_secret("vrc_auth_cookies");
        let api = Arc::new(VrcApiClient::new(stored_cookies.as_deref()));
        api.set_offline_mode(settings.api_offline_mode);
        api.set_rate_limits(
            settings.api_rate_limit_ms,
            settings.api_max_req_per_min as usize,
        );

        let (pipeline_tx, pipeline_rx) = mpsc::channel();
        let (bg_tx, bg_rx) = mpsc::channel::<BgCmd>();
        let (lobby_scan_tx, lobby_scan_rx) = mpsc::channel::<bool>();
        let lobby_scan_active = Arc::new(AtomicBool::new(false));
        let lobby_scan_rescan = Arc::new(AtomicBool::new(false));
        let lobby_scan_done = Arc::new(AtomicUsize::new(0));
        let lobby_scan_total = Arc::new(AtomicUsize::new(0));
        let lobby_scan_failed_uids = Arc::new(Mutex::new(HashSet::new()));

        let mut osc_listener = None;
        let mut osc_rx = None;
        if auto_import_legacy && settings.osc_chatbox_listener_enabled {
            let (tx, rx) = mpsc::channel();
            if let Ok(lst) = OscChatboxListener::start(settings.osc_chatbox_listener_port, tx) {
                osc_listener = Some(lst);
                osc_rx = Some(rx);
            }
        }

        let initial_analytics = AnalyticsBundle::default();
        let initial_vrc_config = VrcConfigSettings::default();
        let mut speech_hub = SpeechEngineHub::new();
        let whisper_dl = WhisperDownloadManager::new();
        let whisper_models_cache = speech::list_whisper_model_statuses();
        let whisper_runtime_cache = speech::is_whisper_runtime_installed();
        let mut ocr_hub = OcrHub::new();
        if auto_import_legacy {
            let scfg = speech_cfg_from_settings(&settings);
            if settings.chatbox.allow_mic_capture
                && settings.chatbox.stt_mic_enabled
                && settings.chatbox.stt_auto_send_mic_osc
            {
                speech_hub.start_mic(&scfg);
            }
            if settings.chatbox.stt_speaker_enabled {
                speech_hub.start_speaker(&scfg);
            }
            if settings.chatbox.ocr_enabled {
                ocr_hub.start();
            }
        }
        let log_dir = PathBuf::from(&settings.vrc_log_dir);
        let tts_voices = Vec::new();

        let core = Arc::new(Mutex::new(EngineCore {
            app_data_dir,
            db,
            watcher: LogWatcher::new(log_dir),
            settings,
            process: ProcessStatus::default(),
            hung_since: None,
            hang_recovery_triggered: false,
            last_priority_below_normal: false,
            instance: InstanceState::default(),
            current_instance_history_id: None,
            last_joinable_location: None,
            last_joinable_world_name: None,
            last_disconnected_instance: None,
            saw_clean_quit: false,
            auto_close_dead_catchup: auto_import_legacy,
            players: HashMap::new(),
            recent_left: VecDeque::new(),
            recent_telemetry: VecDeque::new(),
            join_banners: Vec::new(),
            dispatcher: AlertDispatcher::new(),
            pending_reconnect: None,
            reconnect_history: Vec::new(),
            last_reconnect_trigger_ms: 0,
            last_join_alert_ms: HashMap::new(),
            recent_leave_times: HashMap::new(),
            profile_fetched_uids: HashSet::new(),
            lobby_scan_in_flight: HashSet::new(),
            lobby_scan_tx: lobby_scan_tx.clone(),
            lobby_scan_failed_uids: lobby_scan_failed_uids.clone(),
            recent_arrival_burst: VecDeque::new(),
            active_raid_wave_keys: HashSet::new(),
            pre_wave_arrivals: VecDeque::new(),
            pre_wave_anchor_keys: HashSet::new(),
            last_portal_spawn_ms: None,
            portal_anchor_keys: HashSet::new(),
            prior_raid_exposures: HashMap::new(),
            last_configuring_actor: None,
            bot_probe_attempted_keys: HashSet::new(),
            bot_raid_wave_alerted_at_ms: 0,
            recent_unpacked_avatars: HashMap::new(),
            auth: AuthSessionState::default(),
            friends: Vec::new(),
            notifications: Vec::new(),
            vrc_favorites: Vec::new(),
            player_moderations: Vec::new(),
            my_groups: Vec::new(),
            selected_group_instances: Vec::new(),
            selected_group_audits: Vec::new(),
            selected_group_bans: Vec::new(),
            selected_group_scan_rows: Vec::new(),
            selected_group_requests: Vec::new(),
            sleeper_bot_clusters: Vec::new(),
            suggested_bans: Vec::new(),
            outstanding_moderations: Vec::new(),
            seen_audit_ids: HashSet::new(),
            group_scan_status: None,
            user_search_results: Vec::new(),
            world_search_results: Vec::new(),
            group_search_results: Vec::new(),
            avtrdb_results: Vec::new(),
            user_icons: Vec::new(),
            screenshots: Vec::new(),
            analytics_cache: initial_analytics,
            last_analytics_refresh_ms: 0,
            osc_listener,
            osc_rx,
            last_manual_osc_sent_ms: 0,
            osc_ticker_last_sent_ms: 0,
            osc_ticker_phase: 0,
            osc_ticker_was_showing: false,
            pipeline_rx,
            pipeline_tx,
            tts_voices,
            status_message: startup_msg,
            speech_hub,
            speech_mic_level: 0,
            speech_speaker_level: 0,
            speech_mic_hypothesis: String::new(),
            speech_speaker_hypothesis: String::new(),
            speech_status: "Idle".to_string(),
            whisper_dl,
            whisper_models_cache,
            whisper_runtime_cache,
            audio_input_devices: Vec::new(),
            audio_output_devices: Vec::new(),
            ocr_hub,
            ocr_status: "Idle (WinRT OCR Ready)".to_string(),
            ocr_last_scan_ms: 0,
            ocr_recent_dedup: HashMap::new(),
            local_vrcset_moderations: HashMap::new(),
            last_vrcset_refresh_ms: 0,
            invite_messages: Vec::new(),
            avatar_moderations: Vec::new(),
            calendar_events: Vec::new(),
            blocked_groups: Vec::new(),
            group_invites: Vec::new(),
            moderation_reports: Vec::new(),
            user_prints: Vec::new(),
            own_avatars: Vec::new(),
            vrc_config: initial_vrc_config,
            last_vrc_config_refresh_ms: 0,
            now_playing_text: None,
            device_login: None,
            device_login_status: None,
            device_login_cancel: None,
            server_status: None,
            current_world_detail: None,
            inspected_world: None,
            auto_status_current_mode: String::new(),
            db_cache_dirty: true,
            last_db_cache_ms: 0,
            groups_digest_ms: 0,
            cached_instance_groups: Vec::new(),
            cached_world_notes: Vec::new(),
            cached_world_notes_id: None,
            cached_alerts: Vec::new(),
            cached_watchlist: Vec::new(),
            cached_subs: Vec::new(),
            cached_tags: Vec::new(),
            cached_crash_snapshots: Vec::new(),
            cached_social_feed: Vec::new(),
            cached_friend_log: Vec::new(),
            cached_profile_changes: Vec::new(),
            cached_chat_messages: Vec::new(),
            cached_incidents: Vec::new(),
            cached_automod_rules: Vec::new(),
            cached_shield_overrides: Vec::new(),
            cached_resource_loads: Vec::new(),
            cached_ai_reports: Vec::new(),
            cached_presence: Vec::new(),
            cached_instance_actions: Vec::new(),
            cached_all_mod_actions: Vec::new(),
            cached_mod_highlights: HashMap::new(),
            cached_field_mod_reports: Vec::new(),
            cached_speaker_incidents: Vec::new(),
            cached_speaker_suspects: Vec::new(),
            watchlist_ai_investigation: None,
            last_sfx_hotkey_event: None,
            isolated_test_mode: !auto_import_legacy,
            keyword_mod_hits: VecDeque::new(),
            keyword_strikes: HashMap::new(),
            visible_nametags_recent: HashMap::new(),
            recent_ocr_keyword_overlap: VecDeque::new(),
            ai_busy_status: None,
            ai_in_flight_keys: HashSet::new(),
            cached_stats: (0, 0, 0, 0, 0, 0),
            cached_watchlist_intel: HashMap::new(),
        }));

        {
            let mut c = core.lock().unwrap();
            c.restore_last_disconnected_instance();
            // Seed cross-raid scout exposure memory from recent crash snapshots
            for cs in c.db.list_crash_snapshots(30) {
                for joiner in cs.recent_joiners {
                    *c.prior_raid_exposures.entry(norm_key(&joiner)).or_insert(0) += 1;
                }
            }
        }

        let telemetry = if auto_import_legacy {
            Arc::new(crate::telemetry::TelemetryMonitor::start())
        } else {
            Arc::new(crate::telemetry::TelemetryMonitor::disabled())
        };

        let init_snap = {
            let mut c = core.lock().unwrap();
            c.db_cache_dirty = true;
            let mut s = c.snapshot();
            s.api_offline_mode = api.is_offline_mode();
            s.api_cooldown_secs = api.cooldown_remaining_secs();
            s.api_req_per_min = api.requests_in_last_minute();
            s.api_max_req_per_min = api.max_requests_per_minute();
            s.perf = telemetry.snapshot();
            s
        };
        let latest_snapshot = Arc::new(Mutex::new(Arc::new(init_snap)));

        let publisher = SnapshotPublisher {
            api: api.clone(),
            lobby_scan_active: lobby_scan_active.clone(),
            lobby_scan_done: lobby_scan_done.clone(),
            lobby_scan_total: lobby_scan_total.clone(),
            telemetry: telemetry.clone(),
            latest_snapshot: latest_snapshot.clone(),
        };

        let engine = Self {
            core: core.clone(),
            api: api.clone(),
            bg_tx: bg_tx.clone(),
            lobby_scan_tx: lobby_scan_tx.clone(),
            lobby_scan_active: lobby_scan_active.clone(),
            lobby_scan_rescan: lobby_scan_rescan.clone(),
            lobby_scan_done: lobby_scan_done.clone(),
            lobby_scan_total: lobby_scan_total.clone(),
            lobby_scan_failed_uids: lobby_scan_failed_uids.clone(),
            web_server: Arc::new(Mutex::new(None)),
            telemetry,
            latest_snapshot,
        };

        if auto_import_legacy {
            engine.sync_remote_web_server();
            let offline_start = core.lock().unwrap().settings.api_offline_mode;
            Self::spawn_api_worker(core.clone(), api.clone(), bg_tx.clone(), bg_rx, publisher.clone());
            Self::spawn_lobby_scanner(
                core,
                api,
                bg_tx.clone(),
                lobby_scan_rx,
                lobby_scan_active,
                lobby_scan_rescan,
                lobby_scan_done,
                lobby_scan_total,
                lobby_scan_failed_uids,
                publisher,
            );
            let _ = bg_tx.send(BgCmd::RefreshStartupEnv);
            if !offline_start {
                let _ = bg_tx.send(BgCmd::RestoreSession);
            }
            let _ = bg_tx.send(BgCmd::RefreshScreenshots);
            let _ = bg_tx.send(BgCmd::RefreshAudioDevices);
            let _ = bg_tx.send(BgCmd::RefreshServerStatus);
        } else {
            // Drain unused channels cleanly without spawning network threads in isolated unit tests
            std::mem::forget(bg_rx);
            std::mem::forget(lobby_scan_rx);
            engine.tick_poll(false);
        }

        Ok(engine)
    }

    #[allow(clippy::too_many_arguments)]
    fn spawn_lobby_scanner(
        core: Arc<Mutex<EngineCore>>,
        api: Arc<VrcApiClient>,
        bg_tx: Sender<BgCmd>,
        lobby_scan_rx: Receiver<bool>,
        lobby_scan_active: Arc<AtomicBool>,
        lobby_scan_rescan: Arc<AtomicBool>,
        lobby_scan_done: Arc<AtomicUsize>,
        lobby_scan_total: Arc<AtomicUsize>,
        lobby_scan_failed_uids: Arc<Mutex<HashSet<String>>>,
        publisher: SnapshotPublisher,
    ) {
        std::thread::Builder::new()
            .name("vrc-lobby-scanner".to_string())
            .spawn(move || {
                while let Ok(initial_force) = lobby_scan_rx.recv() {
                    let mut force = initial_force;
                    while lobby_scan_rx.try_iter().any(|f| f) {
                        force = true;
                    }
                    if api.is_offline_mode() || !api.is_authenticated() || api.cooldown_remaining_secs() > 0 {
                        continue;
                    }
                    lobby_scan_active.store(true, Ordering::SeqCst);
                    loop {
                        lobby_scan_rescan.store(false, Ordering::SeqCst);
                        let targets = {
                            let c = core.lock().unwrap();
                            let failed = lobby_scan_failed_uids.lock().unwrap();
                            collect_lobby_scan_targets(&c.players, &failed, force)
                        };
                        if targets.is_empty() || api.is_offline_mode() || api.cooldown_remaining_secs() > 0 {
                            break;
                        }
                        let total = targets.len();
                        lobby_scan_total.store(total, Ordering::Relaxed);
                        lobby_scan_done.store(0, Ordering::Relaxed);

                        let (stream_tx, stream_rx) =
                            mpsc::channel::<(String, Option<String>, String, Option<PlayerDetailProfile>)>();

                        std::thread::scope(|s| {
                            let api_ref = &api;
                            let h = s.spawn(move || {
                                let tx_owned = stream_tx;
                                api_ref.fetch_lobby_profiles_batch(targets, 5, force, &tx_owned);
                            });
                            let mut done = 0usize;
                            while let Ok((pkey, resolved_uid, dn, prof_opt)) = stream_rx.recv() {
                                done += 1;
                                lobby_scan_done.store(done, Ordering::Relaxed);
                                let mut c = core.lock().unwrap();
                                if let Some(prof) = prof_opt {
                                    if let Some(ref ru) = resolved_uid {
                                        lobby_scan_failed_uids.lock().unwrap().remove(&ru.to_ascii_lowercase());
                                    }
                                    lobby_scan_failed_uids.lock().unwrap().remove(&pkey.to_ascii_lowercase());
                                    c.apply_enriched_profile(prof, &bg_tx);
                                    c.status_message = Some(format!(
                                        "Scanning lobby profiles ({}/{})...",
                                        done, total
                                    ));
                                    if done % 2 == 0 || done == total {
                                        let _ = publisher.publish(&mut c);
                                    }
                                } else if !api.is_offline_mode() && api.cooldown_remaining_secs() == 0 {
                                    // Only skip unresolved display names for the instance; transient resolved-UID
                                    // failures recover cleanly on next pass (404s are cached inside VrcApiClient).
                                    if resolved_uid.is_none() {
                                        lobby_scan_failed_uids.lock().unwrap().insert(pkey.to_ascii_lowercase());
                                    }
                                    let _ = dn;
                                }
                            }
                            let _ = h.join();
                        });

                        let mut c = core.lock().unwrap();
                        c.db_cache_dirty = true;
                        let rem = api.cooldown_remaining_secs();
                        if rem > 0 {
                            c.status_message = Some(format!(
                                "Scanned {}/{} lobby profiles — paused {}s for VRChat 429 rate-limit recovery.",
                                lobby_scan_done.load(Ordering::Relaxed),
                                total,
                                rem
                            ));
                            let _ = publisher.publish(&mut c);
                            break;
                        } else {
                            c.status_message = Some(format!(
                                "Completed full lobby profile scan ({}/{} updated).",
                                lobby_scan_done.load(Ordering::Relaxed),
                                total
                            ));
                            let _ = publisher.publish(&mut c);
                        }
                        force = false;
                        if !lobby_scan_rescan.load(Ordering::SeqCst) {
                            break;
                        }
                    }
                    lobby_scan_active.store(false, Ordering::SeqCst);
                    if let Ok(mut c) = core.lock() {
                        let _ = publisher.publish(&mut c);
                    }
                }
            })
            .ok();
    }

    fn spawn_api_worker(
        core: Arc<Mutex<EngineCore>>,
        api: Arc<VrcApiClient>,
        bg_tx: Sender<BgCmd>,
        bg_rx: Receiver<BgCmd>,
        publisher: SnapshotPublisher,
    ) {
        std::thread::Builder::new()
            .name("vrc-api-worker".to_string())
            .spawn(move || {
                while let Ok(cmd) = bg_rx.recv() {
                    match cmd {
                        BgCmd::RestoreSession => {
                            if api.is_offline_mode() {
                                continue;
                            }
                            let state = api.restore_session();
                            {
                                let mut c = core.lock().unwrap();
                                c.auth = state.clone();
                                if state.status == AuthStatus::Authenticated {
                                    let tx = c.pipeline_tx.clone();
                                    api.start_pipeline(tx);
                                    c.status_message = Some(format!(
                                        "Signed in to VRChat as {} (Safe Throttled API Mode)",
                                        state.display_name.as_deref().unwrap_or("User")
                                    ));
                                }
                            }
                            if state.status == AuthStatus::Authenticated {
                                // Lightweight sync only (2 calls) — never flood VRChat on startup!
                                let _ = bg_tx.send(BgCmd::SyncSocialLite);
                                let c = core.lock().unwrap();
                                if c.settings.auto_scan_instance_intel && !c.players.is_empty() {
                                    let _ = c.lobby_scan_tx.send(false);
                                }
                            }
                        }
                        BgCmd::Login(u, p) => {
                            {
                                let mut c = core.lock().unwrap();
                                c.status_message = Some("Signing in to VRChat API...".to_string());
                            }
                            let state = api.login(&u, &p);
                            let enc = api.export_encrypted_cookies();
                            {
                                let mut c = core.lock().unwrap();
                                if let Some(blob) = enc {
                                    c.db.set_secret("vrc_auth_cookies", Some(&blob));
                                }
                                c.auth = state.clone();
                                match state.status {
                                    AuthStatus::Authenticated => {
                                        let tx = c.pipeline_tx.clone();
                                        api.start_pipeline(tx);
                                        c.status_message = Some(format!(
                                            "Signed in to VRChat as {}",
                                            state.display_name.as_deref().unwrap_or("User")
                                        ));
                                    }
                                    AuthStatus::Requires2FA => {
                                        c.status_message = Some(format!(
                                            "2FA required ({}) — enter your verification code",
                                            state.two_factor_methods.join(" / ")
                                        ));
                                    }
                                    AuthStatus::Error => {
                                        c.status_message = state.error.clone();
                                    }
                                    _ => {}
                                }
                            }
                            if state.status == AuthStatus::Authenticated && !api.is_offline_mode() {
                                // Lightweight sync only — no automatic 25-group flood on startup!
                                let _ = bg_tx.send(BgCmd::SyncSocialLite);
                                let c = core.lock().unwrap();
                                if c.settings.auto_scan_instance_intel && !c.players.is_empty() {
                                    let _ = c.lobby_scan_tx.send(false);
                                }
                                if let Some(wid) = c.instance.world_id.clone() {
                                    let _ = bg_tx.send(BgCmd::FetchWorldDetail {
                                        world_id: wid,
                                        for_current_instance: true,
                                    });
                                }
                            }
                        }
                        BgCmd::Verify2FA(method, code) => {
                            {
                                let mut c = core.lock().unwrap();
                                c.status_message = Some(format!("Verifying {} code...", method));
                            }
                            let state = api.verify_2fa(&method, &code);
                            let enc = api.export_encrypted_cookies();
                            {
                                let mut c = core.lock().unwrap();
                                if let Some(blob) = enc {
                                    c.db.set_secret("vrc_auth_cookies", Some(&blob));
                                }
                                c.auth = state.clone();
                                if state.status == AuthStatus::Authenticated {
                                    if !api.is_offline_mode() {
                                        let tx = c.pipeline_tx.clone();
                                        api.start_pipeline(tx);
                                    }
                                    c.status_message = Some(format!(
                                        "2FA verified! Signed in as {}",
                                        state.display_name.as_deref().unwrap_or("User")
                                    ));
                                } else if let Some(err) = &state.error {
                                    c.status_message = Some(err.clone());
                                }
                            }
                            if state.status == AuthStatus::Authenticated && !api.is_offline_mode() {
                                let _ = bg_tx.send(BgCmd::SyncSocialLite);
                                let c = core.lock().unwrap();
                                if c.settings.auto_scan_instance_intel && !c.players.is_empty() {
                                    let _ = c.lobby_scan_tx.send(false);
                                }
                                if let Some(wid) = c.instance.world_id.clone() {
                                    let _ = bg_tx.send(BgCmd::FetchWorldDetail {
                                        world_id: wid,
                                        for_current_instance: true,
                                    });
                                }
                            }
                        }
                        BgCmd::Logout => {
                            api.logout();
                            let mut c = core.lock().unwrap();
                            c.db.set_secret("vrc_auth_cookies", None);
                            c.auth = AuthSessionState::default();
                            c.friends.clear();
                            c.my_groups.clear();
                            c.notifications.clear();
                            c.player_moderations.clear();
                            c.invite_messages.clear();
                            c.avatar_moderations.clear();
                            c.calendar_events.clear();
                            c.blocked_groups.clear();
                            c.group_invites.clear();
                            c.moderation_reports.clear();
                            c.user_prints.clear();
                            c.own_avatars.clear();
                            c.refresh_all_live_notes();
                            c.status_message = Some("Signed out of VRChat".to_string());
                        }
                        BgCmd::ResolveWorldName(wid) => {
                            if let Ok(detail) = api.get_world_detail(&wid) {
                                let mut c = core.lock().unwrap();
                                if c.instance.world_id.as_deref() == Some(&wid) {
                                    c.instance.world_name = Some(detail.name.clone());
                                    c.last_joinable_world_name = Some(detail.name.clone());
                                    if let Some(hid) = c.current_instance_history_id.clone() {
                                        let _ = c.db.update_instance_history(&hid, Some(&detail.name), None, None);
                                    }
                                    c.db.record_world_visit(&wid, &detail.name, 0, EngineCore::now_ms(), false);
                                    c.current_world_detail = Some(detail);
                                }
                            } else if let Some(name) = api.get_world_name(&wid) {
                                let mut c = core.lock().unwrap();
                                if c.instance.world_id.as_deref() == Some(&wid) {
                                    c.instance.world_name = Some(name.clone());
                                    c.last_joinable_world_name = Some(name.clone());
                                    if let Some(hid) = c.current_instance_history_id.clone() {
                                        let _ = c.db.update_instance_history(&hid, Some(&name), None, None);
                                    }
                                    c.db.record_world_visit(&wid, &name, 0, EngineCore::now_ms(), false);
                                }
                            }
                        }
                        BgCmd::EnrichPlayer {
                            user_id,
                            display_name,
                            force,
                        } => {
                            let prof_opt = if force {
                                api.get_user_full_profile(&user_id, true)
                            } else {
                                api.fetch_user_bot_probe(&user_id)
                            };
                            if let Some(prof) = prof_opt {
                                let mut c = core.lock().unwrap();
                                c.apply_enriched_profile(prof, &bg_tx);
                            } else {
                                let mut c = core.lock().unwrap();
                                c.lobby_scan_in_flight.remove(&user_id);
                                c.status_message = Some(format!("Profile fetch skipped/rate-limited for {}", display_name));
                            }
                        }
                        BgCmd::ScanLobbyProfiles => {
                            let c = core.lock().unwrap();
                            let _ = c.lobby_scan_tx.send(false);
                        }
                        BgCmd::PollWatchlistOnline => {
                            if !api.is_authenticated()
                                || api.is_offline_mode()
                                || api.cooldown_remaining_secs() > 0
                            {
                                continue;
                            }
                            let friends = api.get_online_friends();
                            let wl_users: Vec<WatchlistEntry> = {
                                let c = core.lock().unwrap();
                                c.db
                                    .list_watchlist()
                                    .into_iter()
                                    .filter(|w| {
                                        w.entity_type == "user"
                                            && w.target_value.starts_with("usr_")
                                            && w.severity != Severity::Trusted
                                    })
                                    .take(5)
                                    .collect()
                            };
                            for w in wl_users {
                                if api.is_offline_mode() || api.cooldown_remaining_secs() > 0 {
                                    break;
                                }
                                if let Some(fr) = friends.iter().find(|f| f.id == w.target_value) {
                                    let mut c = core.lock().unwrap();
                                    c.process_watchlist_status_change(
                                        &fr.id,
                                        &fr.display_name,
                                        &fr.state,
                                        fr.location.as_deref(),
                                        fr.world_name.as_deref(),
                                    );
                                } else if let Some((state, loc, wname)) =
                                    api.fetch_user_quick_status(&w.target_value)
                                {
                                    let mut c = core.lock().unwrap();
                                    c.process_watchlist_status_change(
                                        &w.target_value,
                                        &w.display_name,
                                        &state,
                                        loc.as_deref(),
                                        wname.as_deref(),
                                    );
                                }
                            }
                        }
                        BgCmd::SyncSocialLite => {
                            if !api.is_authenticated()
                                || api.is_offline_mode()
                                || api.cooldown_remaining_secs() > 0
                            {
                                continue;
                            }
                            // Gentle cached sync: online friends + cached my_groups (15m TTL) so startup doesn't burn 25 API calls!
                            let online_fr = api.get_online_friends();
                            let groups = if api.cooldown_remaining_secs() == 0 {
                                api.get_my_groups_cached(false)
                            } else {
                                Vec::new()
                            };
                            let mut c = core.lock().unwrap();
                            if !online_fr.is_empty() {
                                let mut by_id: HashMap<String, VrcFriend> = c
                                    .friends
                                    .iter()
                                    .cloned()
                                    .map(|f| (f.id.clone(), f))
                                    .collect();
                                for f in &online_fr {
                                    by_id.insert(f.id.clone(), f.clone());
                                }
                                c.friends = by_id.into_values().collect();
                            }
                            if !groups.is_empty() {
                                c.my_groups = groups;
                            }
                            c.auth = api.get_auth_state();
                            if let Some(uid) =
                                c.instance.local_user_id.as_deref().or(c.auth.user_id.as_deref())
                            {
                                c.local_vrcset_moderations =
                                    vrc_system::read_local_vrcset_moderations(uid);
                            }
                            c.refresh_all_live_notes();
                        }
                        BgCmd::SyncSocialNow => {
                            if !api.is_authenticated() {
                                continue;
                            }
                            let all_fr = api.get_all_friends();
                            let notifs = api.get_notifications();
                            let favs = api.get_favorites();
                            let mods = api.get_player_moderations();
                            let av_mods = api.get_avatar_moderations();
                            let groups = api.get_my_groups();
                            let icons = api.list_user_icons();
                            let g_inv = api.get_group_invites();
                            let g_blk = api.get_blocked_groups();
                            let mut c = core.lock().unwrap();
                            let snap_rows: Vec<(String, String, String)> = all_fr
                                .iter()
                                .map(|f| (f.id.clone(), f.display_name.clone(), f.trust_rank.clone()))
                                .collect();
                            c.db.sync_friend_snapshot(&snap_rows);
                            c.friends = all_fr;
                            c.notifications = notifs;
                            c.vrc_favorites = favs;
                            c.player_moderations = mods;
                            c.avatar_moderations = av_mods;
                            c.my_groups = groups;
                            c.group_invites = g_inv;
                            c.blocked_groups = g_blk;
                            c.user_icons = icons;
                            c.auth = api.get_auth_state();
                            if let Some(uid) = c.instance.local_user_id.as_deref().or(c.auth.user_id.as_deref()) {
                                c.local_vrcset_moderations = vrc_system::read_local_vrcset_moderations(uid);
                            }
                            c.refresh_all_live_notes();
                            c.db_cache_dirty = true;
                        }
                        BgCmd::SyncGroupIntel(gid) => {
                            if !api.is_authenticated() {
                                continue;
                            }
                            let groups = api.get_my_groups();
                            let active_gid = if gid.is_empty() {
                                groups.first().map(|g| g.id.clone()).unwrap_or_default()
                            } else {
                                gid
                            };
                            if active_gid.is_empty() {
                                let mut c = core.lock().unwrap();
                                c.my_groups = groups;
                                continue;
                            }
                            let insts = api.get_group_instances(&active_gid);
                            let audits = api.get_group_audit_logs(&active_gid);
                            let bans = api.get_group_bans(&active_gid);
                            let banned_ids: HashSet<String> = bans.iter().map(|b| b.user_id.clone()).collect();
                            let mut suggested = compute_suggested_bans(&audits, 2, 14);
                            suggested.retain(|s| !s.user_id.as_deref().map(|u| banned_ids.contains(u)).unwrap_or(false));
                            let all_notes = core.lock().unwrap().db.list_notes("", None, 500);
                            let outstanding = compute_outstanding_moderations(&audits, &all_notes, 14);
                            let mut c = core.lock().unwrap();
                            c.my_groups = groups;
                            c.settings.selected_group_id = active_gid;
                            c.selected_group_instances = insts;
                            // Check Discord audit forwarding for newly observed audits
                            let forward = c.settings.discord_forward_audit_logs
                                && c.settings.discord_webhook_enabled
                                && !c.settings.discord_webhook_url.is_empty();
                            let webhook_url = c.settings.discord_webhook_url.clone();
                            let first_load = c.seen_audit_ids.is_empty();
                            for a in &audits {
                                if resolve_mod_action_style(&a.event_type).is_some() {
                                    let target_uid = a.target_id.clone();
                                    let target_dn = a.target_display_name.clone();
                                    if target_uid.is_some() || target_dn.is_some() {
                                        let ts = chrono::DateTime::parse_from_rfc3339(&a.created_at)
                                            .map(|dt| dt.timestamp_millis())
                                            .unwrap_or_else(|_| EngineCore::now_ms());
                                        let _ = c.db.record_action_log(&InstanceActionLog {
                                            id: format!("audit-{}", a.id),
                                            instance_history_id: c.current_instance_history_id.clone(),
                                            timestamp: ts,
                                            category: "moderation".to_string(),
                                            action_type: a.event_type.clone(),
                                            world_name: c.instance.world_name.clone(),
                                            location: c.instance.location.clone(),
                                            actor_user_id: a.actor_id.clone(),
                                            actor_display_name: a.actor_display_name.clone(),
                                            target_user_id: target_uid,
                                            target_display_name: target_dn,
                                            detail: a
                                                .description
                                                .clone()
                                                .unwrap_or_else(|| format!("VRChat Group Audit: {}", a.event_type)),
                                            severity: Severity::High,
                                        });
                                    }
                                }
                                let is_new = c.seen_audit_ids.insert(a.id.clone());
                                if is_new && !first_load && forward {
                                    crate::alerts::send_discord_webhook(
                                        &webhook_url,
                                        &AlertRecord {
                                            id: a.id.clone(),
                                            timestamp: EngineCore::now_ms(),
                                            category: "moderation".to_string(),
                                            severity: Severity::Info,
                                            priority: 4,
                                            priority_score: 40,
                                            title: format!("Group Audit: {}", a.event_type),
                                            message: a.description.clone().unwrap_or_else(|| {
                                                format!(
                                                    "{} -> {}",
                                                    a.actor_display_name.as_deref().unwrap_or("mod"),
                                                    a.target_display_name.as_deref().unwrap_or("")
                                                )
                                            }),
                                            user_id: a.target_id.clone(),
                                            display_name: a.target_display_name.clone(),
                                            world_name: None,
                                            location: None,
                                            note_preview: None,
                                            tags: vec!["GroupAudit".to_string()],
                                            evidence: Vec::new(),
                                            acknowledged: true,
                                        },
                                    );
                                }
                            }
                            c.selected_group_audits = audits;
                            c.selected_group_bans = bans;
                            c.suggested_bans = suggested;
                            c.outstanding_moderations = outstanding;
                            c.db_cache_dirty = true;
                        }
                        BgCmd::ScanGroupMembers(gid, limit) => {
                            core.lock().unwrap().group_scan_status =
                                Some("Scanning group roster against local Watchlist & Notes...".to_string());
                            match api.scan_group_members(&gid, limit) {
                                Ok(mut rows) => {
                                    let mut c = core.lock().unwrap();
                                    let wl = c.db.list_watchlist();
                                    for r in &mut rows {
                                        r.flagged_watchlist = wl.iter().any(|w| {
                                            w.entity_type == "user"
                                                && (w.target_value.eq_ignore_ascii_case(&r.user_id)
                                                    || w.display_name.eq_ignore_ascii_case(&r.display_name))
                                        });
                                        r.note_count = c
                                            .db
                                            .notes_for_user(Some(&r.user_id), Some(&r.user_id), Some(&r.display_name))
                                            .len();
                                        r.tag_names = c
                                            .db
                                            .list_entity_tags(
                                                Some(NoteEntityType::User),
                                                Some(&r.user_id),
                                                Some(&r.display_name),
                                            )
                                            .into_iter()
                                            .map(|t| t.tag_name)
                                            .collect();
                                    }
                                    rows.sort_by(|a, b| {
                                        b.flagged_watchlist
                                            .cmp(&a.flagged_watchlist)
                                            .then_with(|| b.note_count.cmp(&a.note_count))
                                            .then_with(|| b.tag_names.len().cmp(&a.tag_names.len()))
                                    });
                                    let clusters = detection::cluster_sleeper_group_members(&rows);
                                    let flagged_cnt = rows.iter().filter(|r| r.flagged_watchlist || r.note_count > 0).count();
                                    c.group_scan_status = Some(format!(
                                        "Scanned {} group members ({} flagged/noted, {} sleeper wave cluster(s)).",
                                        rows.len(),
                                        flagged_cnt,
                                        clusters.len()
                                    ));
                                    c.selected_group_scan_rows = rows;
                                    c.sleeper_bot_clusters = clusters;
                                }
                                Err(e) => {
                                    core.lock().unwrap().group_scan_status = Some(format!("Scan failed: {}", e));
                                }
                            }
                        }
                        BgCmd::GroupKick(gid, uid, dn) => {
                            let res = api.kick_group_member(&gid, &uid);
                            let mut c = core.lock().unwrap();
                            if res.is_ok() {
                                let _ = c.db.record_action_log(&InstanceActionLog {
                                    id: Uuid::new_v4().to_string(),
                                    instance_history_id: c.current_instance_history_id.clone(),
                                    timestamp: EngineCore::now_ms(),
                                    category: "moderation".to_string(),
                                    action_type: "group_kick".to_string(),
                                    world_name: c.instance.world_name.clone(),
                                    location: c.instance.location.clone(),
                                    actor_user_id: c.instance.local_user_id.clone(),
                                    actor_display_name: c.instance.local_display_name.clone(),
                                    target_user_id: Some(uid.clone()),
                                    target_display_name: Some(dn.clone()),
                                    detail: format!("Kicked {} ({}) from group {}", dn, uid, gid),
                                    severity: Severity::High,
                                });
                                c.db_cache_dirty = true;
                            }
                            c.status_message = Some(match res {
                                Ok(_) => format!("Kicked {} from group", dn),
                                Err(e) => format!("Kick failed: {}", e),
                            });
                            let _ = bg_tx.send(BgCmd::SyncGroupIntel(gid));
                        }
                        BgCmd::GroupBan(gid, uid, dn) => {
                            let res = api.ban_group_member(&gid, &uid);
                            let mut c = core.lock().unwrap();
                            if res.is_ok() {
                                let _ = c.db.record_action_log(&InstanceActionLog {
                                    id: Uuid::new_v4().to_string(),
                                    instance_history_id: c.current_instance_history_id.clone(),
                                    timestamp: EngineCore::now_ms(),
                                    category: "moderation".to_string(),
                                    action_type: "group_ban".to_string(),
                                    world_name: c.instance.world_name.clone(),
                                    location: c.instance.location.clone(),
                                    actor_user_id: c.instance.local_user_id.clone(),
                                    actor_display_name: c.instance.local_display_name.clone(),
                                    target_user_id: Some(uid.clone()),
                                    target_display_name: Some(dn.clone()),
                                    detail: format!("Banned {} ({}) from group {}", dn, uid, gid),
                                    severity: Severity::Critical,
                                });
                                c.db_cache_dirty = true;
                            }
                            c.status_message = Some(match res {
                                Ok(_) => format!("Banned {} from group", dn),
                                Err(e) => format!("Ban failed: {}", e),
                            });
                            let _ = bg_tx.send(BgCmd::SyncGroupIntel(gid));
                        }
                        BgCmd::GroupUnban(gid, uid, dn) => {
                            let res = api.unban_group_member(&gid, &uid);
                            let mut c = core.lock().unwrap();
                            if res.is_ok() {
                                let _ = c.db.record_action_log(&InstanceActionLog {
                                    id: Uuid::new_v4().to_string(),
                                    instance_history_id: c.current_instance_history_id.clone(),
                                    timestamp: EngineCore::now_ms(),
                                    category: "moderation".to_string(),
                                    action_type: "group_unban".to_string(),
                                    world_name: c.instance.world_name.clone(),
                                    location: c.instance.location.clone(),
                                    actor_user_id: c.instance.local_user_id.clone(),
                                    actor_display_name: c.instance.local_display_name.clone(),
                                    target_user_id: Some(uid.clone()),
                                    target_display_name: Some(dn.clone()),
                                    detail: format!("Unbanned {} ({}) from group {}", dn, uid, gid),
                                    severity: Severity::Info,
                                });
                                c.db_cache_dirty = true;
                            }
                            c.status_message = Some(match res {
                                Ok(_) => format!("Unbanned {} from group", dn),
                                Err(e) => format!("Unban failed: {}", e),
                            });
                            let _ = bg_tx.send(BgCmd::SyncGroupIntel(gid));
                        }
                        BgCmd::GroupAnnouncement(gid, title, text, notify) => {
                            let res = api.create_group_announcement(&gid, &title, &text, notify);
                            let mut c = core.lock().unwrap();
                            c.status_message = Some(match res {
                                Ok(_) => "Group announcement posted!".to_string(),
                                Err(e) => format!("Announcement failed: {}", e),
                            });
                        }
                        BgCmd::CloseInstance(wid, iid) => {
                            let res = api.close_instance(&wid, &iid);
                            let mut c = core.lock().unwrap();
                            c.status_message = Some(match res {
                                Ok(_) => format!("Closed instance {}:{}", wid, iid),
                                Err(e) => format!("Close instance failed: {}", e),
                            });
                        }
                        BgCmd::SetGroupJoinState(gid, join_state) => {
                            let res = api.set_group_join_state(&gid, &join_state);
                            let mut c = core.lock().unwrap();
                            if let Ok(ref st) = res {
                                if let Some(g) = c.my_groups.iter_mut().find(|g| g.id == gid) {
                                    g.join_state = Some(st.clone());
                                }
                            }
                            c.status_message = Some(match res {
                                Ok(st) => format!("Group join state updated to '{}'", st),
                                Err(e) => format!("Update group joinState failed: {}", e),
                            });
                        }
                        BgCmd::RefreshGroupJoinRequests(gid) => {
                            let res = api.get_group_join_requests(&gid);
                            let mut c = core.lock().unwrap();
                            match res {
                                Ok(reqs) => {
                                    let sus_cnt = reqs.iter().filter(|r| r.is_suspect_bot).count();
                                    c.group_scan_status = Some(format!(
                                        "Loaded {} pending join request(s) ({} bot suspect(s)).",
                                        reqs.len(),
                                        sus_cnt
                                    ));
                                    c.selected_group_requests = reqs;
                                }
                                Err(e) => {
                                    c.group_scan_status = Some(format!("Load join requests failed: {}", e));
                                }
                            }
                        }
                        BgCmd::RespondGroupJoinRequestsBatch { group_id, targets, accept } => {
                            let mut ok_cnt = 0usize;
                            let mut errs = 0usize;
                            for (uid, _dn) in &targets {
                                match api.respond_group_join_request(&group_id, uid, accept) {
                                    Ok(_) => ok_cnt += 1,
                                    Err(_) => errs += 1,
                                }
                            }
                            {
                                let mut c = core.lock().unwrap();
                                c.selected_group_requests.retain(|r| !targets.iter().any(|(u, _)| u == &r.user_id));
                                c.status_message = Some(format!(
                                    "{} {} group join request(s){}.",
                                    if accept { "Accepted" } else { "Denied" },
                                    ok_cnt,
                                    if errs > 0 { format!(" ({} failed)", errs) } else { String::new() }
                                ));
                            }
                            let _ = bg_tx.send(BgCmd::SyncGroupIntel(group_id));
                        }
                        BgCmd::BatchBanGroupMembers { group_id, targets } => {
                            let mut ok_cnt = 0usize;
                            let mut errs = 0usize;
                            for (uid, dn) in &targets {
                                match api.ban_group_member(&group_id, uid) {
                                    Ok(_) => {
                                        ok_cnt += 1;
                                        let c = core.lock().unwrap();
                                        let _ = c.db.record_action_log(&InstanceActionLog {
                                            id: Uuid::new_v4().to_string(),
                                            instance_history_id: c.current_instance_history_id.clone(),
                                            timestamp: EngineCore::now_ms(),
                                            category: "moderation".to_string(),
                                            action_type: "group_batch_ban".to_string(),
                                            world_name: c.instance.world_name.clone(),
                                            location: c.instance.location.clone(),
                                            actor_user_id: None,
                                            actor_display_name: None,
                                            target_user_id: Some(uid.clone()),
                                            target_display_name: Some(dn.clone()),
                                            detail: format!("Batch-banned {} ({}) from group {}", dn, uid, group_id),
                                            severity: Severity::Critical,
                                        });
                                    }
                                    Err(_) => errs += 1,
                                }
                            }
                            {
                                let mut c = core.lock().unwrap();
                                c.status_message = Some(format!(
                                    "Group batch ban complete: {} banned{}.",
                                    ok_cnt,
                                    if errs > 0 { format!(", {} failed", errs) } else { String::new() }
                                ));
                                c.db_cache_dirty = true;
                            }
                            let _ = bg_tx.send(BgCmd::SyncGroupIntel(group_id));
                        }
                        BgCmd::EmergencyCloseAndReopenSafeInstance {
                            group_id,
                            world_id,
                            old_instance_id,
                            group_access,
                            region,
                            age_gate,
                            lock_group,
                            announce,
                        } => {
                            let mut log_parts = Vec::new();
                            if lock_group {
                                match api.set_group_join_state(&group_id, "request") {
                                    Ok(_) => log_parts.push("Locked group joinState -> request".to_string()),
                                    Err(e) => log_parts.push(format!("Lock joinState failed: {}", e)),
                                }
                            }
                            if let Some(old_iid) = old_instance_id {
                                match api.close_instance_ex(&world_id, &old_iid, true) {
                                    Ok(_) => log_parts.push("Closed raided instance".to_string()),
                                    Err(e) => log_parts.push(format!("Close old instance note: {}", e)),
                                }
                            }
                            match api.create_group_instance(&world_id, &group_id, &group_access, &region, age_gate, true) {
                                Ok((wid, new_iid)) => {
                                    log_parts.push(format!("Opened safe instance {}:{}", wid, new_iid));
                                    let _ = api.self_invite(&wid, &new_iid);
                                    if announce {
                                        let _ = api.create_group_announcement(
                                            &group_id,
                                            "Relocated to Safe Instance",
                                            &format!(
                                                "Moved away from a bot raid into a protected {} instance{}. Check active Group Instances to join!",
                                                group_access,
                                                if age_gate { " (18+ Verified)" } else { "" }
                                            ),
                                            false,
                                        );
                                    }
                                }
                                Err(e) => log_parts.push(format!("Create replacement instance failed: {}", e)),
                            }
                            core.lock().unwrap().status_message = Some(log_parts.join(" | "));
                            let _ = bg_tx.send(BgCmd::SyncGroupIntel(group_id));
                        }
                        BgCmd::SearchUsers(q) => {
                            let hits = api.search_users(&q);
                            let mut c = core.lock().unwrap();
                            c.user_search_results = hits;
                        }
                        BgCmd::SearchWorlds(q) => {
                            let hits = api.search_worlds(&q);
                            let mut c = core.lock().unwrap();
                            c.world_search_results = hits;
                        }
                        BgCmd::SearchGroups(q) => {
                            let hits = api.search_groups(&q);
                            let mut c = core.lock().unwrap();
                            c.group_search_results = hits;
                        }
                        BgCmd::SearchAvtrDb(q) => {
                            let hits = api.search_avtrdb(&q);
                            let mut c = core.lock().unwrap();
                            c.avtrdb_results = hits;
                        }
                        BgCmd::RefreshNotifications => {
                            let n = api.get_notifications();
                            core.lock().unwrap().notifications = n;
                        }
                        BgCmd::AcceptFriendReq(nid) => {
                            let res = api.accept_friend_request(&nid);
                            let mut c = core.lock().unwrap();
                            c.status_message = Some(match res {
                                Ok(_) => "Accepted friend request".to_string(),
                                Err(e) => format!("Accept failed: {}", e),
                            });
                            let _ = bg_tx.send(BgCmd::RefreshNotifications);
                        }
                        BgCmd::HideNotification(nid) => {
                            let _ = api.hide_notification(&nid);
                            core.lock().unwrap().notifications.retain(|n| n.id != nid);
                        }
                        BgCmd::SendInvite(uid, loc) => {
                            let res = api.send_invite(&uid, &loc);
                            core.lock().unwrap().status_message = Some(match res {
                                Ok(_) => "Invite sent!".to_string(),
                                Err(e) => format!("Invite failed: {}", e),
                            });
                        }
                        BgCmd::RequestInvite(uid) => {
                            let res = api.send_request_invite(&uid);
                            core.lock().unwrap().status_message = Some(match res {
                                Ok(_) => "Requested invite!".to_string(),
                                Err(e) => format!("ReqInvite failed: {}", e),
                            });
                        }
                        BgCmd::SelfInvite(wid, iid) => {
                            let res = api.self_invite(&wid, &iid);
                            core.lock().unwrap().status_message = Some(match res {
                                Ok(_) => "Self-invite sent to your VRChat client!".to_string(),
                                Err(e) => format!("Self-invite failed: {}", e),
                            });
                        }
                        BgCmd::SendFriendReq(uid) => {
                            let res = api.send_friend_request(&uid);
                            core.lock().unwrap().status_message = Some(match res {
                                Ok(_) => "Friend request sent!".to_string(),
                                Err(e) => format!("Friend request failed: {}", e),
                            });
                        }
                        BgCmd::UnfriendUser(uid) => {
                            let res = api.unfriend_user(&uid);
                            let mut c = core.lock().unwrap();
                            if res.is_ok() {
                                c.friends.retain(|f| f.id != uid);
                                c.status_message = Some("Removed friend".to_string());
                            }
                        }
                        BgCmd::ModeratePlayer(uid, mtype) => {
                            let res = api.moderate_player(&uid, &mtype);
                            let mut c = core.lock().unwrap();
                            if res.is_ok() {
                                let target_dn = c
                                    .players
                                    .values()
                                    .chain(c.recent_left.iter())
                                    .find(|p| p.user_id.as_deref() == Some(uid.as_str()))
                                    .map(|p| p.display_name.clone())
                                    .or_else(|| c.friends.iter().find(|f| f.id == uid).map(|f| f.display_name.clone()))
                                    .or_else(|| c.player_moderations.iter().find(|m| m.target_user_id == uid).map(|m| m.target_display_name.clone()));
                                let _ = c.db.record_action_log(&InstanceActionLog {
                                    id: Uuid::new_v4().to_string(),
                                    instance_history_id: c.current_instance_history_id.clone(),
                                    timestamp: EngineCore::now_ms(),
                                    category: "moderation".to_string(),
                                    action_type: mtype.clone(),
                                    world_name: c.instance.world_name.clone(),
                                    location: c.instance.location.clone(),
                                    actor_user_id: c.instance.local_user_id.clone(),
                                    actor_display_name: c.instance.local_display_name.clone(),
                                    target_user_id: Some(uid.clone()),
                                    target_display_name: target_dn,
                                    detail: format!("Applied VRChat shield action '{}' on {}", mtype, uid),
                                    severity: if mtype == "block" { Severity::Critical } else { Severity::High },
                                });
                                c.db_cache_dirty = true;
                            }
                            c.status_message = Some(match res {
                                Ok(_) => format!("Applied '{}' moderation", mtype),
                                Err(e) => format!("Moderation failed: {}", e),
                            });
                            let _ = bg_tx.send(BgCmd::SyncSocialNow);
                        }
                        BgCmd::UnmoderatePlayer(uid, mtype) => {
                            let res = api.unmoderate_player(&uid, &mtype);
                            let mut c = core.lock().unwrap();
                            if res.is_ok() {
                                let target_dn = c
                                    .players
                                    .values()
                                    .chain(c.recent_left.iter())
                                    .find(|p| p.user_id.as_deref() == Some(uid.as_str()))
                                    .map(|p| p.display_name.clone())
                                    .or_else(|| c.friends.iter().find(|f| f.id == uid).map(|f| f.display_name.clone()))
                                    .or_else(|| c.player_moderations.iter().find(|m| m.target_user_id == uid).map(|m| m.target_display_name.clone()));
                                let un_act = match mtype.as_str() {
                                    "block" => "unblock",
                                    "mute" | "muteChat" => "unmute",
                                    "hideAvatar" => "showAvatar",
                                    "interactOff" => "interactOn",
                                    _ => "unmoderate",
                                };
                                let _ = c.db.record_action_log(&InstanceActionLog {
                                    id: Uuid::new_v4().to_string(),
                                    instance_history_id: c.current_instance_history_id.clone(),
                                    timestamp: EngineCore::now_ms(),
                                    category: "moderation".to_string(),
                                    action_type: un_act.to_string(),
                                    world_name: c.instance.world_name.clone(),
                                    location: c.instance.location.clone(),
                                    actor_user_id: c.instance.local_user_id.clone(),
                                    actor_display_name: c.instance.local_display_name.clone(),
                                    target_user_id: Some(uid.clone()),
                                    target_display_name: target_dn,
                                    detail: format!("Removed '{}' moderation on {}", mtype, uid),
                                    severity: Severity::Info,
                                });
                                c.db_cache_dirty = true;
                            }
                            c.status_message = Some(match res {
                                Ok(_) => format!("Removed '{}' moderation", mtype),
                                Err(e) => format!("Remove moderation failed: {}", e),
                            });
                            let _ = bg_tx.send(BgCmd::SyncSocialNow);
                        }
                        BgCmd::BulkTagGroupMembers {
                            group_id,
                            group_name,
                            tag_name,
                            tag_color,
                            limit,
                        } => {
                            if !api.is_authenticated() {
                                continue;
                            }
                            core.lock().unwrap().group_scan_status = Some(format!(
                                "Fetching members of {} to bulk tag [{}]...",
                                group_name, tag_name
                            ));
                            match api.scan_group_members(&group_id, limit) {
                                Ok(rows) => {
                                    let mut c = core.lock().unwrap();
                                    let mut tagged_cnt = 0usize;
                                    for r in &rows {
                                        if c.db
                                            .add_entity_tag(
                                                NoteEntityType::User,
                                                &r.user_id,
                                                &r.display_name,
                                                &tag_name,
                                                &tag_color,
                                            )
                                            .is_ok()
                                        {
                                            tagged_cnt += 1;
                                        }
                                    }
                                    c.refresh_all_live_notes();
                                    c.db_cache_dirty = true;
                                    let msg = format!(
                                        "Bulk-tagged {} members of {} with [{}]",
                                        tagged_cnt, group_name, tag_name
                                    );
                                    c.group_scan_status = Some(msg.clone());
                                    c.status_message = Some(msg);
                                }
                                Err(e) => {
                                    core.lock().unwrap().group_scan_status =
                                        Some(format!("Bulk group tag failed: {}", e));
                                }
                            }
                        }
                        BgCmd::BulkWatchlistGroupMembers {
                            group_id,
                            group_name,
                            priority,
                            severity,
                            tag_name,
                            limit,
                        } => {
                            if !api.is_authenticated() {
                                continue;
                            }
                            core.lock().unwrap().group_scan_status = Some(format!(
                                "Fetching members of {} to bulk watchlist...",
                                group_name
                            ));
                            match api.scan_group_members(&group_id, limit) {
                                Ok(rows) => {
                                    let mut c = core.lock().unwrap();
                                    let mut added_cnt = 0usize;
                                    let now = EngineCore::now_ms();
                                    let existing = c.db.list_watchlist();
                                    for r in &rows {
                                        let already = existing.iter().any(|w| {
                                            w.entity_type == "user"
                                                && w.target_value.eq_ignore_ascii_case(&r.user_id)
                                        });
                                        if already {
                                            continue;
                                        }
                                        let tags = if tag_name.trim().is_empty() {
                                            vec![format!("Group: {}", group_name)]
                                        } else {
                                            vec![tag_name.clone(), format!("Group: {}", group_name)]
                                        };
                                        let entry = WatchlistEntry {
                                            id: Uuid::new_v4().to_string(),
                                            entity_type: "user".to_string(),
                                            target_value: r.user_id.clone(),
                                            display_name: r.display_name.clone(),
                                            severity,
                                            priority,
                                            tags,
                                            notes: format!("Bulk-watchlisted member of {} ({})", group_name, group_id),
                                            alert_on_join: true,
                                            alert_on_online: true,
                                            alert_on_offline: false,
                                            sound_enabled: true,
                                            tts_enabled: priority <= 2,
                                            silent: false,
                                            auto_shield: AutoShieldFlags::default(),
                                            last_known_state: "unknown".to_string(),
                                            last_known_location: None,
                                            last_status_change: None,
                                            created_at: now,
                                            updated_at: now,
                                        };
                                        if c.db.upsert_watchlist(entry).is_ok() {
                                            added_cnt += 1;
                                        }
                                    }
                                    c.refresh_all_live_notes();
                                    c.db_cache_dirty = true;
                                    let msg = format!(
                                        "Bulk-watchlisted {} new members of {} (P{})",
                                        added_cnt, group_name, priority
                                    );
                                    c.group_scan_status = Some(msg.clone());
                                    c.status_message = Some(msg);
                                }
                                Err(e) => {
                                    core.lock().unwrap().group_scan_status =
                                        Some(format!("Bulk group watchlist failed: {}", e));
                                }
                            }
                        }
                        BgCmd::UpdateSelfStatus(st, desc, bio, icon) => {
                            let res = api.update_self_status(&st, &desc, bio.as_deref(), icon.as_deref());
                            let mut c = core.lock().unwrap();
                            c.status_message = Some(match res {
                                Ok(_) => format!("Updated VRC status -> {}", st),
                                Err(e) => format!("Status update failed: {}", e),
                            });
                            let _ = bg_tx.send(BgCmd::SyncSocialNow);
                        }
                        BgCmd::SelectAvatar(avid) => {
                            let res = api.select_avatar(&avid);
                            core.lock().unwrap().status_message = Some(match res {
                                Ok(_) => format!("Switched avatar to {}", avid),
                                Err(e) => format!("Avatar switch failed: {}", e),
                            });
                        }
                        BgCmd::RefreshUserIcons => {
                            let icons = api.list_user_icons();
                            core.lock().unwrap().user_icons = icons;
                        }
                        BgCmd::RefreshScreenshots => {
                            let list = screenshots::scan_vrchat_screenshots(120);
                            core.lock().unwrap().screenshots = list;
                        }
                        BgCmd::SyncSubscription(sub_id) => {
                            let sub_opt = core
                                .lock()
                                .unwrap()
                                .db
                                .list_watchlist_subscriptions()
                                .into_iter()
                                .find(|s| s.id == sub_id);
                            if let Some(mut sub) = sub_opt {
                                match api.fetch_text_url(&sub.source_url) {
                                    Ok(raw) => {
                                        let mut c = core.lock().unwrap();
                                        match c.db.import_vrcwatch(&raw, &sub.mode) {
                                            Ok((w, _n)) => {
                                                sub.last_synced_at = Some(EngineCore::now_ms());
                                                sub.last_count = Some(w as i64);
                                                sub.last_error = None;
                                                let _ = c.db.upsert_watchlist_subscription(sub);
                                                c.refresh_all_live_notes();
                                                c.status_message = Some(format!("Synced subscription: {} entries", w));
                                            }
                                            Err(e) => {
                                                sub.last_error = Some(e);
                                                let _ = c.db.upsert_watchlist_subscription(sub);
                                            }
                                        }
                                    }
                                    Err(e) => {
                                        sub.last_error = Some(e);
                                        let c = core.lock().unwrap();
                                        let _ = c.db.upsert_watchlist_subscription(sub);
                                    }
                                }
                            }
                        }
                        BgCmd::RefreshInviteMessages(msg_type) => {
                            let res = api.get_invite_messages(&msg_type);
                            let mut c = core.lock().unwrap();
                            match res {
                                Ok(msgs) => c.invite_messages = msgs,
                                Err(e) => c.status_message = Some(format!("Invite messages failed: {}", e)),
                            }
                        }
                        BgCmd::EditInviteMessage(msg_type, slot, text) => {
                            let res = api.edit_invite_message(&msg_type, slot, &text);
                            let mut c = core.lock().unwrap();
                            match res {
                                Ok(msgs) => {
                                    c.invite_messages = msgs;
                                    c.status_message = Some(format!("Updated {} slot #{}", msg_type, slot));
                                }
                                Err(e) => c.status_message = Some(format!("Edit invite message failed: {}", e)),
                            }
                        }
                        BgCmd::RefreshAvatarModerations => {
                            let list = api.get_avatar_moderations();
                            core.lock().unwrap().avatar_moderations = list;
                        }
                        BgCmd::SendAvatarModeration(aid, mtype) => {
                            let res = api.send_avatar_moderation(&aid, &mtype);
                            let list = api.get_avatar_moderations();
                            let mut c = core.lock().unwrap();
                            c.avatar_moderations = list;
                            c.status_message = Some(match res {
                                Ok(_) => format!("Hidden avatar {}", aid),
                                Err(e) => format!("Avatar block failed: {}", e),
                            });
                        }
                        BgCmd::DeleteAvatarModeration(aid, mtype) => {
                            let res = api.delete_avatar_moderation(&aid, &mtype);
                            let list = api.get_avatar_moderations();
                            let mut c = core.lock().unwrap();
                            c.avatar_moderations = list;
                            c.status_message = Some(match res {
                                Ok(_) => format!("Shown avatar {}", aid),
                                Err(e) => format!("Unblock avatar failed: {}", e),
                            });
                        }
                        BgCmd::RefreshGroupInvitesAndBlocked => {
                            let inv = api.get_group_invites();
                            let blk = api.get_blocked_groups();
                            let mut c = core.lock().unwrap();
                            c.group_invites = inv;
                            c.blocked_groups = blk;
                        }
                        BgCmd::AcceptGroupInvite(gid) => {
                            let res = api.accept_group_invite(&gid);
                            let inv = api.get_group_invites();
                            let groups = api.get_my_groups();
                            let mut c = core.lock().unwrap();
                            c.group_invites = inv;
                            c.my_groups = groups;
                            c.status_message = Some(match res {
                                Ok(_) => format!("Joined group {}", gid),
                                Err(e) => format!("Accept invite failed: {}", e),
                            });
                        }
                        BgCmd::DeclineOrUnblockGroup(gid) => {
                            let res = api.decline_or_unblock_group(&gid);
                            let inv = api.get_group_invites();
                            let blk = api.get_blocked_groups();
                            let mut c = core.lock().unwrap();
                            c.group_invites = inv;
                            c.blocked_groups = blk;
                            c.status_message = Some(match res {
                                Ok(_) => format!("Updated group {}", gid),
                                Err(e) => format!("Group action failed: {}", e),
                            });
                        }
                        BgCmd::BlockGroup(gid) => {
                            let res = api.block_group(&gid);
                            let blk = api.get_blocked_groups();
                            let mut c = core.lock().unwrap();
                            c.blocked_groups = blk;
                            c.status_message = Some(match res {
                                Ok(_) => format!("Blocked group {}", gid),
                                Err(e) => format!("Block group failed: {}", e),
                            });
                        }
                        BgCmd::RefreshCalendarEvents(mode) => {
                            let events = api.get_calendar_events(&mode);
                            core.lock().unwrap().calendar_events = events;
                        }
                        BgCmd::FollowCalendarEvent(gid, eid, follow) => {
                            let res = api.follow_calendar_event(&gid, &eid, follow);
                            let mut c = core.lock().unwrap();
                            for ev in &mut c.calendar_events {
                                if ev.id == eid {
                                    ev.user_followed = follow;
                                }
                            }
                            c.status_message = Some(match res {
                                Ok(_) => if follow { "Followed calendar event".to_string() } else { "Unfollowed calendar event".to_string() },
                                Err(e) => format!("Calendar follow failed: {}", e),
                            });
                        }
                        BgCmd::RefreshModerationReports => {
                            let reps = api.get_moderation_reports();
                            core.lock().unwrap().moderation_reports = reps;
                        }
                        BgCmd::SubmitModerationReport(tid, ttype, cat, reason) => {
                            let res = api.submit_moderation_report(&tid, &ttype, &cat, &reason);
                            let reps = api.get_moderation_reports();
                            let mut c = core.lock().unwrap();
                            c.moderation_reports = reps;
                            c.status_message = Some(match res {
                                Ok(_) => format!("Submitted VRChat report for {}", tid),
                                Err(e) => format!("Report failed: {}", e),
                            });
                        }
                        BgCmd::RefreshUserPrints => {
                            let prints = api.get_user_prints();
                            core.lock().unwrap().user_prints = prints;
                        }
                        BgCmd::DeletePrint(pid) => {
                            let res = api.delete_print(&pid);
                            let prints = api.get_user_prints();
                            let mut c = core.lock().unwrap();
                            c.user_prints = prints;
                            c.status_message = Some(match res {
                                Ok(_) => format!("Deleted print {}", pid),
                                Err(e) => format!("Delete print failed: {}", e),
                            });
                        }
                        BgCmd::RefreshOwnAvatars => {
                            let avs = api.get_own_avatars();
                            let mut c = core.lock().unwrap();
                            c.status_message = Some(format!("Loaded {} uploaded avatars", avs.len()));
                            c.own_avatars = avs;
                        }
                        BgCmd::StartDeviceLogin => {
                            {
                                let mut c = core.lock().unwrap();
                                if let Some(old) = c.device_login_cancel.take() {
                                    old.store(true, std::sync::atomic::Ordering::Relaxed);
                                }
                                c.device_login_status = Some("Requesting VRChat browser sign-in code...".to_string());
                            }
                            match api.start_device_login() {
                                Ok(info) => {
                                    win32::open_external_url(&info.verification_url);
                                    let cancel = Arc::new(std::sync::atomic::AtomicBool::new(false));
                                    {
                                        let mut c = core.lock().unwrap();
                                        c.device_login = Some(info.clone());
                                        c.device_login_cancel = Some(cancel.clone());
                                        c.device_login_status = Some(format!(
                                            "Browser opened — approve code {} on vrchat.com...",
                                            info.user_code
                                        ));
                                    }
                                    let core_cl = core.clone();
                                    let api_cl = api.clone();
                                    let bg_cl = bg_tx.clone();
                                    std::thread::Builder::new()
                                        .name("vrc-device-login".to_string())
                                        .spawn(move || {
                                            for _ in 0..60 {
                                                for _ in 0..info.interval_secs {
                                                    if cancel.load(std::sync::atomic::Ordering::Relaxed) {
                                                        return;
                                                    }
                                                    std::thread::sleep(Duration::from_secs(1));
                                                }
                                                if cancel.load(std::sync::atomic::Ordering::Relaxed) {
                                                    return;
                                                }
                                                match api_cl.poll_device_login(&info.device_code) {
                                                    Ok(Some(auth_st)) => {
                                                        let enc = api_cl.export_encrypted_cookies();
                                                        {
                                                            let mut c = core_cl.lock().unwrap();
                                                            if let Some(blob) = enc {
                                                                c.db.set_secret("vrc_auth_cookies", Some(&blob));
                                                            }
                                                            c.auth = auth_st.clone();
                                                            c.device_login = None;
                                                            c.device_login_status = None;
                                                            c.device_login_cancel = None;
                                                            if auth_st.status == AuthStatus::Authenticated {
                                                                let tx = c.pipeline_tx.clone();
                                                                api_cl.start_pipeline(tx);
                                                                c.status_message = Some(format!(
                                                                    "Signed in via browser as {}",
                                                                    auth_st.display_name.as_deref().unwrap_or("User")
                                                                ));
                                                            }
                                                        }
                                                        if auth_st.status == AuthStatus::Authenticated {
                                                            let _ = bg_cl.send(BgCmd::SyncSocialNow);
                                                            let _ = bg_cl.send(BgCmd::ScanLobbyProfiles);
                                                        }
                                                        return;
                                                    }
                                                    Ok(None) => {}
                                                    Err(e) => {
                                                        let mut c = core_cl.lock().unwrap();
                                                        c.device_login = None;
                                                        c.device_login_cancel = None;
                                                        c.device_login_status = Some(e);
                                                        return;
                                                    }
                                                }
                                            }
                                            let mut c = core_cl.lock().unwrap();
                                            c.device_login = None;
                                            c.device_login_cancel = None;
                                            c.device_login_status = Some("Browser sign-in timed out — try again.".to_string());
                                        })
                                        .ok();
                                }
                                Err(e) => {
                                    let mut c = core.lock().unwrap();
                                    c.device_login = None;
                                    c.device_login_status = Some(e);
                                }
                            }
                        }
                        BgCmd::CancelDeviceLogin => {
                            let mut c = core.lock().unwrap();
                            if let Some(old) = c.device_login_cancel.take() {
                                old.store(true, std::sync::atomic::Ordering::Relaxed);
                            }
                            c.device_login = None;
                            c.device_login_status = None;
                        }
                        BgCmd::FetchWorldDetail {
                            world_id,
                            for_current_instance,
                        } => match api.get_world_detail(&world_id) {
                            Ok(detail) => {
                                let mut c = core.lock().unwrap();
                                if for_current_instance {
                                    c.current_world_detail = Some(detail.clone());
                                }
                                c.inspected_world = Some(detail);
                            }
                            Err(e) => {
                                core.lock().unwrap().status_message = Some(e);
                            }
                        },
                        BgCmd::RefreshServerStatus => {
                            let st = api.get_server_status();
                            if let Some(ref s) = st {
                                crate::write_startup_log(&format!(
                                    "HTTPS TLS OK — VRChat status: {} ({})",
                                    s.indicator, s.description
                                ));
                            }
                            core.lock().unwrap().server_status = st;
                        }
                        BgCmd::AddVrcFavorite(ftype, fid, tag) => {
                            let res = api.add_vrc_favorite(&ftype, &fid, &tag);
                            let favs = api.get_favorites();
                            let mut c = core.lock().unwrap();
                            c.vrc_favorites = favs;
                            c.status_message = Some(match res {
                                Ok(_) => format!("Added {} to VRChat favorites ({})", fid, tag),
                                Err(e) => format!("Add favorite failed: {}", e),
                            });
                        }
                        BgCmd::DeleteVrcFavorite(fid) => {
                            let res = api.delete_vrc_favorite(&fid);
                            let favs = api.get_favorites();
                            let mut c = core.lock().unwrap();
                            c.vrc_favorites = favs;
                            c.status_message = Some(match res {
                                Ok(_) => format!("Removed {} from VRChat favorites", fid),
                                Err(e) => format!("Remove favorite failed: {}", e),
                            });
                        }
                        BgCmd::SetVrcUserNote(uid, note) => {
                            let res = api.set_vrc_user_note(&uid, &note);
                            core.lock().unwrap().status_message = Some(match res {
                                Ok(_) => "Synced note to VRChat cloud userNotes".to_string(),
                                Err(e) => format!("VRChat note sync failed: {}", e),
                            });
                        }
                        BgCmd::RunAvatarAiCheck {
                            avatar_name,
                            avatar_author,
                            avatar_id,
                            wearer_name,
                            wearer_uid,
                            size_mb,
                            perf_rank,
                        } => {
                            let core_ai = core.clone();
                            std::thread::Builder::new()
                                .name("vrc-ai-avatar".to_string())
                                .spawn(move || {
                                    let (settings_snap, api_key) = {
                                        let mut c = core_ai.lock().unwrap();
                                        c.ai_busy_status = Some(format!("AI checking avatar \"{}\"...", avatar_name));
                                        let enc = c.db.get_secret("ai_api_key");
                                        let raw_key = enc
                                            .as_deref()
                                            .and_then(|s| win32::dpapi_unprotect(s))
                                            .and_then(|b| String::from_utf8(b).ok())
                                            .or(enc)
                                            .unwrap_or_default();
                                        (c.settings.clone(), raw_key)
                                    };
                                    let av_key = avatar_id
                                        .as_deref()
                                        .filter(|s| !s.trim().is_empty())
                                        .unwrap_or(&avatar_name)
                                        .to_ascii_lowercase();
                                    let res = ai_intel::check_avatar_with_ai(
                                        &settings_snap,
                                        &api_key,
                                        &avatar_name,
                                        avatar_author.as_deref(),
                                        avatar_id.as_deref(),
                                        size_mb,
                                        perf_rank.as_deref(),
                                    );
                                    let mut c = core_ai.lock().unwrap();
                                    c.ai_in_flight_keys.remove(&format!("av:{}", av_key));
                                    c.ai_busy_status = None;
                                    match res {
                                        Ok(rep) => {
                                            c.db.upsert_ai_intel_report(&rep);
                                            c.refresh_all_live_notes();
                                            c.db_cache_dirty = true;
                                            c.status_message = Some(format!(
                                                "AI Avatar Check [{}]: {} ({})",
                                                rep.verdict, rep.target_label, rep.model
                                            ));
                                            if (rep.verdict == "CRASHER_RISK" || rep.verdict == "HEAVY_FX")
                                                && c.settings.alert_categories.ai_avatar_risk
                                            {
                                                let now = EngineCore::now_ms();
                                                let wn = c.instance.world_name.clone();
                                                let loc = c.instance.location.clone();
                                                let sev = if rep.verdict == "CRASHER_RISK" {
                                                    Severity::High
                                                } else {
                                                    Severity::Warning
                                                };
                                                c.emit_alert(
                                                    AlertRecord {
                                                        id: Uuid::new_v4().to_string(),
                                                        timestamp: now,
                                                        category: "ai_avatar_risk".to_string(),
                                                        severity: sev,
                                                        priority: if rep.verdict == "CRASHER_RISK" { 1 } else { 2 },
                                                        priority_score: compute_priority_score(2, sev, 5),
                                                        title: format!("AI Avatar [{}]: {}", rep.verdict, rep.target_label),
                                                        message: format!("Worn by {} — {}", wearer_name, rep.summary),
                                                        user_id: wearer_uid,
                                                        display_name: Some(wearer_name),
                                                        world_name: wn,
                                                        location: loc,
                                                        note_preview: None,
                                                        tags: vec![rep.verdict.clone(), "AIAvatarCheck".to_string()],
                                                        evidence: rep.findings,
                                                        acknowledged: false,
                                                    },
                                                    false,
                                                    None,
                                                    None,
                                                );
                                            }
                                        }
                                        Err(e) => {
                                            c.status_message = Some(format!("AI Avatar Check error: {}", e));
                                        }
                                    }
                                })
                                .ok();
                        }
                        BgCmd::RunAccountBackgroundCheck {
                            user_key,
                            user_id,
                            display_name,
                            account_age_days,
                            trust_rank,
                            current_avatar,
                            local_evidence,
                        } => {
                            let core_ai = core.clone();
                            let api_ai = api.clone();
                            std::thread::Builder::new()
                                .name("vrc-ai-bg".to_string())
                                .spawn(move || {
                                    let (settings_snap, api_key) = {
                                        let mut c = core_ai.lock().unwrap();
                                        c.ai_busy_status = Some(format!(
                                            "AI running background check on \"{}\"...",
                                            display_name
                                        ));
                                        let enc = c.db.get_secret("ai_api_key");
                                        let raw_key = enc
                                            .as_deref()
                                            .and_then(|s| win32::dpapi_unprotect(s))
                                            .and_then(|b| String::from_utf8(b).ok())
                                            .or(enc)
                                            .unwrap_or_default();
                                        (c.settings.clone(), raw_key)
                                    };

                                    let mut vrc_variants: Vec<String> = Vec::new();
                                    if api_ai.is_authenticated() {
                                        let stem = to_leet_skeleton(&display_name);
                                        let q = if stem.len() >= 4 {
                                            stem.chars().take(10).collect::<String>()
                                        } else {
                                            display_name.chars().take(10).collect::<String>()
                                        };
                                        for hit in api_ai.search_users(&q).into_iter().take(12) {
                                            let is_self = user_id
                                                .as_deref()
                                                .map(|u| hit.id.eq_ignore_ascii_case(u))
                                                .unwrap_or(false)
                                                || hit.display_name.eq_ignore_ascii_case(&display_name);
                                            if !is_self {
                                                vrc_variants.push(format!(
                                                    "{} ({}, {})",
                                                    hit.display_name, hit.id, hit.trust_rank
                                                ));
                                            }
                                        }
                                    }

                                    let res = ai_intel::check_account_background_with_ai(
                                        &settings_snap,
                                        &api_key,
                                        &display_name,
                                        user_id.as_deref(),
                                        account_age_days,
                                        trust_rank.as_deref(),
                                        current_avatar.as_deref(),
                                        &vrc_variants,
                                        &local_evidence,
                                    );
                                    let acct_key = user_id
                                        .as_deref()
                                        .unwrap_or(&user_key)
                                        .to_ascii_lowercase();
                                    let mut c = core_ai.lock().unwrap();
                                    c.ai_in_flight_keys.remove(&format!("bg:{}", acct_key));
                                    c.ai_busy_status = None;
                                    match res {
                                        Ok(rep) => {
                                            c.db.upsert_ai_intel_report(&rep);
                                            c.refresh_all_live_notes();
                                            c.db_cache_dirty = true;
                                            c.status_message = Some(format!(
                                                "AI Background Check [{}]: {} ({})",
                                                rep.verdict, display_name, rep.model
                                            ));
                                            if (rep.verdict == "REPEAT_OFFENDER_PATTERN"
                                                || rep.verdict == "POSSIBLE_ALT")
                                                && c.settings.alert_categories.multi_account
                                            {
                                                let now = EngineCore::now_ms();
                                                let wn = c.instance.world_name.clone();
                                                let loc = c.instance.location.clone();
                                                let sev = if rep.verdict == "REPEAT_OFFENDER_PATTERN" {
                                                    Severity::High
                                                } else {
                                                    Severity::Warning
                                                };
                                                c.emit_alert(
                                                    AlertRecord {
                                                        id: Uuid::new_v4().to_string(),
                                                        timestamp: now,
                                                        category: "multi_account".to_string(),
                                                        severity: sev,
                                                        priority: if rep.verdict == "REPEAT_OFFENDER_PATTERN" { 1 } else { 2 },
                                                        priority_score: compute_priority_score(1, sev, 5),
                                                        title: format!("AI Alt / Offender Check [{}]: {}", rep.verdict, display_name),
                                                        message: rep.summary,
                                                        user_id,
                                                        display_name: Some(display_name),
                                                        world_name: wn,
                                                        location: loc,
                                                        note_preview: None,
                                                        tags: vec![rep.verdict.clone(), "AIBackgroundCheck".to_string()],
                                                        evidence: rep.findings,
                                                        acknowledged: false,
                                                    },
                                                    false,
                                                    None,
                                                    None,
                                                );
                                            }
                                        }
                                        Err(e) => {
                                            c.status_message = Some(format!("AI Background Check error: {}", e));
                                        }
                                    }
                                })
                                .ok();
                        }
                        BgCmd::ProbeBotSuspect {
                            player_key,
                            user_id,
                            display_name,
                        } => {
                            if !api.is_authenticated() || api.is_offline_mode() || api.cooldown_remaining_secs() > 0 {
                                continue;
                            }
                            let resolved_uid = match user_id.filter(|u| !u.trim().is_empty()) {
                                Some(u) => Some(u),
                                None => api.resolve_user_id_by_name(&display_name),
                            };
                            if let Some(uid) = resolved_uid {
                                if api.cooldown_remaining_secs() > 0 {
                                    continue;
                                }
                                if let Some(prof) = api.fetch_user_bot_probe(&uid) {
                                    let mut c = core.lock().unwrap();
                                    c.db.save_player_groups_and_mutuals(
                                        &prof.user_id,
                                        &prof.groups,
                                        &prof.mutual_friends,
                                        &prof.mutual_groups,
                                    );
                                    c.db.update_encounter_meta(
                                        &norm_key(&prof.user_id),
                                        Some(&prof.trust_rank),
                                        prof.account_created_at.as_deref(),
                                    );
                                    let in_lobby = c.players.values().any(|p| {
                                        p.key == player_key
                                            || p.user_id
                                                .as_deref()
                                                .map(|u| u.eq_ignore_ascii_case(&prof.user_id))
                                                .unwrap_or(false)
                                            || p.display_name.eq_ignore_ascii_case(&prof.display_name)
                                    });
                                    if in_lobby {
                                        c.apply_enriched_profile(prof, &bg_tx);
                                    } else {
                                        // Pre-spawn / disconnected burst suspect (e.g. pre-crash Wave 2): evaluate & record findings directly
                                        let new_fresh = prof.account_age_days.map(|d| d <= 3).unwrap_or(false);
                                        let is_android = prof
                                            .last_platform
                                            .as_deref()
                                            .map(|pl| pl.eq_ignore_ascii_case("android"))
                                            .unwrap_or(false);
                                        let is_vis = prof.trust_rank.eq_ignore_ascii_case("Visitor");
                                        let grps: Vec<String> = prof
                                            .groups
                                            .iter()
                                            .map(|g| format!("{} ({})", g.name, g.id))
                                            .collect();
                                        if new_fresh || (is_android && is_vis) || !grps.is_empty() {
                                            let now = EngineCore::now_ms();
                                            let wn = c.instance.world_name.clone();
                                            let loc = c.instance.location.clone();
                                            if c.settings.alert_categories.bot_raid
                                                && !c.dispatcher.should_throttle(
                                                    &format!("bot:prespawn:{}", prof.user_id),
                                                    300,
                                                )
                                            {
                                                c.emit_alert(
                                                    AlertRecord {
                                                        id: Uuid::new_v4().to_string(),
                                                        timestamp: now,
                                                        category: "bot_raid".to_string(),
                                                        severity: Severity::High,
                                                        priority: 1,
                                                        priority_score: compute_priority_score(1, Severity::High, 20),
                                                        title: format!(
                                                            "Bot Probe [Pre-Spawn]: {}",
                                                            prof.display_name
                                                        ),
                                                        message: format!(
                                                            "{} | {} | created {:?} ({:?}d) | plat={:?} | groups={}",
                                                            prof.user_id,
                                                            prof.trust_rank,
                                                            prof.account_created_at,
                                                            prof.account_age_days,
                                                            prof.last_platform,
                                                            if grps.is_empty() {
                                                                "none (0)".to_string()
                                                            } else {
                                                                grps.join(", ")
                                                            }
                                                        ),
                                                        user_id: Some(prof.user_id.clone()),
                                                        display_name: Some(prof.display_name.clone()),
                                                        world_name: wn,
                                                        location: loc,
                                                        note_preview: None,
                                                        tags: vec!["BotRaid".to_string(), "PreSpawnProbe".to_string()],
                                                        evidence: grps,
                                                        acknowledged: false,
                                                    },
                                                    false,
                                                    None,
                                                    None,
                                                );
                                            }
                                        }
                                        // Note: Do not stamp [BotRaid] Watchlist solely from Pre-Spawn age before full
                                        // multi-signal corroboration runs; recompute_bot_raid_scores handles confirmed entries.
                                        c.recompute_bot_raid_scores(Some(&bg_tx), false);
                                        c.db_cache_dirty = true;
                                    }
                                }
                            }
                        }
                        BgCmd::RefreshAudioDevices => {
                            let (mics, speakers) = speech::list_wasapi_audio_devices();
                            let mut c = core.lock().unwrap();
                            c.audio_input_devices = mics;
                            c.audio_output_devices = speakers;
                        }
                        BgCmd::TranslateAndSendOsc { raw_text } => {
                            let (settings, gemini_key, host, port, imm, sfx, wn, loc, uid, dn) = {
                                let c = core.lock().unwrap();
                                let enc = c.db.get_secret("ai_api_key");
                                let raw_key = enc
                                    .as_deref()
                                    .and_then(|s| win32::dpapi_unprotect(s))
                                    .and_then(|b| String::from_utf8(b).ok())
                                    .or(enc);
                                (
                                    c.settings.clone(),
                                    raw_key,
                                    c.settings.osc_target_host.clone(),
                                    c.settings.osc_target_port,
                                    c.settings.chatbox.osc_chatbox_immediate,
                                    c.settings.chatbox.osc_chatbox_send_sfx,
                                    c.instance.world_name.clone(),
                                    c.instance.location.clone(),
                                    c.instance.local_user_id.clone(),
                                    c.instance
                                        .local_display_name
                                        .clone()
                                        .unwrap_or_else(|| "You".to_string()),
                                )
                            };
                            let target = settings.chatbox.translate_outbound_target.clone();
                            let fmt_mode = settings.chatbox.translate_outbound_format.clone();
                            let final_msg = match ai_intel::translate_text(
                                &settings,
                                gemini_key.as_deref(),
                                &raw_text,
                                &target,
                            ) {
                                Ok((tr, _)) => ai_intel::format_dual_chatbox(&raw_text, &tr, &fmt_mode),
                                Err(_) => raw_text.chars().take(144).collect(),
                            };
                            let send_res = osc::send_chatbox_osc_ex(&host, port, &final_msg, imm, sfx);
                            let mut c = core.lock().unwrap();
                            match send_res {
                                Ok(_) => {
                                    c.db.record_chat_message(&ChatMessageRecord {
                                        id: Uuid::new_v4().to_string(),
                                        timestamp: EngineCore::now_ms(),
                                        user_key: "local_self".to_string(),
                                        user_id: uid,
                                        display_name: dn,
                                        message: final_msg,
                                        source: "osc_chatbox_out".to_string(),
                                        world_name: wn,
                                        location: loc,
                                        moderation_flagged: false,
                                        outgoing: true,
                                    });
                                    c.db_cache_dirty = true;
                                    c.status_message = Some(format!(
                                        "Sent translated OSC chatbox (-> {})",
                                        target.to_uppercase()
                                    ));
                                }
                                Err(e) => c.status_message = Some(format!("OSC error: {}", e)),
                            }
                        }
                        BgCmd::TranslateInboundMessage {
                            source,
                            user_key,
                            user_id,
                            display_name,
                            text,
                        } => {
                            let (settings, gemini_key, wn, loc) = {
                                let c = core.lock().unwrap();
                                let enc = c.db.get_secret("ai_api_key");
                                let raw_key = enc
                                    .as_deref()
                                    .and_then(|s| win32::dpapi_unprotect(s))
                                    .and_then(|b| String::from_utf8(b).ok())
                                    .or(enc);
                                (
                                    c.settings.clone(),
                                    raw_key,
                                    c.instance.world_name.clone(),
                                    c.instance.location.clone(),
                                )
                            };
                            let target = settings.chatbox.translate_inbound_target.clone();
                            if let Ok((tr, src_lang)) =
                                ai_intel::translate_text(&settings, gemini_key.as_deref(), &text, &target)
                            {
                                let same_lang = src_lang
                                    .split('-')
                                    .next()
                                    .unwrap_or("")
                                    .eq_ignore_ascii_case(target.split('-').next().unwrap_or("en"));
                                if !same_lang && !tr.eq_ignore_ascii_case(text.trim()) {
                                    let tr_source = format!("{}_tr", source);
                                    let mut c = core.lock().unwrap();
                                    let flagged = c.evaluate_text_for_keyword_and_mod_alerts(
                                        &tr,
                                        &tr_source,
                                        &format!("Translated ({} -> {})", src_lang.to_uppercase(), target.to_uppercase()),
                                        user_id.as_deref(),
                                        &display_name,
                                        Some(&bg_tx),
                                    );
                                    c.db.record_chat_message(&ChatMessageRecord {
                                        id: Uuid::new_v4().to_string(),
                                        timestamp: EngineCore::now_ms(),
                                        user_key,
                                        user_id,
                                        display_name: format!(
                                            "{} [{}->{}]",
                                            display_name,
                                            src_lang.to_uppercase(),
                                            target.to_uppercase()
                                        ),
                                        message: tr,
                                        source: tr_source,
                                        world_name: wn,
                                        location: loc,
                                        moderation_flagged: flagged,
                                        outgoing: false,
                                    });
                                    c.db_cache_dirty = true;
                                }
                            }
                        }
                        BgCmd::SendDiscordReport { title, markdown } => {
                            let (url, wn, loc) = {
                                let c = core.lock().unwrap();
                                (
                                    c.settings.discord_webhook_url.clone(),
                                    c.instance.world_name.clone(),
                                    c.instance.location.clone(),
                                )
                            };
                            if url.trim().is_empty() {
                                core.lock().unwrap().status_message = Some(
                                    "Configure a Discord Webhook URL in Settings first.".to_string(),
                                );
                            } else {
                                let trimmed: String = markdown.chars().take(1850).collect();
                                let rep_alert = AlertRecord {
                                    id: Uuid::new_v4().to_string(),
                                    timestamp: EngineCore::now_ms(),
                                    category: "incident_report".to_string(),
                                    severity: Severity::Info,
                                    priority: 2,
                                    priority_score: 100,
                                    title: title.clone(),
                                    message: trimmed,
                                    user_id: None,
                                    display_name: None,
                                    world_name: wn,
                                    location: loc,
                                    note_preview: None,
                                    tags: vec!["SentinelReport".to_string()],
                                    evidence: Vec::new(),
                                    acknowledged: true,
                                };
                                crate::alerts::send_discord_webhook(&url, &rep_alert);
                                core.lock().unwrap().status_message =
                                    Some(format!("Sent '{}' to Discord Webhook!", title));
                            }
                        }
                        BgCmd::RunSpeakerTraceCapture {
                            matched_keywords,
                            snippet,
                            world_name,
                            location,
                            lobby_names,
                        } => {
                            let (settings, api_key, captures_dir) = {
                                let c = core.lock().unwrap();
                                let enc = c.db.get_secret("ai_api_key");
                                let raw_key = enc
                                    .as_deref()
                                    .and_then(|s| win32::dpapi_unprotect(s))
                                    .and_then(|b| String::from_utf8(b).ok())
                                    .or(enc)
                                    .unwrap_or_default();
                                (
                                    c.settings.clone(),
                                    raw_key,
                                    c.app_data_dir.join("speaker_captures"),
                                )
                            };
                            let now_ms = EngineCore::now_ms();
                            let cap_res = win32::capture_vrchat_window_png_bytes();
                            let mut screenshot_path: Option<String> = None;
                            let mut identified_names: Vec<String> = Vec::new();
                            let mut talking_cue_names: Vec<String> = Vec::new();
                            let ai_summary: String;
                            let mut provider = settings.ai_provider.clone();
                            let mut err_msg: Option<String> = None;

                            match cap_res {
                                Ok((png_bytes, w, h)) => {
                                    let _ = std::fs::create_dir_all(&captures_dir);
                                    let file_path = captures_dir.join(format!("trace_{}.png", now_ms));
                                    if std::fs::write(&file_path, &png_bytes).is_ok() {
                                        screenshot_path = Some(file_path.display().to_string());
                                    }
                                    let has_endpoint = settings.ai_provider == "custom_openai"
                                        && !settings.ai_custom_endpoint.trim().is_empty();
                                    if !api_key.trim().is_empty() || has_endpoint {
                                        match ai_intel::analyze_vrchat_screenshot_nametags(
                                            &settings,
                                            &api_key,
                                            &png_bytes,
                                            &lobby_names,
                                            &matched_keywords,
                                            &snippet,
                                        ) {
                                            Ok((names, talking, summary, model_used)) => {
                                                identified_names = names;
                                                talking_cue_names = talking;
                                                ai_summary = summary;
                                                provider = model_used;
                                            }
                                            Err(e) => {
                                                ai_summary = format!(
                                                    "Captured {}x{} VRChat frame, AI vision scan failed: {}",
                                                    w, h, e
                                                );
                                                err_msg = Some(e);
                                            }
                                        }
                                    } else {
                                        ai_summary = format!(
                                            "Captured {}x{} VRChat frame (configure Gemini or Custom OpenAI key in Settings to extract nametags).",
                                            w, h
                                        );
                                        err_msg = Some("AI API key / endpoint not configured".to_string());
                                    }
                                }
                                Err(e) => {
                                    ai_summary = format!("VRChat window capture unavailable: {}", e);
                                    err_msg = Some(e);
                                }
                            }

                            let inc = SpeakerTraceIncident {
                                id: Uuid::new_v4().to_string(),
                                timestamp: now_ms,
                                matched_keywords: matched_keywords.clone(),
                                snippet: snippet.clone(),
                                screenshot_path,
                                identified_names: identified_names.clone(),
                                talking_cue_names: talking_cue_names.clone(),
                                ai_summary: ai_summary.clone(),
                                provider,
                                error: err_msg.clone(),
                                world_name: world_name.clone(),
                                location: location.clone(),
                            };

                            let mut c = core.lock().unwrap();
                            let _ = c.db.insert_speaker_trace_incident(&inc);
                            c.cached_speaker_incidents = c.db.list_speaker_trace_incidents(120);
                            let cur_players: Vec<LivePlayer> = c.players.values().cloned().collect();
                            c.cached_speaker_suspects =
                                compute_speaker_suspect_tallies(&c.cached_speaker_incidents, &cur_players);
                            c.db_cache_dirty = true;

                            if !identified_names.is_empty() {
                                let top_hint = c
                                    .cached_speaker_suspects
                                    .first()
                                    .map(|t| {
                                        format!(
                                            "Top narrowed suspect: {} ({}x hits, {}x mic icon)",
                                            t.display_name, t.hit_count, t.talking_badge_hits
                                        )
                                    })
                                    .unwrap_or_default();
                                c.status_message = Some(format!(
                                    "AI Speaker Trace spotted {}: {} | {}",
                                    identified_names.len(),
                                    identified_names.join(", "),
                                    top_hint
                                ));
                                let top_count = c
                                    .cached_speaker_suspects
                                    .first()
                                    .map(|t| t.hit_count)
                                    .unwrap_or(0);
                                let sev = if !talking_cue_names.is_empty() || top_count >= 2 {
                                    Severity::High
                                } else {
                                    Severity::Warning
                                };
                                let top_uid = c
                                    .cached_speaker_suspects
                                    .first()
                                    .and_then(|s| s.user_id.clone());
                                let top_dn = c
                                    .cached_speaker_suspects
                                    .first()
                                    .map(|s| s.display_name.clone());
                                c.emit_alert(
                                    AlertRecord {
                                        id: Uuid::new_v4().to_string(),
                                        timestamp: now_ms,
                                        category: "moderation".to_string(),
                                        severity: sev,
                                        priority: if sev == Severity::High { 1 } else { 2 },
                                        priority_score: compute_priority_score(1, sev, 5),
                                        title: format!(
                                            "AI Speaker Trace: {} nametag(s) near [{}]",
                                            identified_names.len(),
                                            matched_keywords.join(", ")
                                        ),
                                        message: if top_hint.is_empty() {
                                            ai_summary
                                        } else {
                                            format!("{}\n{}", top_hint, ai_summary)
                                        },
                                        user_id: top_uid,
                                        display_name: top_dn,
                                        world_name,
                                        location,
                                        note_preview: Some(format!("Heard: \"{}\"", snippet)),
                                        tags: vec!["SpeakerTrace".to_string(), "AI".to_string()],
                                        evidence: identified_names,
                                        acknowledged: false,
                                    },
                                    false,
                                    None,
                                    None,
                                );
                            } else if let Some(e) = err_msg {
                                c.status_message = Some(format!("AI Speaker Trace: {}", e));
                            } else {
                                c.status_message = Some(
                                    "AI Speaker Trace captured frame (no visible nametags recognized)."
                                        .to_string(),
                                );
                            }
                        }
                        BgCmd::RunWatchlistNameInvestigation { username } => {
                            let dn = username.trim().to_string();
                            if dn.is_empty() {
                                continue;
                            }
                            let (settings, api_key, local_variants) = {
                                let mut c = core.lock().unwrap();
                                c.ai_busy_status =
                                    Some(format!("Investigating variants/occurrences for \"{}\"...", dn));
                                let enc = c.db.get_secret("ai_api_key");
                                let raw_key = enc
                                    .as_deref()
                                    .and_then(|s| win32::dpapi_unprotect(s))
                                    .and_then(|b| String::from_utf8(b).ok())
                                    .or(enc)
                                    .unwrap_or_default();
                                let mut locals: Vec<String> = Vec::new();
                                let mut seen_local: HashSet<String> = HashSet::new();
                                let stem = to_leet_skeleton(&dn);
                                for enc_row in c.db.search_encounters("", 600) {
                                    let is_match = enc_row.display_name.eq_ignore_ascii_case(&dn)
                                        || detection::are_name_variants(&dn, &enc_row.display_name).is_some()
                                        || (!stem.is_empty()
                                            && stem.len() >= 3
                                            && to_leet_skeleton(&enc_row.display_name).contains(&stem));
                                    if is_match && seen_local.insert(enc_row.display_name.to_ascii_lowercase()) {
                                        locals.push(format!(
                                            "{} (encounters: {}, id: {})",
                                            enc_row.display_name,
                                            enc_row.encounter_count,
                                            enc_row.user_id.as_deref().unwrap_or("unknown")
                                        ));
                                    }
                                    if locals.len() >= 25 {
                                        break;
                                    }
                                }
                                (c.settings.clone(), raw_key, locals)
                            };

                            let mut vrc_hits_fmt: Vec<String> = Vec::new();
                            let mut merged_search_hits: Vec<UserSearchHit> = Vec::new();
                            let mut seen_uids: HashSet<String> = HashSet::new();
                            if api.is_authenticated() {
                                for h in api.search_users(&dn).into_iter().take(15) {
                                    if seen_uids.insert(h.id.clone()) {
                                        vrc_hits_fmt.push(format!(
                                            "{} ({}, {})",
                                            h.display_name, h.id, h.trust_rank
                                        ));
                                        merged_search_hits.push(h);
                                    }
                                }
                                let stem = to_leet_skeleton(&dn);
                                if stem.len() >= 4 && !stem.eq_ignore_ascii_case(&dn) {
                                    for h in api.search_users(&stem).into_iter().take(12) {
                                        if seen_uids.insert(h.id.clone()) {
                                            vrc_hits_fmt.push(format!(
                                                "{} ({}, {}) [stem match]",
                                                h.display_name, h.id, h.trust_rank
                                            ));
                                            merged_search_hits.push(h);
                                        }
                                    }
                                }
                            }

                            let ai_res = ai_intel::investigate_watchlist_name_web(
                                &settings,
                                &api_key,
                                &dn,
                                &vrc_hits_fmt,
                                &local_variants,
                            );

                            let mut c = core.lock().unwrap();
                            c.ai_busy_status = None;
                            if !merged_search_hits.is_empty() {
                                c.user_search_results = merged_search_hits;
                            }
                            match ai_res {
                                Ok(rep) => {
                                    c.db.upsert_ai_intel_report(&rep);
                                    c.watchlist_ai_investigation = Some(rep.clone());
                                    c.db_cache_dirty = true;
                                    c.status_message = Some(format!(
                                        "Name Investigation [{}]: {} ({})",
                                        rep.verdict, dn, rep.model
                                    ));
                                }
                                Err(e) => {
                                    let fallback_summary = if !vrc_hits_fmt.is_empty() || !local_variants.is_empty() {
                                        format!(
                                            "AI unavailable ({}). Found {} VRChat API hit(s) and {} local encounter variant(s):\nVRChat: {}\nLocal: {}",
                                            e,
                                            vrc_hits_fmt.len(),
                                            local_variants.len(),
                                            if vrc_hits_fmt.is_empty() { "None (sign in to query VRChat)".to_string() } else { vrc_hits_fmt.join("; ") },
                                            if local_variants.is_empty() { "None".to_string() } else { local_variants.join("; ") }
                                        )
                                    } else {
                                        format!("AI investigation error: {}", e)
                                    };
                                    c.watchlist_ai_investigation = Some(AiIntelReport {
                                        id: Uuid::new_v4().to_string(),
                                        target_key: format!("watch_web:{}", dn.to_ascii_lowercase()),
                                        report_type: "watchlist_web_lookup".to_string(),
                                        target_label: dn,
                                        provider: "local".to_string(),
                                        verdict: if vrc_hits_fmt.is_empty() && local_variants.is_empty() {
                                            "ERROR".to_string()
                                        } else {
                                            "LOCAL_&_VRC_MATCHES".to_string()
                                        },
                                        summary: fallback_summary,
                                        model: "local-scan".to_string(),
                                        findings: vrc_hits_fmt,
                                        matched_variants: local_variants,
                                        sources: Vec::new(),
                                        timestamp: EngineCore::now_ms(),
                                    });
                                    c.status_message = Some(format!("Watchlist Lookup finished ({})", e));
                                }
                            }
                        }
                        BgCmd::RefreshStartupEnv => {
                            let voices = win32::list_tts_voices();
                            let vrc_cfg = vrc_system::read_vrc_config_and_cache();
                            let mut c = core.lock().unwrap();
                            c.tts_voices = voices;
                            c.vrc_config = vrc_cfg;
                            c.analytics_cache = c.db.get_analytics_bundle();
                            c.last_analytics_refresh_ms = EngineCore::now_ms();
                            c.last_vrc_config_refresh_ms = EngineCore::now_ms();
                        }
                        BgCmd::FetchFileAnalysis {
                            file_id,
                            version,
                            qualifier,
                        } => {
                            if let Some(ana) = api.fetch_avatar_bundle_analysis(
                                &file_id,
                                version,
                                qualifier.as_deref(),
                            ) {
                                if let Some(av_name) = ana.avatar_name.as_deref() {
                                    let av_norm = av_name.trim().to_ascii_lowercase();
                                    let size_mb = ana
                                        .file_size_bytes
                                        .map(|b| (b as f64) / (1024.0 * 1024.0));
                                    let mut c = core.lock().unwrap();
                                    let matched: Vec<String> = c
                                        .players
                                        .iter()
                                        .filter(|(_, p)| {
                                            p.current_avatar_name
                                                .as_deref()
                                                .map(|n| n.trim().to_ascii_lowercase() == av_norm)
                                                .unwrap_or(false)
                                        })
                                        .map(|(k, _)| k.clone())
                                        .collect();
                                    for k in matched {
                                        if let Some(p) = c.players.get_mut(&k) {
                                            if p.last_avatar_size_mb.is_none() {
                                                p.last_avatar_size_mb = size_mb;
                                            }
                                            if p.last_avatar_particles.is_none() {
                                                p.last_avatar_particles = ana.particle_systems;
                                            }
                                            if p.last_avatar_audio_sources.is_none() {
                                                p.last_avatar_audio_sources = ana.audio_sources;
                                            }
                                            if let Some(ref perf) = ana.performance_rating {
                                                if !perf.eq_ignore_ascii_case("Unknown")
                                                    && perf.eq_ignore_ascii_case("VeryPoor")
                                                    && p.recent_avatar_notice.is_none()
                                                {
                                                    let tag = format!(
                                                        "Bundle Perf: VeryPoor{}",
                                                        size_mb
                                                            .map(|m| format!(" ({:.1} MB)", m))
                                                            .unwrap_or_default()
                                                    );
                                                    p.recent_avatar_notice = Some(tag);
                                                }
                                            }
                                        }
                                        c.refresh_live_player_intel(&k);
                                    }
                                    if let Some(ref perf) = ana.performance_rating {
                                        let _ = c.db.record_avatar(&AvatarHistoryRecord {
                                            id: format!("bundle-{}-{}", file_id, version),
                                            timestamp: EngineCore::now_ms(),
                                            avatar_id: None,
                                            avatar_name: av_name.to_string(),
                                            author_name: ana.owner_id.clone(),
                                            wearer_display_name: None,
                                            wearer_user_id: None,
                                            size_mb,
                                            particle_systems: ana.particle_systems,
                                            colliders: None,
                                            audio_sources: ana.audio_sources,
                                            perf_rank: Some(perf.clone()),
                                        });
                                    }
                                    c.db_cache_dirty = true;
                                }
                            }
                        }
                        BgCmd::FetchMutualsOnly {
                            user_key,
                            user_id,
                            display_name,
                        } => {
                            let (mf_cnt, mg_cnt, mf, mg) = api.fetch_mutuals_only(&user_id);
                            let mut c = core.lock().unwrap();
                            c.lobby_scan_in_flight.remove(&format!("mut:{}", user_id));
                            if mf_cnt.is_some() || mg_cnt.is_some() {
                                let groups_cur = c
                                    .players
                                    .get(&user_key)
                                    .map(|p| p.groups.clone())
                                    .unwrap_or_default();
                                let _ = c
                                    .db
                                    .save_player_groups_and_mutuals(&user_id, &groups_cur, &mf, &mg);
                                if let Some(p) = c.players.get_mut(&user_key) {
                                    p.mutual_friends_count = mf_cnt;
                                    p.mutual_groups_count = mg_cnt;
                                    p.mutual_friends = mf;
                                    p.mutual_groups = mg;
                                }
                                c.refresh_live_player_intel(&user_key);
                                c.db_cache_dirty = true;
                            } else {
                                let _ = display_name;
                            }
                        }
                    }
                    if let Ok(mut c) = core.lock() {
                        let _ = publisher.publish(&mut c);
                    }
                }
            })
            .ok();
    }

    pub fn spawn_background_loop(&self, ctx: egui::Context) {
        let eng = self.clone();
        std::thread::Builder::new()
            .name("vrc-sentinel-loop".to_string())
            .spawn(move || {
                // Paint Frame 1 immediately from initial snapshot BEFORE initial log catch-up runs.
                eng.publish_snapshot();
                ctx.request_repaint();
                if eng.tick_poll(true) {
                    ctx.request_repaint();
                }
                let mut tick: u64 = 0;
                loop {
                    std::thread::sleep(Duration::from_millis(1000));
                    tick = tick.wrapping_add(1);
                    let check_proc = tick % 5 == 0;
                    let changed = eng.tick_poll(check_proc);

                    if tick % 30 == 0 {
                        let mut c = eng.core.lock().unwrap();
                        if c.settings.auto_status.enabled
                            && c.auth.status == AuthStatus::Authenticated
                            && c.instance.world_id.is_some()
                        {
                            let others = c.players.values().filter(|p| !p.is_local_player).count();
                            let friends_here = c
                                .players
                                .values()
                                .filter(|p| !p.is_local_player && p.is_friend)
                                .count();
                            let is_alone = if c.settings.auto_status.no_friends_mode {
                                friends_here == 0
                            } else {
                                others == 0
                            };
                            let mode = if is_alone { "alone" } else { "normal" };
                            if c.auto_status_current_mode != mode {
                                c.auto_status_current_mode = mode.to_string();
                                let (st, desc) = if is_alone {
                                    (
                                        c.settings.auto_status.alone_status.clone(),
                                        c.settings.auto_status.alone_description.clone(),
                                    )
                                } else {
                                    (
                                        c.settings.auto_status.normal_status.clone(),
                                        c.settings.auto_status.normal_description.clone(),
                                    )
                                };
                                let _ = eng.bg_tx.send(BgCmd::UpdateSelfStatus(st, desc, None, None));
                            }
                        }
                    }

                    // Auto-complete any remaining uncached lobby players smoothly every 15s (zero API calls once lobby is 100% scanned)
                    if tick % 15 == 0
                        && !eng.lobby_scan_active.load(Ordering::Relaxed)
                        && !eng.api.is_offline_mode()
                        && eng.api.cooldown_remaining_secs() == 0
                    {
                        let need_scan = {
                            let c = eng.core.lock().unwrap();
                            c.settings.auto_scan_instance_intel
                                && c.auth.status == AuthStatus::Authenticated
                                && {
                                    let failed = eng.lobby_scan_failed_uids.lock().unwrap();
                                    !collect_lobby_scan_targets(&c.players, &failed, false).is_empty()
                                }
                        };
                        if need_scan {
                            let _ = eng.lobby_scan_tx.send(false);
                        }
                    }

                    // Gentle periodic polling — NEVER floods VRChat API!
                    // (VRChat WebSocket Pipeline already pushes real-time friend online/offline/location events.)
                    if tick % 300 == 0 {
                        let c = eng.core.lock().unwrap();
                        if !c.settings.api_offline_mode
                            && c.auth.status == AuthStatus::Authenticated
                            && eng.api.cooldown_remaining_secs() == 0
                        {
                            if c.settings.vrcx_social_enabled {
                                let _ = eng.bg_tx.send(BgCmd::SyncSocialLite);
                            }
                            if c.settings.online_poll_enabled {
                                let _ = eng.bg_tx.send(BgCmd::PollWatchlistOnline);
                            }
                        }
                    }

                    if changed {
                        ctx.request_repaint();
                    }
                    eng.tick_osc_running_banner();
                }
            })
            .ok();
    }

    /// Sends MagicChatbox-style overhead `/chatbox/input` bubbles displaying `>  >  >`,
    /// optional username, live active module icons (`👂 Ear`, `💬 Chatbox`, `🔍 KW`, `📡 OSC`),
    /// custom status, and optional telemetry while VRChat is running.
    fn tick_osc_running_banner(&self) {
        let perf = self.telemetry.snapshot();
        enum TickerAction {
            None,
            Clear(String, u16),
            Send {
                host: String,
                port: u16,
                msg: String,
            },
        }
        let action = {
            let mut core = self.core.lock().unwrap();
            let host = core.settings.osc_target_host.trim().to_string();
            let port = core.settings.osc_target_port;
            if !core.process.vrchat_running
                || !core.settings.chatbox.osc_running_ticker_enabled
                || host.is_empty()
            {
                core.osc_ticker_was_showing = false;
                TickerAction::None
            } else {
                let ear_active = core.speech_hub.is_speaker_running() || core.settings.chatbox.stt_speaker_enabled;
                let mic_active = core.speech_hub.is_mic_running() || core.settings.chatbox.stt_mic_enabled;
                let chatbox_active = core.ocr_hub.is_running()
                    || core.settings.chatbox.ocr_enabled
                    || core.osc_listener.is_some()
                    || core.settings.osc_chatbox_listener_enabled;
                let keyword_active = core.settings.chatbox.keyword_alerts_enabled
                    && (!core.settings.chatbox.keyword_alert_filters.is_empty()
                        || core.settings.chatbox.stt_moderation_scan);

                let any_sensor_active = ear_active || mic_active || chatbox_active || keyword_active;
                if core.settings.chatbox.osc_ticker_only_when_listening && !any_sensor_active {
                    if core.osc_ticker_was_showing {
                        core.osc_ticker_was_showing = false;
                        TickerAction::Clear(host, port)
                    } else {
                        TickerAction::None
                    }
                } else {
                    let now = EngineCore::now_ms();
                    if now - core.last_manual_osc_sent_ms < 15_000 {
                        TickerAction::None
                    } else {
                        let interval_ms = (core.settings.chatbox.osc_running_ticker_interval_secs.clamp(2, 15) as i64) * 1000;
                        if now - core.osc_ticker_last_sent_ms < interval_ms {
                            TickerAction::None
                        } else {
                            core.osc_ticker_last_sent_ms = now;
                            core.osc_ticker_was_showing = true;
                            let phase = core.osc_ticker_phase;
                            core.osc_ticker_phase = (phase + 1) % 3;

                            let custom_un = core.settings.chatbox.osc_ticker_custom_username.trim().to_string();
                            let auto_un = core
                                .instance
                                .local_display_name
                                .clone()
                                .or_else(|| core.auth.display_name.clone())
                                .unwrap_or_default();
                            let uname_eff = if custom_un.is_empty() { auto_un } else { custom_un };

                            let mut ext_parts: Vec<String> = Vec::new();
                            if core.settings.chatbox.osc_ticker_include_time {
                                ext_parts.push(chrono::Local::now().format("%H:%M").to_string());
                            }
                            if core.settings.chatbox.osc_ticker_include_world {
                                if let Some(wn) = core.instance.world_name.as_deref() {
                                    let short: String = if wn.chars().count() > 20 {
                                        format!("{}…", wn.chars().take(19).collect::<String>())
                                    } else {
                                        wn.to_string()
                                    };
                                    ext_parts.push(short);
                                }
                            }
                            if core.settings.chatbox.osc_running_ticker_include_telemetry {
                                let mut tbits = Vec::new();
                                if let Some(ms) = perf.ping_ms {
                                    tbits.push(format!("{}ms", ms));
                                }
                                let cnt = core.players.len();
                                if cnt > 0 {
                                    tbits.push(format!("{} online", cnt));
                                }
                                if !tbits.is_empty() {
                                    ext_parts.push(tbits.join(" · "));
                                }
                            }
                            let ext_str = ext_parts.join(" · ");

                            let msg = osc::format_osc_overhead_bubble(&osc::OscOverheadStatusInput {
                                phase,
                                animate_chevrons: core.settings.chatbox.osc_ticker_animate_chevrons,
                                title_text: &core.settings.chatbox.osc_running_ticker_text,
                                show_username: core.settings.chatbox.osc_ticker_show_username,
                                username: (!uname_eff.trim().is_empty()).then_some(uname_eff.as_str()),
                                ear_active,
                                mic_active,
                                show_ear_icon: true,
                                chatbox_active,
                                show_chatbox_icon: true,
                                keyword_active,
                                show_keyword_icon: core.settings.chatbox.osc_ticker_show_keyword_icon,
                                osc_active: true,
                                show_osc_icon: core.settings.chatbox.osc_ticker_show_osc_icon,
                                compact_icons: core.settings.chatbox.osc_ticker_compact_icons,
                                custom_status: &core.settings.chatbox.osc_ticker_custom_status,
                                extras_suffix: (!ext_str.is_empty()).then_some(ext_str.as_str()),
                            });
                            TickerAction::Send { host, port, msg }
                        }
                    }
                }
            }
        };
        match action {
            TickerAction::None => {}
            TickerAction::Clear(host, port) => {
                let _ = osc::clear_chatbox_osc(&host, port);
            }
            TickerAction::Send { host, port, msg } => {
                let _ = osc::send_chatbox_osc_ex(&host, port, &msg, true, false);
            }
        }
    }

    pub fn tick_poll(&self, check_proc: bool) -> bool {
        let mut core = self.core.lock().unwrap();
        let (events, is_catchup) = core.watcher.poll();
        let had_events = !events.is_empty();
        if had_events {
            let batched = core.db.begin_batch().is_ok();
            core.handle_log_events(events, is_catchup, &self.bg_tx);
            if batched && core.db.commit_batch().is_err() {
                core.db.rollback_batch();
            }
            core.db_cache_dirty = true;
        }
        core.handle_pipeline_messages();
        core.handle_incoming_osc_chatbox(&self.bg_tx);
        let had_speech = !core.speech_mic_hypothesis.is_empty() || !core.speech_speaker_hypothesis.is_empty();
        core.handle_speech_events(&self.bg_tx);
        core.handle_ocr_events(&self.bg_tx);
        let has_speech_live = core.speech_hub.is_mic_running()
            || core.speech_hub.is_speaker_running()
            || core.ocr_hub.is_running()
            || core.whisper_dl.snapshot().active
            || had_speech;
        if check_proc {
            core.poll_process_once();
        }
        core.execute_reconnect_if_due();
        let telemetry_pid = if core.settings.telemetry_etw_enabled {
            core.process.vrchat_pid
        } else {
            None
        };
        let telemetry_region = core.instance.location.as_deref().and_then(|loc| {
            let idx = loc.find("~region(")?;
            let rest = &loc[idx + 8..];
            let end = rest.find(')')?;
            let reg = rest[..end].trim();
            if reg.is_empty() {
                None
            } else {
                Some(reg.to_string())
            }
        });
        let has_active_overlay = !core.join_banners.is_empty()
            || !core.dispatcher.active_popups.is_empty()
            || core.pending_reconnect.is_some();
        if had_events || check_proc || has_active_overlay || has_speech_live || core.db_cache_dirty {
            let _ = self.publish_snapshot_from_core(&mut core);
        }
        drop(core);
        self.telemetry
            .update_context(telemetry_pid, telemetry_region.as_deref());
        had_events || check_proc || has_active_overlay || has_speech_live || telemetry_pid.is_some()
    }

    fn publish_snapshot_from_core(&self, c: &mut EngineCore) -> Arc<Snapshot> {
        let mut snap = c.snapshot();
        snap.api_offline_mode = self.api.is_offline_mode();
        snap.api_cooldown_secs = self.api.cooldown_remaining_secs();
        snap.api_req_per_min = self.api.requests_in_last_minute();
        snap.api_max_req_per_min = self.api.max_requests_per_minute();
        snap.lobby_scan_active = self.lobby_scan_active.load(Ordering::Relaxed);
        snap.lobby_scan_done = self.lobby_scan_done.load(Ordering::Relaxed);
        snap.lobby_scan_total = self.lobby_scan_total.load(Ordering::Relaxed);
        snap.perf = self.telemetry.snapshot();
        let arc = Arc::new(snap);
        *self.latest_snapshot.lock().unwrap() = Arc::clone(&arc);
        arc
    }

    pub fn publish_snapshot(&self) -> Arc<Snapshot> {
        let mut c = self.core.lock().unwrap();
        self.publish_snapshot_from_core(&mut c)
    }

    /// Lock-free UI snapshot accessor: returns the latest prebuilt `Arc<Snapshot>` without
    /// ever blocking on `EngineCore` while background workers parse logs or touch SQLite.
    pub fn get_snapshot_arc(&self) -> Arc<Snapshot> {
        self.latest_snapshot.lock().unwrap().clone()
    }

    pub fn get_snapshot(&self) -> Snapshot {
        (*self.get_snapshot_arc()).clone()
    }

    // ---- Notes & Custom Tags & Search ----

    pub fn notes_for_entity(
        &self,
        entity_type: NoteEntityType,
        entity_id: Option<&str>,
        entity_name: Option<&str>,
    ) -> Vec<PersistentNote> {
        self.core
            .lock()
            .unwrap()
            .db
            .notes_for_entity(entity_type, entity_id, entity_name)
    }

    pub fn notes_for_user(
        &self,
        user_id: Option<&str>,
        user_key: Option<&str>,
        display_name: Option<&str>,
    ) -> Vec<PersistentNote> {
        self.core
            .lock()
            .unwrap()
            .db
            .notes_for_user(user_id, user_key, display_name)
    }

    pub fn list_notes(&self, query: &str, filter: Option<NoteEntityType>) -> Vec<PersistentNote> {
        self.core.lock().unwrap().db.list_notes(query, filter, 500)
    }

    pub fn save_note(
        &self,
        id: Option<&str>,
        entity_type: NoteEntityType,
        entity_id: &str,
        entity_name: &str,
        category_tag: &str,
        severity: Severity,
        content: &str,
        pinned: bool,
        show_on_join: bool,
    ) {
        let mut core = self.core.lock().unwrap();
        if core
            .db
            .upsert_note(
                id,
                entity_type,
                entity_id,
                entity_name,
                category_tag,
                severity,
                content,
                pinned,
                show_on_join,
            )
            .is_ok()
        {
            core.refresh_all_live_notes();
            core.status_message = Some(format!("Saved persistent note for {}", entity_name));
        }
        let _ = self.publish_snapshot_from_core(&mut core);
    }

    pub fn delete_note(&self, id: &str) {
        let mut core = self.core.lock().unwrap();
        if core.db.delete_note(id).unwrap_or(false) {
            core.refresh_all_live_notes();
            core.status_message = Some("Deleted persistent note".to_string());
        }
        let _ = self.publish_snapshot_from_core(&mut core);
    }

    pub fn set_encounter_note(&self, user_key: &str, user_id: Option<&str>, display_name: &str, note: &str) {
        let mut core = self.core.lock().unwrap();
        let _ = core.db.set_encounter_note(user_key, user_id, display_name, note);
        core.refresh_all_live_notes();
        core.status_message = Some(format!("Saved persistent encounter note for {}", display_name));
        let _ = self.publish_snapshot_from_core(&mut core);
    }

    pub fn upsert_custom_tag(&self, tag: CustomTag) {
        let mut core = self.core.lock().unwrap();
        let _ = core.db.upsert_custom_tag(tag);
        core.refresh_all_live_notes();
        let _ = self.publish_snapshot_from_core(&mut core);
    }

    pub fn delete_custom_tag(&self, id: &str) {
        let mut core = self.core.lock().unwrap();
        core.db.delete_custom_tag(id);
        core.refresh_all_live_notes();
        let _ = self.publish_snapshot_from_core(&mut core);
    }

    pub fn attach_entity_tag(
        &self,
        entity_type: NoteEntityType,
        entity_id: &str,
        entity_name: &str,
        tag_name: &str,
        color: &str,
    ) {
        let mut core = self.core.lock().unwrap();
        let _ = core
            .db
            .add_entity_tag(entity_type, entity_id, entity_name, tag_name, color);
        core.refresh_all_live_notes();
        core.status_message = Some(format!("Tagged {} with {}", entity_name, tag_name));
        let _ = self.publish_snapshot_from_core(&mut core);
    }

    pub fn detach_entity_tag(&self, entity_type: NoteEntityType, entity_id: &str, tag_name: &str) {
        let mut core = self.core.lock().unwrap();
        core.db.remove_entity_tag(entity_type, entity_id, tag_name);
        core.refresh_all_live_notes();
        let _ = self.publish_snapshot_from_core(&mut core);
    }

    pub fn list_tags_for_entity(
        &self,
        entity_type: Option<NoteEntityType>,
        entity_id: Option<&str>,
        entity_name: Option<&str>,
    ) -> Vec<EntityTagRecord> {
        self.core
            .lock()
            .unwrap()
            .db
            .list_entity_tags(entity_type, entity_id, entity_name)
    }

    pub fn search_encounters(&self, query: &str) -> Vec<EncounterRecord> {
        self.core.lock().unwrap().db.search_encounters(query, 250)
    }

    pub fn co_instance_links(&self, user_key: &str, user_id: Option<&str>) -> Vec<CoInstanceLink> {
        self.core
            .lock()
            .unwrap()
            .db
            .get_co_instance_links(user_key, user_id, 30)
    }

    pub fn list_known_groups(&self, query: &str) -> Vec<(PlayerGroupSummary, usize)> {
        self.core.lock().unwrap().db.list_all_known_groups(query)
    }

    pub fn list_cached_group_members(&self, group_id: &str) -> Vec<(String, String, Option<String>)> {
        self.core
            .lock()
            .unwrap()
            .db
            .list_cached_members_of_group(group_id)
    }

    pub fn get_cached_user_intel(
        &self,
        user_id: &str,
    ) -> (Vec<PlayerGroupSummary>, Vec<MutualEntityRef>, Vec<MutualEntityRef>) {
        self.core.lock().unwrap().db.get_cached_player_intel(user_id)
    }

    pub fn list_profile_changes_for(&self, user_id: Option<&str>) -> Vec<ProfileChangeRecord> {
        self.core.lock().unwrap().db.list_profile_changes(user_id, 100)
    }

    pub fn list_instance_history(&self) -> Vec<InstanceHistoryRecord> {
        self.core.lock().unwrap().db.list_instance_history(120)
    }

    pub fn list_instance_participants(&self, instance_history_id: &str) -> Vec<InstanceParticipantRecord> {
        self.core
            .lock()
            .unwrap()
            .db
            .list_instance_participants(instance_history_id, 250)
    }

    pub fn list_action_logs(&self, instance_history_id: Option<&str>) -> Vec<InstanceActionLog> {
        self.core
            .lock()
            .unwrap()
            .db
            .list_action_logs(instance_history_id, 300)
    }

    pub fn list_past_seen_by_instance(
        &self,
        inst_limit: usize,
        per_inst_limit: usize,
    ) -> Vec<(InstanceHistoryRecord, Vec<InstanceParticipantRecord>)> {
        self.core
            .lock()
            .unwrap()
            .db
            .list_past_seen_by_instance(inst_limit, per_inst_limit)
    }

    pub fn list_avatars(&self, query: &str) -> Vec<AvatarHistoryRecord> {
        self.core.lock().unwrap().db.list_avatar_history(query, 250)
    }

    pub fn list_favorites(&self) -> Vec<LocalFavoriteItem> {
        self.core.lock().unwrap().db.list_local_favorites()
    }

    pub fn upsert_favorite(&self, fav: LocalFavoriteItem) {
        let mut core = self.core.lock().unwrap();
        let _ = core.db.upsert_local_favorite(&fav);
        core.status_message = Some(format!("Saved favorite \"{}\"", fav.name));
    }

    pub fn delete_favorite(&self, id: &str) {
        let _ = self.core.lock().unwrap().db.delete_local_favorite(id);
    }

    pub fn upsert_watchlist(&self, entry: WatchlistEntry) {
        let mut core = self.core.lock().unwrap();
        let name = entry.display_name.clone();
        if core.db.upsert_watchlist(entry).is_ok() {
            core.refresh_all_live_notes();
            core.recompute_bot_raid_scores(None, true);
            core.db_cache_dirty = true;
            core.status_message = Some(format!("Saved watchlist entry for {}", name));
        }
        let _ = self.publish_snapshot_from_core(&mut core);
    }

    pub fn delete_watchlist(&self, id: &str) {
        let mut core = self.core.lock().unwrap();
        let _ = core.db.delete_watchlist(id);
        core.refresh_all_live_notes();
        core.recompute_bot_raid_scores(None, true);
        core.db_cache_dirty = true;
        let _ = self.publish_snapshot_from_core(&mut core);
    }

    /// Removes previously auto-generated Bot/Raid watchlist entries (tagged `AutoDetected` /
    /// `AutoWatchlist` / `PreSpawn` or auto note `"Bot/Raid score ..."`) without touching manual flags or user notes.
    pub fn clear_auto_botraid_watchlist(&self) -> usize {
        let mut core = self.core.lock().unwrap();
        let list = core.db.list_watchlist();
        let mut removed = 0usize;
        for w in list {
            let has_botraid = w.tags.iter().any(|t| t.eq_ignore_ascii_case("BotRaid"));
            let is_auto_tag = w.tags.iter().any(|t| {
                t.eq_ignore_ascii_case("AutoDetected")
                    || t.eq_ignore_ascii_case("AutoWatchlist")
                    || t.eq_ignore_ascii_case("PreSpawn")
            });
            let is_auto_note = w.notes.starts_with("Bot/Raid score ")
                || w.notes.starts_with("Auto-flagged suspected Bot/Raid");
            if has_botraid && (is_auto_tag || is_auto_note) {
                if core.db.delete_watchlist(&w.id).is_ok() {
                    removed += 1;
                }
            }
        }
        core.refresh_all_live_notes();
        core.recompute_bot_raid_scores(None, true);
        core.db_cache_dirty = true;
        core.status_message = Some(format!(
            "Purged {} auto-generated [BotRaid] watchlist entries (manual flags & notes kept).",
            removed
        ));
        let _ = self.publish_snapshot_from_core(&mut core);
        removed
    }

    pub fn upsert_subscription(&self, sub: WatchlistSubscription) {
        let mut core = self.core.lock().unwrap();
        let _ = core.db.upsert_watchlist_subscription(sub);
        core.db_cache_dirty = true;
        let _ = self.publish_snapshot_from_core(&mut core);
    }

    pub fn delete_subscription(&self, id: &str) {
        let mut core = self.core.lock().unwrap();
        core.db.delete_watchlist_subscription(id);
        core.db_cache_dirty = true;
        let _ = self.publish_snapshot_from_core(&mut core);
    }

    pub fn sync_subscription_now(&self, id: &str) {
        let _ = self.bg_tx.send(BgCmd::SyncSubscription(id.to_string()));
    }

    pub fn acknowledge_alert(&self, id: &str) {
        let mut core = self.core.lock().unwrap();
        let _ = core.db.acknowledge_alert(id);
        core.dispatcher.dismiss_popup(id);
        core.db_cache_dirty = true;
        let _ = self.publish_snapshot_from_core(&mut core);
    }

    pub fn acknowledge_all_alerts(&self) {
        let mut core = self.core.lock().unwrap();
        let _ = core.db.acknowledge_all_alerts();
        core.dispatcher.active_popups.clear();
        core.dispatcher.silence_tts();
        core.db_cache_dirty = true;
    }

    pub fn dismiss_popup(&self, alert_id: &str) {
        self.core.lock().unwrap().dispatcher.dismiss_popup(alert_id);
    }

    pub fn dismiss_join_banner(&self, id: &str) {
        self.core.lock().unwrap().join_banners.retain(|b| b.id != id);
    }

    pub fn update_settings(&self, next: AppSettings) {
        let mut core = self.core.lock().unwrap();
        let listener_changed = core.settings.osc_chatbox_listener_enabled != next.osc_chatbox_listener_enabled
            || core.settings.osc_chatbox_listener_port != next.osc_chatbox_listener_port;
        let stt_cfg_changed = core.settings.chatbox.stt_locale != next.chatbox.stt_locale
            || core.settings.chatbox.stt_engine != next.chatbox.stt_engine
            || core.settings.chatbox.whisper_model_id != next.chatbox.whisper_model_id
            || core.settings.chatbox.whisper_translate_to_en != next.chatbox.whisper_translate_to_en
            || core.settings.chatbox.whisper_vad_threshold != next.chatbox.whisper_vad_threshold
            || core.settings.chatbox.whisper_silence_ms != next.chatbox.whisper_silence_ms
            || core.settings.chatbox.whisper_threads != next.chatbox.whisper_threads
            || core.settings.chatbox.stt_mic_device_id != next.chatbox.stt_mic_device_id
            || core.settings.chatbox.stt_speaker_device_id != next.chatbox.stt_speaker_device_id;
        let mic_changed = core.settings.chatbox.stt_mic_enabled != next.chatbox.stt_mic_enabled
            || (next.chatbox.stt_mic_enabled && stt_cfg_changed);
        let speaker_changed =
            core.settings.chatbox.stt_speaker_enabled != next.chatbox.stt_speaker_enabled
                || (next.chatbox.stt_speaker_enabled && stt_cfg_changed);
        let offline_changed = core.settings.api_offline_mode != next.api_offline_mode;
        let ticker_turned_off = core.settings.chatbox.osc_running_ticker_enabled
            && !next.chatbox.osc_running_ticker_enabled
            && core.process.vrchat_running
            && !next.osc_target_host.trim().is_empty();
        let mut next_eff = next.clone();
        if !next_eff.chatbox.allow_mic_capture {
            next_eff.chatbox.stt_mic_enabled = false;
            next_eff.chatbox.stt_auto_send_mic_osc = false;
        }
        if next_eff.remote_web_enabled && next_eff.remote_web_token.trim().is_empty() {
            next_eff.remote_web_token = Uuid::new_v4().simple().to_string();
        }
        let _ = core.db.save_settings(&next_eff);
        core.watcher.set_log_dir(PathBuf::from(&next_eff.vrc_log_dir));
        core.settings = next_eff.clone();
        self.api.set_offline_mode(next.api_offline_mode);
        self.api.set_rate_limits(
            next.api_rate_limit_ms,
            next.api_max_req_per_min as usize,
        );
        if offline_changed {
            if next.api_offline_mode {
                core.status_message = Some(
                    "Local-Log-Only Mode ON — all VRChat API & WebSocket calls stopped."
                        .to_string(),
                );
            } else {
                if core.auth.status == AuthStatus::Authenticated {
                    let tx = core.pipeline_tx.clone();
                    self.api.start_pipeline(tx);
                } else {
                    let _ = self.bg_tx.send(BgCmd::RestoreSession);
                }
                core.status_message = Some("Safe Throttled VRChat API Mode resumed.".to_string());
            }
        }
        if listener_changed {
            if let Some(old) = core.osc_listener.take() {
                old.stop();
            }
            core.osc_rx = None;
            if next.osc_chatbox_listener_enabled {
                let (tx, rx) = mpsc::channel();
                if let Ok(lst) = OscChatboxListener::start(next.osc_chatbox_listener_port, tx) {
                    core.osc_listener = Some(lst);
                    core.osc_rx = Some(rx);
                }
            }
        }
        let scfg = speech_cfg_from_settings(&next_eff);
        if !next_eff.chatbox.allow_mic_capture {
            core.speech_hub.stop_mic();
            core.speech_mic_hypothesis.clear();
        } else if mic_changed {
            if next_eff.chatbox.stt_mic_enabled {
                core.speech_hub.start_mic(&scfg);
            } else {
                core.speech_hub.stop_mic();
                core.speech_mic_hypothesis.clear();
            }
        }
        if speaker_changed {
            if next.chatbox.stt_speaker_enabled {
                core.speech_hub.start_speaker(&scfg);
            } else {
                core.speech_hub.stop_speaker();
            }
        }
        core.sync_priority();
        core.refresh_all_live_notes();
        core.recompute_bot_raid_scores(None, true);
        core.osc_ticker_last_sent_ms = 0;
        core.db_cache_dirty = true;
        core.status_message = Some("Settings saved".to_string());
        let _ = self.publish_snapshot_from_core(&mut core);
        drop(core);
        if ticker_turned_off {
            let _ = osc::clear_chatbox_osc(&next_eff.osc_target_host, next_eff.osc_target_port);
        }
        self.sync_remote_web_server();
    }

    pub fn trust_ignore_user(&self, user_id: Option<&str>, display_name: &str) {
        let mut core = self.core.lock().unwrap();
        let mut s = core.settings.clone();
        if let Some(uid) = user_id {
            if !s.trusted_user_ids.iter().any(|u| u.eq_ignore_ascii_case(uid)) {
                s.trusted_user_ids.push(uid.to_string());
            }
        }
        if !s
            .trusted_display_names
            .iter()
            .any(|n| n.eq_ignore_ascii_case(display_name))
        {
            s.trusted_display_names.push(display_name.to_string());
        }
        let _ = core.db.save_settings(&s);
        core.settings = s;
        core.db.acknowledge_alerts_for_user(user_id, display_name);
        core.refresh_all_live_notes();
        core.db_cache_dirty = true;
        core.status_message = Some(format!("Trusted / muted alerts for {}", display_name));
        let _ = self.publish_snapshot_from_core(&mut core);
    }

    pub fn untrust_user(&self, user_id: Option<&str>, display_name: &str) {
        let mut core = self.core.lock().unwrap();
        let mut s = core.settings.clone();
        if let Some(uid) = user_id {
            s.trusted_user_ids.retain(|u| !u.eq_ignore_ascii_case(uid));
        }
        s.trusted_display_names
            .retain(|n| !n.eq_ignore_ascii_case(display_name));
        let _ = core.db.save_settings(&s);
        core.settings = s;
        core.refresh_all_live_notes();
        core.db_cache_dirty = true;
        core.status_message = Some(format!("Removed trust exemption for {}", display_name));
        let _ = self.publish_snapshot_from_core(&mut core);
    }

    pub fn upsert_automod_rule(&self, rule: AutoModRule) {
        let mut core = self.core.lock().unwrap();
        core.db.upsert_automod_rule(rule);
        core.cached_automod_rules = core.db.list_automod_rules();
        core.db_cache_dirty = true;
        let _ = self.publish_snapshot_from_core(&mut core);
    }

    pub fn delete_automod_rule(&self, id: &str) {
        let mut core = self.core.lock().unwrap();
        core.db.delete_automod_rule(id);
        core.cached_automod_rules = core.db.list_automod_rules();
        core.db_cache_dirty = true;
        let _ = self.publish_snapshot_from_core(&mut core);
    }

    pub fn ack_moderation_incident(&self, id: &str) {
        let mut core = self.core.lock().unwrap();
        core.db.ack_moderation_incident(id);
        core.db_cache_dirty = true;
        let _ = self.publish_snapshot_from_core(&mut core);
    }

    pub fn clear_database(&self, keep_auth: bool, keep_settings: bool) {
        let mut core = self.core.lock().unwrap();
        let res = core.db.clear_entire_database(keep_auth, keep_settings);
        core.refresh_all_live_notes();
        core.db_cache_dirty = true;
        core.status_message = Some(match res {
            Ok(n) => format!("Cleared local database ({} rows wiped).", n),
            Err(e) => format!("Clear database failed: {}", e),
        });
        let _ = self.publish_snapshot_from_core(&mut core);
    }

    pub fn clear_alerts_only(&self) {
        let mut core = self.core.lock().unwrap();
        match core.db.clear_alerts_only() {
            Ok(n) => {
                core.cached_alerts.clear();
                core.db_cache_dirty = true;
                core.status_message = Some(format!("Cleared {} alert record(s).", n));
            }
            Err(e) => {
                core.status_message = Some(format!("Failed to clear alerts: {}", e));
            }
        }
        let _ = self.publish_snapshot_from_core(&mut core);
    }

    pub fn trigger_speaker_trace_now(&self, snippet: String, keywords: Vec<String>) {
        let (wn, loc, lobby_names) = {
            let mut c = self.core.lock().unwrap();
            c.status_message = Some("Capturing VRChat frame for AI nametag speaker trace...".to_string());
            let names: Vec<String> = c
                .players
                .values()
                .filter(|p| !p.is_local_player)
                .map(|p| p.display_name.clone())
                .collect();
            (c.instance.world_name.clone(), c.instance.location.clone(), names)
        };
        let _ = self.bg_tx.send(BgCmd::RunSpeakerTraceCapture {
            matched_keywords: keywords,
            snippet,
            world_name: wn,
            location: loc,
            lobby_names,
        });
    }

    pub fn clear_speaker_traces(&self) {
        let mut core = self.core.lock().unwrap();
        core.db.clear_speaker_trace_incidents();
        core.cached_speaker_incidents.clear();
        core.cached_speaker_suspects.clear();
        core.db_cache_dirty = true;
        core.status_message = Some("Cleared AI speaker trace history.".to_string());
    }

    pub fn investigate_watchlist_username(&self, username: String) {
        let _ = self.bg_tx.send(BgCmd::RunWatchlistNameInvestigation { username });
    }

    pub fn save_field_mod_report(&self, report: FieldModReport) {
        let mut core = self.core.lock().unwrap();
        match core.db.insert_field_mod_report(&report) {
            Ok(_) => {
                core.cached_field_mod_reports = core.db.list_field_mod_reports(300);
                core.db_cache_dirty = true;
                core.status_message = Some(format!(
                    "Saved Field Report [{}] for {} ({})",
                    report.format_codes_only(),
                    report.target_display_name,
                    report.day_key
                ));
            }
            Err(e) => {
                core.status_message = Some(format!("Failed to save report: {}", e));
            }
        }
    }

    pub fn delete_field_mod_report(&self, id: &str) {
        let mut core = self.core.lock().unwrap();
        let _ = core.db.delete_field_mod_report(id);
        core.cached_field_mod_reports = core.db.list_field_mod_reports(300);
        core.db_cache_dirty = true;
    }

    pub fn import_electron_db_now(&self) -> Result<ImportSummary, String> {
        let appdata = std::env::var("APPDATA").map_err(|_| "APPDATA not set".to_string())?;
        let legacy = PathBuf::from(appdata).join("vrc-sentinel").join("sentinel.sqlite3");
        let mut core = self.core.lock().unwrap();
        let sum = core.db.import_from_electron_sentinel_readonly(&legacy)?;
        core.refresh_all_live_notes();
        core.status_message = Some(format!(
            "Read-only import: {} notes, {} encounters, {} watchlists, {} instances.",
            sum.notes_imported, sum.encounters_imported, sum.watchlist_imported, sum.instances_imported
        ));
        Ok(sum)
    }

    pub fn import_vrcx_db_now(&self) -> Result<ImportSummary, String> {
        let appdata = std::env::var("APPDATA").map_err(|_| "APPDATA not set".to_string())?;
        let vrcx = PathBuf::from(appdata).join("VRCX").join("VRCX.sqlite3");
        let mut core = self.core.lock().unwrap();
        let sum = core.db.import_from_vrcx_readonly(&vrcx)?;
        core.refresh_all_live_notes();
        core.status_message = Some(format!(
            "VRCX read-only import: {} encounters, {} memos/notes, {} favorites.",
            sum.encounters_imported, sum.notes_imported, sum.favorites_imported
        ));
        Ok(sum)
    }

    pub fn export_vrcwatch_json(&self, selected: Option<HashSet<String>>) -> String {
        let mut core = self.core.lock().unwrap();
        let author = core.auth.display_name.clone();
        let share = core
            .db
            .export_vrcwatch("Angel Vision Export", selected.as_ref(), author.as_deref());
        serde_json::to_string_pretty(&share).unwrap_or_default()
    }

    pub fn import_vrcwatch_json(&self, raw: &str, mode: &str) -> Result<(usize, usize), String> {
        let mut core = self.core.lock().unwrap();
        let res = core.db.import_vrcwatch(raw, mode)?;
        core.refresh_all_live_notes();
        core.status_message = Some(format!(
            "Imported {} watchlist entries and {} persistent notes.",
            res.0, res.1
        ));
        Ok(res)
    }

    // ---- OSC & Chatpad ----

    pub fn send_osc_chatbox(&self, msg: &str) {
        let should_translate = {
            let mut c = self.core.lock().unwrap();
            c.last_manual_osc_sent_ms = EngineCore::now_ms();
            c.settings.chatbox.translate_outbound_enabled && !msg.trim().is_empty()
        };
        if should_translate {
            let _ = self.bg_tx.send(BgCmd::TranslateAndSendOsc {
                raw_text: msg.trim().to_string(),
            });
            return;
        }
        let (host, port, immediate, play_sfx, world_name, loc, uid, dn) = {
            let core = self.core.lock().unwrap();
            (
                core.settings.osc_target_host.clone(),
                core.settings.osc_target_port,
                core.settings.chatbox.osc_chatbox_immediate,
                core.settings.chatbox.osc_chatbox_send_sfx,
                core.instance.world_name.clone(),
                core.instance.location.clone(),
                core.instance.local_user_id.clone(),
                core.instance
                    .local_display_name
                    .clone()
                    .unwrap_or_else(|| "You".to_string()),
            )
        };
        let mut core = self.core.lock().unwrap();
        if msg.trim().is_empty() {
            match osc::clear_chatbox_osc(&host, port) {
                Ok(_) => core.status_message = Some("Cleared VRChat OSC chatbox".to_string()),
                Err(e) => core.status_message = Some(format!("OSC clear error: {}", e)),
            }
            return;
        }
        match osc::send_chatbox_osc_ex(&host, port, msg, immediate, play_sfx) {
            Ok(_) => {
                core.db.record_chat_message(&ChatMessageRecord {
                    id: Uuid::new_v4().to_string(),
                    timestamp: EngineCore::now_ms(),
                    user_key: "local_self".to_string(),
                    user_id: uid,
                    display_name: dn,
                    message: msg.to_string(),
                    source: "osc_chatbox_out".to_string(),
                    world_name,
                    location: loc,
                    moderation_flagged: false,
                    outgoing: true,
                });
                core.db_cache_dirty = true;
                core.status_message = Some("Sent OSC /chatbox/input message".to_string());
            }
            Err(e) => core.status_message = Some(format!("OSC error: {}", e)),
        }
    }

    pub fn send_osc_param(&self, param: &str, value_type: &str, bool_val: bool, num_val: f32) {
        let (host, port) = {
            let core = self.core.lock().unwrap();
            (core.settings.osc_target_host.clone(), core.settings.osc_target_port)
        };
        let mut core = self.core.lock().unwrap();
        match osc::send_param_osc(&host, port, param, value_type, bool_val, num_val) {
            Ok(_) => core.status_message = Some(format!("Sent OSC /avatar/parameters/{}", param)),
            Err(e) => core.status_message = Some(format!("OSC error: {}", e)),
        }
    }

    // ---- Async VRChat API Actions ----

    pub fn login(&self, user: String, pass: String) {
        let _ = self.bg_tx.send(BgCmd::Login(user, pass));
    }
    pub fn verify_2fa(&self, method: String, code: String) {
        let _ = self.bg_tx.send(BgCmd::Verify2FA(method, code));
    }
    pub fn logout(&self) {
        let _ = self.bg_tx.send(BgCmd::Logout);
    }
    pub fn enrich_player_now(&self, uid: String, name: String) {
        let _ = self.bg_tx.send(BgCmd::EnrichPlayer {
            user_id: uid,
            display_name: name,
            force: true,
        });
    }
    pub fn scan_lobby_profiles(&self) {
        self.lobby_scan_failed_uids.lock().unwrap().clear();
        if self.lobby_scan_active.load(Ordering::Relaxed) {
            self.lobby_scan_rescan.store(true, Ordering::SeqCst);
        } else {
            let _ = self.lobby_scan_tx.send(false);
        }
    }
    pub fn poll_watchlist_online_now(&self) {
        let _ = self.bg_tx.send(BgCmd::PollWatchlistOnline);
    }
    pub fn sync_social_now(&self) {
        let _ = self.bg_tx.send(BgCmd::SyncSocialNow);
    }
    pub fn sync_group_intel(&self, gid: String) {
        let _ = self.bg_tx.send(BgCmd::SyncGroupIntel(gid));
    }
    pub fn scan_group_members(&self, gid: String, limit: usize) {
        let _ = self.bg_tx.send(BgCmd::ScanGroupMembers(gid, limit));
    }
    pub fn kick_group_member(&self, gid: String, uid: String, dn: String) {
        let _ = self.bg_tx.send(BgCmd::GroupKick(gid, uid, dn));
    }
    pub fn ban_group_member(&self, gid: String, uid: String, dn: String) {
        let _ = self.bg_tx.send(BgCmd::GroupBan(gid, uid, dn));
    }
    pub fn unban_group_member(&self, gid: String, uid: String, dn: String) {
        let _ = self.bg_tx.send(BgCmd::GroupUnban(gid, uid, dn));
    }
    pub fn send_group_announcement(&self, gid: String, title: String, text: String, notify: bool) {
        let _ = self.bg_tx.send(BgCmd::GroupAnnouncement(gid, title, text, notify));
    }
    pub fn close_instance(&self, wid: String, iid: String) {
        let _ = self.bg_tx.send(BgCmd::CloseInstance(wid, iid));
    }

    pub fn set_group_join_state(&self, gid: String, join_state: String) {
        let _ = self.bg_tx.send(BgCmd::SetGroupJoinState(gid, join_state));
    }

    pub fn refresh_group_join_requests(&self, gid: String) {
        let _ = self.bg_tx.send(BgCmd::RefreshGroupJoinRequests(gid));
    }

    pub fn respond_group_join_requests_batch(
        &self,
        group_id: String,
        targets: Vec<(String, String)>,
        accept: bool,
    ) {
        if targets.is_empty() {
            return;
        }
        let _ = self.bg_tx.send(BgCmd::RespondGroupJoinRequestsBatch {
            group_id,
            targets,
            accept,
        });
    }

    pub fn batch_ban_group_members(&self, group_id: String, targets: Vec<(String, String)>) {
        if targets.is_empty() {
            return;
        }
        let _ = self.bg_tx.send(BgCmd::BatchBanGroupMembers { group_id, targets });
    }

    pub fn emergency_close_and_reopen_safe_instance(
        &self,
        group_id: String,
        world_id: String,
        old_instance_id: Option<String>,
        group_access: String,
        region: String,
        age_gate: bool,
        lock_group: bool,
        announce: bool,
    ) {
        let _ = self.bg_tx.send(BgCmd::EmergencyCloseAndReopenSafeInstance {
            group_id,
            world_id,
            old_instance_id,
            group_access,
            region,
            age_gate,
            lock_group,
            announce,
        });
    }
    pub fn search_users(&self, q: String) {
        let _ = self.bg_tx.send(BgCmd::SearchUsers(q));
    }
    pub fn search_worlds(&self, q: String) {
        let _ = self.bg_tx.send(BgCmd::SearchWorlds(q));
    }
    pub fn search_groups(&self, q: String) {
        let _ = self.bg_tx.send(BgCmd::SearchGroups(q));
    }
    pub fn search_avtrdb(&self, q: String) {
        let _ = self.bg_tx.send(BgCmd::SearchAvtrDb(q));
    }
    pub fn accept_friend_req(&self, nid: String) {
        let _ = self.bg_tx.send(BgCmd::AcceptFriendReq(nid));
    }
    pub fn hide_notification(&self, nid: String) {
        let _ = self.bg_tx.send(BgCmd::HideNotification(nid));
    }
    pub fn send_invite(&self, uid: String, loc: String) {
        let _ = self.bg_tx.send(BgCmd::SendInvite(uid, loc));
    }
    pub fn send_request_invite(&self, uid: String) {
        let _ = self.bg_tx.send(BgCmd::RequestInvite(uid));
    }
    pub fn self_invite(&self, wid: String, iid: String) {
        let _ = self.bg_tx.send(BgCmd::SelfInvite(wid, iid));
    }
    pub fn send_friend_req(&self, uid: String) {
        let _ = self.bg_tx.send(BgCmd::SendFriendReq(uid));
    }
    pub fn unfriend_user(&self, uid: String) {
        let _ = self.bg_tx.send(BgCmd::UnfriendUser(uid));
    }
    pub fn moderate_player(&self, uid: String, mtype: String) {
        let _ = self.bg_tx.send(BgCmd::ModeratePlayer(uid, mtype));
    }
    pub fn unmoderate_player(&self, uid: String, mtype: String) {
        let _ = self.bg_tx.send(BgCmd::UnmoderatePlayer(uid, mtype));
    }
    pub fn update_self_status(&self, status: String, desc: String, bio: Option<String>, icon: Option<String>) {
        let _ = self.bg_tx.send(BgCmd::UpdateSelfStatus(status, desc, bio, icon));
    }
    pub fn select_avatar(&self, avid: String) {
        let _ = self.bg_tx.send(BgCmd::SelectAvatar(avid));
    }
    pub fn refresh_user_icons(&self) {
        let _ = self.bg_tx.send(BgCmd::RefreshUserIcons);
    }
    pub fn refresh_screenshots(&self) {
        let _ = self.bg_tx.send(BgCmd::RefreshScreenshots);
    }

    // ---- Speech / Audio Hearing & Per-User Shielding & VRCX Actions ----

    pub fn set_speech_mic_active(&self, enable: bool) {
        let mut core = self.core.lock().unwrap();
        if enable && !core.settings.chatbox.allow_mic_capture {
            core.settings.chatbox.stt_mic_enabled = false;
            core.settings.chatbox.stt_auto_send_mic_osc = false;
            core.speech_hub.stop_mic();
            core.speech_mic_hypothesis.clear();
            let s_clone = core.settings.clone();
            let _ = core.db.save_settings(&s_clone);
            core.status_message = Some(
                "Microphone capture is locked OFF (Game Audio Only). Unlock in Settings if needed."
                    .to_string(),
            );
            let _ = self.publish_snapshot_from_core(&mut core);
            return;
        }
        core.settings.chatbox.stt_mic_enabled = enable;
        let s_clone = core.settings.clone();
        let _ = core.db.save_settings(&s_clone);
        let scfg = speech_cfg_from_settings(&s_clone);
        if enable {
            core.speech_hub.start_mic(&scfg);
            core.status_message = Some(format!(
                "Started Microphone Voice Recognition ({})",
                if scfg.engine == "whisper" {
                    format!("Whisper {}", scfg.whisper_model_id)
                } else {
                    "Windows Speech".to_string()
                }
            ));
        } else {
            core.speech_hub.stop_mic();
            core.speech_mic_hypothesis.clear();
            core.status_message = Some("Stopped Microphone Dictation".to_string());
        }
        let _ = self.publish_snapshot_from_core(&mut core);
    }

    pub fn stop_all_audio_capture(&self) {
        let mut core = self.core.lock().unwrap();
        core.settings.chatbox.stt_mic_enabled = false;
        core.settings.chatbox.stt_auto_send_mic_osc = false;
        core.settings.chatbox.stt_speaker_enabled = false;
        core.speech_hub.stop_mic();
        core.speech_hub.stop_speaker();
        core.speech_mic_hypothesis.clear();
        core.speech_speaker_hypothesis.clear();
        let s_clone = core.settings.clone();
        let _ = core.db.save_settings(&s_clone);
        core.status_message =
            Some("Stopped ALL audio capture (Speaker Hearing & Mic off).".to_string());
        let _ = self.publish_snapshot_from_core(&mut core);
    }

    /// Terminates all spawned background workers cleanly when Angel Vision exits.
    pub fn shutdown(&self) {
        let mut core = self.core.lock().unwrap();
        core.speech_hub.stop_mic();
        core.speech_hub.stop_speaker();
        core.ocr_hub.stop();
        if let Some(old) = core.osc_listener.take() {
            old.stop();
        }
        core.osc_rx = None;
    }

    pub fn set_speech_speaker_active(&self, enable: bool) {
        let mut core = self.core.lock().unwrap();
        core.settings.chatbox.stt_speaker_enabled = enable;
        let s_clone = core.settings.clone();
        let _ = core.db.save_settings(&s_clone);
        let scfg = speech_cfg_from_settings(&s_clone);
        if enable {
            core.speech_hub.start_speaker(&scfg);
            core.status_message = Some(format!(
                "Started Lobby Audio Hearing ({})",
                if scfg.engine == "whisper" {
                    format!("Whisper {}", scfg.whisper_model_id)
                } else {
                    "Windows Speech".to_string()
                }
            ));
        } else {
            core.speech_hub.stop_speaker();
            core.status_message = Some("Stopped Lobby Speaker Audio Hearing".to_string());
        }
    }

    pub fn download_whisper_model(&self, model_id: String) {
        let dl = {
            let mut core = self.core.lock().unwrap();
            core.status_message = Some(format!("Downloading Whisper model '{}'...", model_id));
            core.whisper_dl.clone()
        };
        let eng = self.clone();
        dl.start_download(
            model_id,
            Arc::new(move |installed_id| {
                let mut core = eng.core.lock().unwrap();
                core.whisper_models_cache = speech::list_whisper_model_statuses();
                core.whisper_runtime_cache = speech::is_whisper_runtime_installed();
                core.settings.chatbox.stt_engine = "whisper".to_string();
                core.settings.chatbox.whisper_model_id = installed_id.clone();
                let s_clone = core.settings.clone();
                let _ = core.db.save_settings(&s_clone);
                let scfg = speech_cfg_from_settings(&s_clone);
                if core.speech_hub.is_speaker_running() {
                    core.speech_hub.start_speaker(&scfg);
                }
                if core.settings.chatbox.allow_mic_capture && core.speech_hub.is_mic_running() {
                    core.speech_hub.start_mic(&scfg);
                } else {
                    core.speech_hub.stop_mic();
                }
                core.status_message = Some(format!(
                    "Whisper model '{}' installed and activated!",
                    installed_id
                ));
            }),
        );
    }

    pub fn cancel_whisper_download(&self) {
        let core = self.core.lock().unwrap();
        core.whisper_dl.cancel();
    }

    pub fn select_whisper_model(&self, model_id: String) {
        let mut core = self.core.lock().unwrap();
        core.settings.chatbox.stt_engine = "whisper".to_string();
        core.settings.chatbox.whisper_model_id = model_id.clone();
        let s_clone = core.settings.clone();
        let _ = core.db.save_settings(&s_clone);
        let scfg = speech_cfg_from_settings(&s_clone);
        if core.speech_hub.is_speaker_running() {
            core.speech_hub.start_speaker(&scfg);
        }
        if core.settings.chatbox.allow_mic_capture && core.speech_hub.is_mic_running() {
            core.speech_hub.start_mic(&scfg);
        } else {
            core.speech_hub.stop_mic();
        }
        core.status_message = Some(format!("Switched voice engine to Whisper '{}'", model_id));
    }

    pub fn delete_whisper_model(&self, model_id: String) {
        let res = speech::delete_whisper_model_file(&model_id);
        let mut core = self.core.lock().unwrap();
        core.whisper_models_cache = speech::list_whisper_model_statuses();
        core.whisper_runtime_cache = speech::is_whisper_runtime_installed();
        core.status_message = Some(match res {
            Ok(()) => format!("Deleted Whisper model '{}'", model_id),
            Err(e) => e,
        });
    }

    pub fn set_ocr_active(&self, enable: bool) {
        let mut core = self.core.lock().unwrap();
        core.settings.chatbox.ocr_enabled = enable;
        let s_clone = core.settings.clone();
        let _ = core.db.save_settings(&s_clone);
        if enable {
            core.ocr_hub.start();
            core.ocr_last_scan_ms = 0;
            core.status_message = Some(format!(
                "Started Chat OCR ({})",
                core.settings.chatbox.ocr_mode
            ));
        } else {
            core.ocr_hub.stop();
            core.status_message = Some("Stopped Chat OCR".to_string());
        }
    }

    pub fn trigger_ocr_scan_now(&self) {
        let mut core = self.core.lock().unwrap();
        if !core.ocr_hub.is_running() {
            core.ocr_hub.start();
        }
        let mode = core.settings.chatbox.ocr_mode.clone();
        let region = core.settings.chatbox.ocr_scope_region.clone();
        let zoom = core.settings.chatbox.ocr_zoom_factor;
        core.ocr_hub.request_scan_force(&mode, &region, zoom);
        core.status_message = Some(format!("Triggered forced {} OCR scan...", mode));
    }

    pub fn bulk_tag_group_members(
        &self,
        group_id: &str,
        group_name: &str,
        tag_name: &str,
        tag_color: &str,
    ) {
        let mut local_cnt = 0usize;
        let is_auth = {
            let mut core = self.core.lock().unwrap();
            // 1. Tag the group itself so any future member join also shows context
            let _ = core
                .db
                .add_entity_tag(NoteEntityType::Group, group_id, group_name, tag_name, tag_color);
            // 2. Immediately tag all cached members in DB + live lobby members
            let mut targets: HashMap<String, String> = HashMap::new();
            for (uid, dn, _) in core.db.list_cached_members_of_group(group_id) {
                targets.insert(uid, dn);
            }
            for p in core.players.values() {
                if p.groups.iter().any(|g| g.id.eq_ignore_ascii_case(group_id)) {
                    let id = p.user_id.clone().unwrap_or_else(|| p.key.clone());
                    targets.insert(id, p.display_name.clone());
                }
            }
            for r in &core.selected_group_scan_rows {
                if core.settings.selected_group_id.eq_ignore_ascii_case(group_id) {
                    targets.insert(r.user_id.clone(), r.display_name.clone());
                }
            }
            for (uid, dn) in targets {
                if core
                    .db
                    .add_entity_tag(NoteEntityType::User, &uid, &dn, tag_name, tag_color)
                    .is_ok()
                {
                    local_cnt += 1;
                }
            }
            core.refresh_all_live_notes();
            core.db_cache_dirty = true;
            core.status_message = Some(format!(
                "Tagged {} known member(s) of {} with [{}]{}",
                local_cnt,
                group_name,
                tag_name,
                if core.auth.status == AuthStatus::Authenticated {
                    " — syncing full group roster via VRChat API..."
                } else {
                    ""
                }
            ));
            core.auth.status == AuthStatus::Authenticated
        };
        if is_auth {
            let _ = self.bg_tx.send(BgCmd::BulkTagGroupMembers {
                group_id: group_id.to_string(),
                group_name: group_name.to_string(),
                tag_name: tag_name.to_string(),
                tag_color: tag_color.to_string(),
                limit: 300,
            });
        }
    }

    pub fn bulk_watchlist_group_members(
        &self,
        group_id: &str,
        group_name: &str,
        priority: u8,
        severity: Severity,
        tag_name: &str,
    ) {
        let mut local_cnt = 0usize;
        let is_auth = {
            let mut core = self.core.lock().unwrap();
            let now = EngineCore::now_ms();
            let existing = core.db.list_watchlist();
            let mut targets: HashMap<String, String> = HashMap::new();
            for (uid, dn, _) in core.db.list_cached_members_of_group(group_id) {
                targets.insert(uid, dn);
            }
            for p in core.players.values() {
                if p.groups.iter().any(|g| g.id.eq_ignore_ascii_case(group_id)) {
                    let id = p.user_id.clone().unwrap_or_else(|| p.key.clone());
                    targets.insert(id, p.display_name.clone());
                }
            }
            for (uid, dn) in targets {
                if existing.iter().any(|w| {
                    w.entity_type == "user" && w.target_value.eq_ignore_ascii_case(&uid)
                }) {
                    continue;
                }
                let tags = if tag_name.trim().is_empty() {
                    vec![format!("Group: {}", group_name)]
                } else {
                    vec![tag_name.to_string(), format!("Group: {}", group_name)]
                };
                let entry = WatchlistEntry {
                    id: Uuid::new_v4().to_string(),
                    entity_type: "user".to_string(),
                    target_value: uid,
                    display_name: dn,
                    severity,
                    priority,
                    tags,
                    notes: format!("Bulk-watchlisted member of {} ({})", group_name, group_id),
                    alert_on_join: true,
                    alert_on_online: true,
                    alert_on_offline: false,
                    sound_enabled: true,
                    tts_enabled: priority <= 2,
                    silent: false,
                    auto_shield: AutoShieldFlags::default(),
                    last_known_state: "unknown".to_string(),
                    last_known_location: None,
                    last_status_change: None,
                    created_at: now,
                    updated_at: now,
                };
                if core.db.upsert_watchlist(entry).is_ok() {
                    local_cnt += 1;
                }
            }
            core.refresh_all_live_notes();
            core.db_cache_dirty = true;
            core.status_message = Some(format!(
                "Watchlisted {} known member(s) of {}{}",
                local_cnt,
                group_name,
                if core.auth.status == AuthStatus::Authenticated {
                    " — syncing full group roster via VRChat API..."
                } else {
                    ""
                }
            ));
            core.auth.status == AuthStatus::Authenticated
        };
        if is_auth {
            let _ = self.bg_tx.send(BgCmd::BulkWatchlistGroupMembers {
                group_id: group_id.to_string(),
                group_name: group_name.to_string(),
                priority,
                severity,
                tag_name: tag_name.to_string(),
                limit: 300,
            });
        }
    }

    pub fn list_user_shared_instances(
        &self,
        user_key: &str,
        user_id: Option<&str>,
    ) -> Vec<SharedInstanceRecord> {
        self.core
            .lock()
            .unwrap()
            .db
            .list_user_shared_instances(user_key, user_id, 25)
    }

    pub fn get_co_instance_clusters(
        &self,
        user_key: &str,
        user_id: Option<&str>,
    ) -> Vec<CoInstanceCluster> {
        let core = self.core.lock().unwrap();
        let local_uid = core
            .instance
            .local_user_id
            .clone()
            .or_else(|| core.auth.user_id.clone());
        core.db
            .get_co_instance_clusters_for_user(user_key, user_id, 2, local_uid.as_deref())
    }

    /// Computes full WatchlistCardIntel (cached groups, mutuals, associate links, co-instance links,
    /// multi-person clusters, shared instances, notes, tags, encounters) for a Watchlist user card!
    pub fn get_watchlist_card_intel(&self, entry: &WatchlistEntry) -> WatchlistCardIntel {
        let mut core = self.core.lock().unwrap();
        let wl_all = core.db.list_watchlist();
        let local_uid = core
            .instance
            .local_user_id
            .clone()
            .or_else(|| core.auth.user_id.clone());
        core.build_watchlist_card_intel_inner(entry, &wl_all, local_uid.as_deref())
    }

    pub fn toggle_player_shield(&self, uid: &str, mtype: &str, currently_active: bool) {
        if currently_active {
            let _ = self.bg_tx.send(BgCmd::UnmoderatePlayer(uid.to_string(), mtype.to_string()));
        } else {
            let _ = self.bg_tx.send(BgCmd::ModeratePlayer(uid.to_string(), mtype.to_string()));
        }
    }

    /// Manually logs a moderation action taken on a user (e.g. "warn", "kick", "ban") into
    /// SQLite `instance_action_logs` + `moderation_incidents` and refreshes their persistent highlight immediately.
    pub fn record_user_moderation_action(
        &self,
        user_id: Option<String>,
        user_key: Option<String>,
        display_name: String,
        action_type: &str,
        detail: String,
    ) {
        let mut c = self.core.lock().unwrap();
        let now = EngineCore::now_ms();
        let uid_clean = user_id.filter(|s| !s.trim().is_empty());
        let (_, badge_lbl, _, rank) = resolve_mod_action_style(action_type)
            .unwrap_or(("warned", "WARNED", "#facc15", 5));
        let sev = if rank >= 6 {
            Severity::Critical
        } else {
            Severity::High
        };
        let _ = c.db.record_action_log(&InstanceActionLog {
            id: Uuid::new_v4().to_string(),
            instance_history_id: c.current_instance_history_id.clone(),
            timestamp: now,
            category: "moderation".to_string(),
            action_type: action_type.to_string(),
            world_name: c.instance.world_name.clone(),
            location: c.instance.location.clone(),
            actor_user_id: c.instance.local_user_id.clone(),
            actor_display_name: c.instance.local_display_name.clone(),
            target_user_id: uid_clean.clone(),
            target_display_name: Some(display_name.clone()),
            detail: detail.clone(),
            severity: sev,
        });
        c.db.record_moderation_incident(&ModerationIncident {
            id: Uuid::new_v4().to_string(),
            timestamp: now,
            category: format!("mod_{}", action_type),
            category_label: format!("Mod Action: {}", badge_lbl),
            severity: sev,
            user_id: uid_clean.or(user_key),
            display_name: display_name.clone(),
            world_name: c.instance.world_name.clone(),
            source: "moderator_action".to_string(),
            matched_term: badge_lbl.to_string(),
            snippet: detail,
            acknowledged: true,
        });
        c.cached_incidents = c.db.list_moderation_incidents(150);
        let mod_logs = c.db.list_moderation_action_logs(1000);
        c.cached_mod_highlights = build_user_mod_highlights(
            &mod_logs,
            &c.cached_incidents,
            &c.player_moderations,
            &c.selected_group_audits,
        );
        c.db_cache_dirty = true;
        c.status_message = Some(format!("Recorded {} moderation highlight for {}", badge_lbl, display_name));
    }

    pub fn save_shield_override(&self, user_id: &str, display_name: &str, flags: AutoShieldFlags) {
        let mut core = self.core.lock().unwrap();
        core.db.upsert_shield_override(user_id, display_name, &flags);
        core.refresh_all_live_notes();
        core.db_cache_dirty = true;
        core.status_message = Some(format!("Saved auto-shield policy for {}", display_name));
    }

    pub fn refresh_invite_messages(&self, msg_type: &str) {
        let _ = self.bg_tx.send(BgCmd::RefreshInviteMessages(msg_type.to_string()));
    }
    pub fn edit_invite_message(&self, msg_type: &str, slot: i32, message: String) {
        let _ = self.bg_tx.send(BgCmd::EditInviteMessage(msg_type.to_string(), slot, message));
    }
    pub fn refresh_avatar_moderations(&self) {
        let _ = self.bg_tx.send(BgCmd::RefreshAvatarModerations);
    }
    pub fn send_avatar_moderation(&self, avatar_id: &str, mtype: &str) {
        let _ = self.bg_tx.send(BgCmd::SendAvatarModeration(avatar_id.to_string(), mtype.to_string()));
    }
    pub fn delete_avatar_moderation(&self, avatar_id: &str, mtype: &str) {
        let _ = self.bg_tx.send(BgCmd::DeleteAvatarModeration(avatar_id.to_string(), mtype.to_string()));
    }
    pub fn refresh_group_invites_and_blocked(&self) {
        let _ = self.bg_tx.send(BgCmd::RefreshGroupInvitesAndBlocked);
    }
    pub fn accept_group_invite(&self, gid: &str) {
        let _ = self.bg_tx.send(BgCmd::AcceptGroupInvite(gid.to_string()));
    }
    pub fn decline_or_unblock_group(&self, gid: &str) {
        let _ = self.bg_tx.send(BgCmd::DeclineOrUnblockGroup(gid.to_string()));
    }
    pub fn block_group(&self, gid: &str) {
        let _ = self.bg_tx.send(BgCmd::BlockGroup(gid.to_string()));
    }
    pub fn refresh_calendar_events(&self, mode: &str) {
        let _ = self.bg_tx.send(BgCmd::RefreshCalendarEvents(mode.to_string()));
    }
    pub fn follow_calendar_event(&self, gid: &str, eid: &str, follow: bool) {
        let _ = self.bg_tx.send(BgCmd::FollowCalendarEvent(gid.to_string(), eid.to_string(), follow));
    }
    pub fn refresh_moderation_reports(&self) {
        let _ = self.bg_tx.send(BgCmd::RefreshModerationReports);
    }
    pub fn submit_moderation_report(&self, tid: &str, ttype: &str, cat: &str, reason: String) {
        let _ = self.bg_tx.send(BgCmd::SubmitModerationReport(
            tid.to_string(),
            ttype.to_string(),
            cat.to_string(),
            reason,
        ));
    }
    pub fn refresh_user_prints(&self) {
        let _ = self.bg_tx.send(BgCmd::RefreshUserPrints);
    }
    pub fn delete_print(&self, pid: &str) {
        let _ = self.bg_tx.send(BgCmd::DeletePrint(pid.to_string()));
    }
    pub fn refresh_own_avatars(&self) {
        let _ = self.bg_tx.send(BgCmd::RefreshOwnAvatars);
    }

    pub fn save_vrc_config(&self, cfg: VrcConfigSettings) {
        let mut core = self.core.lock().unwrap();
        match vrc_system::write_vrc_config(&cfg) {
            Ok(_) => {
                core.vrc_config = vrc_system::read_vrc_config_and_cache();
                core.status_message = Some("Saved VRChat config.json".to_string());
            }
            Err(e) => core.status_message = Some(format!("Save config.json failed: {}", e)),
        }
    }

    pub fn refresh_vrc_config_now(&self) {
        let mut core = self.core.lock().unwrap();
        core.vrc_config = vrc_system::read_vrc_config_and_cache();
    }

    pub fn sweep_old_vrc_cache_now(&self, days: u64) {
        let mut core = self.core.lock().unwrap();
        match vrc_system::sweep_old_vrc_cache(days) {
            Ok((cnt, bytes)) => {
                core.vrc_config = vrc_system::read_vrc_config_and_cache();
                core.status_message = Some(format!(
                    "Swept {} cache folders ({:.1} MB freed)",
                    cnt,
                    bytes as f64 / (1024.0 * 1024.0)
                ));
            }
            Err(e) => core.status_message = Some(format!("Cache sweep failed: {}", e)),
        }
    }

    pub fn backup_vrchat_registry_to(&self, dest: PathBuf) {
        let mut core = self.core.lock().unwrap();
        core.status_message = Some(match vrc_system::backup_vrchat_registry(&dest) {
            Ok(_) => format!("Exported VRChat registry backup to {}", dest.display()),
            Err(e) => format!("Registry backup failed: {}", e),
        });
    }

    pub fn restore_vrchat_registry_from(&self, src: PathBuf) {
        let mut core = self.core.lock().unwrap();
        core.status_message = Some(match vrc_system::restore_vrchat_registry(&src) {
            Ok(_) => "Restored VRChat registry settings (restart VRChat to apply)".to_string(),
            Err(e) => format!("Registry restore failed: {}", e),
        });
    }

    pub fn launch_world_with_options(&self, wid: &str, iid: Option<&str>) {
        let mut core = self.core.lock().unwrap();
        if let Err(e) = win32::launch_vrchat_uri_with_args(wid, iid, &core.settings) {
            core.status_message = Some(format!("Launch failed: {}", e));
        } else {
            core.status_message = Some(format!("Launching VRChat -> {}", wid));
        }
    }

    pub fn clear_chat_messages_history(&self) {
        let mut core = self.core.lock().unwrap();
        let _ = core.db.clear_chat_messages();
        core.db_cache_dirty = true;
        core.status_message = Some("Cleared voice & chatbox transcript history".to_string());
    }

    pub fn start_device_login(&self) {
        let _ = self.bg_tx.send(BgCmd::StartDeviceLogin);
    }
    pub fn cancel_device_login(&self) {
        let _ = self.bg_tx.send(BgCmd::CancelDeviceLogin);
    }
    pub fn inspect_world(&self, world_id: &str) {
        let _ = self.bg_tx.send(BgCmd::FetchWorldDetail {
            world_id: world_id.to_string(),
            for_current_instance: false,
        });
    }
    pub fn clear_inspected_world(&self) {
        self.core.lock().unwrap().inspected_world = None;
    }
    pub fn refresh_server_status(&self) {
        let _ = self.bg_tx.send(BgCmd::RefreshServerStatus);
    }
    pub fn add_vrc_favorite(&self, fav_type: &str, favorite_id: &str, tag: &str) {
        let _ = self.bg_tx.send(BgCmd::AddVrcFavorite(
            fav_type.to_string(),
            favorite_id.to_string(),
            tag.to_string(),
        ));
    }
    pub fn delete_vrc_favorite(&self, favorite_id: &str) {
        let _ = self.bg_tx.send(BgCmd::DeleteVrcFavorite(favorite_id.to_string()));
    }
    pub fn sync_vrc_user_note(&self, uid: &str, note: &str) {
        let _ = self.bg_tx.send(BgCmd::SetVrcUserNote(uid.to_string(), note.to_string()));
    }

    pub fn set_ai_api_key(&self, raw_key: &str) {
        let mut core = self.core.lock().unwrap();
        let trimmed = raw_key.trim();
        if trimmed.is_empty() {
            core.db.set_secret("ai_api_key", None);
            core.status_message = Some("Cleared stored AI API key".to_string());
        } else {
            let stored = win32::dpapi_protect(trimmed.as_bytes()).unwrap_or_else(|| trimmed.to_string());
            core.db.set_secret("ai_api_key", Some(&stored));
            core.status_message = Some("Saved AI API key securely (Windows DPAPI encrypted)".to_string());
        }
        core.db_cache_dirty = true;
    }

    #[allow(clippy::too_many_arguments)]
    pub fn run_avatar_ai_check(
        &self,
        avatar_name: String,
        avatar_author: Option<String>,
        avatar_id: Option<String>,
        wearer_name: String,
        wearer_uid: Option<String>,
        size_mb: Option<f64>,
        perf_rank: Option<String>,
    ) {
        let _ = self.bg_tx.send(BgCmd::RunAvatarAiCheck {
            avatar_name,
            avatar_author,
            avatar_id,
            wearer_name,
            wearer_uid,
            size_mb,
            perf_rank,
        });
    }

    pub fn run_account_bg_check(&self, user_key: String, user_id: Option<String>, display_name: String) {
        let (age, rank, avi, local_ev) = {
            let core = self.core.lock().unwrap();
            if let Some(p) = core.players.get(&user_key).or_else(|| {
                core.players
                    .values()
                    .find(|p| p.display_name.eq_ignore_ascii_case(&display_name))
            }) {
                let mut ev: Vec<String> = p
                    .alt_pattern_matches
                    .iter()
                    .flat_map(|m| m.reasons.clone())
                    .collect();
                for a in &p.associate_links {
                    ev.push(a.detail.clone());
                }
                if let Some(ref ap) = p.activity_profile {
                    if !ap.peak_days.is_empty() || !ap.peak_hours.is_empty() {
                        ev.push(format!(
                            "Active pattern: days {:?}, hours {:?}",
                            ap.peak_days, ap.peak_hours
                        ));
                    }
                }
                (
                    p.account_age_days,
                    p.trust_rank.clone(),
                    p.current_avatar_name.clone(),
                    ev,
                )
            } else {
                let enc = core
                    .db
                    .get_encounter_by_user_id_or_name(user_id.as_deref(), &display_name);
                let age = enc
                    .as_ref()
                    .and_then(|e| e.account_created_at.as_deref())
                    .and_then(|d| detection::compute_account_age_days(Some(d)));
                (
                    age,
                    enc.as_ref().and_then(|e| e.trust_rank.clone()),
                    enc.as_ref().and_then(|e| e.last_avatar_name.clone()),
                    Vec::new(),
                )
            }
        };
        let _ = self.bg_tx.send(BgCmd::RunAccountBackgroundCheck {
            user_key,
            user_id,
            display_name,
            account_age_days: age,
            trust_rank: rank,
            current_avatar: avi,
            local_evidence: local_ev,
        });
    }

    pub fn list_online_presence(&self, query: &str) -> Vec<OnlinePresenceEntry> {
        self.core
            .lock()
            .unwrap()
            .db
            .list_recent_online_presence(query, 250)
    }

    pub fn get_user_activity_profile(
        &self,
        user_key: &str,
        user_id: Option<&str>,
        display_name: &str,
    ) -> UserActivityProfile {
        self.core
            .lock()
            .unwrap()
            .db
            .get_user_activity_profile(user_key, user_id, display_name)
    }

    pub fn get_multi_place_links(&self, user_key: &str, user_id: Option<&str>) -> Vec<MultiPlaceLink> {
        self.core
            .lock()
            .unwrap()
            .db
            .get_multi_place_links(user_key, user_id, 20)
    }

    pub fn get_user_common_avatars(
        &self,
        user_key: &str,
        user_id: Option<&str>,
        display_name: &str,
    ) -> Vec<UserCommonAvatar> {
        self.core
            .lock()
            .unwrap()
            .db
            .get_user_common_avatars(user_key, user_id, display_name, 12)
    }

    pub fn get_user_last_seen_detail(
        &self,
        user_key: &str,
        user_id: Option<&str>,
        display_name: &str,
    ) -> Option<UserLastSeenDetail> {
        self.core
            .lock()
            .unwrap()
            .db
            .get_user_last_seen_detail(user_key, user_id, display_name)
    }

    pub fn get_cached_profile_detail(&self, user_id: &str) -> Option<CachedUserProfileDetail> {
        self.core.lock().unwrap().db.get_cached_profile_detail(user_id)
    }

    pub fn test_alert_popup(&self) {
        let mut c = self.core.lock().unwrap();
        let now = EngineCore::now_ms();
        let wn = c.instance.world_name.clone();
        let loc = c.instance.location.clone();
        c.emit_alert(
            AlertRecord {
                id: Uuid::new_v4().to_string(),
                timestamp: now,
                category: "system".to_string(),
                severity: Severity::High,
                priority: 1,
                priority_score: 580,
                title: "Test Sentinel Alert & Popup".to_string(),
                message: "Pitch-Black Obsidian Alert HUD, Beep, SAPI TTS & Webhook Pipeline Test.".to_string(),
                user_id: None,
                display_name: Some("Sentinel Diagnostics".to_string()),
                world_name: wn,
                location: loc,
                note_preview: Some("Persistent Note join banners work cleanly!".to_string()),
                tags: vec!["Diagnostics".to_string()],
                evidence: Vec::new(),
                acknowledged: false,
            },
            true,
            None,
            None,
        );
    }

    pub fn cancel_reconnect(&self) {
        self.core.lock().unwrap().pending_reconnect = None;
    }

    pub fn rejoin_last_instance_now(&self) {
        let core = self.core.lock().unwrap();
        if let Some(loc) = &core.last_joinable_location {
            let mut parts = loc.splitn(2, ':');
            let wid = parts.next().unwrap_or("");
            let iid = parts.next();
            let _ = win32::launch_vrchat_uri_with_args(wid, iid, &core.settings);
        }
    }

    pub fn refresh_audio_devices(&self) {
        let _ = self.bg_tx.send(BgCmd::RefreshAudioDevices);
    }

    pub fn send_report_to_discord(&self, title: String, markdown: String) {
        let _ = self.bg_tx.send(BgCmd::SendDiscordReport { title, markdown });
    }

    /// Builds a clean, copy-ready Markdown Incident & Evidence Report for a player
    /// (combining factual profile data, avatar, groups, persistent notes, tags, associates, and recent quotes/actions).
    pub fn build_player_incident_markdown(
        &self,
        user_key: &str,
        user_id: Option<&str>,
        display_name: &str,
    ) -> String {
        let mut c = self.core.lock().unwrap();
        let live = c
            .players
            .values()
            .find(|p| {
                p.key.eq_ignore_ascii_case(user_key)
                    || (user_id.is_some() && p.user_id.as_deref() == user_id)
            })
            .cloned();
        let uid_str = user_id
            .map(|s| s.to_string())
            .or_else(|| live.as_ref().and_then(|p| p.user_id.clone()))
            .unwrap_or_else(|| "Unknown".to_string());
        let rank = live
            .as_ref()
            .and_then(|p| p.trust_rank.clone())
            .unwrap_or_else(|| "Unknown".to_string());
        let age = live
            .as_ref()
            .and_then(|p| p.account_age_days)
            .map(|d| format!("{} days", d))
            .unwrap_or_else(|| "Unknown".to_string());
        let avi = live
            .as_ref()
            .and_then(|p| p.current_avatar_name.clone())
            .unwrap_or_else(|| "Unknown".to_string());
        let world = c
            .instance
            .world_name
            .clone()
            .unwrap_or_else(|| "Unknown".to_string());
        let loc = c
            .instance
            .location
            .clone()
            .unwrap_or_else(|| "Unknown".to_string());
        let notes = c.db.notes_for_user(user_id, Some(user_key), Some(display_name));
        let tags = c
            .db
            .list_entity_tags(Some(NoteEntityType::User), Some(&uid_str), Some(display_name));
        let actions = c.db.list_action_logs(None, 200);
        let chats = c.db.list_chat_messages("", None, 250);

        let mut md = String::new();
        md.push_str(&format!("### Angel Vision — Player Incident Report: `{}`\n", display_name));
        md.push_str(&format!("- **User ID:** `{}`\n", uid_str));
        if uid_str.starts_with("usr_") {
            md.push_str(&format!("- **VRChat Profile:** https://vrchat.com/home/user/{}\n", uid_str));
        }
        md.push_str(&format!("- **Trust Rank / Age:** {} | {}\n", rank, age));
        md.push_str(&format!("- **Current Avatar:** `{}`\n", avi));
        md.push_str(&format!("- **Instance:** {} (`{}`)\n", world, loc));
        md.push_str(&format!(
            "- **Generated:** {}\n",
            chrono::Local::now().format("%Y-%m-%d %H:%M:%S")
        ));

        if !tags.is_empty() {
            let tlist: Vec<String> = tags.iter().map(|t| format!("`{}`", t.tag_name)).collect();
            md.push_str(&format!("- **Tags:** {}\n", tlist.join(", ")));
        }
        if let Some(p) = live {
            if !p.watchlist_matches.is_empty() {
                let wl: Vec<String> = p
                    .watchlist_matches
                    .iter()
                    .map(|w| format!("P{} {} ({})", w.priority, w.display_name, w.severity.label()))
                    .collect();
                md.push_str(&format!("- **Watchlist Matches:** {}\n", wl.join("; ")));
            }
            if !p.groups.is_empty() {
                let gl: Vec<String> = p
                    .groups
                    .iter()
                    .take(10)
                    .map(|g| match &g.short_code {
                        Some(sc) => format!("{} [{}]", g.name, sc),
                        None => g.name.clone(),
                    })
                    .collect();
                md.push_str(&format!("- **Groups ({} total):** {}\n", p.groups.len(), gl.join(", ")));
            }
            if !p.associate_links.is_empty() {
                md.push_str("\n**Known Associate Links:**\n");
                for al in p.associate_links.iter().take(6) {
                    md.push_str(&format!("- {}\n", al.detail));
                }
            }
        }
        if !notes.is_empty() {
            md.push_str("\n**Persistent Notes:**\n");
            for n in notes.iter().take(8) {
                md.push_str(&format!("- [{}] {}\n", n.category_tag, n.content));
            }
        }

        let user_chats: Vec<_> = chats
            .into_iter()
            .filter(|m| {
                m.display_name.eq_ignore_ascii_case(display_name)
                    || (user_id.is_some() && m.user_id.as_deref() == user_id)
            })
            .take(8)
            .collect();
        if !user_chats.is_empty() {
            md.push_str("\n**Recent Captured Chat / OCR / Audio Excerpts:**\n");
            for m in user_chats {
                md.push_str(&format!("- `[{}]` {}\n", m.source, m.message));
            }
        }

        let user_acts: Vec<_> = actions
            .into_iter()
            .filter(|a| {
                a.actor_display_name
                    .as_deref()
                    .map(|n| n.eq_ignore_ascii_case(display_name))
                    .unwrap_or(false)
                    || a.target_display_name
                        .as_deref()
                        .map(|n| n.eq_ignore_ascii_case(display_name))
                        .unwrap_or(false)
            })
            .take(8)
            .collect();
        if !user_acts.is_empty() {
            md.push_str("\n**Recent Instance Events:**\n");
            for a in user_acts {
                md.push_str(&format!("- `{}`: {}\n", a.action_type, a.detail));
            }
        }
        md
    }

    /// Builds a Markdown Moderation Shift Summary for any visited or active instance.
    pub fn build_instance_shift_summary(&self, instance_history_id: &str) -> String {
        let mut c = self.core.lock().unwrap();
        let insts = c.db.list_instance_history(200);
        let Some(inst) = insts.into_iter().find(|i| i.id == instance_history_id) else {
            return "Instance not found.".to_string();
        };
        let parts = c.db.list_instance_participants(instance_history_id, 250);
        let acts = c.db.list_action_logs(Some(instance_history_id), 400);
        let mod_acts: Vec<_> = acts
            .iter()
            .filter(|a| {
                a.category == "moderation"
                    || a.action_type.contains("kick")
                    || a.action_type.contains("ban")
                    || a.action_type.contains("warn")
                    || a.severity >= Severity::Warning
            })
            .collect();
        let mins = inst.duration_seconds / 60;
        let mut md = String::new();
        md.push_str(&format!("### Instance Shift Summary — {}\n", inst.world_name));
        md.push_str(&format!("- **Location:** `{}`\n", inst.location));
        md.push_str(&format!("- **Duration:** {} min | **Peak Players:** {} | **Unique Visitors:** {}\n", mins, inst.peak_players, parts.len()));
        md.push_str(&format!("- **Total Events Logged:** {} | **Moderation / Warning Events:** {}\n", acts.len(), mod_acts.len()));
        if !mod_acts.is_empty() {
            md.push_str("\n**Moderation & Safety Highlights:**\n");
            for a in mod_acts.iter().take(15) {
                md.push_str(&format!("- `{}`: {}\n", a.action_type, a.detail));
            }
        }
        let mut noted_lines: Vec<String> = Vec::new();
        for p in &parts {
            let ns = c.db.notes_for_user(p.user_id.as_deref(), Some(&p.user_key), Some(&p.display_name));
            if let Some(first) = ns.first() {
                noted_lines.push(format!("- **{}** [{}]: {}\n", p.display_name, first.category_tag, first.content));
                if noted_lines.len() >= 10 {
                    break;
                }
            }
        }
        if !noted_lines.is_empty() {
            md.push_str("\n**Noted Visitors Seen:**\n");
            for line in noted_lines {
                md.push_str(&line);
            }
        }
        md
    }

    /// 1-click Watchlists all suspected Bot/Raid Wave accounts currently in the active lobby/burst
    /// and queues VRChat API group/creation probes for any uncached accounts.
    pub fn flag_suspected_raid_wave(&self) -> usize {
        let mut c = self.core.lock().unwrap();
        let bg_tx = self.bg_tx.clone();
        let targets: Vec<(String, Option<String>, String, Vec<String>, u8, bool)> = c
            .players
            .values()
            .filter(|p| {
                !p.is_local_player
                    && !p.is_friend
                    && !p.trusted_ignored
                    && (p.bot_risk_score >= 45 || c.active_raid_wave_keys.contains(&p.key))
            })
            .map(|p| {
                (
                    p.key.clone(),
                    p.user_id.clone(),
                    p.display_name.clone(),
                    p.bot_signals.clone(),
                    p.bot_risk_score.max(75),
                    p.account_created_at.is_none(),
                )
            })
            .collect();
        let mut count = targets.len();
        for (k, uid, dn, sigs, score, needs_probe) in targets {
            c.upsert_bot_watchlist_account(uid.as_deref(), &dn, &sigs, score, &["ManualRaidFlag"]);
            if needs_probe && c.auth.status == AuthStatus::Authenticated && !c.settings.api_offline_mode {
                if c.bot_probe_attempted_keys.insert(k.clone()) {
                    let _ = bg_tx.send(BgCmd::ProbeBotSuspect {
                        player_key: k,
                        user_id: uid,
                        display_name: dn,
                    });
                }
            }
        }
        // Also flag any recent pre-spawn burst suspects not currently in players map
        let pre_spawn: Vec<(String, String)> = c
            .recent_arrival_burst
            .iter()
            .filter(|(_, k, _, _)| c.active_raid_wave_keys.contains(k) && !c.players.contains_key(k))
            .map(|(_, k, dn, _)| (k.clone(), dn.clone()))
            .collect();
        for (k, dn) in pre_spawn {
            count += 1;
            c.upsert_bot_watchlist_account(
                None,
                &dn,
                &["Pre-spawn burst wave suspect".to_string()],
                75,
                &["PreSpawn", "ManualRaidFlag"],
            );
            if c.auth.status == AuthStatus::Authenticated
                && !c.settings.api_offline_mode
                && c.bot_probe_attempted_keys.insert(k.clone())
            {
                let _ = bg_tx.send(BgCmd::ProbeBotSuspect {
                    player_key: k,
                    user_id: None,
                    display_name: dn,
                });
            }
        }
        c.refresh_all_live_notes();
        c.status_message = Some(format!(
            "Flagged {} suspected Bot/Raid accounts to Watchlist & queued group checks.",
            count
        ));
        count
    }

    /// 1-click rate-safe prevention for all currently live recommended kick/bot-raid targets:
    /// optionally hides avatar+mutes, blocks, or group-bans (when active group perms allow).
    pub fn protect_lobby_from_bots(
        &self,
        do_shield: bool,
        do_block: bool,
        do_group_ban: bool,
    ) -> usize {
        let mut c = self.core.lock().unwrap();
        let bg_tx = self.bg_tx.clone();
        let targets: Vec<(String, Option<String>, String, u8, Vec<String>)> = c
            .players
            .values()
            .filter_map(|p| {
                let rec = detection::recommend_moderation_target(p, &c.settings)?;
                if rec.priority <= 1 || p.bot_risk_score >= c.settings.bot_raid_action_threshold.clamp(45, 95) {
                    Some((
                        p.key.clone(),
                        p.user_id.clone(),
                        p.display_name.clone(),
                        p.bot_risk_score.max(75),
                        rec.reasons,
                    ))
                } else {
                    None
                }
            })
            .collect();
        let acted = c.apply_bot_prevention_actions(
            &targets,
            do_shield,
            do_block,
            do_group_ban,
            &bg_tx,
            false,
        );
        c.status_message = Some(if targets.is_empty() {
            "No urgent bot/raid accounts queued for prevention.".to_string()
        } else if acted == 0 {
            format!(
                "{} target(s) identified, but API offline / not signed in or missing group-bans permission.",
                targets.len()
            )
        } else {
            format!("Queued rate-safe protection on {} bot/raid account(s).", acted)
        });
        acted
    }

    pub fn clear_last_disconnected_instance(&self) {
        let mut c = self.core.lock().unwrap();
        c.last_disconnected_instance = None;
        c.recent_left.clear();
        c.status_message = Some("Cleared preserved disconnected instance memory.".to_string());
    }

    pub fn rejoin_disconnected_instance(&self) {
        let core = self.core.lock().unwrap();
        let target_loc = core
            .last_disconnected_instance
            .as_ref()
            .map(|m| m.location.clone())
            .filter(|l| !l.trim().is_empty())
            .or_else(|| core.last_joinable_location.clone());
        if let Some(loc) = target_loc {
            let mut parts = loc.splitn(2, ':');
            let wid = parts.next().unwrap_or("");
            let iid = parts.next();
            let _ = win32::launch_vrchat_uri_with_args(wid, iid, &core.settings);
        }
    }

    pub fn flag_disconnected_lobby_bots(&self) -> usize {
        let mut c = self.core.lock().unwrap();
        let bg_tx = self.bg_tx.clone();
        let Some(mem) = c.last_disconnected_instance.as_ref() else {
            return 0;
        };
        let targets: Vec<(String, Option<String>, String, Vec<String>, u8, bool)> = mem
            .players
            .iter()
            .filter(|p| {
                !p.is_local_player
                    && !p.is_friend
                    && !p.trusted_ignored
                    && (p.bot_risk_score >= 45 || !p.flag_reasons.is_empty())
            })
            .map(|p| {
                (
                    p.key.clone(),
                    p.user_id.clone(),
                    p.display_name.clone(),
                    p.bot_signals.clone(),
                    p.bot_risk_score.max(70),
                    p.account_created_at.is_none(),
                )
            })
            .collect();
        let count = targets.len();
        for (k, uid, dn, sigs, score, needs_probe) in targets {
            c.upsert_bot_watchlist_account(uid.as_deref(), &dn, &sigs, score, &["DisconnectedLobbyFlag"]);
            if needs_probe
                && c.auth.status == AuthStatus::Authenticated
                && !c.settings.api_offline_mode
                && c.bot_probe_attempted_keys.insert(k.clone())
            {
                let _ = bg_tx.send(BgCmd::ProbeBotSuspect {
                    player_key: k,
                    user_id: uid,
                    display_name: dn,
                });
            }
        }
        c.refresh_all_live_notes();
        c.status_message = Some(if count == 0 {
            "No flagged or bot/raid suspects found in disconnected instance memory.".to_string()
        } else {
            format!(
                "Added {} suspects from disconnected instance memory to Watchlist.",
                count
            )
        });
        count
    }

    pub fn ack_keyword_mod_hit(&self, id: &str) {
        let mut c = self.core.lock().unwrap();
        let mut hit_meta: Option<(String, String)> = None;
        if let Some(hit) = c.keyword_mod_hits.iter_mut().find(|h| h.id == id) {
            hit.acknowledged = true;
            hit_meta = Some((hit.display_name.clone(), hit.snippet.clone()));
        }
        if let Some((dn, snip)) = hit_meta {
            let matching_inc_ids: Vec<String> = c
                .cached_incidents
                .iter()
                .filter(|inc| !inc.acknowledged && (inc.display_name == dn || inc.snippet == snip))
                .map(|inc| inc.id.clone())
                .collect();
            for inc_id in matching_inc_ids {
                c.db.ack_moderation_incident(&inc_id);
            }
            c.cached_incidents = c.db.list_moderation_incidents(150);
            c.db_cache_dirty = true;
        }
        let _ = self.publish_snapshot_from_core(&mut c);
    }

    /// Sends an optional discouraging OSC warning + records a persistent `mod_warn`
    /// action and marks the queue item `warned = true` (and optionally acknowledged).
    pub fn warn_from_language_queue(
        &self,
        hit_id: &str,
        send_osc: bool,
        custom_template: Option<&str>,
        ack_after: bool,
    ) {
        let now = EngineCore::now_ms();
        let mut send_args: Option<(String, u16, String, bool, bool)> = None;
        {
            let mut c = self.core.lock().unwrap();
            let Some(idx) = c.keyword_mod_hits.iter().position(|h| h.id == hit_id) else {
                return;
            };
            let (uid, uk, dn, kws, sc, snip) = {
                let hit = &mut c.keyword_mod_hits[idx];
                hit.warned = true;
                hit.warned_at = Some(now);
                if ack_after {
                    hit.acknowledged = true;
                }
                (
                    hit.user_id.clone(),
                    hit.user_key.clone(),
                    hit.display_name.clone(),
                    hit.matched_keywords.clone(),
                    hit.strike_count,
                    hit.snippet.clone(),
                )
            };
            let msg = format_rule_osc_reply(
                custom_template.unwrap_or(""),
                &dn,
                &kws,
                "Language Moderation Queue",
                sc,
            );
            if send_osc && !c.settings.osc_target_host.trim().is_empty() {
                c.last_manual_osc_sent_ms = now;
                send_args = Some((
                    c.settings.osc_target_host.clone(),
                    c.settings.osc_target_port,
                    msg.clone(),
                    c.settings.chatbox.osc_chatbox_immediate,
                    c.settings.chatbox.osc_chatbox_send_sfx,
                ));
            }
            let detail = format!(
                "{} warning on {} ({}): {}",
                if send_osc { "OSC" } else { "Logged" },
                dn,
                kws.join(", "),
                if send_osc { msg.as_str() } else { snip.as_str() }
            );
            let _ = c.db.record_action_log(&InstanceActionLog {
                id: Uuid::new_v4().to_string(),
                instance_history_id: c.current_instance_history_id.clone(),
                timestamp: now,
                category: "moderation".to_string(),
                action_type: "mod_warn".to_string(),
                world_name: c.instance.world_name.clone(),
                location: c.instance.location.clone(),
                actor_user_id: c.instance.local_user_id.clone(),
                actor_display_name: c.instance.local_display_name.clone(),
                target_user_id: uid.clone(),
                target_display_name: Some(dn.clone()),
                detail: detail.clone(),
                severity: Severity::High,
            });
            c.db.record_moderation_incident(&ModerationIncident {
                id: Uuid::new_v4().to_string(),
                timestamp: now,
                category: "mod_warn".to_string(),
                category_label: "Moderation Warning Sent".to_string(),
                severity: Severity::High,
                user_id: uid.or(uk),
                display_name: dn.clone(),
                world_name: c.instance.world_name.clone(),
                source: if send_osc { "osc_warn".to_string() } else { "queue_warn".to_string() },
                matched_term: kws.join(", "),
                snippet: detail,
                acknowledged: ack_after,
            });
            c.cached_incidents = c.db.list_moderation_incidents(150);
            let mod_logs = c.db.list_moderation_action_logs(1000);
            c.cached_mod_highlights = build_user_mod_highlights(
                &mod_logs,
                &c.cached_incidents,
                &c.player_moderations,
                &c.selected_group_audits,
            );
            c.db_cache_dirty = true;
            c.status_message = Some(format!(
                "{} {} (highlight applied{})",
                if send_osc { "Sent OSC warning to" } else { "Logged warning for" },
                dn,
                if ack_after { ", acked" } else { ", click Ack when done" }
            ));
            let _ = self.publish_snapshot_from_core(&mut c);
        }
        if let Some((host, port, msg, imm, sfx)) = send_args {
            let _ = osc::send_chatbox_osc_ex(&host, port, &msg, imm, sfx);
        }
    }

    /// Manually tests simulating the Voicemod / Soundboard hotkey press immediately (used by Settings UI).
    pub fn test_voicemod_hotkey_now(&self, override_combo: Option<&str>) {
        let (combo, isolated) = {
            let c = self.core.lock().unwrap();
            let raw = override_combo
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .unwrap_or(c.settings.rule_hotkey_sfx_combo.trim())
                .to_string();
            (raw, c.isolated_test_mode)
        };
        let res = if isolated {
            win32::parse_hotkey_combo(&combo).map(|p| p.canonical)
        } else {
            win32::simulate_hotkey_press(&combo)
        };
        let mut c = self.core.lock().unwrap();
        match res {
            Ok(canon) => {
                c.last_sfx_hotkey_event = Some((
                    EngineCore::now_ms(),
                    canon.clone(),
                    "Manual Settings Test".to_string(),
                ));
                c.status_message = Some(format!("Simulated Voicemod SFX hotkey: {}", canon));
            }
            Err(e) => {
                c.status_message = Some(format!("Hotkey error: {}", e));
            }
        }
        let _ = self.publish_snapshot_from_core(&mut c);
    }

    pub fn clear_keyword_mod_hits(&self, channel: Option<&str>) {
        let mut c = self.core.lock().unwrap();
        if let Some(ch) = channel {
            c.keyword_mod_hits.retain(|h| h.channel != ch);
        } else {
            c.keyword_mod_hits.clear();
            c.keyword_strikes.clear();
        }
        let _ = self.publish_snapshot_from_core(&mut c);
    }

    pub fn assign_keyword_hit_speaker(
        &self,
        hit_id: &str,
        user_key: String,
        user_id: Option<String>,
        display_name: String,
    ) {
        let mut c = self.core.lock().unwrap();
        let Some((snippet, ts, terms_str, src_lbl, wn)) = c
            .keyword_mod_hits
            .iter()
            .find(|h| h.id == hit_id)
            .map(|h| {
                (
                    h.snippet.clone(),
                    h.timestamp,
                    h.matched_keywords.join(", "),
                    h.source_label.clone(),
                    h.world_name.clone(),
                )
            })
        else {
            return;
        };
        let strikes = c.record_keyword_strike(&user_key, &snippet, ts);
        if let Some(hit) = c.keyword_mod_hits.iter_mut().find(|h| h.id == hit_id) {
            hit.user_key = Some(user_key.clone());
            hit.user_id = user_id.clone();
            hit.display_name = display_name.clone();
            hit.attribution_method = "Manual Moderator Assignment".to_string();
            hit.attribution_confidence = "Confirmed".to_string();
            hit.strike_count = strikes;
        }
        let thresh = c.settings.chatbox.mod_strike_threshold.clamp(1, 10);
        let inc = ModerationIncident {
            id: Uuid::new_v4().to_string(),
            timestamp: ts,
            category: "keyword_assigned".to_string(),
            category_label: format!("Assigned Speaker ({})", src_lbl),
            severity: if strikes >= thresh {
                Severity::Critical
            } else {
                Severity::High
            },
            user_id: user_id.clone(),
            display_name: display_name.clone(),
            world_name: wn,
            source: "manual_assign".to_string(),
            matched_term: terms_str,
            snippet,
            acknowledged: false,
        };
        c.db.record_moderation_incident(&inc);
        c.db_cache_dirty = true;
        c.status_message = Some(format!(
            "Attributed keyword hit to {} (strike {}x/{}x)",
            display_name, strikes, thresh
        ));
        let _ = self.publish_snapshot_from_core(&mut c);
    }

    #[cfg(test)]
    pub fn test_mark_visible_nametag(&self, user_key: &str) {
        let mut c = self.core.lock().unwrap();
        let now = EngineCore::now_ms();
        c.visible_nametags_recent.insert(user_key.to_string(), now);
        let _ = self.publish_snapshot_from_core(&mut c);
    }

    #[cfg(test)]
    pub fn test_inject_keyword_event(
        &self,
        text: &str,
        source_code: &str,
        source_label: &str,
        user_id: Option<&str>,
        display_name: &str,
    ) -> bool {
        let mut c = self.core.lock().unwrap();
        let hit = c.evaluate_text_for_keyword_and_mod_alerts(
            text,
            source_code,
            source_label,
            user_id,
            display_name,
            Some(&self.bg_tx),
        );
        let _ = self.publish_snapshot_from_core(&mut c);
        hit
    }

    pub fn regenerate_remote_web_token(&self) -> String {
        let tok = Uuid::new_v4().simple().to_string();
        {
            let mut c = self.core.lock().unwrap();
            c.settings.remote_web_token = tok.clone();
            let s_clone = c.settings.clone();
            let _ = c.db.save_settings(&s_clone);
            c.status_message = Some("Regenerated Remote Web Monitor access token".to_string());
        }
        self.sync_remote_web_server();
        tok
    }

    pub fn sync_remote_web_server(&self) {
        let (enabled, bind_all, port, token) = {
            let mut c = self.core.lock().unwrap();
            if c.settings.remote_web_enabled && c.settings.remote_web_token.trim().is_empty() {
                c.settings.remote_web_token = Uuid::new_v4().simple().to_string();
                let s_clone = c.settings.clone();
                let _ = c.db.save_settings(&s_clone);
            }
            (
                c.settings.remote_web_enabled,
                c.settings.remote_web_bind_all,
                c.settings.remote_web_port.max(1024),
                c.settings.remote_web_token.clone(),
            )
        };

        let mut ws_guard = self.web_server.lock().unwrap();
        if !enabled {
            if let Some(mut srv) = ws_guard.take() {
                srv.stop();
            }
            return;
        }
        let needs_restart = match ws_guard.as_ref() {
            None => true,
            Some(srv) => srv.bind_all != bind_all || srv.port != port || srv.token != token,
        };
        if !needs_restart {
            return;
        }
        if let Some(mut old) = ws_guard.take() {
            old.stop();
        }
        match crate::web_server::RemoteWebServerHandle::start(
            self.clone(),
            bind_all,
            port,
            token,
        ) {
            Ok(handle) => {
                let addr = handle.listen_addr.clone();
                *ws_guard = Some(handle);
                self.core.lock().unwrap().status_message =
                    Some(format!("Remote Web Monitor active on http://{}/", addr));
            }
            Err(e) => {
                self.core.lock().unwrap().status_message =
                    Some(format!("Remote Web Monitor error: {}", e));
            }
        }
    }

    pub fn remote_web_listening_addr(&self) -> Option<String> {
        self.web_server
            .lock()
            .unwrap()
            .as_ref()
            .map(|h| h.listen_addr.clone())
    }

    pub fn set_status_message(&self, msg: String) {
        self.core.lock().unwrap().status_message = Some(msg);
    }

    pub fn export_raid_evidence_markdown(&self) -> String {
        let snap = self.get_snapshot();
        let players: &[LivePlayer] = if !snap.players.is_empty() {
            &snap.players
        } else if let Some(mem) = &snap.last_disconnected_instance {
            &mem.players
        } else {
            &[]
        };
        let mut lines = Vec::new();
        lines.push("# Angel Vision Raid / Moderation Evidence Packet".to_string());
        lines.push(format!(
            "Generated: {}",
            chrono::Utc::now().to_rfc3339()
        ));
        lines.push(format!(
            "World: {} | Location: {}",
            snap.instance.world_name.as_deref().unwrap_or("Unknown"),
            snap.instance.location.as_deref().unwrap_or("None")
        ));
        if let Some(gid) = &snap.instance.active_group_id {
            lines.push(format!("Host Group ID: {}", gid));
        }
        lines.push(String::new());
        lines.push("## Suspected Lead Actors & Raid Wave Accounts".to_string());
        for p in players
            .iter()
            .filter(|p| p.bot_lead_score >= 55 || p.bot_risk_score >= 45 || !p.watchlist_matches.is_empty())
        {
            lines.push(format!(
                "- **{}** (`{}`) | Rank: {} | Age: {}d | LeadScore: {} | BotScore: {}",
                p.display_name,
                p.user_id.as_deref().unwrap_or("pending-uid"),
                p.trust_rank.as_deref().unwrap_or("Unknown"),
                p.account_age_days.map(|d| d.to_string()).unwrap_or_else(|| "?".to_string()),
                p.bot_lead_score,
                p.bot_risk_score
            ));
            for r in p.bot_lead_reasons.iter().chain(p.bot_signals.iter()) {
                lines.push(format!("  - {}", r));
            }
        }
        lines.push(String::new());
        lines.push("## Recent Alerts & Keyword Evidence".to_string());
        for a in snap.alerts.iter().take(15) {
            lines.push(format!("- [{}] {}: {}", a.severity.label(), a.title, a.message));
        }
        for h in snap.keyword_mod_hits.iter().take(15) {
            lines.push(format!(
                "- [{} {}x] {}: [{}] \"{}\"",
                h.channel.to_uppercase(),
                h.strike_count,
                h.display_name,
                h.matched_keywords.join(", "),
                h.snippet
            ));
        }
        lines.join("\n")
    }

    pub fn build_remote_web_state_json(&self) -> String {
        let snap = self.get_snapshot();
        let mask = |s: &str| -> String {
            if snap.settings.streamer_mode_enabled {
                "***".to_string()
            } else {
                s.to_string()
            }
        };
        let players_json: Vec<serde_json::Value> = snap
            .players
            .iter()
            .map(|p| {
                serde_json::json!({
                    "key": p.key,
                    "user_id": if snap.settings.streamer_mode_enabled { None } else { p.user_id.clone() },
                    "display_name": mask(&p.display_name),
                    "trust_rank": p.trust_rank,
                    "account_age_days": p.account_age_days,
                    "age_verified": p.age_verified,
                    "bot_risk_score": p.bot_risk_score,
                    "bot_signals": p.bot_signals,
                    "bot_lead_score": p.bot_lead_score,
                    "bot_lead_reasons": p.bot_lead_reasons,
                    "is_friend": p.is_friend,
                    "primary_note": p.primary_note_text().map(&mask),
                })
            })
            .collect();
        let mem_json = snap.last_disconnected_instance.as_ref().map(|m| {
            let mp: Vec<serde_json::Value> = m
                .players
                .iter()
                .map(|p| {
                    serde_json::json!({
                        "key": p.key,
                        "user_id": if snap.settings.streamer_mode_enabled { None } else { p.user_id.clone() },
                        "display_name": mask(&p.display_name),
                        "trust_rank": p.trust_rank,
                        "account_age_days": p.account_age_days,
                        "age_verified": p.age_verified,
                        "bot_risk_score": p.bot_risk_score,
                        "bot_signals": p.bot_signals,
                        "bot_lead_score": p.bot_lead_score,
                        "bot_lead_reasons": p.bot_lead_reasons,
                        "is_friend": p.is_friend,
                        "primary_note": p.primary_note_text().map(&mask),
                    })
                })
                .collect();
            serde_json::json!({
                "world_id": m.world_id,
                "world_name": m.world_name.as_deref().map(&mask).unwrap_or_else(|| m.world_id.clone()),
                "players": mp,
            })
        });
        let alerts_json: Vec<serde_json::Value> = snap
            .alerts
            .iter()
            .take(50)
            .map(|a| {
                serde_json::json!({
                    "id": a.id,
                    "timestamp": a.timestamp,
                    "category": a.category,
                    "severity": a.severity.label(),
                    "title": if snap.settings.streamer_mode_enabled { a.category.clone() } else { a.title.clone() },
                    "message": mask(&a.message),
                    "acknowledged": a.acknowledged,
                })
            })
            .collect();
        let kw_json: Vec<serde_json::Value> = snap
            .keyword_mod_hits
            .iter()
            .take(40)
            .map(|h| {
                serde_json::json!({
                    "id": h.id,
                    "channel": h.channel,
                    "display_name": mask(&h.display_name),
                    "matched_keywords": h.matched_keywords,
                    "snippet": mask(&h.snippet),
                    "attribution_confidence": h.attribution_confidence,
                    "strike_count": h.strike_count,
                })
            })
            .collect();
        serde_json::json!({
            "updated_at_ms": EngineCore::now_ms(),
            "allow_actions": snap.settings.remote_web_allow_actions,
            "process": {
                "vrchat_running": snap.process.vrchat_running,
                "vrchat_responding": snap.process.vrchat_responding,
            },
            "instance": {
                "world_id": snap.instance.world_id,
                "instance_id": snap.instance.instance_id,
                "world_name": snap.instance.world_name.as_deref().map(&mask),
                "active_group_id": snap.instance.active_group_id,
                "is_age_gated": snap.instance.is_age_gated,
                "player_count": snap.players.len(),
            },
            "players": players_json,
            "last_disconnected_instance": mem_json,
            "alerts": alerts_json,
            "keyword_mod_hits": kw_json,
        })
        .to_string()
    }

    pub fn execute_remote_web_action(
        &self,
        body: &serde_json::Value,
    ) -> Result<String, (u16, String)> {
        let allowed = self.core.lock().unwrap().settings.remote_web_allow_actions;
        if !allowed {
            return Err((
                403,
                "Remote actions are disabled (read-only mode). Enable them in Settings -> Remote Web Monitor.".to_string(),
            ));
        }
        let action = body
            .get("action")
            .and_then(|v| v.as_str())
            .ok_or_else(|| (400, "Missing action".to_string()))?;
        match action {
            "ack_alert" => {
                let id = body
                    .get("id")
                    .and_then(|v| v.as_str())
                    .ok_or_else(|| (400, "Missing alert id".to_string()))?;
                self.acknowledge_alert(id);
                Ok("Alert acknowledged".to_string())
            }
            "ack_all" => {
                self.acknowledge_all_alerts();
                Ok("All alerts acknowledged".to_string())
            }
            "ban_wave" => {
                let n = self.protect_lobby_from_bots(false, true, true);
                Ok(format!("Queued group ban / protection on {} targets", n))
            }
            "block_wave" => {
                let n = self.protect_lobby_from_bots(true, true, false);
                Ok(format!("Queued shield/block on {} targets", n))
            }
            "ban_user" => {
                let gid = body
                    .get("group_id")
                    .and_then(|v| v.as_str())
                    .ok_or_else(|| (400, "Missing group_id".to_string()))?;
                let uid = body
                    .get("user_id")
                    .and_then(|v| v.as_str())
                    .ok_or_else(|| (400, "Missing user_id".to_string()))?;
                let dn = body
                    .get("display_name")
                    .and_then(|v| v.as_str())
                    .unwrap_or(uid);
                self.ban_group_member(gid.to_string(), uid.to_string(), dn.to_string());
                Ok(format!("Queued group ban for {}", dn))
            }
            "lock_group" => {
                let gid = body
                    .get("group_id")
                    .and_then(|v| v.as_str())
                    .ok_or_else(|| (400, "Missing group_id".to_string()))?;
                let js = body
                    .get("join_state")
                    .and_then(|v| v.as_str())
                    .unwrap_or("request");
                self.set_group_join_state(gid.to_string(), js.to_string());
                Ok(format!("Updating group {} joinState -> {}", gid, js))
            }
            "close_instance" => {
                let wid = body
                    .get("world_id")
                    .and_then(|v| v.as_str())
                    .ok_or_else(|| (400, "Missing world_id".to_string()))?;
                let iid = body
                    .get("instance_id")
                    .and_then(|v| v.as_str())
                    .ok_or_else(|| (400, "Missing instance_id".to_string()))?;
                self.close_instance(wid.to_string(), iid.to_string());
                Ok("Closing instance".to_string())
            }
            other => Err((400, format!("Unsupported action '{}'", other))),
        }
    }
}

fn speech_cfg_from_settings(s: &AppSettings) -> SpeechRunConfig {
    SpeechRunConfig {
        engine: s.chatbox.stt_engine.clone(),
        locale: s.chatbox.stt_locale.clone(),
        whisper_model_id: s.chatbox.whisper_model_id.clone(),
        whisper_translate_to_en: s.chatbox.whisper_translate_to_en,
        whisper_vad_threshold: s.chatbox.whisper_vad_threshold,
        whisper_silence_ms: s.chatbox.whisper_silence_ms,
        whisper_threads: s.chatbox.whisper_threads,
        mic_device_id: s.chatbox.stt_mic_device_id.clone(),
        speaker_device_id: s.chatbox.stt_speaker_device_id.clone(),
    }
}

pub fn compute_speaker_suspect_tallies(
    incidents: &[SpeakerTraceIncident],
    players: &[LivePlayer],
) -> Vec<SpeakerSuspectTally> {
    let mut map: HashMap<String, SpeakerSuspectTally> = HashMap::new();
    for inc in incidents {
        let talk_low: HashSet<String> = inc
            .talking_cue_names
            .iter()
            .map(|n| n.trim().to_ascii_lowercase())
            .filter(|n| !n.is_empty())
            .collect();

        let mut seen_in_inc: HashSet<String> = HashSet::new();
        for raw_name in inc.identified_names.iter().chain(inc.talking_cue_names.iter()) {
            let trimmed = raw_name.trim();
            if trimmed.is_empty() {
                continue;
            }
            let key_low = trimmed.to_ascii_lowercase();
            if !seen_in_inc.insert(key_low.clone()) {
                continue;
            }
            let live_match = players
                .iter()
                .find(|p| p.display_name.eq_ignore_ascii_case(trimmed));
            let canonical_name = live_match
                .map(|p| p.display_name.clone())
                .unwrap_or_else(|| trimmed.to_string());
            let canonical_uid = live_match.and_then(|p| p.user_id.clone());
            let canonical_key = live_match
                .map(|p| p.key.clone())
                .unwrap_or_else(|| norm_key(&canonical_name));

            let has_talk = talk_low.contains(&key_low);
            let entry = map.entry(key_low).or_insert_with(|| SpeakerSuspectTally {
                user_key: canonical_key,
                user_id: canonical_uid.clone(),
                display_name: canonical_name,
                hit_count: 0,
                talking_badge_hits: 0,
                last_seen_ms: inc.timestamp,
                matched_keywords: Vec::new(),
            });
            if entry.user_id.is_none() && canonical_uid.is_some() {
                entry.user_id = canonical_uid;
            }
            entry.hit_count += 1;
            if has_talk {
                entry.talking_badge_hits += 1;
            }
            if inc.timestamp > entry.last_seen_ms {
                entry.last_seen_ms = inc.timestamp;
            }
            for kw in &inc.matched_keywords {
                if !entry.matched_keywords.iter().any(|k| k.eq_ignore_ascii_case(kw)) {
                    entry.matched_keywords.push(kw.clone());
                }
            }
        }
    }
    let mut out: Vec<SpeakerSuspectTally> = map.into_values().collect();
    out.sort_by(|a, b| {
        let sa = a.talking_badge_hits * 3 + a.hit_count;
        let sb = b.talking_badge_hits * 3 + b.hit_count;
        sb.cmp(&sa)
            .then_with(|| b.hit_count.cmp(&a.hit_count))
            .then_with(|| b.last_seen_ms.cmp(&a.last_seen_ms))
    });
    out
}

pub fn collect_lobby_scan_targets(
    players: &HashMap<String, LivePlayer>,
    failed_keys: &HashSet<String>,
    force: bool,
) -> Vec<(String, Option<String>, String)> {
    let mut uncached: Vec<&LivePlayer> = players
        .values()
        .filter(|p| {
            if p.is_local_player {
                return false;
            }
            if !force && p.api_enriched && (!p.groups.is_empty() || p.bio.is_some() || p.account_created_at.is_some()) {
                return false;
            }
            let fkey = p
                .user_id
                .as_deref()
                .unwrap_or(&p.key)
                .to_ascii_lowercase();
            force || !failed_keys.contains(&fkey)
        })
        .collect();

    uncached.sort_by(|a, b| {
        let pa = (
            a.bot_risk_score,
            !a.alt_pattern_matches.is_empty(),
            detection::extract_trailing_4hex(&a.display_name).is_some(),
            a.account_created_at.is_none(),
            a.user_id.is_some(),
        );
        let pb = (
            b.bot_risk_score,
            !b.alt_pattern_matches.is_empty(),
            detection::extract_trailing_4hex(&b.display_name).is_some(),
            b.account_created_at.is_none(),
            b.user_id.is_some(),
        );
        pb.cmp(&pa)
    });

    uncached
        .into_iter()
        .map(|p| (p.key.clone(), p.user_id.clone(), p.display_name.clone()))
        .collect()
}
