use crate::detection::recommend_moderation_target;
use crate::engine::{SentinelEngine, Snapshot};
use crate::models::{QuickChatPreset, Severity};
use crate::theme::{
    self, ACCENT_BLUE, ACCENT_CYAN, ACCENT_GOLD, ACCENT_PURPLE, BG_CARD, BG_CARD_ALT, BG_ROOT,
    SEV_CRITICAL, SEV_HIGH, SEV_TRUSTED, SEV_WARNING, TEXT_DIM, TEXT_MAIN, TEXT_MUTED,
};
use crate::ui::helpers::{
    fmt_rel_ago, fmt_ts, fmt_ts_short, mask_str, quick_watchlist_upsert, PlayerModalTarget,
};
use egui::{Color32, RichText, Ui, ViewportBuilder, ViewportId};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum MiniCategoryKind {
    Watchlist,
    Notes,
    VoteKicks,
    Moderation,
    OnlineWatch,
}

impl MiniCategoryKind {
    pub fn label(&self) -> &'static str {
        match self {
            Self::Watchlist => "Watchlist Alerts",
            Self::Notes => "Persistent Notes",
            Self::VoteKicks => "Vote-Kicks (VTK)",
            Self::Moderation => "Kicks / Bans / AutoMod",
            Self::OnlineWatch => "Watchlist Online",
        }
    }

    pub fn viewport_id(&self) -> ViewportId {
        let name = match self {
            Self::Watchlist => "mini_cat_watchlist",
            Self::Notes => "mini_cat_notes",
            Self::VoteKicks => "mini_cat_vtk",
            Self::Moderation => "mini_cat_mod",
            Self::OnlineWatch => "mini_cat_online",
        };
        ViewportId::from_hash_of(name)
    }
}

pub struct OverlayState {
    pub show_single_instance_hud: bool,
    pub show_perf_hud: bool,
    pub single_hud_tab: u8, // 0=All (Groups+Users), 1=New & Bots Only, 2=Kick Queue, 3=Online People
    pub hud_online_filter: u8, // 0=All Online, 1=Friends, 2=Watchlist, 3=Joinable
    pub hud_online_search: String,
    pub show_mini_roster: bool,
    pub show_quick_chatpad_window: bool,
    pub show_groups_mod_mini: bool,
    pub show_chatbox_keywords_hud: bool,
    pub show_audio_keywords_hud: bool,
    pub show_lang_mod_queue_hud: bool,
    pub show_instance_mod_hud: bool,
    pub show_f12_report_overlay: bool,
    pub f12_preselect_user: Option<(Option<String>, String)>,
    pub kw_hud_multi_strike_only: bool,
    pub kw_hud_search: String,
    pub audio_hud_search: String,
    pub lang_queue_search: String,
    pub lang_queue_show_acked: bool,
    pub instance_mod_hud_filter: String,
    pub instance_mod_hud_only_current: bool,
    pub show_circle_roster_hud: bool,
    pub show_circle_groups_hud: bool,
    pub show_circle_mod_hud: bool,
    pub last_hud_size: f32,
    pub open_category_minis: Vec<MiniCategoryKind>,
    pub chatpad_cat_filter: String,
    pub chatpad_custom_text: String,
    pub chatpad_editing: bool,
    pub editing_preset_id: Option<String>,
    pub new_preset_label: String,
    pub new_preset_cat: String,
    pub new_preset_msg: String,
    pub new_preset_col: String,
    pub new_preset_hotkey: String,
}

impl Default for OverlayState {
    fn default() -> Self {
        Self {
            show_single_instance_hud: true,
            show_perf_hud: true,
            single_hud_tab: 0,
            hud_online_filter: 0,
            hud_online_search: String::new(),
            show_mini_roster: false,
            show_quick_chatpad_window: false,
            show_groups_mod_mini: false,
            show_chatbox_keywords_hud: false,
            show_audio_keywords_hud: false,
            show_lang_mod_queue_hud: false,
            show_instance_mod_hud: false,
            show_f12_report_overlay: false,
            f12_preselect_user: None,
            kw_hud_multi_strike_only: false,
            kw_hud_search: String::new(),
            audio_hud_search: String::new(),
            lang_queue_search: String::new(),
            lang_queue_show_acked: false,
            instance_mod_hud_filter: "all".to_string(),
            instance_mod_hud_only_current: true,
            show_circle_roster_hud: false,
            show_circle_groups_hud: false,
            show_circle_mod_hud: false,
            last_hud_size: 275.0,
            open_category_minis: Vec::new(),
            chatpad_cat_filter: "All".to_string(),
            chatpad_custom_text: String::new(),
            chatpad_editing: false,
            editing_preset_id: None,
            new_preset_label: String::new(),
            new_preset_cat: "Custom".to_string(),
            new_preset_msg: String::new(),
            new_preset_col: "#22d3ee".to_string(),
            new_preset_hotkey: String::new(),
        }
    }
}

impl OverlayState {
    pub fn toggle_category_mini(&mut self, kind: MiniCategoryKind) {
        if self.open_category_minis.contains(&kind) {
            self.open_category_minis.retain(|k| *k != kind);
        } else {
            self.open_category_minis.push(kind);
        }
    }
}

struct HudOnlinePerson {
    user_id: Option<String>,
    display_name: String,
    state_label: String,
    status: Option<String>,
    status_description: Option<String>,
    trust_rank: Option<String>,
    world_name: Option<String>,
    world_id: Option<String>,
    instance_id: Option<String>,
    location: Option<String>,
    is_friend: bool,
    is_in_lobby: bool,
    watchlist_sev: Option<Severity>,
}

fn collect_hud_online_people(snap: &Snapshot) -> Vec<HudOnlinePerson> {
    let mut map: std::collections::HashMap<String, HudOnlinePerson> = std::collections::HashMap::new();

    for f in snap.friends.iter().filter(|f| f.state != "offline") {
        let key = f.id.to_ascii_lowercase();
        let wl_sev = snap
            .watchlist
            .iter()
            .filter(|w| {
                w.entity_type == "user"
                    && (w.target_value.eq_ignore_ascii_case(&f.id)
                        || w.display_name.eq_ignore_ascii_case(&f.display_name))
            })
            .map(|w| w.severity)
            .max();
        let in_lobby = snap
            .players
            .iter()
            .any(|p| p.user_id.as_deref().is_some_and(|u| u.eq_ignore_ascii_case(&f.id)));
        map.insert(
            key,
            HudOnlinePerson {
                user_id: Some(f.id.clone()),
                display_name: f.display_name.clone(),
                state_label: f.state.clone(),
                status: f.status.clone(),
                status_description: f.status_description.clone(),
                trust_rank: Some(f.trust_rank.clone()),
                world_name: f.world_name.clone(),
                world_id: f.world_id.clone(),
                instance_id: f.instance_id.clone(),
                location: f.location.clone(),
                is_friend: true,
                is_in_lobby: in_lobby,
                watchlist_sev: wl_sev,
            },
        );
    }

    for w in snap.watchlist.iter().filter(|w| {
        w.entity_type == "user"
            && matches!(w.last_known_state.as_str(), "online" | "active" | "in_instance")
    }) {
        let uid = w.target_value.starts_with("usr_").then(|| w.target_value.clone());
        let key = uid
            .as_deref()
            .unwrap_or(&w.display_name)
            .to_ascii_lowercase();
        let (wid, iid) = w
            .last_known_location
            .as_deref()
            .filter(|l| l.starts_with("wrld_"))
            .and_then(|l| l.split_once(':'))
            .map(|(w_id, i_id)| (Some(w_id.to_string()), Some(i_id.to_string())))
            .unwrap_or((None, None));
        let in_lobby = snap.players.iter().any(|p| {
            uid.as_deref()
                .and_then(|u| p.user_id.as_deref().map(|pu| pu.eq_ignore_ascii_case(u)))
                .unwrap_or(false)
                || p.display_name.eq_ignore_ascii_case(&w.display_name)
        });
        map.entry(key)
            .and_modify(|row| {
                row.watchlist_sev = Some(row.watchlist_sev.map(|s| s.max(w.severity)).unwrap_or(w.severity));
                row.is_in_lobby |= in_lobby;
            })
            .or_insert_with(|| HudOnlinePerson {
                user_id: uid,
                display_name: w.display_name.clone(),
                state_label: w.last_known_state.clone(),
                status: None,
                status_description: None,
                trust_rank: None,
                world_name: None,
                world_id: wid,
                instance_id: iid,
                location: w.last_known_location.clone(),
                is_friend: false,
                is_in_lobby: in_lobby,
                watchlist_sev: Some(w.severity),
            });
    }

    let mut out: Vec<HudOnlinePerson> = map.into_values().collect();
    out.sort_by(|a, b| {
        b.watchlist_sev
            .cmp(&a.watchlist_sev)
            .then_with(|| b.is_in_lobby.cmp(&a.is_in_lobby))
            .then_with(|| b.world_id.is_some().cmp(&a.world_id.is_some()))
            .then_with(|| b.is_friend.cmp(&a.is_friend))
            .then_with(|| a.display_name.to_ascii_lowercase().cmp(&b.display_name.to_ascii_lowercase()))
    });
    out
}

fn render_online_people_browser(
    ui: &mut Ui,
    state: &mut OverlayState,
    snap: &Snapshot,
    engine: &SentinelEngine,
    modal: &mut Option<PlayerModalTarget>,
    passthrough: bool,
) {
    let sm = snap.settings.streamer_mode_enabled;
    let all_online = collect_hud_online_people(snap);
    let friends_cnt = all_online.iter().filter(|r| r.is_friend).count();
    let wl_cnt = all_online.iter().filter(|r| r.watchlist_sev.is_some()).count();
    let join_cnt = all_online.iter().filter(|r| r.world_id.is_some()).count();

    if !passthrough {
        ui.horizontal_wrapped(|ui| {
            ui.add(
                egui::TextEdit::singleline(&mut state.hud_online_search)
                    .desired_width(140.0)
                    .hint_text("Search online person/world..."),
            );
            if ui.small_button("Refresh").on_hover_text("Sync VRChat online friends & watchlist presence").clicked() {
                engine.sync_social_now();
                engine.poll_watchlist_online_now();
            }
        });
        ui.horizontal_wrapped(|ui| {
            for (idx, lbl, col) in [
                (0u8, format!("All ({})", all_online.len()), ACCENT_CYAN),
                (1u8, format!("Friends ({})", friends_cnt), SEV_TRUSTED),
                (2u8, format!("Watchlist ({})", wl_cnt), SEV_CRITICAL),
                (3u8, format!("Joinable ({})", join_cnt), ACCENT_BLUE),
            ] {
                if theme::pill_toggle_button(ui, &lbl, state.hud_online_filter == idx, col).clicked() {
                    state.hud_online_filter = idx;
                }
            }
        });
        ui.add_space(2.0);
    }

    let q = state.hud_online_search.trim().to_ascii_lowercase();
    let mut shown = 0usize;
    for r in all_online {
        let f_ok = match state.hud_online_filter {
            1 => r.is_friend,
            2 => r.watchlist_sev.is_some(),
            3 => r.world_id.is_some(),
            _ => true,
        };
        if !f_ok {
            continue;
        }
        if !q.is_empty() {
            let hit = r.display_name.to_ascii_lowercase().contains(&q)
                || r.world_name.as_deref().unwrap_or("").to_ascii_lowercase().contains(&q)
                || r.status_description.as_deref().unwrap_or("").to_ascii_lowercase().contains(&q)
                || r.location.as_deref().unwrap_or("").to_ascii_lowercase().contains(&q);
            if !hit {
                continue;
            }
        }
        shown += 1;
        let status_norm = r.status.as_deref().unwrap_or(r.state_label.as_str()).to_ascii_lowercase();
        let st_col = if status_norm.contains("join") {
            ACCENT_CYAN
        } else if status_norm.contains("ask") {
            SEV_WARNING
        } else if status_norm.contains("busy") {
            SEV_CRITICAL
        } else {
            SEV_TRUSTED
        };
        let border_col = r.watchlist_sev.map(theme::sev_color).unwrap_or(st_col);
        let st_finding = if snap.settings.scan_pronouns_and_status {
            crate::detection::scan_status_concerning(
                r.status.as_deref(),
                r.status_description.as_deref(),
                &snap.settings.flagged_status_keywords,
            )
        } else {
            None
        };

        theme::highlighted_card_frame(border_col, BG_CARD).show(ui, |ui| {
            ui.horizontal_wrapped(|ui| {
                theme::badge_pill(
                    ui,
                    r.status.as_deref().unwrap_or(r.state_label.as_str()),
                    st_col,
                );
                let name_disp = theme::truncate_ellipsis(&mask_str(&r.display_name, sm), 20);
                if !passthrough {
                    if ui
                        .add(
                            egui::Button::new(RichText::new(name_disp).size(10.8).strong().color(TEXT_MAIN))
                                .frame(false),
                        )
                        .clicked()
                    {
                        let ukey = r
                            .user_id
                            .clone()
                            .unwrap_or_else(|| r.display_name.to_ascii_lowercase());
                        *modal = Some(PlayerModalTarget::open_basic(
                            ukey,
                            r.user_id.clone(),
                            r.display_name.clone(),
                        ));
                    }
                } else {
                    ui.label(RichText::new(name_disp).size(10.8).strong().color(TEXT_MAIN));
                }
                if r.is_in_lobby {
                    theme::badge_pill(ui, "HERE", ACCENT_CYAN);
                }
                if let Some(wsev) = r.watchlist_sev {
                    theme::badge_pill(ui, "WL", theme::sev_color(wsev));
                } else if r.is_friend {
                    theme::badge_pill(ui, "Friend", SEV_TRUSTED);
                }
                if let Some(ref tr) = r.trust_rank {
                    theme::badge_pill(ui, tr, ACCENT_BLUE);
                }
                if !passthrough {
                    if let Some(ref wid) = r.world_id {
                        if ui.small_button("Join").on_hover_text("Launch VRChat into their instance").clicked() {
                            engine.launch_world_with_options(wid, r.instance_id.as_deref());
                        }
                    }
                }
            });
            if let Some(ref desc) = r.status_description.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
                let col = st_finding
                    .as_ref()
                    .map(|f| theme::sev_color(f.severity))
                    .unwrap_or(TEXT_MUTED);
                let txt = if st_finding.is_some() {
                    format!("⚠ {}", theme::truncate_ellipsis(desc, 56))
                } else {
                    theme::truncate_ellipsis(desc, 56)
                };
                ui.label(RichText::new(txt).size(9.6).color(col));
            }
            let loc_txt = r
                .world_name
                .as_deref()
                .map(|w| mask_str(w, sm))
                .or_else(|| r.location.as_deref().map(|l| match l {
                    "private" => "Private World".to_string(),
                    "offline" => "Offline".to_string(),
                    other => mask_str(other, sm),
                }))
                .unwrap_or_else(|| "Online / Web".to_string());
            ui.label(RichText::new(loc_txt).size(9.4).color(TEXT_DIM));
        });
        ui.add_space(2.0);
    }

    if shown == 0 {
        ui.label(
            RichText::new("No matching online friends or watchlisted users yet (sign in or click Refresh).")
                .size(10.0)
                .color(TEXT_DIM),
        );
    }
}

