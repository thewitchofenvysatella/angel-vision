pub mod analytics_media;
pub mod avatars;
pub mod chat_voice;
pub mod groups;
pub mod helpers;
pub mod notes_connections;
pub mod overlays;
pub mod radial_report;
pub mod roster;
pub mod social;
pub mod tools_settings;
pub mod vrcx_panels;
pub mod watchlist;

use crate::engine::{SentinelEngine, Snapshot};
use crate::models::{AuthStatus, Severity};
use crate::theme::{
    self, ACCENT_BLUE, ACCENT_CYAN, ACCENT_GOLD, ACCENT_PURPLE, BG_CARD, BG_PANEL, BG_ROOT,
    BORDER_CRISP, SEV_CRITICAL, SEV_HIGH, SEV_TRUSTED, SEV_WARNING, TEXT_DIM, TEXT_MAIN,
    TEXT_MUTED,
};
use crate::ui::analytics_media::AnalyticsMediaState;
use crate::ui::avatars::AvatarsViewState;
use crate::ui::chat_voice::ChatVoiceViewState;
use crate::ui::groups::GroupsViewState;
use crate::ui::helpers::{mask_str, render_player_modal, PlayerModalTarget, TextureCache};
use crate::ui::notes_connections::NotesConnectionsViewState;
use crate::ui::overlays::{MiniCategoryKind, OverlayState};
use crate::ui::radial_report::RadialReportState;
use crate::ui::roster::RosterViewState;
use crate::ui::social::SocialViewState;
use crate::ui::tools_settings::ToolsSettingsState;
use crate::ui::vrcx_panels::{AuthModalState, FriendsSidebarState, NewInstanceDialogState};
use crate::ui::watchlist::WatchlistViewState;
use eframe::egui;
use egui::{Color32, RichText, Stroke, Ui};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NavPage {
    // MONITORING
    LiveRoster,
    Avatars,
    Watchlist,
    Alerts,
    VoiceChatbox,
    ModerationChat,
    // SOCIAL & INTEL
    SocialHub,
    GroupOps,
    NotesConnections,
    ChartsHistory,
    // SYSTEM
    ToolsLauncher,
    SettingsStorage,
}

impl NavPage {
    pub fn title(&self) -> &'static str {
        match self {
            Self::LiveRoster => "Live Roster",
            Self::Avatars => "Avatars & Flags",
            Self::Watchlist => "Watchlist",
            Self::Alerts => "Alerts & Feed",
            Self::VoiceChatbox => "Chat OCR, Audio & Chatpad",
            Self::ModerationChat => "Moderation & Rules",
            Self::SocialHub => "Friends, Feed & Social",
            Self::GroupOps => "Groups & Bulk Tagging",
            Self::NotesConnections => "Connections, Notes & AI Reports",
            Self::ChartsHistory => "History, Charts & Media",
            Self::ToolsLauncher => "Tools & Launcher",
            Self::SettingsStorage => "Settings",
        }
    }
}

pub struct SentinelApp {
    engine: SentinelEngine,
    page: NavPage,
    modal: Option<PlayerModalTarget>,
    textures: TextureCache,
    roster_state: RosterViewState,
    avatars_state: AvatarsViewState,
    watchlist_state: WatchlistViewState,
    groups_state: GroupsViewState,
    notes_state: NotesConnectionsViewState,
    social_state: SocialViewState,
    analytics_state: AnalyticsMediaState,
    tools_state: ToolsSettingsState,
    chat_voice_state: ChatVoiceViewState,
    overlay_state: OverlayState,
    radial_state: RadialReportState,
    auth_modal: AuthModalState,
    new_instance_dialog: NewInstanceDialogState,
    friends_sidebar: FriendsSidebarState,
    applied_always_on_top: bool,
    theme_initialized: bool,
    startup_rect_checked: bool,
    cached_snap: Option<(std::time::Instant, std::sync::Arc<Snapshot>)>,
    last_perf_refresh: std::time::Instant,
}

impl SentinelApp {
    pub fn new(engine: SentinelEngine, cc: &eframe::CreationContext<'_>) -> Self {
        crate::write_startup_log("SentinelApp::new start");
        theme::apply_black_theme(&cc.egui_ctx);
        crate::write_startup_log("Applied black theme");
        engine.spawn_background_loop(cc.egui_ctx.clone());
        crate::write_startup_log("Spawned background loop; returning SentinelApp");
        Self {
            engine,
            page: NavPage::LiveRoster,
            modal: None,
            textures: TextureCache::default(),
            roster_state: RosterViewState::default(),
            avatars_state: AvatarsViewState::default(),
            watchlist_state: WatchlistViewState::default(),
            groups_state: GroupsViewState::default(),
            notes_state: NotesConnectionsViewState::default(),
            social_state: SocialViewState::default(),
            analytics_state: AnalyticsMediaState::default(),
            tools_state: ToolsSettingsState::default(),
            chat_voice_state: ChatVoiceViewState::default(),
            overlay_state: OverlayState::default(),
            radial_state: RadialReportState::default(),
            auth_modal: AuthModalState::default(),
            new_instance_dialog: NewInstanceDialogState::default(),
            friends_sidebar: FriendsSidebarState::default(),
            applied_always_on_top: false,
            theme_initialized: true,
            startup_rect_checked: false,
            cached_snap: None,
            last_perf_refresh: std::time::Instant::now(),
        }
    }

    fn sync_always_on_top(&mut self, ctx: &egui::Context, want: bool) {
        if want != self.applied_always_on_top {
            self.applied_always_on_top = want;
            let level = if want {
                egui::WindowLevel::AlwaysOnTop
            } else {
                egui::WindowLevel::Normal
            };
            ctx.send_viewport_cmd(egui::ViewportCommand::WindowLevel(level));
        }
    }

