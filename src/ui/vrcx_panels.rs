use crate::engine::{SentinelEngine, Snapshot};
use crate::models::{AuthStatus, NoteEntityType, Severity, VrcFriend};
use crate::theme::{
    self, ACCENT_BLUE, ACCENT_CYAN, ACCENT_PURPLE, BG_CARD, BG_CARD_ALT, BG_PANEL, BORDER_CRISP,
    SEV_CRITICAL, SEV_TRUSTED, SEV_WARNING, TEXT_DIM, TEXT_MAIN, TEXT_MUTED,
};
use crate::ui::helpers::{mask_str, PlayerModalTarget};
use crate::vrc_api::build_vrc_instance_id;
use eframe::egui::{self, Color32, RichText, Stroke, Ui};
use std::collections::BTreeMap;

pub struct AuthModalState {
    pub open: bool,
    pub username: String,
    pub password: String,
    pub twofa_code: String,
    pub selected_2fa_method: String,
    pub status_draft: String,
    pub status_desc_draft: String,
    pub status_synced_once: bool,
}

impl Default for AuthModalState {
    fn default() -> Self {
        Self {
            open: false,
            username: String::new(),
            password: String::new(),
            twofa_code: String::new(),
            selected_2fa_method: String::new(),
            status_draft: "active".to_string(),
            status_desc_draft: String::new(),
            status_synced_once: false,
        }
    }
}

pub struct NewInstanceDialogState {
    pub open: bool,
    pub world_id: String,
    pub world_name: String,
    pub instance_type: String, // "public" | "friends_plus" | "friends" | "invite_plus" | "invite" | "group"
    pub group_id: String,
    pub group_access: String, // "public" | "plus" | "members"
    pub region: String,       // "us" | "use" | "eu" | "jp"
    pub age_gate: bool,
    pub fav_world_group: String,
}

impl Default for NewInstanceDialogState {
    fn default() -> Self {
        Self {
            open: false,
            world_id: String::new(),
            world_name: String::new(),
            instance_type: "friends_plus".to_string(),
            group_id: String::new(),
            group_access: "plus".to_string(),
            region: "us".to_string(),
            age_gate: false,
            fav_world_group: "worlds1".to_string(),
        }
    }
}

impl NewInstanceDialogState {
    pub fn open_for_world(&mut self, wid: String, wname: String) {
        self.world_id = wid;
        self.world_name = wname;
        self.open = true;
    }
}

pub struct FriendsSidebarState {
    pub search_q: String,
    pub group_by_instance: bool,
    pub show_same_instance: bool,
    pub show_online: bool,
    pub show_active: bool,
    pub show_offline: bool,
}

impl Default for FriendsSidebarState {
    fn default() -> Self {
        Self {
            search_q: String::new(),
            group_by_instance: true,
            show_same_instance: true,
            show_online: true,
            show_active: true,
            show_offline: false,
        }
    }
}

pub fn vrc_status_color(status: Option<&str>, state: &str) -> Color32 {
    if state == "offline" {
        return TEXT_DIM;
    }
    match status.unwrap_or("active").to_ascii_lowercase().as_str() {
        "join me" => ACCENT_CYAN,
        "ask me" => SEV_WARNING,
        "busy" => SEV_CRITICAL,
        _ => SEV_TRUSTED,
    }
}