pub fn render_chatpad_body(
    ui: &mut Ui,
    state: &mut OverlayState,
    snap: &Snapshot,
    engine: &SentinelEngine,
    compact: bool,
) {
    // Check keyboard number triggers 1..9 when no text edit holds focus
    if !ui.ctx().wants_keyboard_input() {
        let keys = [
            egui::Key::Num1,
            egui::Key::Num2,
            egui::Key::Num3,
            egui::Key::Num4,
            egui::Key::Num5,
            egui::Key::Num6,
            egui::Key::Num7,
            egui::Key::Num8,
            egui::Key::Num9,
        ];
        for (i, k) in keys.iter().enumerate() {
            if ui.input(|inp| inp.key_pressed(*k)) {
                if let Some(pr) = snap.settings.quick_presets.get(i) {
                    engine.send_osc_chatbox(&pr.message);
                }
            }
        }
    }

    // Category pills
    let mut cats: Vec<String> = vec!["All".to_string()];
    for p in &snap.settings.quick_presets {
        if !cats.iter().any(|c| c.eq_ignore_ascii_case(&p.category)) {
            cats.push(p.category.clone());
        }
    }

    theme::split_header_row(
        ui,
        |ui| {
            for c in &cats {
                if theme::pill_toggle_button(ui, c, &state.chatpad_cat_filter == c, ACCENT_CYAN).clicked() {
                    state.chatpad_cat_filter = c.clone();
                }
            }
        },
        |ui| {
            if ui
                .small_button(if state.chatpad_editing { "Close Editor" } else { "+ New / Edit" })
                .clicked()
            {
                if state.chatpad_editing {
                    state.chatpad_editing = false;
                    state.editing_preset_id = None;
                    state.new_preset_label.clear();
                    state.new_preset_msg.clear();
                    state.new_preset_hotkey.clear();
                } else {
                    state.editing_preset_id = None;
                    state.new_preset_label.clear();
                    state.new_preset_cat = "Custom".to_string();
                    state.new_preset_msg.clear();
                    state.new_preset_col = "#22d3ee".to_string();
                    state.new_preset_hotkey.clear();
                    state.chatpad_editing = true;
                }
            }
            if !compact {
                let mut s = snap.settings.clone();
                if ui
                    .checkbox(&mut s.chatpad_always_on_top, "Pin Top")
                    .changed()
                {
                    engine.update_settings(s);
                }
            }
        },
    );

    ui.add_space(4.0);
    // Quick free-text OSC send row
    ui.horizontal(|ui| {
        let resp = ui.add(
            egui::TextEdit::singleline(&mut state.chatpad_custom_text)
                .desired_width((ui.available_width() - 80.0).max(140.0))
                .hint_text("Type live OSC chatbox message (Enter to send)..."),
        );
        let send_now = (resp.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)))
            || ui.button("Send OSC").clicked();
        if send_now && !state.chatpad_custom_text.trim().is_empty() {
            engine.send_osc_chatbox(state.chatpad_custom_text.trim());
            state.chatpad_custom_text.clear();
        }
    });

    if state.chatpad_editing {
        let is_edit = state.editing_preset_id.is_some();
        ui.add_space(4.0);
        theme::highlighted_card_frame(if is_edit { ACCENT_CYAN } else { ACCENT_PURPLE }, BG_CARD_ALT).show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.label(
                    RichText::new(if is_edit {
                        "Edit Quick OSC Message Preset"
                    } else {
                        "Add / Program New Quick Message Button"
                    })
                    .strong()
                    .color(if is_edit { ACCENT_CYAN } else { ACCENT_PURPLE }),
                );
                if is_edit {
                    if ui.small_button("Cancel Edit").clicked() {
                        state.editing_preset_id = None;
                        state.new_preset_label.clear();
                        state.new_preset_msg.clear();
                        state.new_preset_hotkey.clear();
                        state.chatpad_editing = false;
                    }
                }
            });
            ui.horizontal_wrapped(|ui| {
                ui.add(egui::TextEdit::singleline(&mut state.new_preset_label).desired_width(140.0).hint_text("Button Label"));
                ui.add(egui::TextEdit::singleline(&mut state.new_preset_cat).desired_width(115.0).hint_text("Category"));
                ui.add(egui::TextEdit::singleline(&mut state.new_preset_hotkey).desired_width(75.0).hint_text("Key / Hint"));
                for col in ["#22d3ee", "#fb923c", "#ef4444", "#a78bfa", "#10b981", "#fbbf24"] {
                    let c = theme::parse_hex_color(col, ACCENT_CYAN);
                    if theme::clickable_badge(ui, "■", c, state.new_preset_col == col).clicked() {
                        state.new_preset_col = col.to_string();
                    }
                }
            });
            ui.add(egui::TextEdit::singleline(&mut state.new_preset_msg).desired_width(f32::INFINITY).hint_text("Chatbox message text..."));
            ui.horizontal(|ui| {
                let save_lbl = if is_edit { "Update Preset" } else { "Save Preset Button" };
                if ui.button(save_lbl).clicked()
                    && !state.new_preset_label.trim().is_empty()
                    && !state.new_preset_msg.trim().is_empty()
                {
                    let mut s = snap.settings.clone();
                    if crate::models::upsert_quick_chat_preset(
                        &mut s.quick_presets,
                        state.editing_preset_id.as_deref(),
                        &state.new_preset_label,
                        &state.new_preset_cat,
                        &state.new_preset_msg,
                        Some(&state.new_preset_col),
                        Some(&state.new_preset_hotkey),
                    ) {
                        engine.update_settings(s);
                    }
                    state.editing_preset_id = None;
                    state.new_preset_label.clear();
                    state.new_preset_msg.clear();
                    state.new_preset_hotkey.clear();
                    if is_edit {
                        state.chatpad_editing = false;
                    }
                }
                if is_edit {
                    if let Some(eid) = state.editing_preset_id.clone() {
                        if theme::danger_button(ui, "Delete Preset").clicked() {
                            let mut s = snap.settings.clone();
                            if crate::models::delete_quick_chat_preset(&mut s.quick_presets, &eid) {
                                engine.update_settings(s);
                            }
                            state.editing_preset_id = None;
                            state.new_preset_label.clear();
                            state.new_preset_msg.clear();
                            state.new_preset_hotkey.clear();
                            state.chatpad_editing = false;
                        }
                    }
                }
            });
        });
    }

    ui.add_space(6.0);
    let mut del_id: Option<String> = None;
    let mut edit_req: Option<QuickChatPreset> = None;
    egui::ScrollArea::vertical().id_salt(if compact { "chatpad_mini_scroll" } else { "chatpad_main_scroll" }).show(ui, |ui| {
        for (idx, p) in snap.settings.quick_presets.iter().enumerate() {
            if state.chatpad_cat_filter != "All" && !p.category.eq_ignore_ascii_case(&state.chatpad_cat_filter) {
                continue;
            }
            let is_being_edited = state.editing_preset_id.as_deref() == Some(p.id.as_str());
            let bcol = if is_being_edited {
                ACCENT_CYAN
            } else {
                p.color
                    .as_deref()
                    .map(|c| theme::parse_hex_color(c, ACCENT_CYAN))
                    .unwrap_or(ACCENT_CYAN)
            };
            theme::highlighted_card_frame(bcol, BG_CARD).show(ui, |ui| {
                ui.horizontal_wrapped(|ui| {
                    if idx < 9 {
                        theme::badge_pill(ui, &format!("[{}]", idx + 1), bcol);
                    } else if let Some(hk) = p.hotkey_hint.as_deref().filter(|s| !s.trim().is_empty()) {
                        theme::badge_pill(ui, hk, bcol);
                    }
                    theme::badge_pill(ui, &p.category, TEXT_DIM);
                    if ui
                        .add(
                            egui::Button::new(RichText::new(&p.label).strong().color(TEXT_MAIN))
                                .fill(Color32::from_rgba_unmultiplied(bcol.r(), bcol.g(), bcol.b(), 28))
                                .stroke(egui::Stroke::new(1.0_f32, bcol))
                                .rounding(7.0),
                        )
                        .clicked()
                    {
                        engine.send_osc_chatbox(&p.message);
                    }
                    if ui.small_button("Edit").on_hover_text("Edit this preset label, message, category, or color").clicked() {
                        edit_req = Some(p.clone());
                    }
                    if theme::danger_button(ui, "Delete").on_hover_text("Delete this preset message").clicked() {
                        del_id = Some(p.id.clone());
                    }
                });
                ui.label(RichText::new(&p.message).size(10.5).color(TEXT_MUTED));
            });
            ui.add_space(3.0);
        }
    });

    if let Some(p) = edit_req {
        state.editing_preset_id = Some(p.id);
        state.new_preset_label = p.label;
        state.new_preset_cat = p.category;
        state.new_preset_msg = p.message;
        state.new_preset_col = p.color.unwrap_or_else(|| "#22d3ee".to_string());
        state.new_preset_hotkey = p.hotkey_hint.unwrap_or_default();
        state.chatpad_editing = true;
    }

    if let Some(id) = del_id {
        let mut s = snap.settings.clone();
        if crate::models::delete_quick_chat_preset(&mut s.quick_presets, &id) {
            engine.update_settings(s);
        }
        if state.editing_preset_id.as_deref() == Some(id.as_str()) {
            state.editing_preset_id = None;
            state.new_preset_label.clear();
            state.new_preset_msg.clear();
            state.new_preset_hotkey.clear();
            state.chatpad_editing = false;
        }
    }
}

pub fn trigger_hud_layout_reset(ctx: &egui::Context) {
    let key = egui::Id::new("sentinel_hud_layout_epoch");
    let next = ctx.data(|d| d.get_temp::<u64>(key).unwrap_or(0)).wrapping_add(1).max(1);
    ctx.data_mut(|d| d.insert_temp(key, next));
}

const HUD_POS_KEY: &str = "saved_hud_pos_v2";
const HUD_EPOCH_KEY: &str = "sentinel_hud_layout_epoch";
const HUD_FRAME_SEQ_KEY: &str = "sentinel_hud_frame_seq";

fn hud_is_sane_pos(p: egui::Pos2) -> bool {
    p.x.is_finite()
        && p.y.is_finite()
        && p.x > -4000.0
        && p.y > -2500.0
        && p.x < 10000.0
        && p.y < 10000.0
}

fn hud_advance_frame_seq(root_ctx: &egui::Context) -> u64 {
    root_ctx.data_mut(|d| {
        let key = egui::Id::new(HUD_FRAME_SEQ_KEY);
        let next = d.get_temp::<u64>(key).unwrap_or(0).saturating_add(1).max(1);
        d.insert_temp(key, next);
        next
    })
}

pub(crate) fn hud_prepare_viewport(
    root_ctx: &egui::Context,
    vp_id: ViewportId,
    mut builder: ViewportBuilder,
    default_pos: egui::Pos2,
) -> (ViewportBuilder, Option<egui::Pos2>) {
    let epoch_key = egui::Id::new(HUD_EPOCH_KEY);
    let cur_epoch = root_ctx.data(|d| d.get_temp::<u64>(epoch_key).unwrap_or(0));
    let cur_seq = root_ctx.data(|d| d.get_temp::<u64>(egui::Id::new(HUD_FRAME_SEQ_KEY)).unwrap_or(1));

    let placed_key = vp_id.0.with("applied_reset_epoch");
    let seq_key = vp_id.0.with("last_seen_seq");
    let save_key = vp_id.0.with(HUD_POS_KEY);

    let prev_epoch = root_ctx.data(|d| d.get_temp::<u64>(placed_key)).unwrap_or(0);
    let prev_seq = root_ctx.data(|d| d.get_temp::<u64>(seq_key));
    let is_opening = prev_seq.map_or(true, |prev| cur_seq != prev.saturating_add(1));
    let reset_triggered = cur_epoch > prev_epoch;

    root_ctx.data_mut(|d| {
        d.insert_temp(seq_key, cur_seq);
        if is_opening {
            d.insert_temp(vp_id.0.with("frames_open"), 0u32);
            d.remove::<egui::Pos2>(vp_id.0.with("last_saved_pos"));
        }
        if reset_triggered {
            d.insert_temp(placed_key, cur_epoch);
        }
    });

    let mut snap_pos: Option<egui::Pos2> = None;
    if reset_triggered {
        root_ctx.data_mut(|d| d.insert_persisted(save_key, default_pos));
        builder = builder.with_position(default_pos);
        // Only send OuterPosition for an already-open HUD; newly spawned viewports take builder.with_position
        if !is_opening {
            snap_pos = Some(default_pos);
        }
    } else if is_opening {
        let chosen = root_ctx
            .data_mut(|d| d.get_persisted::<egui::Pos2>(save_key))
            .filter(|p| hud_is_sane_pos(*p))
            .unwrap_or(default_pos);
        builder = builder.with_position(chosen);
    }
    (builder, snap_pos)
}

pub(crate) fn hud_begin_frame(ui_ctx: &egui::Context, snap_pos: Option<egui::Pos2>) {
    crate::theme::ensure_black_theme(ui_ctx);
    if let Some(p) = snap_pos {
        ui_ctx.send_viewport_cmd(egui::ViewportCommand::OuterPosition(p));
    }
}

/// Sends `ViewportCommand::MousePassthrough` only when state transitions, avoiding per-frame winit style churn.
fn hud_sync_passthrough(ui_ctx: &egui::Context, vp_id: ViewportId, passthrough: bool) {
    let key = vp_id.0.with("last_passthrough");
    let prev = ui_ctx.data(|d| d.get_temp::<bool>(key));
    if prev != Some(passthrough) {
        ui_ctx.data_mut(|d| d.insert_temp(key, passthrough));
        if prev.is_some() {
            ui_ctx.send_viewport_cmd(egui::ViewportCommand::MousePassthrough(passthrough));
        }
    }
}

/// Starts a native OS viewport drag cleanly on primary drag start (never every held frame).
fn hud_handle_drag_response(resp: &egui::Response, ui_ctx: &egui::Context) {
    if resp.hovered() {
        ui_ctx.set_cursor_icon(egui::CursorIcon::Grab);
    }
    if resp.is_pointer_button_down_on()
        && !ui_ctx.input(|i| i.viewport().focused.unwrap_or(true))
    {
        ui_ctx.send_viewport_cmd(egui::ViewportCommand::Focus);
    }
    if resp.drag_started_by(egui::PointerButton::Primary) {
        ui_ctx.set_cursor_icon(egui::CursorIcon::Grabbing);
        ui_ctx.send_viewport_cmd(egui::ViewportCommand::StartDrag);
    }
}

pub(crate) fn hud_finish_frame(
    root_ctx: &egui::Context,
    ui_ctx: &egui::Context,
    vp_id: ViewportId,
    _allow_drag: bool,
) {
    let frames_key = vp_id.0.with("frames_open");
    let frames_open = ui_ctx.data_mut(|d| {
        let next = d.get_temp::<u32>(frames_key).unwrap_or(0).saturating_add(1);
        d.insert_temp(frames_key, next);
        next
    });
    // Wait a few frames after viewport spawn before persisting OuterPosition so transient Win32 (0,0) coords never overwrite saved state.
    if frames_open < 5 {
        return;
    }
    if let Some(outer) = ui_ctx.input(|i| i.viewport().outer_rect) {
        let p = outer.min;
        if outer.width() > 30.0 && outer.height() > 30.0 && hud_is_sane_pos(p) {
            let last_key = vp_id.0.with("last_saved_pos");
            let changed = root_ctx
                .data(|d| d.get_temp::<egui::Pos2>(last_key))
                .map_or(true, |prev| (prev - p).length_sq() > 1.0);
            if changed {
                root_ctx.data_mut(|d| {
                    d.insert_temp(last_key, p);
                    d.insert_persisted(vp_id.0.with(HUD_POS_KEY), p);
                });
            }
        }
    }
}

fn hud_drag_grip_ex(ui: &mut Ui, ui_ctx: &egui::Context, allow_drag: bool, compact: bool) {
    if !allow_drag {
        return;
    }
    let label = if compact { "⠿" } else { "⠿ Move" };
    let min_w = if compact { 22.0 } else { 52.0 };
    let grip = ui.add(
        egui::Button::new(RichText::new(label).size(10.0).strong().color(ACCENT_CYAN))
            .fill(Color32::from_rgb(15, 22, 34))
            .stroke(egui::Stroke::new(
                1.0_f32,
                Color32::from_rgba_unmultiplied(ACCENT_CYAN.r(), ACCENT_CYAN.g(), ACCENT_CYAN.b(), 110),
            ))
            .rounding(egui::Rounding::same(5.0))
            .min_size(egui::vec2(min_w, 18.0))
            .sense(egui::Sense::click_and_drag()),
    );
    hud_handle_drag_response(&grip, ui_ctx);
    grip.on_hover_text("Drag to reposition HUD anywhere");
}