    fn nav_button(
        &mut self,
        ui: &mut Ui,
        page: NavPage,
        label: &str,
        badge: Option<(String, Color32)>,
    ) {
        let active = self.page == page;
        let fill = if active {
            Color32::from_rgb(16, 30, 44)
        } else {
            Color32::TRANSPARENT
        };
        let stroke = if active {
            Stroke::new(1.0_f32, ACCENT_CYAN)
        } else {
            Stroke::NONE
        };
        let text_col = if active { ACCENT_CYAN } else { TEXT_MAIN };

        let frame = egui::Frame::none()
            .fill(fill)
            .stroke(stroke)
            .rounding(6.0)
            .inner_margin(egui::Margin::symmetric(8.0, 4.5));
        let resp = frame
            .show(ui, |ui| {
                ui.set_min_width(ui.available_width());
                ui.horizontal(|ui| {
                    ui.label(RichText::new(label).size(11.5).strong().color(text_col));
                    if let Some((btxt, bcol)) = badge {
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            theme::badge_pill(ui, &btxt, bcol);
                        });
                    }
                });
            })
            .response
            .interact(egui::Sense::click());
        if resp.clicked() {
            self.page = page;
        }
        ui.add_space(1.5);
    }

    fn render_sidebar(&mut self, ctx: &egui::Context, snap: &Snapshot) {
        let dim_alpha = (snap.settings.ui_left_dim_percent.min(80) as f32 / 100.0) * 140.0;
        let _ = dim_alpha;

        egui::SidePanel::left("obsidian_sidebar")
            .exact_width(196.0)
            .resizable(false)
            .frame(
                egui::Frame::none()
                    .fill(BG_PANEL)
                    .stroke(Stroke::new(1.0_f32, BORDER_CRISP))
                    .inner_margin(egui::Margin::symmetric(8.0, 10.0)),
            )
            .show(ctx, |ui| {
                // Angel Vision Celestial Brand Header
                theme::glass_card_frame(ACCENT_GOLD).show(ui, |ui| {
                    ui.horizontal(|ui| {
                        if let Some(logo) = self.textures.get_embedded_logo(ctx) {
                            ui.add(
                                egui::Image::new((logo.id(), egui::vec2(32.0, 32.0)))
                                    .rounding(16.0),
                            );
                        }
                        ui.vertical(|ui| {
                            ui.horizontal(|ui| {
                                ui.label(RichText::new("ANGEL VISION").size(12.5).strong().color(TEXT_MAIN));
                                theme::badge_pill(ui, &format!("v{}", snap.app_version), ACCENT_GOLD);
                            });
                            ui.label(RichText::new("Celestial VRC Telemetry & Watch").size(9.2).color(ACCENT_CYAN));
                        });
                    });
                });
                ui.add_space(6.0);

                egui::ScrollArea::vertical().id_salt("sidebar_scroll").show(ui, |ui| {
                    let flagged_n = snap
                        .players
                        .iter()
                        .filter(|p| !p.trusted_ignored && p.highest_severity().map(|s| s >= Severity::Warning).unwrap_or(false))
                        .count();
                    let unread_alerts = snap.alerts.iter().filter(|a| !a.acknowledged).count();
                    let online_fr = snap.friends.iter().filter(|f| f.state != "offline").count();

                    // SECTION 1: MONITORING
                    ui.label(RichText::new("MONITORING").size(9.5).strong().color(TEXT_DIM));
                    ui.add_space(2.0);
                    self.nav_button(
                        ui,
                        NavPage::LiveRoster,
                        "Live Roster",
                        Some((
                            if flagged_n > 0 {
                                format!("{} | {}!", snap.players.len(), flagged_n)
                            } else {
                                snap.players.len().to_string()
                            },
                            if flagged_n > 0 { SEV_CRITICAL } else { ACCENT_CYAN },
                        )),
                    );
                    let live_avi_risks = crate::ui::avatars::count_live_flagged_or_heavy(&snap);
                    let total_watched_avis = snap
                        .watchlist
                        .iter()
                        .filter(|w| w.entity_type == "avatar")
                        .count();
                    let avi_badge = if live_avi_risks > 0 {
                        Some((format!("{}!", live_avi_risks), SEV_CRITICAL))
                    } else if total_watched_avis > 0 {
                        Some((total_watched_avis.to_string(), ACCENT_PURPLE))
                    } else {
                        let worn_cnt = snap.players.iter().filter(|p| p.current_avatar_name.is_some()).count();
                        (worn_cnt > 0).then(|| (worn_cnt.to_string(), ACCENT_CYAN))
                    };
                    self.nav_button(ui, NavPage::Avatars, "Avatars & Flags", avi_badge);
                    let wl_pg_cnt = snap
                        .watchlist
                        .iter()
                        .filter(|w| w.entity_type == "user" || w.entity_type == "group")
                        .count();
                    self.nav_button(
                        ui,
                        NavPage::Watchlist,
                        "Watchlist",
                        Some((wl_pg_cnt.to_string(), ACCENT_BLUE)),
                    );
                    self.nav_button(
                        ui,
                        NavPage::Alerts,
                        "Alerts & Feed",
                        if unread_alerts > 0 {
                            Some((unread_alerts.to_string(), SEV_CRITICAL))
                        } else {
                            Some((snap.alerts.len().to_string(), TEXT_MUTED))
                        },
                    );
                    let ocr_voice_badge = if snap.ocr_active || snap.speech_speaker_active || snap.speech_mic_active {
                        let mut parts = Vec::new();
                        if snap.ocr_active {
                            parts.push("OCR");
                        }
                        if snap.speech_speaker_active {
                            parts.push("EAR");
                        }
                        if snap.speech_mic_active {
                            parts.push("MIC");
                        }
                        Some((parts.join("+"), ACCENT_CYAN))
                    } else {
                        None
                    };
                    self.nav_button(ui, NavPage::VoiceChatbox, "Chat OCR & Audio", ocr_voice_badge);
                    self.nav_button(
                        ui,
                        NavPage::ModerationChat,
                        "Moderation & Rules",
                        if snap.moderation_incidents.iter().any(|m| !m.acknowledged) {
                            Some(("!".to_string(), SEV_HIGH))
                        } else {
                            None
                        },
                    );

                    ui.add_space(8.0);
                    // SECTION 2: SOCIAL & INTEL
                    ui.label(RichText::new("SOCIAL & INTEL").size(9.5).strong().color(TEXT_DIM));
                    ui.add_space(2.0);
                    self.nav_button(
                        ui,
                        NavPage::SocialHub,
                        "Friends & Feed",
                        if !snap.notifications.is_empty() {
                            Some((format!("{}⚡", snap.notifications.len()), SEV_WARNING))
                        } else if !snap.friends.is_empty() {
                            Some((online_fr.to_string(), SEV_TRUSTED))
                        } else {
                            None
                        },
                    );
                    self.nav_button(
                        ui,
                        NavPage::GroupOps,
                        "Groups & Tagging",
                        if !snap.my_groups.is_empty() {
                            Some((snap.my_groups.len().to_string(), ACCENT_PURPLE))
                        } else {
                            None
                        },
                    );
                    self.nav_button(
                        ui,
                        NavPage::NotesConnections,
                        "Connections & Notes",
                        Some((snap.stats.0.to_string(), ACCENT_CYAN)),
                    );
                    self.nav_button(
                        ui,
                        NavPage::ChartsHistory,
                        "History & Media",
                        Some((snap.stats.2.to_string(), TEXT_MUTED)),
                    );

                    ui.add_space(8.0);
                    // SECTION 3: SYSTEM
                    ui.label(RichText::new("SYSTEM").size(9.5).strong().color(TEXT_DIM));
                    ui.add_space(2.0);
                    self.nav_button(ui, NavPage::ToolsLauncher, "Tools & Launcher", None);
                    self.nav_button(ui, NavPage::SettingsStorage, "Settings", None);
                });

                // Bottom Status Dock (Matches Original VRC Sentinel status dock)
                ui.with_layout(egui::Layout::bottom_up(egui::Align::LEFT), |ui| {
                    let online_fr = snap.friends.iter().filter(|f| f.state != "offline").count();
                    let wl_users: Vec<_> = snap.watchlist.iter().filter(|w| w.entity_type == "user").collect();
                    let wl_online = wl_users
                        .iter()
                        .filter(|w| matches!(w.last_known_state.as_str(), "online" | "active" | "in_instance"))
                        .count();

                    theme::highlighted_card_frame(BORDER_CRISP, BG_CARD).show(ui, |ui| {
                        ui.set_min_width(ui.available_width());
                        // Row 1: VRChat Client
                        ui.horizontal(|ui| {
                            let dot = if !snap.process.vrchat_running {
                                TEXT_DIM
                            } else if !snap.process.vrchat_responding {
                                SEV_CRITICAL
                            } else {
                                SEV_TRUSTED
                            };
                            theme::status_dot(ui, dot, 7.0);
                            ui.label(RichText::new("VRChat Client").size(10.5).color(TEXT_MUTED));
                            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                let txt = if !snap.process.vrchat_running {
                                    "Offline"
                                } else if !snap.process.vrchat_responding {
                                    "HUNG!"
                                } else {
                                    "Active"
                                };
                                ui.label(RichText::new(txt).size(10.5).strong().color(dot));
                            });
                        });
                        // Row 2: VRChat API
                        ui.horizontal(|ui| {
                            let (dot, txt) = match snap.auth.status {
                                AuthStatus::Authenticated => (SEV_TRUSTED, "Connected"),
                                AuthStatus::Requires2FA => (SEV_WARNING, "2FA"),
                                _ => (TEXT_DIM, "Signed Out"),
                            };
                            theme::status_dot(ui, dot, 7.0);
                            if ui
                                .add(egui::Button::new(RichText::new("VRChat API").size(10.5).color(TEXT_MUTED)).frame(false))
                                .clicked()
                            {
                                self.auth_modal.open = true;
                            }
                            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                ui.label(RichText::new(txt).size(10.5).strong().color(dot));
                            });
                        });
                        // Row 3: Live Pipeline
                        ui.horizontal(|ui| {
                            let dot = if snap.auth.pipeline_connected { ACCENT_CYAN } else { TEXT_DIM };
                            theme::status_dot(ui, dot, 7.0);
                            ui.label(RichText::new("Live Pipeline").size(10.5).color(TEXT_MUTED));
                            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                ui.label(
                                    RichText::new(if snap.auth.pipeline_connected { "LIVE" } else { "Idle" })
                                        .size(10.5)
                                        .strong()
                                        .color(dot),
                                );
                            });
                        });
                        // Row 4: Friends Online & Watchlist Online
                        ui.horizontal(|ui| {
                            theme::status_dot(ui, if online_fr > 0 { SEV_TRUSTED } else { TEXT_DIM }, 7.0);
                            ui.label(RichText::new("Friends Online").size(10.5).color(TEXT_MUTED));
                            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                ui.label(
                                    RichText::new(format!("{} / {}", online_fr, snap.friends.len()))
                                        .size(10.5)
                                        .strong()
                                        .color(TEXT_MAIN),
                                );
                            });
                        });
                        ui.horizontal(|ui| {
                            theme::status_dot(ui, if wl_online > 0 { SEV_HIGH } else { TEXT_DIM }, 7.0);
                            ui.label(RichText::new("Watchlist Online").size(10.5).color(TEXT_MUTED));
                            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                ui.label(
                                    RichText::new(format!("{} / {}", wl_online, wl_users.len()))
                                        .size(10.5)
                                        .strong()
                                        .color(if wl_online > 0 { SEV_HIGH } else { TEXT_MAIN }),
                                );
                            });
                        });
                        if snap.auth.status != AuthStatus::Authenticated {
                            if ui.small_button("Sign In / VRChat API...").clicked() {
                                self.auth_modal.open = true;
                            }
                        }
                        if let Some(wn) = &snap.instance.world_name {
                            ui.label(
                                RichText::new(format!(
                                    "Room: {}",
                                    mask_str(wn, snap.settings.streamer_mode_enabled)
                                ))
                                .size(10.5)
                                .color(ACCENT_CYAN),
                            );
                        }
                    });
                });
            });
    }

    fn render_topbar(&mut self, ctx: &egui::Context, snap: &Snapshot) {
        egui::TopBottomPanel::top("obsidian_topbar")
            .exact_height(40.0)
            .frame(
                egui::Frame::none()
                    .fill(Color32::from_rgb(9, 11, 16))
                    .stroke(Stroke::new(1.0_f32, BORDER_CRISP))
                    .inner_margin(egui::Margin::symmetric(12.0, 5.0)),
            )
            .show(ctx, |ui| {
                ui.horizontal_centered(|ui| {
                    ui.label(RichText::new(self.page.title()).size(13.0).strong().color(TEXT_MAIN));
                    if let Some(wn) = &snap.instance.world_name {
                        let clean = mask_str(wn, snap.settings.streamer_mode_enabled);
                        let short = theme::truncate_ellipsis(&clean, 24);
                        theme::badge_pill(ui, &short, ACCENT_CYAN);
                    }
                    if snap.instance.is_instance_master {
                        theme::badge_pill(ui, "MASTER", SEV_TRUSTED);
                    }
                    if let Some(ref ai_st) = snap.ai_busy_status {
                        theme::badge_pill(ui, &theme::truncate_ellipsis(ai_st, 22), ACCENT_PURPLE);
                    }

                    // Live VRChat API Safety / Local-Log-Only Mode pill (1-click toggle)
                    let (api_lbl, api_col, api_tip) = if snap.api_offline_mode {
                        (
                            "LOCAL ONLY".to_string(),
                            SEV_WARNING,
                            "Local-Log-Only Mode ON — ZERO VRChat API calls. Click to resume safe throttled API mode.",
                        )
                    } else if snap.api_cooldown_secs > 0 {
                        (
                            format!("API PAUSED {}s", snap.api_cooldown_secs),
                            SEV_CRITICAL,
                            "VRChat rate-limit cooldown active — all requests paused to protect your account.",
                        )
                    } else {
                        (
                            format!("API {}/{}", snap.api_req_per_min, snap.api_max_req_per_min),
                            if snap.api_req_per_min == 0 { TEXT_DIM } else { SEV_TRUSTED },
                            "VRChat API requests in last 60s (strict safety cap). Click to toggle Local-Log-Only Mode.",
                        )
                    };
                    if theme::clickable_badge(ui, &api_lbl, api_col, snap.api_offline_mode || snap.api_cooldown_secs > 0)
                        .on_hover_text(api_tip)
                        .clicked()
                    {
                        let mut s = snap.settings.clone();
                        s.api_offline_mode = !s.api_offline_mode;
                        self.engine.update_settings(s);
                    }

                    // Live DXGI FPS & Instance/Photon Ping pills (click to toggle transparent Telemetry HUD)
                    let (fps_txt, fps_col) = match snap.perf.fps {
                        Some(f) if f >= 60.0 => (format!("FPS {:.0}", f), SEV_TRUSTED),
                        Some(f) if f >= 35.0 => (format!("FPS {:.0}", f), ACCENT_CYAN),
                        Some(f) => (format!("FPS {:.0}", f), SEV_HIGH),
                        None if snap.perf.vrchat_running => ("FPS --".to_string(), TEXT_MUTED),
                        None => ("FPS Off".to_string(), TEXT_DIM),
                    };
                    if theme::clickable_badge(ui, &fps_txt, fps_col, self.overlay_state.show_perf_hud)
                        .on_hover_text(format!("{}\nClick to toggle Ping & FPS HUD", snap.perf.fps_status))
                        .clicked()
                    {
                        self.overlay_state.show_perf_hud = !self.overlay_state.show_perf_hud;
                    }
                    let (ping_txt, ping_col) = match snap.perf.ping_ms {
                        Some(ms) if ms <= 45 => (format!("PING {}ms", ms), SEV_TRUSTED),
                        Some(ms) if ms <= 100 => (format!("PING {}ms", ms), ACCENT_GOLD),
                        Some(ms) => (format!("PING {}ms", ms), SEV_CRITICAL),
                        None => ("PING --".to_string(), TEXT_DIM),
                    };
                    if theme::clickable_badge(ui, &ping_txt, ping_col, self.overlay_state.show_perf_hud)
                        .on_hover_text(format!("Source: {}\nClick to toggle Ping & FPS HUD", snap.perf.ping_source))
                        .clicked()
                    {
                        self.overlay_state.show_perf_hud = !self.overlay_state.show_perf_hud;
                    }

                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        let mut s = snap.settings.clone();

                        // 1. Account Pill
                        if snap.auth.status != AuthStatus::Authenticated {
                            if theme::clickable_badge(ui, "Sign In", ACCENT_CYAN, true).clicked() {
                                self.auth_modal.open = true;
                            }
                        } else if let Some(dn) = &snap.auth.display_name {
                            if theme::clickable_badge(
                                ui,
                                &theme::truncate_ellipsis(&mask_str(dn, s.streamer_mode_enabled), 16),
                                SEV_TRUSTED,
                                true,
                            )
                                .on_hover_text("VRChat Account & Status")
                                .clicked()
                            {
                                self.auth_modal.open = true;
                            }
                        }

                        // 2. Friends Sidebar Toggle
                        if theme::pill_toggle_button(ui, "Friends", s.show_friends_sidebar, SEV_TRUSTED).clicked() {
                            s.show_friends_sidebar = !s.show_friends_sidebar;
                            self.engine.update_settings(s.clone());
                        }

                        // 3. + Instance Builder & 1-Click Voicemod SFX
                        if ui.small_button("+ Instance").on_hover_text("Create New VRChat Instance").clicked() {
                            self.new_instance_dialog.open = true;
                        }
                        if ui
                            .small_button("🔊 SFX")
                            .on_hover_text(format!(
                                "Press Voicemod SFX hotkey ({}) manually right now (rule auto-trigger: {})",
                                s.rule_hotkey_sfx_combo,
                                if s.rule_hotkey_sfx_enabled { "ON" } else { "OFF" }
                            ))
                            .clicked()
                        {
                            self.engine.test_voicemod_hotkey_now(None);
                        }
                        if theme::pill_toggle_button(
                            ui,
                            "📋 F12 Report",
                            self.overlay_state.show_f12_report_overlay,
                            ACCENT_GOLD,
                        )
                        .on_hover_text("Toggle F12 Radial Moderation Report Menu")
                        .clicked()
                        {
                            self.overlay_state.show_f12_report_overlay =
                                !self.overlay_state.show_f12_report_overlay;
                        }

                        // 4. Unified Overlays & HUDs Dropdown (replaces 6 cluttered buttons!)
                        let any_hud = self.overlay_state.show_single_instance_hud
                            || self.overlay_state.show_perf_hud
                            || self.overlay_state.show_chatbox_keywords_hud
                            || self.overlay_state.show_audio_keywords_hud
                            || self.overlay_state.show_lang_mod_queue_hud
                            || self.overlay_state.show_instance_mod_hud
                            || self.overlay_state.show_circle_roster_hud
                            || self.overlay_state.show_circle_groups_hud
                            || self.overlay_state.show_circle_mod_hud
                            || self.overlay_state.show_mini_roster
                            || self.overlay_state.show_groups_mod_mini
                            || self.overlay_state.show_quick_chatpad_window;
                        if theme::pill_toggle_button(
                            ui,
                            &format!("HUD ({})", snap.players.len()),
                            self.overlay_state.show_single_instance_hud,
                            ACCENT_CYAN,
                        )
                        .on_hover_text("Toggle Single Unified Instance HUD (Users + Groups + New/Bots + Kick Queue)")
                        .clicked()
                        {
                            self.overlay_state.show_single_instance_hud =
                                !self.overlay_state.show_single_instance_hud;
                        }
                        ui.menu_button(
                            RichText::new(if any_hud { "● Overlays ▾" } else { "○ Overlays ▾" })
                                .size(11.0)
                                .strong()
                                .color(if any_hud { ACCENT_CYAN } else { TEXT_MAIN }),
                            |ui| {
                                ui.set_min_width(245.0);
                                ui.label(RichText::new("Unified Transparent HUDs").size(10.5).strong().color(ACCENT_CYAN));
                                ui.checkbox(
                                    &mut self.overlay_state.show_single_instance_hud,
                                    "● Single Instance HUD (Users + Groups + New/Bots)",
                                );
                                ui.checkbox(
                                    &mut self.overlay_state.show_perf_hud,
                                    "● Ping & FPS Telemetry HUD (DXGI + Network)",
                                );
                                ui.separator();
                                ui.label(RichText::new("Individual Circle HUDs").size(10.5).strong().color(ACCENT_CYAN));
                                ui.checkbox(&mut self.overlay_state.show_circle_roster_hud, "● Names Circle HUD");
                                ui.checkbox(&mut self.overlay_state.show_circle_groups_hud, "● Groups Circle HUD");
                                ui.checkbox(&mut self.overlay_state.show_circle_mod_hud, "● Moderation Circle HUD");
                                ui.horizontal(|ui| {
                                    if ui.small_button("Show All 3").clicked() {
                                        self.overlay_state.show_circle_roster_hud = true;
                                        self.overlay_state.show_circle_groups_hud = true;
                                        self.overlay_state.show_circle_mod_hud = true;
                                    }
                                    if ui.small_button("Hide All").clicked() {
                                        self.overlay_state.show_single_instance_hud = false;
                                        self.overlay_state.show_perf_hud = false;
                                        self.overlay_state.show_circle_roster_hud = false;
                                        self.overlay_state.show_circle_groups_hud = false;
                                        self.overlay_state.show_circle_mod_hud = false;
                                    }
                                    if ui.small_button("Reset Pos").on_hover_text("Reset all floating HUD positions to defaults").clicked() {
                                        overlays::trigger_hud_layout_reset(ui.ctx());
                                    }
                                });
                                let mut s_hud = snap.settings.clone();
                                let mut hud_chg = false;
                                hud_chg |= ui
                                    .checkbox(&mut s_hud.circular_hud_passthrough, "Click-Through (Lock for Gameplay)")
                                    .changed();
                                ui.horizontal(|ui| {
                                    ui.label("Opacity:");
                                    hud_chg |= ui
                                        .add(
                                            egui::Slider::new(&mut s_hud.circular_hud_opacity, 0.15..=0.95)
                                                .custom_formatter(|v, _| format!("{:.0}%", v * 100.0)),
                                        )
                                        .changed();
                                });
                                ui.horizontal(|ui| {
                                    for (val, lbl) in [(0.35f32, "35% Ghost"), (0.58, "58% Glass"), (0.80, "80% Dark")] {
                                        if ui.small_button(lbl).clicked() {
                                            s_hud.circular_hud_opacity = val;
                                            hud_chg = true;
                                        }
                                    }
                                });
                                ui.horizontal(|ui| {
                                    ui.label("Size:");
                                    hud_chg |= ui
                                        .add(egui::Slider::new(&mut s_hud.circular_hud_size, 210.0..=360.0).suffix("px"))
                                        .changed();
                                });
                                ui.separator();
                                ui.label(RichText::new("Floating Mini Windows").size(10.5).strong().color(ACCENT_PURPLE));
                                let cb_kw_cnt = snap.keyword_mod_hits.iter().filter(|h| h.channel == "chatbox").count();
                                let au_kw_cnt = snap.keyword_mod_hits.iter().filter(|h| h.channel == "audio").count();
                                let q_pend = snap.keyword_mod_hits.iter().filter(|h| !h.acknowledged).count();
                                let imod_cnt = snap.recent_instance_actions.iter().filter(|a| a.category == "moderation").count();
                                ui.checkbox(
                                    &mut self.overlay_state.show_lang_mod_queue_hud,
                                    format!("Language & Mod Queue HUD ({} pending)", q_pend),
                                );
                                ui.checkbox(
                                    &mut self.overlay_state.show_instance_mod_hud,
                                    format!("Instance Mod Actions HUD ({})", imod_cnt),
                                );
                                ui.checkbox(
                                    &mut self.overlay_state.show_chatbox_keywords_hud,
                                    format!("Chatbox Keyword Offenders HUD ({})", cb_kw_cnt),
                                );
                                ui.checkbox(
                                    &mut self.overlay_state.show_audio_keywords_hud,
                                    format!("Audio Keyword Recognition HUD ({})", au_kw_cnt),
                                );
                                ui.checkbox(&mut self.overlay_state.show_mini_roster, "Mini Roster Overlay");
                                ui.checkbox(&mut self.overlay_state.show_groups_mod_mini, "Groups & Mod Mini");
                                ui.checkbox(&mut self.overlay_state.show_quick_chatpad_window, "Quick Chatpad Mini");
                                ui.menu_button("Category Minis ->", |ui| {
                                    for kind in [
                                        MiniCategoryKind::Watchlist,
                                        MiniCategoryKind::Notes,
                                        MiniCategoryKind::VoteKicks,
                                        MiniCategoryKind::Moderation,
                                        MiniCategoryKind::OnlineWatch,
                                    ] {
                                        let open = self.overlay_state.open_category_minis.contains(&kind);
                                        if ui.selectable_label(open, kind.label()).clicked() {
                                            self.overlay_state.toggle_category_mini(kind);
                                            ui.close_menu();
                                        }
                                    }
                                });
                                ui.separator();
                                ui.label(RichText::new("Window & UI Zoom").size(10.5).strong().color(ACCENT_BLUE));
                                ui.horizontal(|ui| {
                                    ui.label("Scale:");
                                    hud_chg |= ui
                                        .add(
                                            egui::Slider::new(&mut s_hud.ui_scale, 0.75..=1.15)
                                                .step_by(0.05)
                                                .custom_formatter(|v, _| format!("{:.0}%", v * 100.0)),
                                        )
                                        .changed();
                                });
                                hud_chg |= ui.checkbox(&mut s_hud.always_on_top, "Pin Main Window on Top").changed();
                                hud_chg |= ui.checkbox(&mut s_hud.api_offline_mode, "Local-Log-Only Mode (Pause VRChat API)").changed();
                                hud_chg |= ui.checkbox(&mut s_hud.global_hotkeys_enabled, "Global Hotkeys (Ctrl+Alt+H/L/O/P)").changed();
                                if hud_chg {
                                    self.engine.update_settings(s_hud);
                                }
                            },
                        );

                        // 5. Unread Alerts Quick Ack (only visible when alerts exist)
                        let unread = snap.alerts.iter().filter(|a| !a.acknowledged).count();
                        if unread > 0 {
                            if theme::clickable_badge(ui, &format!("Ack ({})", unread), SEV_HIGH, true).clicked() {
                                self.engine.acknowledge_all_alerts();
                            }
                        }
                    });
                });
            });
    }

    fn render_banners(&mut self, ui: &mut Ui, snap: &Snapshot) {
        let sm = snap.settings.streamer_mode_enabled;

        // Unmistakable Streamer Mode banner so usernames are never silently *** out
        if sm {
            theme::highlighted_card_frame(SEV_WARNING, theme::sev_bg(Severity::Warning)).show(ui, |ui| {
                theme::split_header_row(
                    ui,
                    |ui| {
                        theme::badge_pill(ui, "STREAMER MODE ON", SEV_WARNING);
                        ui.label(
                            RichText::new("Usernames, IDs, and world names are currently masked.")
                                .strong()
                                .color(TEXT_MAIN),
                        );
                    },
                    |ui| {
                        if ui.small_button("Turn OFF Streamer Mode").clicked() {
                            let mut s = snap.settings.clone();
                            s.streamer_mode_enabled = false;
                            self.engine.update_settings(s);
                        }
                    },
                );
            });
            ui.add_space(5.0);
        }

        // VRChat Server Incident Alert
        if let Some(st) = &snap.server_status {
            if st.indicator != "none" && !st.indicator.is_empty() {
                theme::highlighted_card_frame(SEV_HIGH, theme::sev_bg(Severity::High)).show(ui, |ui| {
                    ui.horizontal_wrapped(|ui| {
                        theme::badge_pill(ui, "VRCHAT STATUS", SEV_HIGH);
                        ui.label(RichText::new(&st.description).strong().color(TEXT_MAIN));
                        if ui.small_button("status.vrchat.com").clicked() {
                            crate::win32::open_external_url("https://status.vrchat.com");
                        }
                    });
                });
                ui.add_space(4.0);
            }
        }

        // Pending Reconnect Countdown Banner
        if let Some(rec) = &snap.pending_reconnect {
            let now = chrono::Utc::now().timestamp_millis();
            let rem_s = ((rec.trigger_at_ms - now) / 1000).max(0);
            theme::highlighted_card_frame(SEV_CRITICAL, theme::sev_bg(Severity::Critical)).show(ui, |ui| {
                theme::split_header_row(
                    ui,
                    |ui| {
                        theme::badge_pill(ui, "AUTO-RECONNECT", SEV_CRITICAL);
                        ui.label(
                            RichText::new(format!(
                                "{} -> Relaunching {} in {}s",
                                rec.reason,
                                theme::truncate_ellipsis(&mask_str(&rec.world_name, sm), 36),
                                rem_s
                            ))
                            .strong()
                            .color(TEXT_MAIN),
                        );
                    },
                    |ui| {
                        if theme::danger_button(ui, "Cancel").clicked() {
                            self.engine.cancel_reconnect();
                        }
                        if ui.small_button("Launch Now").clicked() {
                            self.engine.rejoin_last_instance_now();
                        }
                    },
                );
            });
            ui.add_space(5.0);
        }

        // Active Join Banners (Persistent Notes + Watchlist + Flagged arrivals)
        for b in &snap.active_join_banners {
            let col = theme::sev_color(b.severity);
            theme::highlighted_card_frame(col, theme::sev_bg(b.severity)).show(ui, |ui| {
                theme::split_header_row(
                    ui,
                    |ui| {
                        theme::badge_pill(ui, "JOIN ALERT", col);
                        ui.label(
                            RichText::new(mask_str(&b.display_name, sm))
                                .size(13.0)
                                .strong()
                                .color(TEXT_MAIN),
                        );
                        for wt in b.watchlist_tags.iter().take(3) {
                            theme::badge_pill(ui, wt, SEV_HIGH);
                        }
                        for et in b.entity_tags.iter().take(3) {
                            theme::badge_pill(ui, &et.tag_name, theme::parse_hex_color(&et.color, ACCENT_CYAN));
                        }
                    },
                    |ui| {
                        if ui.small_button("Dismiss").clicked() {
                            self.engine.dismiss_join_banner(&b.id);
                        }
                        if ui.small_button("Trust/Ignore").clicked() {
                            self.engine.trust_ignore_user(b.user_id.as_deref(), &b.display_name);
                            self.engine.dismiss_join_banner(&b.id);
                        }
                        if ui.small_button("Inspect").clicked() {
                            self.modal = Some(PlayerModalTarget::open_basic(
                                b.user_key.clone(),
                                b.user_id.clone(),
                                b.display_name.clone(),
                            ));
                        }
                    },
                );
                for n in &b.notes {
                    ui.label(
                        RichText::new(format!("[{}] {}", n.category_tag, n.content))
                            .size(11.2)
                            .color(Color32::from_rgb(207, 250, 254)),
                    );
                }
                for fs in &b.flag_summary {
                    ui.label(RichText::new(fs).size(10.5).color(TEXT_MUTED));
                }
            });
            ui.add_space(4.0);
        }

        // Transient status feedback
        if let Some(msg) = &snap.status_message {
            ui.label(
                RichText::new(format!("› {}", theme::truncate_ellipsis(msg, 120)))
                    .size(10.5)
                    .color(ACCENT_CYAN),
            );
            ui.add_space(2.0);
        }
    }
}