pub fn render_auth_modal(
    ctx: &egui::Context,
    state: &mut AuthModalState,
    snap: &Snapshot,
    engine: &SentinelEngine,
) {
    if !state.open {
        return;
    }
    let mut keep_open = true;
    let screen = ctx.screen_rect();
    let max_w = (screen.width() - 48.0).clamp(360.0, 440.0);
    let max_h = (screen.height() - 64.0).clamp(320.0, 560.0);
    egui::Window::new("VRChat Account & API Session")
        .open(&mut keep_open)
        .frame(
            egui::Frame::window(&ctx.style())
                .fill(crate::theme::BG_ROOT)
                .stroke(Stroke::new(1.0_f32, Color32::from_rgb(44, 48, 66))),
        )
        .constrain(true)
        .resizable(false)
        .collapsible(false)
        .default_width(max_w)
        .max_width(max_w)
        .max_height(max_h)
        .anchor(egui::Align2::CENTER_CENTER, egui::vec2(0.0, 0.0))
        .show(ctx, |ui| {
            ui.set_max_width(ui.available_width());
            // Server health indicator
            if let Some(st) = &snap.server_status {
                let col = if st.indicator == "none" {
                    SEV_TRUSTED
                } else {
                    SEV_WARNING
                };
                ui.horizontal(|ui| {
                    theme::status_dot(ui, col, 8.0);
                    ui.label(
                        RichText::new(format!("VRChat API Status: {}", st.description))
                            .size(11.0)
                            .color(col),
                    );
                });
                ui.add_space(4.0);
            }

            match snap.auth.status {
                AuthStatus::Authenticated => {
                    if !state.status_synced_once {
                        state.status_draft = snap
                            .auth
                            .status_text
                            .clone()
                            .unwrap_or_else(|| "active".to_string());
                        state.status_desc_draft =
                            snap.auth.status_description.clone().unwrap_or_default();
                        state.status_synced_once = true;
                    }
                    theme::glass_card_frame(SEV_TRUSTED).show(ui, |ui| {
                        ui.horizontal(|ui| {
                            theme::status_dot(ui, SEV_TRUSTED, 10.0);
                            ui.label(
                                RichText::new(
                                    snap.auth.display_name.as_deref().unwrap_or("Signed In"),
                                )
                                .size(15.0)
                                .strong()
                                .color(TEXT_MAIN),
                            );
                            if snap.auth.is_vrc_plus {
                                theme::badge_pill(ui, "VRC+", ACCENT_PURPLE);
                            }
                            theme::badge_pill(
                                ui,
                                if snap.auth.pipeline_connected {
                                    "WebSocket LIVE"
                                } else {
                                    "WS Connecting..."
                                },
                                if snap.auth.pipeline_connected {
                                    ACCENT_CYAN
                                } else {
                                    SEV_WARNING
                                },
                            );
                        });
                        if let Some(uid) = &snap.auth.user_id {
                            ui.label(RichText::new(uid).size(10.5).color(TEXT_DIM));
                        }
                    });
                    ui.add_space(8.0);
                    ui.label(RichText::new("Update VRChat Status").strong().color(ACCENT_CYAN));
                    ui.horizontal(|ui| {
                        for st in ["join me", "active", "ask me", "busy"] {
                            let col = vrc_status_color(Some(st), "online");
                            if theme::pill_toggle_button(ui, st, state.status_draft == st, col)
                                .clicked()
                            {
                                state.status_draft = st.to_string();
                            }
                        }
                    });
                    ui.add(
                        egui::TextEdit::singleline(&mut state.status_desc_draft)
                            .desired_width(f32::INFINITY)
                            .hint_text("Status message..."),
                    );
                    ui.add_space(6.0);
                    ui.horizontal(|ui| {
                        if ui.button("Save Status").clicked() {
                            engine.update_self_status(
                                state.status_draft.clone(),
                                state.status_desc_draft.clone(),
                                None,
                                None,
                            );
                        }
                        if ui.button("Sync Friends & Groups").clicked() {
                            engine.sync_social_now();
                            engine.scan_lobby_profiles();
                        }
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            if theme::danger_button(ui, "Sign Out").clicked() {
                                state.status_synced_once = false;
                                engine.logout();
                            }
                        });
                    });
                }
                AuthStatus::Requires2FA => {
                    // Always auto-select VRChat's actual returned method (e.g. emailOtp vs totp)
                    if !snap.auth.two_factor_methods.is_empty()
                        && !snap
                            .auth
                            .two_factor_methods
                            .iter()
                            .any(|m| m.eq_ignore_ascii_case(&state.selected_2fa_method))
                    {
                        state.selected_2fa_method = snap.auth.two_factor_methods[0].clone();
                    }
                    theme::glass_card_frame(SEV_WARNING).show(ui, |ui| {
                        ui.label(
                            RichText::new("Two-Factor Authentication Required")
                                .size(14.0)
                                .strong()
                                .color(SEV_WARNING),
                        );
                        ui.label(
                            RichText::new(
                                "Check your authenticator app or email inbox for your 6-digit VRChat verification code.",
                            )
                            .size(11.0)
                            .color(TEXT_MUTED),
                        );
                        if let Some(err) = &snap.auth.error {
                            ui.label(RichText::new(err).size(11.5).color(SEV_CRITICAL));
                        }
                        ui.add_space(4.0);
                        ui.horizontal(|ui| {
                            ui.label("Method:");
                            for m in &snap.auth.two_factor_methods {
                                let lbl = match m.to_ascii_lowercase().as_str() {
                                    "emailotp" => "Email Code (emailOtp)",
                                    "totp" => "Authenticator (TOTP)",
                                    "otp" => "Recovery Code (OTP)",
                                    _ => m.as_str(),
                                };
                                if theme::pill_toggle_button(
                                    ui,
                                    lbl,
                                    state.selected_2fa_method.eq_ignore_ascii_case(m),
                                    ACCENT_CYAN,
                                )
                                .clicked()
                                {
                                    state.selected_2fa_method = m.clone();
                                }
                            }
                        });
                        ui.add_space(4.0);
                        ui.horizontal(|ui| {
                            let resp = ui.add(
                                egui::TextEdit::singleline(&mut state.twofa_code)
                                    .desired_width(180.0)
                                    .hint_text("123456"),
                            );
                            let enter =
                                resp.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
                            if (ui.button("Verify Code").clicked() || enter)
                                && !state.twofa_code.trim().is_empty()
                            {
                                let method = if state.selected_2fa_method.is_empty() {
                                    snap.auth
                                        .two_factor_methods
                                        .first()
                                        .cloned()
                                        .unwrap_or_else(|| "totp".to_string())
                                } else {
                                    state.selected_2fa_method.clone()
                                };
                                engine.verify_2fa(method, state.twofa_code.trim().to_string());
                                state.twofa_code.clear();
                            }
                            if ui.small_button("Back / Reset").clicked() {
                                engine.logout();
                            }
                        });
                    });
                }
                _ => {
                    // Option 1: 1-Click VRChat.com Browser Login (Device Code - VRCX QrLogin parity)
                    theme::glass_card_frame(ACCENT_CYAN).show(ui, |ui| {
                        ui.label(
                            RichText::new("Option 1: Sign In via VRChat.com Browser (Easiest)")
                                .size(13.0)
                                .strong()
                                .color(ACCENT_CYAN),
                        );
                        ui.label(
                            RichText::new(
                                "Opens VRChat's official login approval page in your browser — no typing passwords or fighting 2FA codes.",
                            )
                            .size(11.0)
                            .color(TEXT_MUTED),
                        );
                        if let Some(dev) = &snap.device_login {
                            ui.add_space(4.0);
                            ui.horizontal(|ui| {
                                ui.label(RichText::new("Code:").color(TEXT_MUTED));
                                ui.label(
                                    RichText::new(&dev.user_code)
                                        .size(20.0)
                                        .strong()
                                        .color(ACCENT_CYAN),
                                );
                                if ui.small_button("Open Browser Link").clicked() {
                                    crate::win32::open_external_url(&dev.verification_url);
                                }
                                if ui.small_button("Cancel").clicked() {
                                    engine.cancel_device_login();
                                }
                            });
                        } else {
                            ui.add_space(4.0);
                            if ui.button("Sign In with VRChat.com Browser").clicked() {
                                engine.start_device_login();
                            }
                        }
                        if let Some(ds) = &snap.device_login_status {
                            ui.label(RichText::new(ds).size(11.0).color(SEV_WARNING));
                        }
                    });

                    ui.add_space(8.0);

                    // Option 2: Direct Username / Email + Password
                    theme::card_frame().show(ui, |ui| {
                        ui.label(
                            RichText::new("Option 2: Username / Email & Password")
                                .size(13.0)
                                .strong()
                                .color(TEXT_MAIN),
                        );
                        if let Some(err) = &snap.auth.error {
                            ui.label(RichText::new(err).size(11.5).color(SEV_CRITICAL));
                        }
                        ui.add_space(4.0);
                        ui.label(RichText::new("VRChat Username or Email").size(11.0).color(TEXT_MUTED));
                        ui.add(
                            egui::TextEdit::singleline(&mut state.username)
                                .desired_width(f32::INFINITY)
                                .hint_text("Username or email"),
                        );
                        ui.add_space(4.0);
                        ui.label(RichText::new("Password").size(11.0).color(TEXT_MUTED));
                        let pwd_resp = ui.add(
                            egui::TextEdit::singleline(&mut state.password)
                                .password(true)
                                .desired_width(f32::INFINITY)
                                .hint_text("Password"),
                        );
                        let enter =
                            pwd_resp.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
                        ui.add_space(6.0);
                        ui.horizontal(|ui| {
                            if (ui.button("Sign In to VRChat").clicked() || enter)
                                && !state.username.trim().is_empty()
                                && !state.password.is_empty()
                            {
                                engine.login(state.username.trim().to_string(), state.password.clone());
                                state.password.clear();
                            }
                            ui.label(
                                RichText::new("Cookies encrypted locally via Windows DPAPI")
                                    .size(10.0)
                                    .color(TEXT_DIM),
                            );
                        });
                    });
                }
            }
        });
    state.open = keep_open;
}