pub(crate) fn hud_drag_grip(ui: &mut Ui, ui_ctx: &egui::Context, allow_drag: bool) {
    hud_drag_grip_ex(ui, ui_ctx, allow_drag, false);
}

pub fn render_secondary_viewports(
    ctx: &egui::Context,
    state: &mut OverlayState,
    snap: &Snapshot,
    engine: &SentinelEngine,
    modal: &mut Option<PlayerModalTarget>,
) {
    hud_advance_frame_seq(ctx);
    let sm = snap.settings.streamer_mode_enabled;

    // 1. Floating Corner Alert Popup HUD (when popup_enabled && !active_popups.is_empty())
    if snap.settings.popup_enabled && !snap.active_popups.is_empty() {
        let monitor_size = ctx.input(|i| i.viewport().monitor_size).unwrap_or(egui::vec2(1920.0, 1080.0));
        let hud_w = 370.0;
        let hud_h = (snap.active_popups.len() as f32 * 96.0 + 18.0).clamp(108.0, 320.0);
        let margin = 18.0;
        let default_pos = match snap.settings.popup_position.as_str() {
            "top-left" => egui::pos2(margin, margin),
            "bottom-left" => egui::pos2(margin, (monitor_size.y - hud_h - 48.0).max(margin)),
            "bottom-right" => egui::pos2((monitor_size.x - hud_w - margin).max(margin), (monitor_size.y - hud_h - 48.0).max(margin)),
            _ => egui::pos2((monitor_size.x - hud_w - margin).max(margin), margin),
        };
        let vp_id = ViewportId::from_hash_of("sentinel_corner_popup_hud");
        const ALERT_HUD_TITLE: &str = "Angel Vision — Alert HUD";
        let base_builder = ViewportBuilder::default()
            .with_title(ALERT_HUD_TITLE)
            .with_inner_size([hud_w, hud_h])
            .with_decorations(false)
            .with_transparent(true)
            .with_always_on_top()
            .with_taskbar(false)
            .with_resizable(false);
        let (builder, snap_pos) = hud_prepare_viewport(ctx, vp_id, base_builder, default_pos);
        ctx.show_viewport_immediate(vp_id, builder, |ui_ctx, _class| {
            hud_begin_frame(ui_ctx, snap_pos);
            let h_key = vp_id.0.with("last_alert_h");
            let prev_h = ui_ctx.data(|d| d.get_temp::<f32>(h_key));
            ui_ctx.data_mut(|d| d.insert_temp(h_key, hud_h));
            if let Some(ph) = prev_h {
                if (ph - hud_h).abs() > 1.0 {
                    ui_ctx.send_viewport_cmd(egui::ViewportCommand::InnerSize(egui::vec2(hud_w, hud_h)));
                }
            }
            crate::win32::sync_hud_window_transparency(ALERT_HUD_TITLE, false, 0.92, false);
            egui::CentralPanel::default()
                .frame(
                    egui::Frame::none()
                        .fill(Color32::from_rgb(8, 11, 18))
                        .stroke(egui::Stroke::new(
                            1.25_f32,
                            Color32::from_rgba_unmultiplied(ACCENT_CYAN.r(), ACCENT_CYAN.g(), ACCENT_CYAN.b(), 150),
                        ))
                        .rounding(egui::Rounding::same(12.0))
                        .inner_margin(6.0),
                )
                .show(ui_ctx, |ui| {
                    egui::ScrollArea::vertical().show(ui, |ui| {
                        for pop in &snap.active_popups {
                            let a = &pop.alert;
                            let col = theme::sev_color(a.severity);
                            theme::highlighted_card_frame(col, theme::sev_bg(a.severity)).show(ui, |ui| {
                                ui.horizontal(|ui| {
                                    hud_drag_grip(ui, ui_ctx, true);
                                    theme::badge_pill(ui, a.severity.label(), col);
                                    ui.label(
                                        RichText::new(theme::truncate_ellipsis(&a.title, 28))
                                            .size(11.5)
                                            .strong()
                                            .color(TEXT_MAIN),
                                    );
                                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                        if ui.small_button("×").clicked() {
                                            engine.dismiss_popup(&a.id);
                                        }
                                    });
                                });
                                ui.label(RichText::new(&a.message).size(10.8).color(TEXT_MUTED));
                            });
                            ui.add_space(4.0);
                        }
                    });
                });
            hud_finish_frame(ctx, ui_ctx, vp_id, true);
        });
    }

    // 2. Mini Live Roster Overlay
    if state.show_mini_roster {
        let vp_id = ViewportId::from_hash_of("sentinel_mini_roster");
        let mut base_builder = ViewportBuilder::default()
            .with_title("Angel Vision — Mini Lobby Overlay")
            .with_inner_size([360.0, 500.0])
            .with_resizable(true);
        if snap.settings.mini_overlay_always_on_top {
            base_builder = base_builder.with_always_on_top();
        }
        let (builder, snap_pos) = hud_prepare_viewport(ctx, vp_id, base_builder, egui::pos2(36.0, 48.0));
        ctx.show_viewport_immediate(vp_id, builder, |ui_ctx, _class| {
            hud_begin_frame(ui_ctx, snap_pos);
            if ui_ctx.input(|i| i.viewport().close_requested()) {
                state.show_mini_roster = false;
            }
            egui::CentralPanel::default()
                .frame(egui::Frame::none().fill(BG_ROOT).inner_margin(8.0))
                .show(ui_ctx, |ui| {
                    ui.horizontal(|ui| {
                        hud_drag_grip(ui, ui_ctx, true);
                        ui.label(
                            RichText::new(format!(
                                "{} ({} live)",
                                mask_str(snap.instance.world_name.as_deref().unwrap_or("Lobby"), sm),
                                snap.players.len()
                            ))
                            .strong()
                            .color(ACCENT_CYAN),
                        );
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            let mut s = snap.settings.clone();
                            if ui.checkbox(&mut s.mini_overlay_always_on_top, "Top").changed() {
                                engine.update_settings(s);
                            }
                        });
                    });
                    ui.separator();
                    egui::ScrollArea::vertical().show(ui, |ui| {
                        for p in &snap.players {
                            let mini_hl = crate::ui::helpers::mod_hl_tuple(
                                snap,
                                p.user_id.as_deref(),
                                Some(&p.key),
                                &p.display_name,
                            );
                            let col = mini_hl
                                .map(|(_, c, _)| c)
                                .or_else(|| p.highest_severity().map(theme::sev_color))
                                .unwrap_or(crate::theme::BORDER_CRISP);
                            theme::highlighted_card_frame(col, BG_CARD).show(ui, |ui| {
                                ui.horizontal_wrapped(|ui| {
                                    if theme::highlighted_username_button(
                                        ui,
                                        &mask_str(&p.display_name, sm),
                                        mini_hl,
                                        TEXT_MAIN,
                                        11.0,
                                    )
                                    .clicked()
                                    {
                                        *modal = Some(PlayerModalTarget::open_for(p));
                                    }
                                    if let Some(tr) = &p.trust_rank {
                                        theme::badge_pill(ui, tr, TEXT_DIM);
                                    }
                                    for w in &p.watchlist_matches {
                                        theme::badge_pill(ui, &format!("P{}", w.priority), theme::sev_color(w.severity));
                                    }
                                });
                                if let Some(nt) = p.primary_note_text() {
                                    ui.label(RichText::new(nt).size(10.5).color(ACCENT_CYAN));
                                }
                            });
                            ui.add_space(2.0);
                        }
                    });
                });
            hud_finish_frame(ctx, ui_ctx, vp_id, true);
        });
    }

    // 3. Quick Chatpad Floating Overlay
    if state.show_quick_chatpad_window {
        let vp_id = ViewportId::from_hash_of("sentinel_quick_chatpad_mini");
        let mut base_builder = ViewportBuilder::default()
            .with_title("Quick Chatpad — VRChat OSC")
            .with_inner_size([380.0, 480.0])
            .with_resizable(true);
        if snap.settings.chatpad_always_on_top {
            base_builder = base_builder.with_always_on_top();
        }
        let (builder, snap_pos) = hud_prepare_viewport(ctx, vp_id, base_builder, egui::pos2(420.0, 64.0));
        ctx.show_viewport_immediate(vp_id, builder, |ui_ctx, _class| {
            hud_begin_frame(ui_ctx, snap_pos);
            if ui_ctx.input(|i| i.viewport().close_requested()) {
                state.show_quick_chatpad_window = false;
            }
            egui::CentralPanel::default()
                .frame(egui::Frame::none().fill(BG_ROOT).inner_margin(8.0))
                .show(ui_ctx, |ui| {
                    render_chatpad_body(ui, state, snap, engine, true);
                });
            hud_finish_frame(ctx, ui_ctx, vp_id, true);
        });
    }

    // 4. Groups & Moderation Mini Window
    if state.show_groups_mod_mini {
        let vp_id = ViewportId::from_hash_of("sentinel_groups_mod_mini");
        let mut base_builder = ViewportBuilder::default()
            .with_title("Groups & Moderation Mini")
            .with_inner_size([400.0, 490.0])
            .with_resizable(true);
        if snap.settings.intel_overlay_always_on_top {
            base_builder = base_builder.with_always_on_top();
        }
        let (builder, snap_pos) = hud_prepare_viewport(ctx, vp_id, base_builder, egui::pos2(60.0, 90.0));
        ctx.show_viewport_immediate(vp_id, builder, |ui_ctx, _class| {
            hud_begin_frame(ui_ctx, snap_pos);
            if ui_ctx.input(|i| i.viewport().close_requested()) {
                state.show_groups_mod_mini = false;
            }
            egui::CentralPanel::default()
                .frame(egui::Frame::none().fill(BG_ROOT).inner_margin(8.0))
                .show(ui_ctx, |ui| {
                    ui.horizontal(|ui| {
                        hud_drag_grip(ui, ui_ctx, true);
                        ui.label(RichText::new("Lobby Groups & Active Moderation History").strong().color(ACCENT_PURPLE));
                    });
                    ui.separator();
                    egui::ScrollArea::vertical().show(ui, |ui| {
                        ui.label(RichText::new(format!("Top Lobby Groups ({})", snap.instance_groups.len())).strong().color(ACCENT_CYAN));
                        for gd in snap.instance_groups.iter().take(8) {
                            theme::card_frame().show(ui, |ui| {
                                ui.horizontal(|ui| {
                                    ui.label(RichText::new(&gd.name).strong().color(TEXT_MAIN));
                                    theme::badge_pill(ui, &format!("{} in room", gd.members_in_instance.len()), ACCENT_BLUE);
                                    if gd.watchlist_match.is_some() {
                                        theme::badge_pill(ui, "WATCHLIST", SEV_CRITICAL);
                                    }
                                });
                            });
                            ui.add_space(2.0);
                        }
                        ui.add_space(6.0);
                        ui.label(RichText::new("Recent Kicks / Bans / Warns / Joins").strong().color(SEV_WARNING));
                        for act in snap.recent_instance_actions.iter().take(20) {
                            ui.horizontal_wrapped(|ui| {
                                ui.label(RichText::new(fmt_ts_short(act.timestamp)).size(10.0).color(TEXT_DIM));
                                theme::badge_pill(ui, &act.action_type, theme::sev_color(act.severity));
                                ui.label(RichText::new(&act.detail).size(10.5).color(TEXT_MAIN));
                            });
                        }
                    });
                });
            hud_finish_frame(ctx, ui_ctx, vp_id, true);
        });
    }

    // 5. Category Mini Windows
    let open_kinds = state.open_category_minis.clone();
    for (idx, kind) in open_kinds.into_iter().enumerate() {
        let vp_id = kind.viewport_id();
        let base_builder = ViewportBuilder::default()
            .with_title(format!("Mini — {}", kind.label()))
            .with_inner_size([360.0, 420.0])
            .with_always_on_top()
            .with_resizable(true);
        let cascade = egui::pos2(90.0 + idx as f32 * 28.0, 110.0 + idx as f32 * 28.0);
        let (builder, snap_pos) = hud_prepare_viewport(ctx, vp_id, base_builder, cascade);
        ctx.show_viewport_immediate(vp_id, builder, |ui_ctx, _class| {
            hud_begin_frame(ui_ctx, snap_pos);
            if ui_ctx.input(|i| i.viewport().close_requested()) {
                state.open_category_minis.retain(|k| *k != kind);
            }
            egui::CentralPanel::default()
                .frame(egui::Frame::none().fill(BG_ROOT).inner_margin(8.0))
                .show(ui_ctx, |ui| {
                    ui.horizontal(|ui| {
                        hud_drag_grip(ui, ui_ctx, true);
                        ui.label(RichText::new(kind.label()).strong().color(ACCENT_CYAN));
                    });
                    ui.separator();
                    egui::ScrollArea::vertical().show(ui, |ui| match kind {
                        MiniCategoryKind::Notes => {
                            for p in snap.players.iter().filter(|p| p.note_count() > 0) {
                                theme::card_frame().show(ui, |ui| {
                                    ui.label(RichText::new(mask_str(&p.display_name, sm)).strong().color(TEXT_MAIN));
                                    if let Some(n) = p.primary_note_text() {
                                        ui.label(RichText::new(n).size(11.0).color(ACCENT_CYAN));
                                    }
                                });
                                ui.add_space(2.0);
                            }
                        }
                        MiniCategoryKind::OnlineWatch => {
                            render_online_people_browser(ui, state, snap, engine, modal, false);
                        }
                        _ => {
                            let cat_filter = match kind {
                                MiniCategoryKind::Watchlist => "watchlist",
                                MiniCategoryKind::VoteKicks => "vtk",
                                MiniCategoryKind::Moderation => "mod",
                                _ => "",
                            };
                            for a in snap.alerts.iter().filter(|a| a.category.contains(cat_filter) || (kind == MiniCategoryKind::Moderation && (a.category == "automod" || a.category == "moderation"))) {
                                theme::highlighted_card_frame(theme::sev_color(a.severity), BG_CARD).show(ui, |ui| {
                                    ui.horizontal(|ui| {
                                        ui.label(RichText::new(&a.title).strong().color(TEXT_MAIN));
                                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                            ui.label(RichText::new(fmt_ts_short(a.timestamp)).size(9.5).color(TEXT_DIM));
                                        });
                                    });
                                    ui.label(RichText::new(&a.message).size(10.5).color(TEXT_MUTED));
                                });
                                ui.add_space(2.0);
                            }
                        }
                    });
                });
            hud_finish_frame(ctx, ui_ctx, vp_id, true);
        });
    }
    // 6. Single Unified Transparent Instance HUD (Users + Groups + New Status + Bot Kick Queue)
    if state.show_single_instance_hud {
        render_single_instance_hud(ctx, state, snap, engine, modal, sm);
    }

    // 7. Chatbox Keyword Offenders HUD, Audio Keyword HUD, Language & Mod Queue HUD, Instance Mod Actions HUD
    if state.show_chatbox_keywords_hud {
        render_chatbox_keywords_hud(ctx, state, snap, engine, modal, sm);
    }
    if state.show_audio_keywords_hud {
        render_audio_keywords_hud(ctx, state, snap, engine, modal, sm);
    }
    if state.show_lang_mod_queue_hud {
        render_lang_mod_queue_hud(ctx, state, snap, engine, modal, sm);
    }
    if state.show_instance_mod_hud {
        render_instance_mod_hud(ctx, state, snap, modal, sm);
    }

    // 8. Optional Separate Circular Transparent Gameplay HUDs (Names / Groups / Moderation)
    render_circular_transparent_huds(ctx, state, snap, sm);

    // 9. Angel Vision — Live DXGI Frame Rate & Instance/Photon Ping HUD
    if state.show_perf_hud {
        render_perf_telemetry_hud(ctx, state, snap);
    }
}