impl eframe::App for SentinelApp {
    fn clear_color(&self, _visuals: &egui::Visuals) -> [f32; 4] {
        // Transparent clear so secondary HUD viewports never render an opaque black square!
        // (The main window panels paint solid BG_ROOT / BG_PANEL over their entire rect.)
        [0.0, 0.0, 0.0, 0.0]
    }

    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        static FIRST_FRAME: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(true);
        let log_first = FIRST_FRAME.swap(false, std::sync::atomic::Ordering::Relaxed);
        if log_first {
            crate::write_startup_log("First update() entered");
        }
        theme::ensure_black_theme(ctx);
        if !self.theme_initialized {
            theme::apply_black_theme(ctx);
            self.theme_initialized = true;
        }

        let had_ui_input = ctx.input(|i| {
            i.pointer.any_released()
                || i.pointer.any_pressed()
                || i.events.iter().any(|e| {
                    matches!(
                        e,
                        egui::Event::Key { pressed: true, .. } | egui::Event::Text(_)
                    )
                })
        });
        if !self.startup_rect_checked {
            self.startup_rect_checked = true;
            let (cur_rect, outer_rect) = ctx.input(|i| (i.viewport().inner_rect, i.viewport().outer_rect));
            let too_small = cur_rect
                .map(|r| r.width() < 860.0 || r.height() < 520.0)
                .unwrap_or(false);
            let offscreen = outer_rect
                .map(|r| r.max.x < 80.0 || r.max.y < 80.0 || r.min.x < -120.0 || r.min.y < -80.0)
                .unwrap_or(false);
            ctx.send_viewport_cmd(egui::ViewportCommand::MinInnerSize(egui::vec2(920.0, 580.0)));
            if too_small {
                ctx.send_viewport_cmd(egui::ViewportCommand::InnerSize(egui::vec2(1240.0, 780.0)));
            }
            if offscreen {
                ctx.send_viewport_cmd(egui::ViewportCommand::OuterPosition(egui::pos2(120.0, 80.0)));
            }
        }
        let cache_ttl = if self.overlay_state.show_perf_hud || self.overlay_state.show_single_instance_hud {
            std::time::Duration::from_millis(320)
        } else {
            std::time::Duration::from_millis(450)
        };
        let snap_arc = match &self.cached_snap {
            Some((ts, s)) if ts.elapsed() < cache_ttl => std::sync::Arc::clone(s),
            _ => {
                let s = self.engine.get_snapshot_arc();
                self.cached_snap = Some((std::time::Instant::now(), std::sync::Arc::clone(&s)));
                self.last_perf_refresh = std::time::Instant::now();
                s
            }
        };
        let snap = snap_arc.as_ref();
        let target_zoom = snap.settings.ui_scale.clamp(0.75, 1.15);
        if (ctx.zoom_factor() - target_zoom).abs() > 0.005 {
            ctx.set_zoom_factor(target_zoom);
        }
        // Global Windows Hotkeys (read-only GetAsyncKeyState, zero hooks)
        if snap.settings.global_hotkeys_enabled {
            for act in crate::win32::poll_global_hotkeys() {
                match act {
                    crate::win32::GlobalHotkeyAction::ToggleCircularHuds => {
                        self.overlay_state.show_single_instance_hud =
                            !self.overlay_state.show_single_instance_hud;
                    }
                    crate::win32::GlobalHotkeyAction::ToggleHudLock => {
                        let mut s = snap.settings.clone();
                        s.circular_hud_passthrough = !s.circular_hud_passthrough;
                        self.engine.update_settings(s);
                    }
                    crate::win32::GlobalHotkeyAction::TriggerOcrScan => {
                        self.engine.trigger_ocr_scan_now();
                    }
                    crate::win32::GlobalHotkeyAction::ToggleF12ReportOverlay => {
                        self.overlay_state.show_f12_report_overlay =
                            !self.overlay_state.show_f12_report_overlay;
                    }
                    crate::win32::GlobalHotkeyAction::StreamerPanic => {
                        self.overlay_state.show_single_instance_hud = false;
                        self.overlay_state.show_perf_hud = false;
                        self.overlay_state.show_chatbox_keywords_hud = false;
                        self.overlay_state.show_audio_keywords_hud = false;
                        self.overlay_state.show_lang_mod_queue_hud = false;
                        self.overlay_state.show_instance_mod_hud = false;
                        self.overlay_state.show_circle_roster_hud = false;
                        self.overlay_state.show_circle_groups_hud = false;
                        self.overlay_state.show_circle_mod_hud = false;
                        self.overlay_state.show_mini_roster = false;
                        self.overlay_state.show_groups_mod_mini = false;
                        self.overlay_state.show_quick_chatpad_window = false;
                        self.overlay_state.open_category_minis.clear();
                        let mut s = snap.settings.clone();
                        s.streamer_mode_enabled = true;
                        self.engine.update_settings(s);
                    }
                }
            }
        }
        if log_first {
            crate::write_startup_log(&format!(
                "First get_snapshot ok: players={} streamer_mode={}",
                snap.players.len(),
                snap.settings.streamer_mode_enabled
            ));
        }
        self.sync_always_on_top(ctx, snap.settings.always_on_top);