pub fn render_world_inspector_modal(
    ctx: &egui::Context,
    snap: &Snapshot,
    engine: &SentinelEngine,
    new_inst: &mut NewInstanceDialogState,
) {
    let Some(w) = &snap.inspected_world else {
        return;
    };
    let mut keep_open = true;
    let screen = ctx.screen_rect();
    let max_w = (screen.width() - 48.0).clamp(380.0, 540.0);
    let max_h = (screen.height() - 64.0).clamp(320.0, 520.0);
    egui::Window::new(format!("World Inspector — {}", theme::truncate_ellipsis(&w.name, 28)))
        .id(egui::Id::new("world_inspector_modal"))
        .open(&mut keep_open)
        .frame(
            egui::Frame::window(&ctx.style())
                .fill(crate::theme::BG_ROOT)
                .stroke(Stroke::new(1.0_f32, Color32::from_rgb(44, 48, 66))),
        )
        .constrain(true)
        .default_pos(screen.center())
        .pivot(egui::Align2::CENTER_CENTER)
        .resizable(true)
        .default_width(max_w)
        .max_width(max_w)
        .max_height(max_h)
        .show(ctx, |ui| {
            ui.set_max_width(ui.available_width());
            ui.horizontal_wrapped(|ui| {
                ui.label(RichText::new(&w.name).size(14.5).strong().color(TEXT_MAIN));
                theme::badge_pill(
                    ui,
                    &w.release_status.to_uppercase(),
                    if w.release_status == "public" { SEV_TRUSTED } else { ACCENT_PURPLE },
                );
                if w.is_pc {
                    theme::badge_pill(ui, "PC", ACCENT_BLUE);
                }
                if w.is_quest {
                    theme::badge_pill(ui, "Quest/Android", SEV_TRUSTED);
                }
            });
            ui.label(RichText::new(format!("by {}  •  {}", w.author_name, w.id)).size(11.0).color(TEXT_MUTED));
            ui.add_space(4.0);
            ui.horizontal_wrapped(|ui| {
                theme::badge_pill(ui, &format!("{} Online", w.occupants), ACCENT_CYAN);
                theme::badge_pill(ui, &format!("Cap {} (Rec {})", w.capacity, w.recommended_capacity), TEXT_MUTED);
                theme::badge_pill(ui, &format!("{} Visits", w.visits), TEXT_DIM);
                theme::badge_pill(ui, &format!("{} Favs", w.favorites), ACCENT_PURPLE);
            });
            if !w.description.trim().is_empty() {
                ui.add_space(6.0);
                theme::card_frame().show(ui, |ui| {
                    ui.label(RichText::new(&w.description).size(11.5).color(TEXT_MAIN));
                });
            }
            ui.add_space(8.0);
            ui.horizontal_wrapped(|ui| {
                if ui.button("Create New Instance...").clicked() {
                    new_inst.open_for_world(w.id.clone(), w.name.clone());
                }
                if ui.button("Launch World").clicked() {
                    engine.launch_world_with_options(&w.id, None);
                }
                if ui.button("+ VRChat Favorite").clicked() {
                    engine.add_vrc_favorite("world", &w.id, &new_inst.fav_world_group);
                }
                if ui.button("+ World Note").clicked() {
                    engine.save_note(
                        None,
                        NoteEntityType::World,
                        &w.id,
                        &w.name,
                        "World",
                        Severity::Info,
                        &format!("World by {} (cap {})", w.author_name, w.capacity),
                        true,
                        true,
                    );
                }
                if ui.small_button("Open Web Page").clicked() {
                    crate::win32::open_external_url(&format!("https://vrchat.com/home/world/{}", w.id));
                }
            });
        });
    if !keep_open {
        engine.clear_inspected_world();
    }
}