fn render_single_instance_hud(
    ctx: &egui::Context,
    state: &mut OverlayState,
    snap: &Snapshot,
    engine: &SentinelEngine,
    modal: &mut Option<PlayerModalTarget>,
    sm: bool,
) {
    const SINGLE_HUD_TITLE: &str = "Angel Vision — Instance HUD";
    let vp_id = ViewportId::from_hash_of("sentinel_single_instance_hud");
    let opacity = snap.settings.circular_hud_opacity.clamp(0.15, 0.95);
    let passthrough = snap.settings.circular_hud_passthrough;
    let monitor = ctx
        .input(|i| i.viewport().monitor_size)
        .unwrap_or(egui::vec2(1920.0, 1080.0));
    let hud_w = 370.0;
    let hud_h = 465.0;
    let def_x = (monitor.x - hud_w - 20.0).max(20.0);
    let def_y = if snap.settings.popup_position == "top-right" && snap.settings.popup_enabled {
        130.0
    } else {
        26.0
    };

    let mut base_builder = ViewportBuilder::default()
        .with_title(SINGLE_HUD_TITLE)
        .with_inner_size([hud_w, hud_h])
        .with_decorations(false)
        .with_transparent(true)
        .with_always_on_top()
        .with_taskbar(false)
        .with_resizable(true);
    if passthrough {
        base_builder = base_builder.with_mouse_passthrough(true);
    }
    let (builder, snap_pos) = hud_prepare_viewport(ctx, vp_id, base_builder, egui::pos2(def_x, def_y));

    ctx.show_viewport_immediate(vp_id, builder, |ui_ctx, _class| {
        hud_begin_frame(ui_ctx, snap_pos);
        if ui_ctx.input(|i| i.viewport().close_requested()) {
            state.show_single_instance_hud = false;
        }
        hud_sync_passthrough(ui_ctx, vp_id, passthrough);
        crate::win32::sync_hud_window_transparency(SINGLE_HUD_TITLE, false, opacity, passthrough);

        let using_disconnected_mem = snap.players.is_empty() && snap.last_disconnected_instance.is_some();
        let hud_players: &[crate::models::LivePlayer] = if !snap.players.is_empty() {
            &snap.players
        } else if let Some(mem) = &snap.last_disconnected_instance {
            &mem.players
        } else {
            &[]
        };
        let total_users = hud_players.len();
        let cap = if using_disconnected_mem {
            None
        } else {
            snap.current_world_detail
                .as_ref()
                .map(|w| w.capacity)
                .filter(|&c| c > 0)
        };
        let new_thresh = snap.settings.new_account_flag_days.max(1);
        let new_count = hud_players
            .iter()
            .filter(|p| p.account_age_days.map(|d| d <= new_thresh).unwrap_or(false))
            .count();
        let bot_count = hud_players
            .iter()
            .filter(|p| !p.trusted_ignored && p.bot_risk_score >= 45)
            .count();
        let kick_items: Vec<(&crate::models::LivePlayer, crate::detection::ModerationRecommendation)> =
            hud_players
                .iter()
                .filter_map(|p| recommend_moderation_target(p, &snap.settings).map(|r| (p, r)))
                .collect();
        let kick_count = kick_items.len();

        let accent = if !kick_items.is_empty() && kick_items.iter().any(|(_, r)| r.priority <= 1) {
            SEV_CRITICAL
        } else if bot_count > 0 {
            SEV_HIGH
        } else {
            ACCENT_CYAN
        };

        egui::CentralPanel::default()
            .frame(
                egui::Frame::none()
                    .fill(Color32::from_rgb(8, 11, 18))
                    .stroke(egui::Stroke::new(
                        1.5_f32,
                        Color32::from_rgba_unmultiplied(accent.r(), accent.g(), accent.b(), 190),
                    ))
                    .rounding(egui::Rounding::same(12.0))
                    .inner_margin(9.0),
            )
            .show(ui_ctx, |ui| {
                // Header Row (Draggable via `⠿ Move` grip when unlocked)
                ui.horizontal(|ui| {
                    hud_drag_grip(ui, ui_ctx, !passthrough);
                    let count_label = if using_disconnected_mem {
                        format!("LAST MEM: {}", total_users)
                    } else {
                        match cap {
                            Some(c) => format!("USERS: {}/{}", total_users, c),
                            None => format!("USERS: {}", total_users),
                        }
                    };
                    theme::badge_pill(ui, &count_label, accent);
                    let world_lbl = if using_disconnected_mem {
                        snap.last_disconnected_instance
                            .as_ref()
                            .map(|m| {
                                let w = m.world_name.as_deref().unwrap_or(&m.world_id);
                                format!("{} (Mem)", mask_str(w, sm))
                            })
                            .unwrap_or_else(|| "Disconnected Memory".to_string())
                    } else {
                        snap.instance
                            .world_name
                            .as_deref()
                            .map(|w| mask_str(w, sm))
                            .unwrap_or_else(|| "No Active Lobby".to_string())
                    };
                    ui.label(
                        RichText::new(theme::truncate_ellipsis(&world_lbl, 20))
                            .size(11.0)
                            .strong()
                            .color(TEXT_MAIN),
                    );
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if !passthrough {
                            if ui
                                .add(
                                    egui::Button::new(RichText::new("×").size(12.0).color(TEXT_MUTED))
                                        .frame(false),
                                )
                                .on_hover_text("Hide Instance HUD")
                                .clicked()
                            {
                                state.show_single_instance_hud = false;
                            }
                        } else {
                            theme::badge_pill(ui, "LOCK", TEXT_DIM);
                        }
                        if snap.instance.is_instance_master {
                            theme::badge_pill(ui, "MASTER", SEV_TRUSTED);
                        }
                    });
                });

                // Live KPI & Active Instance Group Strip
                ui.horizontal_wrapped(|ui| {
                    theme::badge_pill(
                        ui,
                        &format!("New: {}", new_count),
                        if new_count > 0 { SEV_WARNING } else { TEXT_DIM },
                    );
                    theme::badge_pill(
                        ui,
                        &format!("Bots: {}", bot_count),
                        if bot_count > 0 { SEV_CRITICAL } else { TEXT_DIM },
                    );
                    theme::badge_pill(
                        ui,
                        &format!("Kick Queue: {}", kick_count),
                        if kick_count > 0 { SEV_CRITICAL } else { SEV_TRUSTED },
                    );
                    theme::badge_pill(
                        ui,
                        &format!("Groups: {}", snap.instance_groups.len()),
                        ACCENT_PURPLE,
                    );
                    if let Some(fps) = snap.perf.fps {
                        let fc = if fps >= 60.0 {
                            SEV_TRUSTED
                        } else if fps >= 35.0 {
                            ACCENT_CYAN
                        } else {
                            SEV_HIGH
                        };
                        theme::badge_pill(ui, &format!("{:.0} FPS", fps), fc);
                    }
                    if let Some(pms) = snap.perf.ping_ms {
                        let pc = if pms <= 45 {
                            SEV_TRUSTED
                        } else if pms <= 100 {
                            ACCENT_GOLD
                        } else {
                            SEV_CRITICAL
                        };
                        theme::badge_pill(ui, &format!("{} ms", pms), pc);
                    }
                });

                if let Some(ref agid) = snap.instance.active_group_id {
                    let host_name = snap
                        .instance_groups
                        .iter()
                        .find(|g| &g.group_id == agid)
                        .map(|g| g.name.clone())
                        .or_else(|| {
                            snap.my_groups
                                .iter()
                                .find(|g| &g.id == agid)
                                .map(|g| g.name.clone())
                        })
                        .unwrap_or_else(|| agid.clone());
                    let can_ban = snap
                        .my_groups
                        .iter()
                        .any(|g| &g.id == agid && g.has_perm("group-bans-manage"));
                    ui.horizontal(|ui| {
                        ui.label(
                            RichText::new(format!(
                                "Host Group: {}",
                                theme::truncate_ellipsis(&host_name, 26)
                            ))
                            .size(10.0)
                            .color(ACCENT_PURPLE),
                        );
                        if can_ban {
                            theme::badge_pill(ui, "GROUP BAN PERM", SEV_TRUSTED);
                        }
                    });
                }

                // Filter tabs when unlocked
                let online_cnt = collect_hud_online_people(snap).len();
                if !passthrough {
                    ui.horizontal_wrapped(|ui| {
                        for (idx, lbl) in [
                            (0u8, "All (Grp+Users)".to_string()),
                            (1u8, format!("New/Bots ({})", new_count + bot_count)),
                            (2u8, format!("Kick ({})", kick_count)),
                            (3u8, format!("Online ({})", online_cnt)),
                        ] {
                            if theme::pill_toggle_button(ui, &lbl, state.single_hud_tab == idx, accent).clicked() {
                                state.single_hud_tab = idx;
                            }
                        }
                    });
                }
                ui.separator();

                egui::ScrollArea::vertical()
                    .id_salt("single_hud_scroll")
                    .auto_shrink([false, false])
                    .show(ui, |ui| {
                        let tab = if passthrough { 0 } else { state.single_hud_tab };

                        if tab == 3 {
                            render_online_people_browser(ui, state, snap, engine, modal, passthrough);
                            return;
                        }

                        if tab == 2 {
                            // Dedicated Kick / Ban Queue View
                            if kick_items.is_empty() {
                                ui.label(
                                    RichText::new("No accounts currently recommended to kick/ban.")
                                        .size(10.5)
                                        .color(SEV_TRUSTED),
                                );
                            } else {
                                if !passthrough {
                                    let can_ban = snap.instance.active_group_id.as_ref().map(|agid| {
                                        snap.my_groups.iter().any(|g| &g.id == agid && g.has_perm("group-bans-manage"))
                                    }).unwrap_or(false);
                                    ui.horizontal_wrapped(|ui| {
                                        if ui.small_button("Shield/Mute All").clicked() {
                                            engine.protect_lobby_from_bots(true, false, false);
                                        }
                                        if theme::danger_button(ui, "Block All").clicked() {
                                            engine.protect_lobby_from_bots(false, true, false);
                                        }
                                        if can_ban && theme::danger_button(ui, "Group-Ban All").clicked() {
                                            engine.protect_lobby_from_bots(false, true, true);
                                        }
                                    });
                                    ui.add_space(3.0);
                                }
                                let can_ban_kick = snap.instance.active_group_id.as_ref().map(|agid| {
                                    snap.my_groups.iter().any(|g| &g.id == agid && g.has_perm("group-bans-manage"))
                                }).unwrap_or(false);
                                for (p, rec) in &kick_items {
                                    let rcol = theme::sev_color(rec.severity);
                                    theme::highlighted_card_frame(rcol, BG_CARD).show(ui, |ui| {
                                        ui.horizontal_wrapped(|ui| {
                                            theme::badge_pill(ui, &rec.action, rcol);
                                            if p.bot_lead_score >= 55 {
                                                theme::badge_pill(ui, &format!("LEAD {}", p.bot_lead_score), SEV_CRITICAL);
                                            }
                                            let k_hl = crate::ui::helpers::mod_hl_tuple(
                                                snap,
                                                p.user_id.as_deref(),
                                                Some(&p.key),
                                                &p.display_name,
                                            );
                                            if !passthrough {
                                                if theme::highlighted_username_button(
                                                    ui,
                                                    &mask_str(&p.display_name, sm),
                                                    k_hl,
                                                    rcol,
                                                    10.8,
                                                )
                                                .clicked()
                                                {
                                                    *modal = Some(PlayerModalTarget::open_for(p));
                                                }
                                            } else {
                                                let lbl_col = k_hl.map(|(_, c, _)| c).unwrap_or(rcol);
                                                ui.label(RichText::new(mask_str(&p.display_name, sm)).strong().color(lbl_col));
                                            }
                                            if let Some(age) = p.account_age_days {
                                                theme::badge_pill(ui, &format!("{}d", age), if age <= new_thresh { SEV_CRITICAL } else { TEXT_DIM });
                                            }
                                            if !passthrough {
                                                if ui.small_button("Copy").on_hover_text("Copy exact name for VRChat instance kick").clicked() {
                                                    ui.ctx().copy_text(p.display_name.clone());
                                                }
                                                if let (true, Some(agid), Some(uid)) = (can_ban_kick, snap.instance.active_group_id.as_ref(), p.user_id.as_ref()) {
                                                    if theme::danger_button(ui, "Ban").clicked() {
                                                        engine.ban_group_member(agid.clone(), uid.clone(), p.display_name.clone());
                                                    }
                                                }
                                            }
                                        });
                                        for r in rec.reasons.iter().take(2) {
                                            ui.label(RichText::new(format!("• {}", theme::truncate_ellipsis(r, 56))).size(9.5).color(TEXT_MUTED));
                                        }
                                    });
                                    ui.add_space(2.0);
                                }
                            }
                            return;
                        }

                        // Compact Groups Summary Block inside the Single HUD (Tab 0)
                        if tab == 0 && !snap.instance_groups.is_empty() {
                            ui.label(
                                RichText::new(format!("LOBBY GROUPS ({})", snap.instance_groups.len()))
                                    .size(9.5)
                                    .strong()
                                    .color(ACCENT_PURPLE),
                            );
                            for gd in snap.instance_groups.iter().take(6) {
                                let is_raid_grp = hud_players.iter().any(|p| {
                                    !p.trusted_ignored
                                        && p.bot_risk_score >= 45
                                        && p.groups.iter().any(|g| g.id == gd.group_id)
                                });
                                let col = if gd.watchlist_match.is_some() || is_raid_grp {
                                    SEV_CRITICAL
                                } else if !gd.tags.is_empty() {
                                    SEV_WARNING
                                } else {
                                    TEXT_MAIN
                                };
                                let sc = gd
                                    .short_code
                                    .as_deref()
                                    .map(|s| format!(" [{}]", s))
                                    .unwrap_or_default();
                                let tag = if is_raid_grp {
                                    " ⚠RAID"
                                } else if gd.watchlist_match.is_some() {
                                    " ●WL"
                                } else {
                                    ""
                                };
                                ui.label(
                                    RichText::new(theme::truncate_ellipsis(
                                        &format!("• {}{} ({}){}", gd.name, sc, gd.members_in_instance.len(), tag),
                                        44,
                                    ))
                                    .size(9.8)
                                    .color(col),
                                );
                            }
                            ui.separator();
                        }

                        // Live Instance Users List with New / Bot / Group status
                        ui.label(
                            RichText::new(if tab == 1 {
                                format!("NEW & SUSPECT ACCOUNTS ({})", new_count + bot_count)
                            } else if using_disconnected_mem {
                                format!("LAST LOBBY ({}) — Preserved After Disconnect", total_users)
                            } else {
                                format!("INSTANCE USERS ({}) — New / Bots / Group", total_users)
                            })
                            .size(9.5)
                            .strong()
                            .color(ACCENT_CYAN),
                        );

                        if hud_players.is_empty() {
                            ui.label(RichText::new("Waiting for active VRChat instance...").size(10.0).color(TEXT_DIM));
                            return;
                        }
                        if using_disconnected_mem && !passthrough {
                            ui.horizontal_wrapped(|ui| {
                                if ui.small_button("Rejoin Last").clicked() {
                                    engine.rejoin_disconnected_instance();
                                }
                                if bot_count > 0 && theme::danger_button(ui, "Flag Bots").clicked() {
                                    engine.flag_disconnected_lobby_bots();
                                }
                            });
                            ui.add_space(2.0);
                        }

                        let mut ordered: Vec<&crate::models::LivePlayer> = hud_players.iter().collect();
                        ordered.sort_by(|a, b| {
                            let ka = recommend_moderation_target(a, &snap.settings).is_some();
                            let kb = recommend_moderation_target(b, &snap.settings).is_some();
                            (b.bot_lead_score >= 55).cmp(&(a.bot_lead_score >= 55))
                                .then_with(|| kb.cmp(&ka))
                                .then_with(|| b.bot_lead_score.cmp(&a.bot_lead_score))
                                .then_with(|| b.bot_risk_score.cmp(&a.bot_risk_score))
                                .then_with(|| {
                                    let na = a.account_age_days.map(|d| d <= new_thresh).unwrap_or(false);
                                    let nb = b.account_age_days.map(|d| d <= new_thresh).unwrap_or(false);
                                    nb.cmp(&na)
                                })
                                .then_with(|| a.display_name.to_ascii_lowercase().cmp(&b.display_name.to_ascii_lowercase()))
                        });

                        for p in ordered {
                            let is_new = p.account_age_days.map(|d| d <= new_thresh).unwrap_or(false);
                            let is_lead = !p.trusted_ignored && p.bot_lead_score >= 55;
                            let is_bot = !p.trusted_ignored && p.bot_risk_score >= 45;
                            if tab == 1 && !is_new && !is_bot && !is_lead {
                                continue;
                            }
                            let rec = recommend_moderation_target(p, &snap.settings);
                            let hud_hl = crate::ui::helpers::mod_hl_tuple(
                                snap,
                                p.user_id.as_deref(),
                                Some(&p.key),
                                &p.display_name,
                            );
                            let row_col = if let Some((_, hl_col, _)) = hud_hl {
                                hl_col
                            } else if is_lead || rec.is_some() || (!p.trusted_ignored && p.bot_risk_score >= 75) {
                                SEV_CRITICAL
                            } else if is_bot {
                                SEV_HIGH
                            } else if !p.trusted_ignored && !p.watchlist_matches.is_empty() {
                                SEV_WARNING
                            } else if is_new {
                                SEV_WARNING
                            } else if p.is_friend || p.trusted_ignored {
                                SEV_TRUSTED
                            } else {
                                TEXT_MAIN
                            };

                            let age_lbl = match p.account_age_days {
                                Some(d) if d <= 3 => format!("NEW {}d", d),
                                Some(d) if d <= new_thresh => format!("NEW {}d", d),
                                Some(d) => format!("{}d", d),
                                None => {
                                    if p.trust_rank.as_deref().map(|r| r.eq_ignore_ascii_case("Visitor")).unwrap_or(false) {
                                        "Visitor".to_string()
                                    } else {
                                        "?".to_string()
                                    }
                                }
                            };
                            let grp_lbl = if let Some(rep_g) = p.groups.iter().find(|g| g.is_representing).or_else(|| p.groups.first()) {
                                let extra = if p.groups.len() > 1 {
                                    format!("+{}", p.groups.len() - 1)
                                } else {
                                    String::new()
                                };
                                let code_or_name = rep_g
                                    .short_code
                                    .as_deref()
                                    .unwrap_or(&rep_g.name);
                                format!("[{}{}]", theme::truncate_ellipsis(code_or_name, 10), extra)
                            } else if p.api_enriched {
                                "[0 grp]".to_string()
                            } else {
                                String::new()
                            };
                            let bot_lbl = if is_lead {
                                format!(" [LEAD{}]", p.bot_lead_score)
                            } else if rec.is_some() && !p.trusted_ignored && p.bot_risk_score >= 75 {
                                format!(" [KICK · BOT{}]", p.bot_risk_score)
                            } else if is_bot {
                                format!(" [BOT{}]", p.bot_risk_score)
                            } else if rec.is_some() {
                                " [KICK]".to_string()
                            } else {
                                String::new()
                            };
                            let prefix = if is_lead {
                                "🎯"
                            } else if rec.is_some() {
                                "⛔"
                            } else if is_bot {
                                "⚠"
                            } else if is_new {
                                "🆕"
                            } else if p.is_friend {
                                "★"
                            } else {
                                "•"
                            };

                            ui.horizontal(|ui| {
                                let age_col = if is_new { SEV_WARNING } else { TEXT_DIM };
                                let text = format!(
                                    "{} {}",
                                    prefix,
                                    theme::truncate_ellipsis(&mask_str(&p.display_name, sm), 17)
                                );
                                if !passthrough {
                                    if theme::highlighted_username_button(
                                        ui,
                                        &text,
                                        hud_hl,
                                        row_col,
                                        10.0,
                                    )
                                    .clicked()
                                    {
                                        *modal = Some(PlayerModalTarget::open_for(p));
                                    }
                                } else {
                                    ui.label(RichText::new(text).size(10.0).strong().color(row_col));
                                    if let Some((badge, hl_col, _)) = hud_hl {
                                        theme::badge_pill(ui, badge, hl_col);
                                    }
                                }
                                ui.label(RichText::new(age_lbl).size(9.3).color(age_col));
                                if !grp_lbl.is_empty() {
                                    ui.label(RichText::new(grp_lbl).size(9.2).color(ACCENT_PURPLE));
                                }
                                if !bot_lbl.is_empty() {
                                    ui.label(RichText::new(bot_lbl).size(9.3).strong().color(SEV_CRITICAL));
                                }
                            });
                        }
                    });
            });
        hud_finish_frame(ctx, ui_ctx, vp_id, !passthrough);
    });
}