        self.render_sidebar(ctx, &snap);
        vrcx_panels::render_friends_sidebar(
            ctx,
            &mut self.friends_sidebar,
            &snap,
            &self.engine,
            &mut self.modal,
            &mut self.auth_modal,
        );
        self.render_topbar(ctx, &snap);

        egui::CentralPanel::default()
            .frame(
                egui::Frame::none()
                    .fill(BG_ROOT)
                    .inner_margin(egui::Margin::symmetric(10.0, 8.0)),
            )
            .show(ctx, |ui| {
                ui.set_max_width(ui.available_width());
                self.render_banners(ui, &snap);
                match self.page {
                    NavPage::LiveRoster => roster::render(
                        ui,
                        &mut self.roster_state,
                        &snap,
                        &self.engine,
                        &mut self.modal,
                    ),
                    NavPage::Avatars => avatars::render(
                        ui,
                        &mut self.avatars_state,
                        &snap,
                        &self.engine,
                        &mut self.modal,
                    ),
                    NavPage::Watchlist => watchlist::render(
                        ui,
                        &mut self.watchlist_state,
                        &snap,
                        &self.engine,
                        &mut self.modal,
                    ),
                    NavPage::Alerts => watchlist::render_alerts_page(
                        ui,
                        &mut self.watchlist_state,
                        &snap,
                        &self.engine,
                        &mut self.modal,
                    ),
                    NavPage::GroupOps => groups::render(
                        ui,
                        &mut self.groups_state,
                        &snap,
                        &self.engine,
                        &mut self.modal,
                    ),
                    NavPage::NotesConnections => notes_connections::render(
                        ui,
                        &mut self.notes_state,
                        &snap,
                        &self.engine,
                        &mut self.modal,
                    ),
                    NavPage::SocialHub => social::render(
                        ui,
                        &mut self.social_state,
                        &snap,
                        &self.engine,
                        &mut self.modal,
                    ),
                    NavPage::ChartsHistory => analytics_media::render_history_charts(
                        ui,
                        ctx,
                        &mut self.analytics_state,
                        &snap,
                        &self.engine,
                        &mut self.textures,
                        &mut self.modal,
                    ),
                    NavPage::VoiceChatbox => chat_voice::render(
                        ui,
                        &mut self.chat_voice_state,
                        &mut self.overlay_state,
                        &snap,
                        &self.engine,
                    ),
                    NavPage::ModerationChat => tools_settings::render_moderation_chat(
                        ui,
                        &mut self.tools_state,
                        &mut self.overlay_state,
                        &snap,
                        &self.engine,
                        &mut self.modal,
                    ),
                    NavPage::ToolsLauncher => tools_settings::render_tools_view(
                        ui,
                        &mut self.tools_state,
                        &snap,
                        &self.engine,
                        &mut self.modal,
                    ),
                    NavPage::SettingsStorage => tools_settings::render_settings_view(
                        ui,
                        &mut self.tools_state,
                        &snap,
                        &self.engine,
                    ),
                }
            });