pub fn render_new_instance_dialog(
    ctx: &egui::Context,
    state: &mut NewInstanceDialogState,
    snap: &Snapshot,
    engine: &SentinelEngine,
) {
    if !state.open {
        return;
    }
    if state.world_id.is_empty() {
        if let Some(wid) = &snap.instance.world_id {
            state.world_id = wid.clone();
            state.world_name = snap
                .instance
                .world_name
                .clone()
                .unwrap_or_else(|| wid.clone());
        }
    }
    if state.group_id.is_empty() {
        if let Some(g) = snap.my_groups.first() {
            state.group_id = g.id.clone();
        }
    }

    let mut keep_open = true;
    let screen = ctx.screen_rect();
    let max_w = (screen.width() - 48.0).clamp(360.0, 460.0);
    let max_h = (screen.height() - 64.0).clamp(320.0, 540.0);
    egui::Window::new("Create New VRChat Instance")
        .open(&mut keep_open)
        .frame(
            egui::Frame::window(&ctx.style())
                .fill(crate::theme::BG_ROOT)
                .stroke(Stroke::new(1.0_f32, Color32::from_rgb(44, 48, 66))),
        )
        .constrain(true)
        .resizable(false)
        .default_width(max_w)
        .max_width(max_w)
        .max_height(max_h)
        .anchor(egui::Align2::CENTER_CENTER, egui::vec2(0.0, 0.0))
        .show(ctx, |ui| {
            ui.set_max_width(ui.available_width());
            ui.label(RichText::new("World ID (wrld_...)").size(11.0).color(TEXT_MUTED));
            ui.add(
                egui::TextEdit::singleline(&mut state.world_id)
                    .desired_width(f32::INFINITY)
                    .hint_text("wrld_..."),
            );
            if !state.world_name.is_empty() {
                ui.label(RichText::new(&state.world_name).size(11.5).color(ACCENT_CYAN));
            }
            ui.add_space(6.0);

            ui.label(RichText::new("Access Type").size(11.5).strong().color(TEXT_MAIN));
            ui.horizontal_wrapped(|ui| {
                for (k, lbl) in [
                    ("public", "Public"),
                    ("friends_plus", "Friends+"),
                    ("friends", "Friends"),
                    ("invite_plus", "Invite+"),
                    ("invite", "Invite"),
                    ("group", "Group"),
                ] {
                    if theme::pill_toggle_button(ui, lbl, state.instance_type == k, ACCENT_CYAN)
                        .clicked()
                    {
                        state.instance_type = k.to_string();
                    }
                }
            });

            if state.instance_type == "group" {
                ui.add_space(4.0);
                ui.horizontal(|ui| {
                    ui.label("Group:");
                    egui::ComboBox::from_id_salt("new_inst_group_cb")
                        .selected_text(
                            snap.my_groups
                                .iter()
                                .find(|g| g.id == state.group_id)
                                .map(|g| g.name.as_str())
                                .unwrap_or("Select Group"),
                        )
                        .show_ui(ui, |ui| {
                            for g in &snap.my_groups {
                                ui.selectable_value(&mut state.group_id, g.id.clone(), &g.name);
                            }
                        });
                });
                ui.horizontal(|ui| {
                    ui.label("Group Access:");
                    for (k, lbl) in [
                        ("public", "Group Public"),
                        ("plus", "Group+"),
                        ("members", "Group Members"),
                    ] {
                        if theme::pill_toggle_button(
                            ui,
                            lbl,
                            state.group_access == k,
                            ACCENT_PURPLE,
                        )
                        .clicked()
                        {
                            state.group_access = k.to_string();
                        }
                    }
                });
                ui.checkbox(&mut state.age_gate, "18+ Age-Gated Instance (~ageGate)");
            }

            ui.add_space(6.0);
            ui.label(RichText::new("Server Region").size(11.5).strong().color(TEXT_MAIN));
            ui.horizontal(|ui| {
                for (k, lbl) in [
                    ("us", "US West"),
                    ("use", "US East"),
                    ("eu", "Europe"),
                    ("jp", "Japan"),
                ] {
                    if theme::pill_toggle_button(ui, lbl, state.region == k, ACCENT_BLUE).clicked()
                    {
                        state.region = k.to_string();
                    }
                }
            });

            ui.add_space(8.0);
            let uid = snap
                .auth
                .user_id
                .as_deref()
                .or(snap.instance.local_user_id.as_deref())
                .unwrap_or("usr_self");
            let can_build = state.world_id.trim().starts_with("wrld_")
                && (state.instance_type != "group" || state.group_id.starts_with("grp_"));

            ui.horizontal(|ui| {
                if ui
                    .add_enabled(can_build, egui::Button::new("Launch in VRChat"))
                    .clicked()
                {
                    let iid = build_vrc_instance_id(
                        &state.instance_type,
                        uid,
                        &state.group_id,
                        &state.group_access,
                        &state.region,
                        state.age_gate,
                    );
                    engine.launch_world_with_options(state.world_id.trim(), Some(&iid));
                }
                if ui
                    .add_enabled(
                        can_build && snap.auth.status == AuthStatus::Authenticated,
                        egui::Button::new("Self-Invite"),
                    )
                    .clicked()
                {
                    let iid = build_vrc_instance_id(
                        &state.instance_type,
                        uid,
                        &state.group_id,
                        &state.group_access,
                        &state.region,
                        state.age_gate,
                    );
                    engine.self_invite(state.world_id.trim().to_string(), iid);
                }
                if ui
                    .add_enabled(can_build, egui::Button::new("Copy Launch Link"))
                    .clicked()
                {
                    let iid = build_vrc_instance_id(
                        &state.instance_type,
                        uid,
                        &state.group_id,
                        &state.group_access,
                        &state.region,
                        state.age_gate,
                    );
                    let link = format!(
                        "https://vrchat.com/home/launch?worldId={}&instanceId={}",
                        state.world_id.trim(),
                        iid
                    );
                    ui.ctx().copy_text(link);
                }
            });
        });
    state.open = keep_open;
}