fn render_circular_hud_shell(
    ctx: &egui::Context,
    vp_name: &str,
    win_title: &str,
    header_title: &str,
    default_pos: egui::Pos2,
    size: f32,
    _size_changed: bool,
    opacity: f32,
    passthrough: bool,
    accent: Color32,
    ring_ratio: f32,
    open_flag: &mut bool,
    mut body: impl FnMut(&mut Ui),
) {
    let vp_id = ViewportId::from_hash_of(vp_name);
    let mut base_builder = ViewportBuilder::default()
        .with_title(win_title)
        .with_inner_size([size, size])
        .with_decorations(false)
        .with_transparent(true)
        .with_always_on_top()
        .with_taskbar(false)
        .with_resizable(false);
    if passthrough {
        base_builder = base_builder.with_mouse_passthrough(true);
    }
    let (builder, snap_pos) = hud_prepare_viewport(ctx, vp_id, base_builder, default_pos);

    ctx.show_viewport_immediate(vp_id, builder, |ui_ctx, _class| {
        hud_begin_frame(ui_ctx, snap_pos);
        if ui_ctx.input(|i| i.viewport().close_requested()) {
            *open_flag = false;
        }

        // Dynamically sync click-through transition and per-HUD diameter only when changed
        hud_sync_passthrough(ui_ctx, vp_id, passthrough);
        let sz_key = vp_id.0.with("last_circle_size");
        let prev_sz = ui_ctx.data(|d| d.get_temp::<f32>(sz_key));
        ui_ctx.data_mut(|d| d.insert_temp(sz_key, size));
        if let Some(ps) = prev_sz {
            if (ps - size).abs() > 0.5 {
                ui_ctx.send_viewport_cmd(egui::ViewportCommand::InnerSize(egui::vec2(size, size)));
            }
        }

        // Native Win32 circular clip region + DWM shadow/border removal + true OS layered alpha + click-through!
        // Guarantees 100% real circular transparency on AMD, NVIDIA, and Intel GPUs on Windows 10/11.
        crate::win32::sync_hud_window_transparency(win_title, true, opacity, passthrough);

        egui::CentralPanel::default()
            .frame(egui::Frame::none().fill(Color32::TRANSPARENT))
            .show(ui_ctx, |ui| {
                let rect = ui.max_rect();
                let center = rect.center();
                let radius = (rect.width().min(rect.height()) * 0.5 - 2.0).max(40.0);
                let painter = ui.painter();

                // Solid obsidian disc inside OpenGL framebuffer while Win32 LWA_ALPHA drives true
                // uniform see-through translucency (15%–95%) with zero square corners and sharp text!
                painter.circle_filled(center, radius, Color32::from_rgb(7, 10, 17));
                // Subtle radial inner glass ring
                painter.circle_filled(
                    center,
                    (radius - 6.0).max(30.0),
                    Color32::from_rgb(10, 14, 23),
                );

                // Crisp outer neon bezel + inner hairline ring
                painter.circle_stroke(
                    center,
                    radius - 1.0,
                    egui::Stroke::new(
                        2.0_f32,
                        Color32::from_rgba_unmultiplied(accent.r(), accent.g(), accent.b(), 210),
                    ),
                );
                painter.circle_stroke(
                    center,
                    radius - 5.5,
                    egui::Stroke::new(
                        1.0_f32,
                        Color32::from_rgba_unmultiplied(accent.r(), accent.g(), accent.b(), 85),
                    ),
                );

                // Live status gauge arc around the perimeter
                let segs = 48;
                let active_segs = ((ring_ratio.clamp(0.06, 1.0)) * segs as f32).round() as usize;
                let arc_r = radius - 3.0;
                let start_ang = -std::f32::consts::FRAC_PI_2;
                let mut pts = Vec::with_capacity(active_segs + 1);
                for i in 0..=active_segs {
                    let t = i as f32 / segs as f32;
                    let ang = start_ang + t * std::f32::consts::TAU;
                    pts.push(egui::pos2(center.x + arc_r * ang.cos(), center.y + arc_r * ang.sin()));
                }
                if pts.len() >= 2 {
                    painter.add(egui::Shape::line(
                        pts,
                        egui::Stroke::new(3.0_f32, accent),
                    ));
                }

                // Inscribed safe square inside the circle (side = radius * sqrt(2))
                let half_box = radius * 0.69;
                let content_rect = egui::Rect::from_center_size(
                    center,
                    egui::vec2(half_box * 2.0, half_box * 2.0),
                );

                // Outer bezel drag strips outside `content_rect` so inner scrollbars and buttons never clash
                if !passthrough {
                    let bezel_strips = [
                        egui::Rect::from_min_max(rect.min, egui::pos2(rect.max.x, content_rect.min.y)),
                        egui::Rect::from_min_max(egui::pos2(rect.min.x, content_rect.max.y), rect.max),
                        egui::Rect::from_min_max(
                            egui::pos2(rect.min.x, content_rect.min.y),
                            egui::pos2(content_rect.min.x, content_rect.max.y),
                        ),
                        egui::Rect::from_min_max(
                            egui::pos2(content_rect.max.x, content_rect.min.y),
                            egui::pos2(rect.max.x, content_rect.max.y),
                        ),
                    ];
                    for (idx, strip) in bezel_strips.into_iter().enumerate() {
                        if strip.width() > 2.0 && strip.height() > 2.0 {
                            let drag_resp = ui.interact(
                                strip,
                                ui.id().with(("circle_bezel_drag", idx)),
                                egui::Sense::click_and_drag(),
                            );
                            hud_handle_drag_response(&drag_resp, ui_ctx);
                        }
                    }
                }

                ui.allocate_new_ui(egui::UiBuilder::new().max_rect(content_rect), |ui| {
                    ui.set_max_width(content_rect.width());
                    ui.horizontal(|ui| {
                        hud_drag_grip_ex(ui, ui_ctx, !passthrough, true);
                        ui.label(
                            RichText::new(header_title)
                                .size(10.5)
                                .strong()
                                .color(accent),
                        );
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            if !passthrough {
                                if ui
                                    .add(
                                        egui::Button::new(RichText::new("×").size(11.0).color(TEXT_MUTED))
                                            .frame(false),
                                    )
                                    .on_hover_text("Close circle HUD")
                                    .clicked()
                                {
                                    *open_flag = false;
                                }
                            } else {
                                ui.label(RichText::new("LOCK").size(8.2).color(TEXT_DIM));
                            }
                        });
                    });
                    ui.separator();
                    egui::ScrollArea::vertical()
                        .id_salt(vp_name)
                        .auto_shrink([false, false])
                        .max_height((content_rect.height() - 24.0).max(55.0))
                        .show(ui, |ui| {
                            ui.set_max_width(content_rect.width() - 6.0);
                            body(ui);
                        });
                });
            });
        hud_finish_frame(ctx, ui_ctx, vp_id, !passthrough);
    });
}

fn render_circular_transparent_huds(
    ctx: &egui::Context,
    state: &mut OverlayState,
    snap: &Snapshot,
    sm: bool,
) {
    let size = snap.settings.circular_hud_size.clamp(210.0, 360.0);
    let size_changed = (size - state.last_hud_size).abs() > 0.5;
    if size_changed {
        state.last_hud_size = size;
    }
    let opacity = snap.settings.circular_hud_opacity.clamp(0.15, 0.95);
    let passthrough = snap.settings.circular_hud_passthrough;
    let monitor = ctx
        .input(|i| i.viewport().monitor_size)
        .unwrap_or(egui::vec2(1920.0, 1080.0));
    let right_x = (monitor.x - size - 24.0).max(20.0);

    // 1. Circular Names / Instance Roster Hub
    if state.show_circle_roster_hud {
        let total = snap.players.len();
        let flagged_cnt = snap
            .players
            .iter()
            .filter(|p| {
                !p.trusted_ignored
                    && p.highest_severity()
                        .map(|s| s >= crate::models::Severity::Warning)
                        .unwrap_or(false)
            })
            .count();
        let accent = if flagged_cnt > 0 { SEV_CRITICAL } else { ACCENT_CYAN };
        let ratio = if total == 0 {
            0.15
        } else {
            ((total as f32) / 40.0).clamp(0.15, 1.0)
        };
        let title = format!("NAMES ({})", total);
        let mut open = state.show_circle_roster_hud;
        render_circular_hud_shell(
            ctx,
            "circle_hud_names",
            "Angel Vision HUD — Names",
            &title,
            egui::pos2(right_x, 28.0),
            size,
            size_changed,
            opacity,
            passthrough,
            accent,
            ratio,
            &mut open,
            |ui| {
                if let Some(wn) = &snap.instance.world_name {
                    ui.label(
                        RichText::new(theme::truncate_ellipsis(&mask_str(wn, sm), 24))
                            .size(9.2)
                            .color(ACCENT_CYAN),
                    );
                }
                if snap.players.is_empty() {
                    ui.label(RichText::new("No active instance").size(9.8).color(TEXT_DIM));
                }
                for p in &snap.players {
                    let sev = if p.trusted_ignored { None } else { p.highest_severity() };
                    let col = if let Some(s) = sev {
                        theme::sev_color(s)
                    } else if p.is_friend {
                        SEV_TRUSTED
                    } else if p.note_count() > 0 {
                        ACCENT_CYAN
                    } else {
                        TEXT_MAIN
                    };
                    let age_tag = p
                        .account_age_days
                        .filter(|&d| d <= snap.settings.new_account_flag_days.max(1))
                        .map(|d| format!(" [{}d]", d))
                        .unwrap_or_default();
                    let bot_tag = if !p.trusted_ignored && p.bot_risk_score >= 50 {
                        format!(" [BOT{}]", p.bot_risk_score)
                    } else {
                        String::new()
                    };
                    let prefix = if !p.trusted_ignored && p.bot_risk_score >= 75 {
                        "⚠ "
                    } else if !p.watchlist_matches.is_empty() {
                        "● "
                    } else if !p.alt_pattern_matches.is_empty() {
                        "▲ "
                    } else if p.is_friend {
                        "★ "
                    } else {
                        "• "
                    };
                    ui.label(
                        RichText::new(theme::truncate_ellipsis(
                            &format!("{}{}{}{}", prefix, mask_str(&p.display_name, sm), age_tag, bot_tag),
                            26,
                        ))
                        .size(10.0)
                        .color(col),
                    );
                }
            },
        );
        state.show_circle_roster_hud = open;
    }

    // 2. Circular Instance Groups Hub
    if state.show_circle_groups_hud {
        let g_cnt = snap.instance_groups.len();
        let flagged_g = snap
            .instance_groups
            .iter()
            .filter(|g| g.watchlist_match.is_some())
            .count();
        let accent = if flagged_g > 0 { SEV_HIGH } else { ACCENT_PURPLE };
        let ratio = ((g_cnt as f32) / 25.0).clamp(0.15, 1.0);
        let title = format!("GROUPS ({})", g_cnt);
        let mut open = state.show_circle_groups_hud;
        render_circular_hud_shell(
            ctx,
            "circle_hud_groups",
            "Angel Vision HUD — Groups",
            &title,
            egui::pos2(right_x, 28.0 + size + 14.0),
            size,
            size_changed,
            opacity,
            passthrough,
            accent,
            ratio,
            &mut open,
            |ui| {
                if snap.instance_groups.is_empty() {
                    ui.label(
                        RichText::new("No lobby groups cached yet.")
                            .size(9.8)
                            .color(TEXT_DIM),
                    );
                }
                for gd in snap.instance_groups.iter().take(24) {
                    let col = if gd.watchlist_match.is_some() {
                        SEV_CRITICAL
                    } else if !gd.tags.is_empty() {
                        SEV_WARNING
                    } else {
                        TEXT_MAIN
                    };
                    let sc = gd
                        .short_code
                        .as_deref()
                        .map(|s| format!(" [{}]", s))
                        .unwrap_or_default();
                    ui.label(
                        RichText::new(theme::truncate_ellipsis(
                            &format!("• {}{} ({})", gd.name, sc, gd.members_in_instance.len()),
                            25,
                        ))
                        .size(10.0)
                        .color(col),
                    );
                }
            },
        );
        state.show_circle_groups_hud = open;
    }

    // 3. Circular Instance Moderation & Safety Events Hub
    if state.show_circle_mod_hud {
        let mod_actions: Vec<_> = snap
            .recent_instance_actions
            .iter()
            .filter(|a| {
                a.category == "moderation"
                    || a.action_type.contains("kick")
                    || a.action_type.contains("ban")
                    || a.action_type.contains("warn")
                    || a.severity >= crate::models::Severity::Warning
            })
            .take(18)
            .collect();
        let mod_alerts: Vec<_> = snap
            .alerts
            .iter()
            .filter(|a| !a.acknowledged)
            .take(10)
            .collect();
        let ev_total = mod_actions.len() + mod_alerts.len();
        let accent = if ev_total > 0 { SEV_WARNING } else { SEV_TRUSTED };
        let ratio = ((ev_total as f32) / 15.0).clamp(0.15, 1.0);
        let title = format!("MOD ({})", ev_total);
        let mut open = state.show_circle_mod_hud;
        render_circular_hud_shell(
            ctx,
            "circle_hud_mod",
            "Angel Vision HUD — Moderation",
            &title,
            egui::pos2(right_x, (28.0 + (size + 14.0) * 2.0).min((monitor.y - size - 48.0).max(20.0))),
            size,
            size_changed,
            opacity,
            passthrough,
            accent,
            ratio,
            &mut open,
            |ui| {
                if mod_alerts.is_empty() && mod_actions.is_empty() {
                    ui.label(
                        RichText::new("Instance clean — no kicks, warns, or alerts.")
                            .size(9.8)
                            .color(SEV_TRUSTED),
                    );
                }
                for a in &mod_alerts {
                    ui.label(
                        RichText::new(theme::truncate_ellipsis(
                            &format!("[{}] {}", fmt_ts_short(a.timestamp), a.title),
                            28,
                        ))
                        .size(9.8)
                        .strong()
                        .color(theme::sev_color(a.severity)),
                    );
                }
                for act in &mod_actions {
                    ui.label(
                        RichText::new(theme::truncate_ellipsis(
                            &format!("[{}] {}: {}", fmt_ts_short(act.timestamp), act.action_type, act.detail),
                            30,
                        ))
                        .size(9.4)
                        .color(theme::sev_color(act.severity)),
                    );
                }
            },
        );
        state.show_circle_mod_hud = open;
    }
}