        // Player Dossier Modal
        render_player_modal(
            ctx,
            &mut self.modal,
            &snap.players,
            &snap.recent_left,
            snap.last_disconnected_instance.as_ref(),
            &snap.custom_tags,
            snap.instance.location.as_deref(),
            snap.instance.active_group_id.as_deref(),
            snap.settings.streamer_mode_enabled,
            &snap,
            &self.engine,
            &mut self.textures,
            &mut self.overlay_state,
        );

        // VRCX Account / Login, World Inspector & New Instance Builder Modals
        vrcx_panels::render_auth_modal(ctx, &mut self.auth_modal, &snap, &self.engine);
        vrcx_panels::render_world_inspector_modal(
            ctx,
            &snap,
            &self.engine,
            &mut self.new_instance_dialog,
        );
        vrcx_panels::render_new_instance_dialog(
            ctx,
            &mut self.new_instance_dialog,
            &snap,
            &self.engine,
        );

        // Secondary Floating Overlays & Popup Corner HUD
        overlays::render_secondary_viewports(
            ctx,
            &mut self.overlay_state,
            &snap,
            &self.engine,
            &mut self.modal,
        );
        radial_report::render_radial_report_viewport(
            ctx,
            &mut self.overlay_state,
            &mut self.radial_state,
            &snap,
            &self.engine,
        );

        // Keep light periodic refresh alive for animations/countdowns/live voice meters
        if log_first {
            crate::write_startup_log("First update() completed cleanly");
        }
        if had_ui_input {
            self.cached_snap = None;
            ctx.request_repaint();
            return;
        }
        let refresh_ms = if snap.speech_mic_active
            || snap.speech_speaker_active
            || snap.device_login.is_some()
            || snap.pending_reconnect.is_some()
        {
            220
        } else {
            1000
        };
        ctx.request_repaint_after(std::time::Duration::from_millis(refresh_ms));
    }
}