pub fn render_friends_sidebar(
    ctx: &egui::Context,
    state: &mut FriendsSidebarState,
    snap: &Snapshot,
    engine: &SentinelEngine,
    modal: &mut Option<PlayerModalTarget>,
    auth_modal: &mut AuthModalState,
) {
    if !snap.settings.show_friends_sidebar {
        return;
    }
    let sm = snap.settings.streamer_mode_enabled;

    egui::SidePanel::right("vrcx_friends_sidebar")
        .exact_width(212.0)
        .resizable(true)
        .min_width(185.0)
        .max_width(290.0)
        .frame(
            egui::Frame::none()
                .fill(BG_PANEL)
                .stroke(Stroke::new(1.0_f32, BORDER_CRISP))
                .inner_margin(egui::Margin::symmetric(7.0, 8.0)),
        )
        .show(ctx, |ui| {
            // Search + Refresh header (VRCX Sidebar parity)
            ui.horizontal(|ui| {
                ui.add(
                    egui::TextEdit::singleline(&mut state.search_q)
                        .desired_width(ui.available_width() - 56.0)
                        .hint_text("Search friends..."),
                );
                if ui
                    .small_button("↻")
                    .on_hover_text("Refresh VRChat Friends & Social")
                    .clicked()
                {
                    engine.sync_social_now();
                }
                if theme::pill_toggle_button(ui, "Grp", state.group_by_instance, ACCENT_CYAN)
                    .on_hover_text("Group online friends by instance")
                    .clicked()
                {
                    state.group_by_instance = !state.group_by_instance;
                }
            });
            ui.add_space(6.0);

            if snap.auth.status != AuthStatus::Authenticated {
                theme::glass_card_frame(ACCENT_CYAN).show(ui, |ui| {
                    ui.label(
                        RichText::new("VRChat Friends & Presence")
                            .size(13.0)
                            .strong()
                            .color(ACCENT_CYAN),
                    );
                    ui.label(
                        RichText::new(
                            "Sign in to unlock live Friends locations, activity feed, world details, favorites, and group scanning.",
                        )
                        .size(11.0)
                        .color(TEXT_MUTED),
                    );
                    ui.add_space(6.0);
                    if ui.button("Sign In to VRChat...").clicked() {
                        auth_modal.open = true;
                    }
                });
                return;
            }

            let q = state.search_q.trim().to_ascii_lowercase();
            let cur_loc = snap.instance.location.as_deref().unwrap_or("");
            let matches_q = |f: &&VrcFriend| -> bool {
                q.is_empty()
                    || f.display_name.to_ascii_lowercase().contains(&q)
                    || f.world_name
                        .as_deref()
                        .unwrap_or("")
                        .to_ascii_lowercase()
                        .contains(&q)
                    || f.status_description
                        .as_deref()
                        .unwrap_or("")
                        .to_ascii_lowercase()
                        .contains(&q)
            };

            let same_inst: Vec<&VrcFriend> = snap
                .friends
                .iter()
                .filter(|f| {
                    !cur_loc.is_empty()
                        && f.location
                            .as_deref()
                            .map(|l| l.eq_ignore_ascii_case(cur_loc))
                            .unwrap_or(false)
                })
                .filter(matches_q)
                .collect();

            let online: Vec<&VrcFriend> = snap
                .friends
                .iter()
                .filter(|f| {
                    f.state == "online"
                        && !same_inst.iter().any(|s| s.id == f.id)
                })
                .filter(matches_q)
                .collect();

            let active: Vec<&VrcFriend> = snap
                .friends
                .iter()
                .filter(|f| f.state == "active")
                .filter(matches_q)
                .collect();

            let offline: Vec<&VrcFriend> = snap
                .friends
                .iter()
                .filter(|f| f.state == "offline")
                .filter(matches_q)
                .collect();

            egui::ScrollArea::vertical()
                .id_salt("vrcx_friends_scroll")
                .show(ui, |ui| {
                    // 1. Same Instance Friends
                    if !same_inst.is_empty() {
                        if ui
                            .selectable_label(
                                false,
                                RichText::new(format!(
                                    "{} IN YOUR LOBBY ({})",
                                    if state.show_same_instance { "▾" } else { "▸" },
                                    same_inst.len()
                                ))
                                .size(10.5)
                                .strong()
                                .color(ACCENT_CYAN),
                            )
                            .clicked()
                        {
                            state.show_same_instance = !state.show_same_instance;
                        }
                        if state.show_same_instance {
                            for f in &same_inst {
                                render_sidebar_friend_row(ui, f, snap, engine, modal, sm);
                            }
                        }
                        ui.add_space(6.0);
                    }

                    // 2. Online Friends
                    if ui
                        .selectable_label(
                            false,
                            RichText::new(format!(
                                "{} ONLINE IN WORLD ({})",
                                if state.show_online { "▾" } else { "▸" },
                                online.len()
                            ))
                            .size(10.5)
                            .strong()
                            .color(SEV_TRUSTED),
                        )
                        .clicked()
                    {
                        state.show_online = !state.show_online;
                    }
                    if state.show_online {
                        if state.group_by_instance {
                            let mut by_loc: BTreeMap<String, Vec<&VrcFriend>> = BTreeMap::new();
                            for f in &online {
                                let label = f
                                    .world_name
                                    .clone()
                                    .or_else(|| {
                                        f.location.as_deref().map(|l| {
                                            if l == "private" {
                                                "Private World".to_string()
                                            } else {
                                                l.to_string()
                                            }
                                        })
                                    })
                                    .unwrap_or_else(|| "Private World".to_string());
                                by_loc.entry(label).or_default().push(f);
                            }
                            for (wname, group) in by_loc {
                                ui.horizontal(|ui| {
                                    ui.label(
                                        RichText::new(format!(
                                            "{} ({})",
                                            mask_str(&wname, sm),
                                            group.len()
                                        ))
                                        .size(10.0)
                                        .strong()
                                        .color(ACCENT_BLUE),
                                    );
                                    if let Some(first_wid) = group.first().and_then(|f| f.world_id.as_deref()) {
                                        if first_wid.starts_with("wrld_") {
                                            let iid = group.first().and_then(|f| f.instance_id.as_deref());
                                            ui.with_layout(
                                                egui::Layout::right_to_left(egui::Align::Center),
                                                |ui| {
                                                    if ui.small_button("Join").clicked() {
                                                        engine.launch_world_with_options(first_wid, iid);
                                                    }
                                                },
                                            );
                                        }
                                    }
                                });
                                for f in group {
                                    render_sidebar_friend_row(ui, f, snap, engine, modal, sm);
                                }
                                ui.add_space(3.0);
                            }
                        } else {
                            for f in &online {
                                render_sidebar_friend_row(ui, f, snap, engine, modal, sm);
                            }
                        }
                    }

                    ui.add_space(6.0);
                    // 3. Active on Web / Mobile
                    if ui
                        .selectable_label(
                            false,
                            RichText::new(format!(
                                "{} ACTIVE ON WEB ({})",
                                if state.show_active { "▾" } else { "▸" },
                                active.len()
                            ))
                            .size(10.5)
                            .strong()
                            .color(ACCENT_BLUE),
                        )
                        .clicked()
                    {
                        state.show_active = !state.show_active;
                    }
                    if state.show_active {
                        for f in &active {
                            render_sidebar_friend_row(ui, f, snap, engine, modal, sm);
                        }
                    }

                    ui.add_space(6.0);
                    // 4. Offline
                    if ui
                        .selectable_label(
                            false,
                            RichText::new(format!(
                                "{} OFFLINE ({})",
                                if state.show_offline { "▾" } else { "▸" },
                                offline.len()
                            ))
                            .size(10.5)
                            .strong()
                            .color(TEXT_DIM),
                        )
                        .clicked()
                    {
                        state.show_offline = !state.show_offline;
                    }
                    if state.show_offline {
                        for f in offline.iter().take(120) {
                            render_sidebar_friend_row(ui, f, snap, engine, modal, sm);
                        }
                    }
                });
        });
}