fn open_modal_for_kw_hit(
    snap: &Snapshot,
    hit: &crate::models::KeywordModerationHit,
    modal: &mut Option<PlayerModalTarget>,
) {
    let uk = hit.user_key.as_deref().unwrap_or("");
    let uid = hit.user_id.as_deref();
    if let Some(lp) = snap
        .players
        .iter()
        .chain(snap.recent_left.iter())
        .chain(snap.last_disconnected_instance.iter().flat_map(|m| m.players.iter()))
        .find(|p| {
            (!uk.is_empty() && p.key == uk)
                || (uid.is_some() && p.user_id.as_deref() == uid)
                || p.display_name.eq_ignore_ascii_case(&hit.display_name)
        })
    {
        *modal = Some(PlayerModalTarget::open_for(lp));
    } else {
        *modal = Some(PlayerModalTarget::open_basic(
            hit.user_key
                .clone()
                .unwrap_or_else(|| hit.display_name.to_ascii_lowercase()),
            hit.user_id.clone(),
            hit.display_name.clone(),
        ));
    }
}

fn render_transparent_kw_hud_shell(
    ctx: &egui::Context,
    vp_name: &str,
    win_title: &str,
    badge_text: &str,
    sub_title: &str,
    default_pos: egui::Pos2,
    snap: &Snapshot,
    accent: Color32,
    open_flag: &mut bool,
    mut body: impl FnMut(&mut Ui, bool),
) {
    let vp_id = ViewportId::from_hash_of(vp_name);
    let opacity = snap.settings.circular_hud_opacity.clamp(0.15, 0.95);
    let passthrough = snap.settings.circular_hud_passthrough;

    let mut base_builder = ViewportBuilder::default()
        .with_title(win_title)
        .with_inner_size([390.0, 445.0])
        .with_decorations(false)
        .with_transparent(true)
        .with_always_on_top()
        .with_taskbar(false)
        .with_resizable(true);
    if passthrough {
        base_builder = base_builder.with_mouse_passthrough(true);
    }
    let (builder, snap_pos) = hud_prepare_viewport(ctx, vp_id, base_builder, default_pos);

    ctx.show_viewport_immediate(vp_id, builder, |ui_ctx, _class| {
        hud_begin_frame(ui_ctx, snap_pos);
        if ui_ctx.input(|i| i.viewport().close_requested()) {
            *open_flag = false;
        }
        hud_sync_passthrough(ui_ctx, vp_id, passthrough);
        crate::win32::sync_hud_window_transparency(win_title, false, opacity, passthrough);

        egui::CentralPanel::default()
            .frame(
                egui::Frame::none()
                    .fill(Color32::from_rgb(8, 11, 18))
                    .stroke(egui::Stroke::new(
                        1.5_f32,
                        Color32::from_rgba_unmultiplied(accent.r(), accent.g(), accent.b(), 195),
                    ))
                    .rounding(egui::Rounding::same(12.0))
                    .inner_margin(9.0),
            )
            .show(ui_ctx, |ui| {
                ui.horizontal(|ui| {
                    hud_drag_grip(ui, ui_ctx, !passthrough);
                    theme::badge_pill(ui, badge_text, accent);
                    ui.label(
                        RichText::new(theme::truncate_ellipsis(sub_title, 26))
                            .size(11.0)
                            .strong()
                            .color(TEXT_MAIN),
                    );
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if !passthrough {
                            if ui
                                .add(
                                    egui::Button::new(RichText::new("×").size(12.0).color(TEXT_MUTED))
                                        .frame(false),
                                )
                                .on_hover_text("Hide HUD")
                                .clicked()
                            {
                                *open_flag = false;
                            }
                        } else {
                            theme::badge_pill(ui, "LOCK", TEXT_DIM);
                        }
                    });
                });
                body(ui, passthrough);
            });
        hud_finish_frame(ctx, ui_ctx, vp_id, !passthrough);
    });
}

fn render_kw_hit_mod_actions(
    ui: &mut Ui,
    hit: &crate::models::KeywordModerationHit,
    snap: &Snapshot,
    engine: &SentinelEngine,
    sm: bool,
) {
    let is_attributed = hit.user_key.is_some();
    ui.horizontal_wrapped(|ui| {
        if is_attributed {
            if ui
                .small_button("OSC Warn")
                .on_hover_text("Send discouraging notice over VRChat OSC & record persistent WARNED highlight (click Ack once handled)")
                .clicked()
            {
                engine.warn_from_language_queue(&hit.id, true, None, false);
            }
            if ui
                .small_button("Log Warn")
                .on_hover_text("Mark user WARNED locally & keep username highlighted across sessions")
                .clicked()
            {
                engine.warn_from_language_queue(&hit.id, false, None, false);
            }
            if !hit.acknowledged
                && ui
                    .small_button("Warn+Ack")
                    .on_hover_text("Send OSC warning & acknowledge queue item in one click")
                    .clicked()
            {
                engine.warn_from_language_queue(&hit.id, true, None, true);
            }
            if let Some(uid) = hit.user_id.as_deref() {
                if ui.small_button("Mute").clicked() {
                    engine.moderate_player(uid.to_string(), "mute".to_string());
                }
                if ui.small_button("Hide Avi").clicked() {
                    engine.moderate_player(uid.to_string(), "hideAvatar".to_string());
                }
                if theme::danger_button(ui, "Block").clicked() {
                    engine.moderate_player(uid.to_string(), "block".to_string());
                }
                if let Some(agid) = snap.instance.active_group_id.as_deref() {
                    let can_kick = snap.my_groups.iter().any(|g| g.id == agid && g.has_perm("group-members-remove"));
                    let can_ban = snap.my_groups.iter().any(|g| g.id == agid && g.has_perm("group-bans-manage"));
                    if can_kick && theme::danger_button(ui, "Grp Kick").clicked() {
                        engine.kick_group_member(agid.to_string(), uid.to_string(), hit.display_name.clone());
                    }
                    if can_ban && theme::danger_button(ui, "Grp Ban").clicked() {
                        engine.ban_group_member(agid.to_string(), uid.to_string(), hit.display_name.clone());
                    }
                }
            }
            if ui
                .small_button("Log Kick")
                .on_hover_text("Log an instance kick and highlight username persistently")
                .clicked()
            {
                engine.record_user_moderation_action(
                    hit.user_id.clone(),
                    hit.user_key.clone(),
                    hit.display_name.clone(),
                    "kick",
                    format!("Kicked after flagged language [{}]", hit.matched_keywords.join(", ")),
                );
            }
            if ui.small_button("Watch").clicked() {
                quick_watchlist_upsert(
                    engine,
                    hit.user_id.as_deref(),
                    &hit.display_name,
                    hit.location.as_deref(),
                    false,
                    "KeywordWatch",
                    &format!("Matched [{}]: {}", hit.matched_keywords.join(", "), hit.snippet),
                );
            }
            if theme::danger_button(ui, "P1 Flag").clicked() {
                quick_watchlist_upsert(
                    engine,
                    hit.user_id.as_deref(),
                    &hit.display_name,
                    hit.location.as_deref(),
                    true,
                    "KeywordFlag",
                    &format!("Flagged [{}]: {}", hit.matched_keywords.join(", "), hit.snippet),
                );
            }
        } else {
            if ui
                .small_button("OSC Warn Chat")
                .on_hover_text("Broadcast discouraging OSC rule notice to chat & mark warned")
                .clicked()
            {
                engine.warn_from_language_queue(&hit.id, true, None, false);
            }
            if !snap.players.is_empty() {
                ui.menu_button("Assign Speaker ▾", |ui| {
                    for p in snap.players.iter().filter(|p| !p.is_local_player).take(20) {
                        if ui.button(mask_str(&p.display_name, sm)).clicked() {
                            engine.assign_keyword_hit_speaker(
                                &hit.id,
                                p.key.clone(),
                                p.user_id.clone(),
                                p.display_name.clone(),
                            );
                            ui.close_menu();
                        }
                    }
                });
            }
        }
        if !hit.acknowledged {
            if theme::pill_toggle_button(ui, "Ack", false, SEV_TRUSTED)
                .on_hover_text("Acknowledge once warned / moderation action is complete")
                .clicked()
            {
                engine.ack_keyword_mod_hit(&hit.id);
            }
        } else {
            theme::badge_pill(ui, "ACKED", SEV_TRUSTED);
        }
    });
}

fn render_chatbox_keywords_hud(
    ctx: &egui::Context,
    state: &mut OverlayState,
    snap: &Snapshot,
    engine: &SentinelEngine,
    modal: &mut Option<PlayerModalTarget>,
    sm: bool,
) {
    let thresh = snap.settings.chatbox.mod_strike_threshold.clamp(1, 10);
    let q = state.kw_hud_search.trim().to_ascii_lowercase();
    let hits: Vec<&crate::models::KeywordModerationHit> = snap
        .keyword_mod_hits
        .iter()
        .filter(|h| h.channel == "chatbox")
        .filter(|h| !state.kw_hud_multi_strike_only || h.strike_count >= 2)
        .filter(|h| {
            q.is_empty()
                || h.display_name.to_ascii_lowercase().contains(&q)
                || h.snippet.to_ascii_lowercase().contains(&q)
                || h.matched_keywords
                    .iter()
                    .any(|k| k.to_ascii_lowercase().contains(&q))
        })
        .collect();
    let total_hits = snap
        .keyword_mod_hits
        .iter()
        .filter(|h| h.channel == "chatbox")
        .count();
    let multi_cnt = hits.iter().filter(|h| h.strike_count >= thresh).count();
    let accent = if multi_cnt > 0 {
        SEV_CRITICAL
    } else if !hits.is_empty() {
        SEV_HIGH
    } else {
        ACCENT_CYAN
    };
    let mut open = state.show_chatbox_keywords_hud;

    render_transparent_kw_hud_shell(
        ctx,
        "sentinel_chatbox_kw_hud",
        "Angel Vision — Chatbox Keywords HUD",
        &format!("CHAT KW: {}", total_hits),
        &format!("Chatbox Offenders (Thresh {}x)", thresh),
        egui::pos2(24.0, 64.0),
        snap,
        accent,
        &mut open,
        |ui, passthrough| {
            ui.horizontal_wrapped(|ui| {
                theme::badge_pill(
                    ui,
                    if snap.ocr_active { "OCR: ON" } else { "OCR: Off" },
                    if snap.ocr_active { SEV_TRUSTED } else { TEXT_DIM },
                );
                if multi_cnt > 0 {
                    theme::badge_pill(ui, &format!("{} AT THRESHOLD", multi_cnt), SEV_CRITICAL);
                }
                if !passthrough {
                    ui.checkbox(&mut state.kw_hud_multi_strike_only, "2+ Strikes");
                    if total_hits > 0 && ui.small_button("Clear").clicked() {
                        engine.clear_keyword_mod_hits(Some("chatbox"));
                    }
                }
            });
            if !passthrough {
                ui.add(
                    egui::TextEdit::singleline(&mut state.kw_hud_search)
                        .desired_width(ui.available_width())
                        .hint_text("Filter offender / keyword / world..."),
                );
            }
            ui.separator();
            egui::ScrollArea::vertical()
                .id_salt("chatbox_kw_hud_scroll")
                .auto_shrink([false, false])
                .show(ui, |ui| {
                    if hits.is_empty() {
                        ui.label(
                            RichText::new("No chatbox / OCR keyword offenders matched yet.")
                                .size(10.5)
                                .color(TEXT_DIM),
                        );
                        return;
                    }
                    for h in &hits {
                        let c_col = if h.strike_count >= thresh {
                            SEV_CRITICAL
                        } else if h.strike_count >= 2 {
                            SEV_HIGH
                        } else {
                            SEV_WARNING
                        };
                        theme::highlighted_card_frame(c_col, Color32::from_rgba_unmultiplied(15, 20, 32, 230))
                            .show(ui, |ui| {
                                ui.horizontal_wrapped(|ui| {
                                    let kw_hl = crate::ui::helpers::mod_hl_tuple(
                                        snap,
                                        h.user_id.as_deref(),
                                        h.user_key.as_deref(),
                                        &h.display_name,
                                    );
                                    if !passthrough && h.user_key.is_some() {
                                        if theme::highlighted_username_button(
                                            ui,
                                            &mask_str(&h.display_name, sm),
                                            kw_hl,
                                            TEXT_MAIN,
                                            11.0,
                                        )
                                        .clicked()
                                        {
                                            open_modal_for_kw_hit(snap, h, modal);
                                        }
                                    } else {
                                        let col = kw_hl.map(|(_, c, _)| c).unwrap_or(TEXT_MAIN);
                                        ui.label(
                                            RichText::new(mask_str(&h.display_name, sm))
                                                .strong()
                                                .size(11.0)
                                                .color(col),
                                        );
                                        if let Some((badge, hl_col, _)) = kw_hl {
                                            theme::badge_pill(ui, badge, hl_col);
                                        }
                                    }
                                    if h.warned {
                                        theme::badge_pill(ui, "WARN SENT", Color32::from_rgb(250, 204, 21));
                                    }
                                    theme::badge_pill(
                                        ui,
                                        &format!("{}x/{}x", h.strike_count, thresh),
                                        c_col,
                                    );
                                    theme::badge_pill(ui, &h.attribution_confidence, ACCENT_BLUE);
                                    ui.label(
                                        RichText::new(format!("{} ({})", fmt_ts(h.timestamp), fmt_rel_ago(h.timestamp)))
                                            .size(9.5)
                                            .color(TEXT_DIM),
                                    );
                                });
                                ui.horizontal_wrapped(|ui| {
                                    for kw in &h.matched_keywords {
                                        theme::badge_pill(ui, kw, SEV_CRITICAL);
                                    }
                                    ui.label(
                                        RichText::new(format!(
                                            "@ {} · {}",
                                            mask_str(h.world_name.as_deref().unwrap_or("Unknown World"), sm),
                                            h.source_label
                                        ))
                                        .size(9.8)
                                        .color(ACCENT_CYAN),
                                    );
                                });
                                ui.label(RichText::new(format!("\"{}\"", h.snippet)).size(10.5).color(TEXT_MAIN));
                                if !passthrough {
                                    if h.user_key.is_none() && !h.speaker_candidates.is_empty() {
                                        ui.horizontal_wrapped(|ui| {
                                            ui.label(RichText::new("Suspects:").size(9.5).color(TEXT_MUTED));
                                            for cand in h.speaker_candidates.iter().take(3) {
                                                if ui
                                                    .small_button(format!(
                                                        "Assign {} ({}%)",
                                                        mask_str(&cand.display_name, sm),
                                                        cand.confidence_pct
                                                    ))
                                                    .on_hover_text(&cand.reason)
                                                    .clicked()
                                                {
                                                    engine.assign_keyword_hit_speaker(
                                                        &h.id,
                                                        cand.user_key.clone(),
                                                        cand.user_id.clone(),
                                                        cand.display_name.clone(),
                                                    );
                                                }
                                            }
                                        });
                                    }
                                    render_kw_hit_mod_actions(ui, h, snap, engine, sm);
                                }
                            });
                        ui.add_space(3.0);
                    }
                });
        },
    );
    state.show_chatbox_keywords_hud = open;
}

fn render_audio_keywords_hud(
    ctx: &egui::Context,
    state: &mut OverlayState,
    snap: &Snapshot,
    engine: &SentinelEngine,
    modal: &mut Option<PlayerModalTarget>,
    sm: bool,
) {
    let thresh = snap.settings.chatbox.mod_strike_threshold.clamp(1, 10);
    let q = state.audio_hud_search.trim().to_ascii_lowercase();
    let hits: Vec<&crate::models::KeywordModerationHit> = snap
        .keyword_mod_hits
        .iter()
        .filter(|h| h.channel == "audio")
        .filter(|h| {
            q.is_empty()
                || h.display_name.to_ascii_lowercase().contains(&q)
                || h.snippet.to_ascii_lowercase().contains(&q)
                || h.matched_keywords
                    .iter()
                    .any(|k| k.to_ascii_lowercase().contains(&q))
                || h.speaker_candidates
                    .iter()
                    .any(|c| c.display_name.to_ascii_lowercase().contains(&q))
        })
        .collect();
    let total_hits = snap
        .keyword_mod_hits
        .iter()
        .filter(|h| h.channel == "audio")
        .count();
    let accent = if hits.iter().any(|h| h.strike_count >= thresh) {
        SEV_CRITICAL
    } else if !hits.is_empty() {
        ACCENT_PURPLE
    } else {
        ACCENT_BLUE
    };
    let mut open = state.show_audio_keywords_hud;

    render_transparent_kw_hud_shell(
        ctx,
        "sentinel_audio_kw_hud",
        "Angel Vision — Audio Keywords HUD",
        &format!("AUDIO KW: {}", total_hits),
        "Nearby Voice Keywords & Hints",
        egui::pos2(24.0, 520.0),
        snap,
        accent,
        &mut open,
        |ui, passthrough| {
            ui.horizontal_wrapped(|ui| {
                theme::badge_pill(
                    ui,
                    if snap.speech_speaker_active { "EAR: ON" } else { "EAR: Off" },
                    if snap.speech_speaker_active { ACCENT_PURPLE } else { TEXT_DIM },
                );
                theme::badge_pill(
                    ui,
                    if snap.ocr_active { "OCR Nametag Hint: ON" } else { "OCR Hint: Off" },
                    if snap.ocr_active { ACCENT_CYAN } else { TEXT_DIM },
                );
                if !passthrough && total_hits > 0 && ui.small_button("Clear").clicked() {
                    engine.clear_keyword_mod_hits(Some("audio"));
                }
            });
            if !passthrough {
                ui.add(
                    egui::TextEdit::singleline(&mut state.audio_hud_search)
                        .desired_width(ui.available_width())
                        .hint_text("Filter heard keyword / speech / suspect..."),
                );
            }
            ui.separator();
            egui::ScrollArea::vertical()
                .id_salt("audio_kw_hud_scroll")
                .auto_shrink([false, false])
                .show(ui, |ui| {
                    if hits.is_empty() {
                        ui.label(
                            RichText::new("No nearby audio recognition keyword hits yet.")
                                .size(10.5)
                                .color(TEXT_DIM),
                        );
                        return;
                    }
                    for h in &hits {
                        let conf_col = match h.attribution_confidence.as_str() {
                            "Confirmed" => SEV_TRUSTED,
                            "High" => ACCENT_CYAN,
                            "Likely" => SEV_WARNING,
                            _ => TEXT_MUTED,
                        };
                        let border = if h.strike_count >= thresh && h.user_key.is_some() {
                            SEV_CRITICAL
                        } else if !h.acknowledged {
                            ACCENT_PURPLE
                        } else {
                            TEXT_DIM
                        };
                        theme::highlighted_card_frame(border, Color32::from_rgba_unmultiplied(15, 20, 32, 230))
                            .show(ui, |ui| {
                                ui.horizontal_wrapped(|ui| {
                                    ui.label(
                                        RichText::new(format!(
                                            "🕒 {} ({})",
                                            fmt_ts(h.timestamp),
                                            fmt_rel_ago(h.timestamp)
                                        ))
                                        .size(10.0)
                                        .strong()
                                        .color(ACCENT_CYAN),
                                    );
                                    theme::badge_pill(
                                        ui,
                                        &format!("{} · {}", h.attribution_confidence, h.attribution_method),
                                        conf_col,
                                    );
                                    if h.user_key.is_some() {
                                        theme::badge_pill(
                                            ui,
                                            &format!("{}x/{}x", h.strike_count, thresh),
                                            border,
                                        );
                                    }
                                });
                                ui.horizontal_wrapped(|ui| {
                                    let kw_hl = crate::ui::helpers::mod_hl_tuple(
                                        snap,
                                        h.user_id.as_deref(),
                                        h.user_key.as_deref(),
                                        &h.display_name,
                                    );
                                    if !passthrough && h.user_key.is_some() {
                                        if theme::highlighted_username_button(
                                            ui,
                                            &mask_str(&h.display_name, sm),
                                            kw_hl,
                                            TEXT_MAIN,
                                            11.0,
                                        )
                                        .clicked()
                                        {
                                            open_modal_for_kw_hit(snap, h, modal);
                                        }
                                    } else {
                                        let col = kw_hl.map(|(_, c, _)| c).unwrap_or(TEXT_MAIN);
                                        ui.label(
                                            RichText::new(mask_str(&h.display_name, sm))
                                                .strong()
                                                .size(11.0)
                                                .color(col),
                                        );
                                        if let Some((badge, hl_col, _)) = kw_hl {
                                            theme::badge_pill(ui, badge, hl_col);
                                        }
                                    }
                                    if h.warned {
                                        theme::badge_pill(ui, "WARN SENT", Color32::from_rgb(250, 204, 21));
                                    }
                                    ui.label(
                                        RichText::new(format!(
                                            "@ {}",
                                            mask_str(h.world_name.as_deref().unwrap_or("Unknown World"), sm)
                                        ))
                                        .size(10.0)
                                        .color(TEXT_MUTED),
                                    );
                                });
                                ui.horizontal_wrapped(|ui| {
                                    for kw in &h.matched_keywords {
                                        theme::badge_pill(ui, kw, SEV_CRITICAL);
                                    }
                                });
                                ui.label(RichText::new(format!("Heard: \"{}\"", h.snippet)).size(10.5).color(TEXT_MAIN));
                                if !passthrough {
                                    if h.user_key.is_none() && !h.speaker_candidates.is_empty() {
                                        ui.horizontal_wrapped(|ui| {
                                            ui.label(RichText::new("Likely Nearby:").size(9.5).color(SEV_WARNING));
                                            for cand in h.speaker_candidates.iter().take(4) {
                                                if ui
                                                    .small_button(format!(
                                                        "Assign {} ({}%)",
                                                        mask_str(&cand.display_name, sm),
                                                        cand.confidence_pct
                                                    ))
                                                    .on_hover_text(&cand.reason)
                                                    .clicked()
                                                {
                                                    engine.assign_keyword_hit_speaker(
                                                        &h.id,
                                                        cand.user_key.clone(),
                                                        cand.user_id.clone(),
                                                        cand.display_name.clone(),
                                                    );
                                                }
                                            }
                                        });
                                    }
                                    render_kw_hit_mod_actions(ui, h, snap, engine, sm);
                                }
                            });
                        ui.add_space(3.0);
                    }
                });
        },
    );
    state.show_audio_keywords_hud = open;
}

/// Dedicated Language & Moderation Queue HUD showing users who typed or spoke offensive/flagged keywords
/// (e.g. from Chatbox OCR, OSC, Audio, or AutoMod keyword rules), with 1-click Warn/Mute/Kick/Ban & Ack.
fn render_lang_mod_queue_hud(
    ctx: &egui::Context,
    state: &mut OverlayState,
    snap: &Snapshot,
    engine: &SentinelEngine,
    modal: &mut Option<PlayerModalTarget>,
    sm: bool,
) {
    let q = state.lang_queue_search.trim().to_ascii_lowercase();
    let pending_cnt = snap.keyword_mod_hits.iter().filter(|h| !h.acknowledged).count();
    let warned_cnt = snap.keyword_mod_hits.iter().filter(|h| !h.acknowledged && h.warned).count();

    let hits: Vec<&crate::models::KeywordModerationHit> = snap
        .keyword_mod_hits
        .iter()
        .filter(|h| state.lang_queue_show_acked || !h.acknowledged)
        .filter(|h| {
            q.is_empty()
                || h.display_name.to_ascii_lowercase().contains(&q)
                || h.snippet.to_ascii_lowercase().contains(&q)
                || h.matched_keywords.iter().any(|k| k.to_ascii_lowercase().contains(&q))
                || h.rule_names.iter().any(|r| r.to_ascii_lowercase().contains(&q))
        })
        .collect();

    let accent = if pending_cnt > 0 { SEV_CRITICAL } else { ACCENT_PURPLE };
    let mut open = state.show_lang_mod_queue_hud;

    render_transparent_kw_hud_shell(
        ctx,
        "sentinel_lang_mod_queue_hud",
        "Angel Vision — Language & Mod Queue HUD",
        &format!("MOD QUEUE: {}", pending_cnt),
        "Flagged Language & Action Queue",
        egui::pos2(36.0, 420.0),
        snap,
        accent,
        &mut open,
        |ui, passthrough| {
            ui.horizontal_wrapped(|ui| {
                theme::badge_pill(
                    ui,
                    &format!("Pending: {}", pending_cnt),
                    if pending_cnt > 0 { SEV_CRITICAL } else { SEV_TRUSTED },
                );
                if warned_cnt > 0 {
                    theme::badge_pill(ui, &format!("Warned: {}", warned_cnt), Color32::from_rgb(250, 204, 21));
                }
                if !passthrough {
                    ui.checkbox(&mut state.lang_queue_show_acked, "Show Acked");
                    if ui
                        .small_button(format!("🔊 SFX ({})", snap.settings.rule_hotkey_sfx_combo))
                        .on_hover_text("Trigger configured Voicemod SFX hotkey right now")
                        .clicked()
                    {
                        engine.test_voicemod_hotkey_now(None);
                    }
                    if ui
                        .small_button("📋 F12 Report")
                        .on_hover_text("Open F12 Radial Moderation Report Menu")
                        .clicked()
                    {
                        state.show_f12_report_overlay = true;
                    }
                    if pending_cnt > 0 && ui.small_button("Ack All Pending").clicked() {
                        let ids: Vec<String> = snap
                            .keyword_mod_hits
                            .iter()
                            .filter(|h| !h.acknowledged)
                            .map(|h| h.id.clone())
                            .collect();
                        for id in ids {
                            engine.ack_keyword_mod_hit(&id);
                        }
                    }
                }
            });
            if !passthrough {
                ui.add(
                    egui::TextEdit::singleline(&mut state.lang_queue_search)
                        .desired_width(ui.available_width())
                        .hint_text("Filter offender / flagged keyword / rule..."),
                );
            }
            ui.separator();
            egui::ScrollArea::vertical()
                .id_salt("lang_mod_queue_hud_scroll")
                .auto_shrink([false, false])
                .show(ui, |ui| {
                    if hits.is_empty() {
                        ui.label(
                            RichText::new("No pending flagged language offenders in queue.")
                                .size(10.5)
                                .color(SEV_TRUSTED),
                        );
                        return;
                    }
                    for h in &hits {
                        let c_col = if h.acknowledged {
                            SEV_TRUSTED
                        } else if h.warned {
                            Color32::from_rgb(250, 204, 21)
                        } else {
                            SEV_CRITICAL
                        };
                        theme::highlighted_card_frame(c_col, Color32::from_rgba_unmultiplied(14, 18, 30, 234))
                            .show(ui, |ui| {
                                ui.horizontal_wrapped(|ui| {
                                    let q_hl = crate::ui::helpers::mod_hl_tuple(
                                        snap,
                                        h.user_id.as_deref(),
                                        h.user_key.as_deref(),
                                        &h.display_name,
                                    );
                                    if !passthrough && h.user_key.is_some() {
                                        if theme::highlighted_username_button(
                                            ui,
                                            &mask_str(&h.display_name, sm),
                                            q_hl,
                                            TEXT_MAIN,
                                            11.5,
                                        )
                                        .clicked()
                                        {
                                            open_modal_for_kw_hit(snap, h, modal);
                                        }
                                    } else {
                                        let col = q_hl.map(|(_, c, _)| c).unwrap_or(TEXT_MAIN);
                                        ui.label(
                                            RichText::new(mask_str(&h.display_name, sm))
                                                .strong()
                                                .size(11.5)
                                                .color(col),
                                        );
                                        if let Some((badge, hl_col, _)) = q_hl {
                                            theme::badge_pill(ui, badge, hl_col);
                                        }
                                    }
                                    theme::badge_pill(ui, &h.channel.to_uppercase(), ACCENT_CYAN);
                                    if h.warned {
                                        theme::badge_pill(ui, "WARNED", Color32::from_rgb(250, 204, 21));
                                    }
                                    theme::badge_pill(ui, &format!("{}x", h.strike_count), SEV_HIGH);
                                    ui.label(
                                        RichText::new(fmt_rel_ago(h.timestamp))
                                            .size(9.5)
                                            .color(TEXT_DIM),
                                    );
                                });
                                ui.horizontal_wrapped(|ui| {
                                    for kw in &h.matched_keywords {
                                        theme::badge_pill(ui, kw, SEV_CRITICAL);
                                    }
                                    for rn in &h.rule_names {
                                        theme::badge_pill(ui, &format!("Rule: {}", rn), ACCENT_PURPLE);
                                    }
                                });
                                ui.label(RichText::new(format!("\"{}\"", h.snippet)).size(10.5).color(TEXT_MAIN));
                                if !passthrough {
                                    render_kw_hit_mod_actions(ui, h, snap, engine, sm);
                                }
                            });
                        ui.add_space(3.0);
                    }
                });
        },
    );
    state.show_lang_mod_queue_hud = open;
}