fn render_sidebar_friend_row(
    ui: &mut Ui,
    f: &VrcFriend,
    snap: &Snapshot,
    engine: &SentinelEngine,
    modal: &mut Option<PlayerModalTarget>,
    sm: bool,
) {
    let dot_col = vrc_status_color(f.status.as_deref(), &f.state);
    egui::Frame::none()
        .fill(BG_CARD)
        .stroke(Stroke::new(1.0_f32, Color32::from_rgb(24, 28, 38)))
        .rounding(6.0)
        .inner_margin(egui::Margin::symmetric(7.0, 4.0))
        .show(ui, |ui| {
            ui.horizontal(|ui| {
                theme::status_dot(ui, dot_col, 7.5);
                if ui
                    .add(
                        egui::Button::new(
                            RichText::new(mask_str(&f.display_name, sm))
                                .size(11.5)
                                .strong()
                                .color(if f.state == "offline" { TEXT_MUTED } else { TEXT_MAIN }),
                        )
                        .frame(false),
                    )
                    .clicked()
                {
                    *modal = Some(PlayerModalTarget::open_basic(
                        f.id.to_ascii_lowercase(),
                        Some(f.id.clone()),
                        f.display_name.clone(),
                    ));
                }
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if f.state == "online" {
                        if ui.small_button("Req").on_hover_text("Request Invite").clicked() {
                            engine.send_request_invite(f.id.clone());
                        }
                        if let Some(loc) = snap.instance.location.as_deref() {
                            if ui.small_button("Inv").on_hover_text("Invite to your world").clicked() {
                                engine.send_invite(f.id.clone(), loc.to_string());
                            }
                        }
                    }
                });
            });
            if let Some(desc) = f.status_description.as_deref().filter(|s| !s.trim().is_empty()) {
                ui.label(
                    RichText::new(desc)
                        .size(9.5)
                        .color(TEXT_DIM),
                );
            }
        });
    ui.add_space(2.0);
    let _ = BG_CARD_ALT;
}