pub fn classify_mod_action_bucket(action_type: &str) -> &'static str {
    let low = action_type.trim().to_ascii_lowercase();
    if low.contains("vote_kick") || low.contains("vote-kick") || low == "vtk" {
        "vtk"
    } else if low.contains("kick") || low.contains("ban") {
        "kick_ban"
    } else if low.contains("warn") || low.contains("keyword") {
        "warn"
    } else {
        "shield"
    }
}

/// Dedicated transparent HUD showing moderation activity in the instance:
/// Vote Kicks, Actual Kicks/Bans, Warnings sent from moderation/OSC rules, and Shields.
fn render_instance_mod_hud(
    ctx: &egui::Context,
    state: &mut OverlayState,
    snap: &Snapshot,
    modal: &mut Option<PlayerModalTarget>,
    sm: bool,
) {
    let raw_list: Vec<crate::models::InstanceActionLog> = if state.instance_mod_hud_only_current {
        snap.recent_instance_actions
            .iter()
            .filter(|a| {
                a.category == "moderation"
                    || classify_mod_action_bucket(&a.action_type) != "shield"
                    || a.action_type.contains("block")
                    || a.action_type.contains("mute")
                    || a.action_type.contains("hide")
            })
            .cloned()
            .collect()
    } else {
        snap.all_moderation_actions.clone()
    };

    let vtk_cnt = raw_list.iter().filter(|a| classify_mod_action_bucket(&a.action_type) == "vtk").count();
    let kick_cnt = raw_list.iter().filter(|a| classify_mod_action_bucket(&a.action_type) == "kick_ban").count();
    let warn_cnt = raw_list.iter().filter(|a| classify_mod_action_bucket(&a.action_type) == "warn").count();

    let filtered: Vec<&crate::models::InstanceActionLog> = raw_list
        .iter()
        .filter(|a| state.instance_mod_hud_filter == "all" || classify_mod_action_bucket(&a.action_type) == state.instance_mod_hud_filter)
        .take(120)
        .collect();

    let accent = if kick_cnt > 0 || vtk_cnt > 0 {
        SEV_CRITICAL
    } else if warn_cnt > 0 {
        SEV_WARNING
    } else {
        ACCENT_PURPLE
    };
    let mut open = state.show_instance_mod_hud;

    render_transparent_kw_hud_shell(
        ctx,
        "sentinel_instance_mod_actions_hud",
        "Angel Vision — Instance Mod Actions HUD",
        &format!("MOD LOG: {}", raw_list.len()),
        &format!(
            "VTK {} · Kicks/Bans {} · Warns {}",
            vtk_cnt, kick_cnt, warn_cnt
        ),
        egui::pos2(430.0, 420.0),
        snap,
        accent,
        &mut open,
        |ui, passthrough| {
            ui.horizontal_wrapped(|ui| {
                theme::badge_pill(ui, &format!("VTK: {}", vtk_cnt), ACCENT_PURPLE);
                theme::badge_pill(ui, &format!("Kick/Ban: {}", kick_cnt), Color32::from_rgb(244, 114, 182));
                theme::badge_pill(ui, &format!("Warn: {}", warn_cnt), Color32::from_rgb(250, 204, 21));
                if !passthrough {
                    ui.checkbox(&mut state.instance_mod_hud_only_current, "This Lobby");
                }
            });
            if !passthrough {
                ui.horizontal_wrapped(|ui| {
                    for (key, lbl, col) in [
                        ("all", "All", ACCENT_CYAN),
                        ("vtk", "Vote Kicks", ACCENT_PURPLE),
                        ("kick_ban", "Kicks/Bans", SEV_CRITICAL),
                        ("warn", "Warnings", Color32::from_rgb(250, 204, 21)),
                        ("shield", "Shields", Color32::from_rgb(45, 212, 191)),
                    ] {
                        if theme::pill_toggle_button(ui, lbl, state.instance_mod_hud_filter == key, col).clicked() {
                            state.instance_mod_hud_filter = key.to_string();
                        }
                    }
                });
            }
            ui.separator();
            egui::ScrollArea::vertical()
                .id_salt("instance_mod_hud_scroll")
                .auto_shrink([false, false])
                .show(ui, |ui| {
                    if filtered.is_empty() {
                        ui.label(
                            RichText::new("No vote-kicks, kicks, bans, or moderation warnings logged yet.")
                                .size(10.5)
                                .color(TEXT_DIM),
                        );
                        return;
                    }
                    for &act in &filtered {
                        let bucket = classify_mod_action_bucket(&act.action_type);
                        let col = match bucket {
                            "vtk" => ACCENT_PURPLE,
                            "kick_ban" => Color32::from_rgb(244, 114, 182),
                            "warn" => Color32::from_rgb(250, 204, 21),
                            _ => Color32::from_rgb(45, 212, 191),
                        };
                        theme::highlighted_card_frame(col, Color32::from_rgba_unmultiplied(14, 18, 30, 230))
                            .show(ui, |ui| {
                                ui.horizontal_wrapped(|ui| {
                                    ui.label(RichText::new(fmt_ts_short(act.timestamp)).size(9.5).color(TEXT_DIM));
                                    theme::badge_pill(ui, &act.action_type.to_uppercase(), col);
                                    if let Some(dn) = act.target_display_name.as_deref().filter(|s| !s.trim().is_empty()) {
                                        let m_hl = crate::ui::helpers::mod_hl_tuple(
                                            snap,
                                            act.target_user_id.as_deref(),
                                            None,
                                            dn,
                                        );
                                        if !passthrough {
                                            if theme::highlighted_username_button(
                                                ui,
                                                &mask_str(dn, sm),
                                                m_hl,
                                                TEXT_MAIN,
                                                10.8,
                                            )
                                            .clicked()
                                            {
                                                if let Some(lp) = snap.players.iter().find(|p| {
                                                    (act.target_user_id.is_some() && p.user_id == act.target_user_id)
                                                        || p.display_name.eq_ignore_ascii_case(dn)
                                                }) {
                                                    *modal = Some(PlayerModalTarget::open_for(lp));
                                                } else {
                                                    let key = act.target_user_id.clone().unwrap_or_else(|| dn.to_ascii_lowercase());
                                                    *modal = Some(PlayerModalTarget::open_basic(key, act.target_user_id.clone(), dn.to_string()));
                                                }
                                            }
                                        } else {
                                            ui.label(RichText::new(mask_str(dn, sm)).strong().color(col));
                                        }
                                    }
                                });
                                ui.label(RichText::new(mask_str(&act.detail, sm)).size(10.0).color(TEXT_MUTED));
                            });
                        ui.add_space(2.0);
                    }
                });
        },
    );
    state.show_instance_mod_hud = open;
}

fn render_perf_telemetry_hud(
    ctx: &egui::Context,
    state: &mut OverlayState,
    snap: &Snapshot,
) {
    const PERF_HUD_TITLE: &str = "Angel Vision — Ping & FPS HUD";
    let vp_id = ViewportId::from_hash_of("angel_vision_perf_hud");
    let opacity = snap.settings.circular_hud_opacity.clamp(0.15, 0.95);
    let passthrough = snap.settings.circular_hud_passthrough;

    let mut base_builder = ViewportBuilder::default()
        .with_title(PERF_HUD_TITLE)
        .with_inner_size([305.0, 206.0])
        .with_decorations(false)
        .with_transparent(true)
        .with_always_on_top()
        .with_taskbar(false)
        .with_resizable(true);
    if passthrough {
        base_builder = base_builder.with_mouse_passthrough(true);
    }
    let (builder, snap_pos) = hud_prepare_viewport(ctx, vp_id, base_builder, egui::pos2(20.0, 26.0));

    ctx.show_viewport_immediate(vp_id, builder, |ui_ctx, _class| {
        hud_begin_frame(ui_ctx, snap_pos);
        if ui_ctx.input(|i| i.viewport().close_requested()) {
            state.show_perf_hud = false;
        }
        hud_sync_passthrough(ui_ctx, vp_id, passthrough);
        crate::win32::sync_hud_window_transparency(PERF_HUD_TITLE, false, opacity, passthrough);

        let accent = if snap.perf.ping_ms.map(|m| m > 120).unwrap_or(false)
            || snap.perf.fps.map(|f| f < 25.0).unwrap_or(false)
        {
            SEV_HIGH
        } else {
            ACCENT_CYAN
        };

        egui::CentralPanel::default()
            .frame(
                egui::Frame::none()
                    .fill(Color32::from_rgb(6, 9, 17))
                    .stroke(egui::Stroke::new(
                        1.5_f32,
                        Color32::from_rgba_unmultiplied(accent.r(), accent.g(), accent.b(), 195),
                    ))
                    .rounding(egui::Rounding::same(12.0))
                    .inner_margin(9.0),
            )
            .show(ui_ctx, |ui| {
                // Header
                ui.horizontal(|ui| {
                    hud_drag_grip(ui, ui_ctx, !passthrough);
                    theme::badge_pill(ui, "ANGEL TELEMETRY", ACCENT_GOLD);
                    if let Some(reg) = &snap.perf.instance_region {
                        theme::badge_pill(ui, &reg.to_uppercase(), ACCENT_PURPLE);
                    }
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if !passthrough {
                            if ui
                                .add(
                                    egui::Button::new(RichText::new("×").size(12.0).color(TEXT_MUTED))
                                        .frame(false),
                                )
                                .on_hover_text("Hide Ping & FPS HUD")
                                .clicked()
                            {
                                state.show_perf_hud = false;
                            }
                        } else {
                            theme::badge_pill(ui, "LOCK", TEXT_DIM);
                        }
                    });
                });

                ui.add_space(4.0);

                // Side-by-side FPS & Instance Ping telemetry cards
                ui.columns(2, |cols| {
                    {
                        let ui = &mut cols[0];
                        let (fps_val, fps_col) = match snap.perf.fps {
                            Some(f) if f >= 60.0 => (format!("{:.0} fps", f), SEV_TRUSTED),
                            Some(f) if f >= 35.0 => (format!("{:.0} fps", f), ACCENT_CYAN),
                            Some(f) => (format!("{:.0} fps", f), SEV_HIGH),
                            None if snap.perf.vrchat_running => ("Idle".to_string(), TEXT_MUTED),
                            None => ("Offline".to_string(), TEXT_DIM),
                        };
                        let sub = match (snap.perf.frame_time_ms, snap.perf.fps_1pct_low) {
                            (Some(ft), Some(l1)) => format!("{:.1} ms | 1% low {:.0}", ft, l1),
                            (Some(ft), None) => format!("{:.1} ms frame", ft),
                            _ => theme::truncate_ellipsis(&snap.perf.fps_status, 24),
                        };
                        theme::kpi_card(ui, "VRCHAT DXGI FPS", &fps_val, &sub, fps_col);
                        ui.add_space(3.0);
                        theme::sparkline_chart(ui, &snap.perf.fps_history, 28.0, fps_col, 15.0);
                    }
                    {
                        let ui = &mut cols[1];
                        let (ping_val, ping_col) = match snap.perf.ping_ms {
                            Some(ms) if ms <= 45 => (format!("{} ms", ms), SEV_TRUSTED),
                            Some(ms) if ms <= 100 => (format!("{} ms", ms), ACCENT_GOLD),
                            Some(ms) => (format!("{} ms", ms), SEV_CRITICAL),
                            None => ("-- ms".to_string(), TEXT_DIM),
                        };
                        let jit = snap
                            .perf
                            .jitter_ms
                            .map(|j| format!("±{}ms", j))
                            .unwrap_or_else(|| "±--".to_string());
                        let sub = if snap.perf.udp_peer_kbps > 0.1 {
                            format!("{} | {:.1} KB/s UDP", jit, snap.perf.udp_peer_kbps)
                        } else if let Some(api_ms) = snap.perf.vrc_api_ping_ms {
                            format!("{} | API {}ms", jit, api_ms)
                        } else {
                            jit
                        };
                        theme::kpi_card(ui, "NETWORK PING", &ping_val, &sub, ping_col);
                        ui.add_space(3.0);
                        theme::sparkline_chart(ui, &snap.perf.ping_history, 28.0, ping_col, 10.0);
                    }
                });

                ui.add_space(4.0);
                ui.horizontal_wrapped(|ui| {
                    let etw_badge = if snap.perf.etw_active { "ETW ON" } else { "ETW OFF" };
                    let pid_txt = snap
                        .perf
                        .vrchat_pid
                        .map(|p| format!("PID {} · {}", p, etw_badge))
                        .unwrap_or_else(|| format!("VRC Offline · {}", etw_badge));
                    ui.label(
                        RichText::new(format!("{} | {}", pid_txt, snap.perf.ping_source))
                            .size(9.4)
                            .color(TEXT_MUTED),
                    );
                });
                if let Some(ref peer) = snap.perf.udp_peer_ip {
                    let relay_txt = snap
                        .perf
                        .region_ping_ms
                        .map(|r| format!(" · Relay {}ms", r))
                        .unwrap_or_default();
                    let note = if snap.perf.udp_icmp_blocked {
                        format!("UDP Peer: {} (relay drops ICMP; showing region/API{})", peer, relay_txt)
                    } else {
                        format!("Live UDP Peer: {}{}", peer, relay_txt)
                    };
                    ui.label(RichText::new(note).size(9.2).color(ACCENT_BLUE));
                } else if let Some(rm) = snap.perf.region_ping_ms {
                    ui.label(
                        RichText::new(format!("Photon Region Relay Ping: {} ms", rm))
                            .size(9.2)
                            .color(ACCENT_BLUE),
                    );
                }
            });
        hud_finish_frame(ctx, ui_ctx, vp_id, !passthrough);
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hud_sane_pos_rejects_minimized_and_allows_secondary_monitor() {
        assert!(!hud_is_sane_pos(egui::pos2(-32000.0, -32000.0)));
        assert!(!hud_is_sane_pos(egui::pos2(f32::NAN, 100.0)));
        assert!(!hud_is_sane_pos(egui::pos2(12000.0, 200.0)));
        assert!(hud_is_sane_pos(egui::pos2(-1920.0, 40.0)));
        assert!(hud_is_sane_pos(egui::pos2(1500.0, 30.0)));
    }

    #[test]
    fn hud_prepare_viewport_avoids_frame0_snap_and_resets_cleanly() {
        let ctx = egui::Context::default();
        let vp_id = ViewportId::from_hash_of("test_hud_vp");
        let def = egui::pos2(1400.0, 80.0);

        // Frame 1 (open): sets builder position but NO OuterPosition snap_pos
        hud_advance_frame_seq(&ctx);
        let (b1, snap1) = hud_prepare_viewport(&ctx, vp_id, ViewportBuilder::default(), def);
        assert!(snap1.is_none());
        assert_eq!(b1.position, Some(def));

        // Frame 2 (still open): leaves position untouched so user dragging works freely
        hud_advance_frame_seq(&ctx);
        let (b2, snap2) = hud_prepare_viewport(&ctx, vp_id, ViewportBuilder::default(), def);
        assert!(snap2.is_none());
        assert!(b2.position.is_none());

        // Trigger layout reset while open -> returns snap_pos = Some(default)
        trigger_hud_layout_reset(&ctx);
        hud_advance_frame_seq(&ctx);
        let (b3, snap3) = hud_prepare_viewport(&ctx, vp_id, ViewportBuilder::default(), def);
        assert_eq!(snap3, Some(def));
        assert_eq!(b3.position, Some(def));

        // Close for a frame, then reopen -> restores builder position without OuterPosition spam
        hud_advance_frame_seq(&ctx);
        hud_advance_frame_seq(&ctx);
        let (b4, snap4) = hud_prepare_viewport(&ctx, vp_id, ViewportBuilder::default(), def);
        assert!(snap4.is_none());
        assert_eq!(b4.position, Some(def));
    }
}
