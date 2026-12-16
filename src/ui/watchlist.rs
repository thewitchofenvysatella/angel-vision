use crate::engine::{SentinelEngine, Snapshot};
use crate::models::{
    AutoShieldFlags, CustomTag, NoteEntityType, Severity, WatchlistEntry, WatchlistSubscription,
};
use crate::theme::{
    self, ACCENT_BLUE, ACCENT_CYAN, ACCENT_GOLD, ACCENT_PURPLE, BG_CARD, BG_CARD_ALT,
    BORDER_CRISP, SEV_CRITICAL, SEV_HIGH, SEV_TRUSTED, SEV_WARNING, TEXT_DIM, TEXT_MAIN,
    TEXT_MUTED,
};
use crate::ui::helpers::{
    fmt_rel_ago, fmt_ts, mask_str, render_associate_and_cluster_pills, render_entity_tag_chips,
    render_expandable_card_intel, trust_rank_color, PlayerModalTarget,
};
use egui::{Color32, RichText, Ui};
use std::collections::HashSet;
use uuid::Uuid;

pub struct WatchlistViewState {
    pub main_tab: u8, // 0=Watchlist, 1=Tag Registry, 2=Profile Edits, 3=Feeds
    pub show_add_form: bool,
    pub alert_cat_filter: String,
    pub alert_sev_filter: String,
    pub alert_search: String,
    pub entity_filter: String,
    pub search_filter: String,
    pub severity_filter: Option<Severity>,
    pub form_type: String,
    pub form_target: String,
    pub form_display: String,
    pub form_severity: Severity,
    pub form_priority: u8,
    pub form_tags: Vec<String>,
    pub form_notes: String,
    pub form_alert_join: bool,
    pub form_alert_online: bool,
    pub form_alert_offline: bool,
    pub form_sound: bool,
    pub form_tts: bool,
    pub form_ban_evader_branch: bool,
    pub form_branch_aliases: String,
    pub vrc_picker_query: String,
    pub new_tag_name: String,
    pub new_tag_color: String,
    pub new_tag_desc: String,
    pub new_tag_prio: u8,
    pub new_tag_alert_on_join: bool,
    pub sub_name: String,
    pub sub_url: String,
    pub import_status: Option<String>,
    pub expanded_cards: HashSet<String>,
    pub alias_edit_buf: std::collections::HashMap<String, String>,
}

impl Default for WatchlistViewState {
    fn default() -> Self {
        Self {
            main_tab: 0,
            show_add_form: false,
            alert_cat_filter: "all".to_string(),
            alert_sev_filter: "all".to_string(),
            alert_search: String::new(),
            entity_filter: "all".to_string(),
            search_filter: String::new(),
            severity_filter: None,
            form_type: "user".to_string(),
            form_target: String::new(),
            form_display: String::new(),
            form_severity: Severity::High,
            form_priority: 2,
            form_tags: Vec::new(),
            form_notes: String::new(),
            form_alert_join: true,
            form_alert_online: true,
            form_alert_offline: false,
            form_sound: true,
            form_tts: true,
            form_ban_evader_branch: true,
            form_branch_aliases: String::new(),
            vrc_picker_query: String::new(),
            new_tag_name: String::new(),
            new_tag_color: "#ef4444".to_string(),
            new_tag_desc: String::new(),
            new_tag_prio: 2,
            new_tag_alert_on_join: true,
            sub_name: String::new(),
            sub_url: String::new(),
            import_status: None,
            expanded_cards: HashSet::new(),
            alias_edit_buf: std::collections::HashMap::new(),
        }
    }
}

pub fn render(
    ui: &mut Ui,
    state: &mut WatchlistViewState,
    snap: &Snapshot,
    engine: &SentinelEngine,
    modal: &mut Option<PlayerModalTarget>,
) {
    let sm = snap.settings.streamer_mode_enabled;

    // Unified Full-Width Top Subtab Bar (Watchlist & Alerts separated)
    let cur_tab = state.main_tab.min(3);
    let mut next_tab: Option<u8> = None;
    theme::split_header_row(
        ui,
        |ui| {
            if theme::pill_toggle_button(
                ui,
                &format!("Watchlist ({})", snap.watchlist.len()),
                cur_tab == 0,
                ACCENT_CYAN,
            )
            .clicked()
            {
                next_tab = Some(0);
            }
            if theme::pill_toggle_button(
                ui,
                &format!("Tags ({})", snap.custom_tags.len()),
                cur_tab == 1,
                ACCENT_PURPLE,
            )
            .clicked()
            {
                next_tab = Some(1);
            }
            if theme::pill_toggle_button(
                ui,
                &format!("Edits ({})", snap.profile_changes.len()),
                cur_tab == 2,
                ACCENT_BLUE,
            )
            .clicked()
            {
                next_tab = Some(2);
            }
            if theme::pill_toggle_button(
                ui,
                &format!("Feeds ({})", snap.watchlist_subscriptions.len()),
                cur_tab == 3,
                ACCENT_CYAN,
            )
            .clicked()
            {
                next_tab = Some(3);
            }
        },
        |ui| {
            if cur_tab == 0 {
                let add_lbl = if state.show_add_form { "Close Form" } else { "+ Add Entry" };
                if theme::pill_toggle_button(ui, add_lbl, state.show_add_form, ACCENT_CYAN).clicked()
                {
                    state.show_add_form = !state.show_add_form;
                }
                if ui.small_button("Export").on_hover_text("Export .vrcwatch JSON").clicked() {
                    let json = engine.export_vrcwatch_json(None);
                    if let Some(path) = rfd::FileDialog::new()
                        .set_file_name("angel-vision-watchlist.vrcwatch")
                        .add_filter("VRCWatch Share", &["vrcwatch", "json"])
                        .save_file()
                    {
                        let _ = std::fs::write(&path, &json);
                        state.import_status = Some(format!("Exported to {}", path.display()));
                    }
                }
                if ui.small_button("Import").on_hover_text("Import .vrcwatch JSON").clicked() {
                    if let Some(path) = rfd::FileDialog::new()
                        .add_filter("VRCWatch / JSON", &["vrcwatch", "json"])
                        .pick_file()
                    {
                        match std::fs::read_to_string(&path) {
                            Ok(raw) => match engine.import_vrcwatch_json(&raw, "merge") {
                                Ok((w, n)) => {
                                    state.import_status = Some(format!(
                                        "Imported {} watchlist + {} notes cleanly!",
                                        w, n
                                    ));
                                }
                                Err(e) => {
                                    state.import_status = Some(format!("Import error: {}", e))
                                }
                            },
                            Err(e) => state.import_status = Some(format!("Read error: {}", e)),
                        }
                    }
                }
                if snap.auth.status == crate::models::AuthStatus::Authenticated
                    && !snap.api_offline_mode
                    && ui.small_button("Poll Online").clicked()
                {
                    engine.poll_watchlist_online_now();
                }
            }
        },
    );
    if let Some(t) = next_tab {
        state.main_tab = t;
    }

    if let Some(st) = &state.import_status {
        ui.label(RichText::new(st).size(10.5).color(ACCENT_CYAN));
    }

    ui.add_space(5.0);

    match cur_tab {
        0 => {
            // Always-accessible Smart Watchlist Add + VRChat/AI Multi-Occurrence Lookup strip
            theme::card_frame().show(ui, |ui| {
                ui.horizontal_wrapped(|ui| {
                    ui.label(
                        RichText::new("Add New Watch / Smart User & Ban-Evader Lookup")
                            .size(11.5)
                            .strong()
                            .color(ACCENT_CYAN),
                    );
                    ui.add(
                        egui::TextEdit::singleline(&mut state.vrc_picker_query)
                            .desired_width(210.0)
                            .hint_text("Search username or paste usr_..."),
                    );
                    if ui.small_button("Search VRChat Users").clicked()
                        && !state.vrc_picker_query.trim().is_empty()
                    {
                        engine.search_users(state.vrc_picker_query.trim().to_string());
                    }
                    if ui
                        .small_button("AI Web & Variant Check")
                        .on_hover_text("Searches VRChat + local encounters + AI analysis for ban evaders, alts & web occurrences")
                        .clicked()
                        && !state.vrc_picker_query.trim().is_empty()
                    {
                        engine.investigate_watchlist_username(state.vrc_picker_query.trim().to_string());
                    }
                    if theme::pill_toggle_button(
                        ui,
                        if state.show_add_form { "Hide Full Form" } else { "+ Add New Watch" },
                        state.show_add_form,
                        ACCENT_GOLD,
                    )
                    .clicked()
                    {
                        if !state.show_add_form && !state.vrc_picker_query.trim().is_empty() {
                            let q = state.vrc_picker_query.trim().to_string();
                            state.form_type = "user".to_string();
                            if state.form_target.trim().is_empty() {
                                state.form_target = q.clone();
                            }
                            if state.form_display.trim().is_empty() {
                                state.form_display = q;
                            }
                        }
                        state.show_add_form = !state.show_add_form;
                    }
                    if !state.vrc_picker_query.trim().is_empty()
                        && ui.small_button("+ Quick Watch User (Branched)").clicked()
                    {
                        let q = state.vrc_picker_query.trim().to_string();
                        let mut entry = WatchlistEntry {
                            id: format!("wl-user-{}", q.to_ascii_lowercase()),
                            entity_type: "user".to_string(),
                            target_value: q.clone(),
                            display_name: q,
                            severity: Severity::High,
                            priority: 2,
                            tags: Vec::new(),
                            notes: "Added via Quick Watch (Ban-Evader Branched)".to_string(),
                            alert_on_join: true,
                            alert_on_online: true,
                            alert_on_offline: false,
                            sound_enabled: true,
                            tts_enabled: true,
                            silent: false,
                            auto_shield: AutoShieldFlags::default(),
                            last_known_state: "unknown".to_string(),
                            last_known_location: None,
                            last_status_change: None,
                            created_at: chrono::Utc::now().timestamp_millis(),
                            updated_at: chrono::Utc::now().timestamp_millis(),
                        };
                        entry.set_ban_evader_branch(true);
                        engine.upsert_watchlist(entry);
                        state.import_status = Some("Added user to Watchlist with Ban-Evader Branching ON.".to_string());
                    }
                });

                if !snap.user_search_results.is_empty() {
                    ui.add_space(4.0);
                    ui.label(
                        RichText::new(format!("VRChat Search Hits ({}) — click to Watch or Inspect:", snap.user_search_results.len()))
                            .size(10.0)
                            .color(TEXT_DIM),
                    );
                    ui.horizontal_wrapped(|ui| {
                        for hit in snap.user_search_results.iter().take(8) {
                            theme::highlighted_card_frame(BORDER_CRISP, BG_CARD).show(ui, |ui| {
                                ui.horizontal(|ui| {
                                    ui.label(
                                        RichText::new(&hit.display_name)
                                            .size(10.8)
                                            .strong()
                                            .color(TEXT_MAIN),
                                    );
                                    theme::badge_pill(ui, &hit.trust_rank, ACCENT_BLUE);
                                    if ui.small_button("+ Watch (Branched)").clicked() {
                                        let mut entry = WatchlistEntry {
                                            id: format!("wl-user-{}", hit.id.to_ascii_lowercase()),
                                            entity_type: "user".to_string(),
                                            target_value: hit.id.clone(),
                                            display_name: hit.display_name.clone(),
                                            severity: Severity::High,
                                            priority: 2,
                                            tags: Vec::new(),
                                            notes: format!("Added from VRChat search ({})", hit.trust_rank),
                                            alert_on_join: true,
                                            alert_on_online: true,
                                            alert_on_offline: false,
                                            sound_enabled: true,
                                            tts_enabled: true,
                                            silent: false,
                                            auto_shield: AutoShieldFlags::default(),
                                            last_known_state: "unknown".to_string(),
                                            last_known_location: None,
                                            last_status_change: None,
                                            created_at: chrono::Utc::now().timestamp_millis(),
                                            updated_at: chrono::Utc::now().timestamp_millis(),
                                        };
                                        entry.set_ban_evader_branch(true);
                                        entry.set_branch_aliases(vec![hit.display_name.clone()]);
                                        engine.upsert_watchlist(entry);
                                    }
                                    if ui.small_button("Form").clicked() {
                                        state.form_type = "user".to_string();
                                        state.form_target = hit.id.clone();
                                        state.form_display = hit.display_name.clone();
                                        state.form_ban_evader_branch = true;
                                        state.show_add_form = true;
                                    }
                                    if ui.small_button("Inspect").clicked() {
                                        *modal = Some(PlayerModalTarget::open_basic(
                                            hit.id.clone(),
                                            Some(hit.id.clone()),
                                            hit.display_name.clone(),
                                        ));
                                    }
                                });
                            });
                        }
                    });
                }

                if let Some(rep) = &snap.watchlist_ai_investigation {
                    ui.add_space(4.0);
                    theme::highlighted_card_frame(ACCENT_PURPLE, BG_CARD).show(ui, |ui| {
                        ui.horizontal_wrapped(|ui| {
                            theme::badge_pill(ui, &rep.verdict, ACCENT_PURPLE);
                            theme::badge_pill(ui, &rep.model, ACCENT_CYAN);
                            ui.label(
                                RichText::new(format!("AI Name & Occurrence Report: {}", rep.target_label))
                                    .size(11.0)
                                    .strong()
                                    .color(TEXT_MAIN),
                            );
                        });
                        ui.label(RichText::new(&rep.summary).size(10.5).color(TEXT_MUTED));
                    });
                }
            });
            ui.add_space(4.0);

            // Collapsible Add Watchlist Entry Form
            if state.show_add_form {
                theme::card_frame().show(ui, |ui| {
                    ui.horizontal_wrapped(|ui| {
                        ui.label(RichText::new("New Watchlist Target").size(12.0).strong().color(ACCENT_CYAN));
                        for (t, lbl) in [
                            ("user", "User"),
                            ("group", "Group"),
                            ("avatar", "Avatar"),
                            ("world", "World"),
                            ("keyword", "Keyword"),
                        ] {
                            if theme::pill_toggle_button(ui, lbl, state.form_type == t, ACCENT_BLUE)
                                .clicked()
                            {
                                state.form_type = t.to_string();
                            }
                        }
                    });

                    // Online VRC Picker for User / Group
                    if snap.auth.status == crate::models::AuthStatus::Authenticated
                        && (state.form_type == "user" || state.form_type == "group")
                    {
                        ui.horizontal_wrapped(|ui| {
                            ui.add(
                                egui::TextEdit::singleline(&mut state.vrc_picker_query)
                                    .desired_width(220.0)
                                    .hint_text(format!("Lookup VRChat {} online...", state.form_type)),
                            );
                            if ui.small_button("Search VRChat").clicked()
                                && !state.vrc_picker_query.trim().is_empty()
                            {
                                if state.form_type == "user" {
                                    engine.search_users(state.vrc_picker_query.trim().to_string());
                                } else {
                                    engine.search_groups(state.vrc_picker_query.trim().to_string());
                                }
                            }
                            if state.form_type == "user" {
                                for hit in snap.user_search_results.iter().take(4) {
                                    if ui.small_button(format!("+ {}", hit.display_name)).clicked() {
                                        state.form_target = hit.id.clone();
                                        state.form_display = hit.display_name.clone();
                                    }
                                }
                            } else if state.form_type == "group" {
                                for hit in snap.group_search_results.iter().take(4) {
                                    if ui.small_button(format!("+ {}", hit.name)).clicked() {
                                        state.form_target = hit.id.clone();
                                        state.form_display = hit.name.clone();
                                    }
                                }
                            }
                        });
                    } else if state.form_type == "avatar" {
                        ui.horizontal_wrapped(|ui| {
                            ui.add(
                                egui::TextEdit::singleline(&mut state.vrc_picker_query)
                                    .desired_width(210.0)
                                    .hint_text("Search AvtrDB by name/author..."),
                            );
                            if ui.small_button("Search Avatars").clicked()
                                && !state.vrc_picker_query.trim().is_empty()
                            {
                                engine.search_avtrdb(state.vrc_picker_query.trim().to_string());
                            }
                            for hit in snap.avtrdb_results.iter().take(4) {
                                if ui
                                    .small_button(format!("+ {}", theme::truncate_ellipsis(&hit.name, 20)))
                                    .on_hover_text(format!("{} by {}", hit.id, hit.author_name))
                                    .clicked()
                                {
                                    state.form_target = hit.id.clone();
                                    state.form_display = hit.name.clone();
                                    if state.form_notes.trim().is_empty() && !hit.author_name.is_empty() {
                                        state.form_notes = format!("Avatar by {}", hit.author_name);
                                    }
                                }
                            }
                        });
                        // Quick-pick from live lobby avatars
                        let lobby_avis: Vec<(String, String, Option<String>)> = snap
                            .players
                            .iter()
                            .filter_map(|p| {
                                let an = p.current_avatar_name.as_deref()?.trim();
                                if an.is_empty() {
                                    return None;
                                }
                                let tgt = p
                                    .current_avatar_id
                                    .as_deref()
                                    .filter(|s| !s.trim().is_empty())
                                    .unwrap_or(an)
                                    .to_string();
                                Some((tgt, an.to_string(), p.current_avatar_author.clone()))
                            })
                            .take(6)
                            .collect();
                        if !lobby_avis.is_empty() {
                            ui.horizontal_wrapped(|ui| {
                                ui.label(RichText::new("In Lobby Now:").size(10.0).color(ACCENT_PURPLE));
                                for (tgt, an, auth) in lobby_avis {
                                    if ui
                                        .small_button(format!("+ {}", theme::truncate_ellipsis(&an, 18)))
                                        .on_hover_text(format!("Target: {}", tgt))
                                        .clicked()
                                    {
                                        state.form_target = tgt;
                                        state.form_display = an;
                                        if state.form_notes.trim().is_empty() {
                                            if let Some(a) = auth {
                                                state.form_notes = format!("Avatar by {}", a);
                                            }
                                        }
                                    }
                                }
                            });
                        }
                    }

                    ui.horizontal_wrapped(|ui| {
                        ui.add(
                            egui::TextEdit::singleline(&mut state.form_target)
                                .desired_width(220.0)
                                .hint_text("usr_... / grp_... / avtr_... / keyword"),
                        );
                        ui.add(
                            egui::TextEdit::singleline(&mut state.form_display)
                                .desired_width(180.0)
                                .hint_text("Display label"),
                        );
                        ui.label(RichText::new("Prio:").size(10.5).color(TEXT_MUTED));
                        for pr in 1..=5u8 {
                            if theme::pill_toggle_button(
                                ui,
                                &format!("P{}", pr),
                                state.form_priority == pr,
                                ACCENT_CYAN,
                            )
                            .clicked()
                            {
                                state.form_priority = pr;
                            }
                        }
                        ui.label(RichText::new("Sev:").size(10.5).color(TEXT_MUTED));
                        for sv in [
                            Severity::Critical,
                            Severity::High,
                            Severity::Warning,
                            Severity::Info,
                            Severity::Trusted,
                        ] {
                            if theme::pill_toggle_button(
                                ui,
                                sv.label(),
                                state.form_severity == sv,
                                theme::sev_color(sv),
                            )
                            .clicked()
                            {
                                state.form_severity = sv;
                            }
                        }
                    });

                    // Selectable custom tags
                    if !snap.custom_tags.is_empty() {
                        ui.horizontal_wrapped(|ui| {
                            ui.label(RichText::new("Tags:").size(10.5).color(TEXT_MUTED));
                            for ct in snap.custom_tags.iter().take(14) {
                                let sel = state.form_tags.iter().any(|t| t == &ct.name);
                                let col = theme::parse_hex_color(&ct.color, ACCENT_CYAN);
                                if theme::clickable_badge(ui, &ct.name, col, sel).clicked() {
                                    if sel {
                                        state.form_tags.retain(|t| t != &ct.name);
                                    } else {
                                        state.form_tags.push(ct.name.clone());
                                    }
                                }
                            }
                        });
                    }

                    ui.add(
                        egui::TextEdit::singleline(&mut state.form_notes)
                            .desired_width(f32::INFINITY)
                            .hint_text("Watchlist note / context (shown immediately on join)..."),
                    );

                    if state.form_type == "user" {
                        ui.horizontal_wrapped(|ui| {
                            ui.checkbox(
                                &mut state.form_ban_evader_branch,
                                "Branch for Ban Evaders (leet/confusable skeleton & aliases)",
                            );
                            ui.add(
                                egui::TextEdit::singleline(&mut state.form_branch_aliases)
                                    .desired_width(220.0)
                                    .hint_text("Branch aliases (comma-separated)..."),
                            );
                        });
                    }

                    ui.horizontal_wrapped(|ui| {
                        ui.checkbox(&mut state.form_alert_join, "Join Alert");
                        ui.checkbox(&mut state.form_alert_online, "Online Alert");
                        ui.checkbox(&mut state.form_alert_offline, "Offline");
                        ui.checkbox(&mut state.form_sound, "Sound");
                        ui.checkbox(&mut state.form_tts, "TTS");
                        if ui.button("Save Watchlist Entry").clicked()
                            && !state.form_target.trim().is_empty()
                        {
                            let tgt = state.form_target.trim().to_string();
                            let disp = if state.form_display.trim().is_empty() {
                                tgt.clone()
                            } else {
                                state.form_display.trim().to_string()
                            };
                            let mut entry = WatchlistEntry {
                                id: format!("wl-{}-{}", state.form_type, tgt.to_ascii_lowercase()),
                                entity_type: state.form_type.clone(),
                                target_value: tgt,
                                display_name: disp,
                                severity: state.form_severity,
                                priority: state.form_priority,
                                tags: state.form_tags.clone(),
                                notes: state.form_notes.trim().to_string(),
                                alert_on_join: state.form_alert_join,
                                alert_on_online: state.form_alert_online,
                                alert_on_offline: state.form_alert_offline,
                                sound_enabled: state.form_sound,
                                tts_enabled: state.form_tts,
                                silent: false,
                                auto_shield: AutoShieldFlags::default(),
                                last_known_state: "unknown".to_string(),
                                last_known_location: None,
                                last_status_change: None,
                                created_at: 0,
                                updated_at: 0,
                            };
                            if state.form_type == "user" {
                                entry.set_ban_evader_branch(state.form_ban_evader_branch);
                                let aliases: Vec<String> = state
                                    .form_branch_aliases
                                    .split(',')
                                    .map(|s| s.trim().to_string())
                                    .filter(|s| !s.is_empty())
                                    .collect();
                                if !aliases.is_empty() {
                                    entry.set_branch_aliases(aliases);
                                }
                            }
                            engine.upsert_watchlist(entry);
                            state.form_target.clear();
                            state.form_display.clear();
                            state.form_notes.clear();
                            state.form_tags.clear();
                            state.form_branch_aliases.clear();
                            state.show_add_form = false;
                        }
                    });
                });
                ui.add_space(5.0);
            }

            // Compact Search, Entity-Type & Severity Filter Bar
            let av_cnt = snap.watchlist.iter().filter(|w| w.entity_type == "avatar").count();
            let usr_cnt = snap.watchlist.iter().filter(|w| w.entity_type == "user").count();
            let grp_cnt = snap.watchlist.iter().filter(|w| w.entity_type == "group").count();
            ui.horizontal_wrapped(|ui| {
                ui.add(
                    egui::TextEdit::singleline(&mut state.search_filter)
                        .desired_width(210.0)
                        .hint_text("Search watchlist by name, ID, note, or tag..."),
                );
                for (ef, lbl) in [
                    ("all", "All Types".to_string()),
                    ("user", format!("Users ({})", usr_cnt)),
                    ("avatar", format!("👁 Avatars ({})", av_cnt)),
                    ("group", format!("Groups ({})", grp_cnt)),
                    ("keyword", "Keywords".to_string()),
                    ("world", "Worlds".to_string()),
                ] {
                    let col = if ef == "avatar" { ACCENT_PURPLE } else { ACCENT_BLUE };
                    if theme::pill_toggle_button(ui, &lbl, state.entity_filter == ef, col).clicked() {
                        state.entity_filter = ef.to_string();
                    }
                }
            });
            ui.horizontal_wrapped(|ui| {
                ui.label(RichText::new("Severity:").size(10.0).color(TEXT_DIM));
                if theme::pill_toggle_button(ui, "All", state.severity_filter.is_none(), ACCENT_CYAN)
                    .clicked()
                {
                    state.severity_filter = None;
                }
                for sv in [
                    Severity::Critical,
                    Severity::High,
                    Severity::Warning,
                    Severity::Trusted,
                ] {
                    if theme::pill_toggle_button(
                        ui,
                        sv.label(),
                        state.severity_filter == Some(sv),
                        theme::sev_color(sv),
                    )
                    .clicked()
                    {
                        state.severity_filter = Some(sv);
                    }
                }
            });
            ui.add_space(4.0);

            let fq = state.search_filter.trim().to_ascii_lowercase();
            egui::ScrollArea::vertical().id_salt("wl_list_scroll").show(ui, |ui| {
                if snap.watchlist.is_empty() {
                    theme::card_frame().show(ui, |ui| {
                        ui.label(
                            RichText::new("No watchlist entries yet. Click '+ Add Entry' above or flag/watch anyone from Live Instance.")
                                .size(11.5)
                                .color(TEXT_DIM),
                        );
                    });
                }
                for w in &snap.watchlist {
                    if state.entity_filter != "all" && w.entity_type != state.entity_filter {
                        continue;
                    }
                    if let Some(sv) = state.severity_filter {
                        if w.severity != sv {
                            continue;
                        }
                    }
                    if !fq.is_empty()
                        && !w.display_name.to_ascii_lowercase().contains(&fq)
                        && !w.target_value.to_ascii_lowercase().contains(&fq)
                        && !w.notes.to_ascii_lowercase().contains(&fq)
                        && !w.tags.iter().any(|t| t.to_ascii_lowercase().contains(&fq))
                        && !w.branch_aliases().iter().any(|a| a.to_ascii_lowercase().contains(&fq))
                    {
                        continue;
                    }
                    let scol = theme::sev_color(w.severity);
                    let intel = if w.entity_type == "user" {
                        Some(engine.get_watchlist_card_intel(w))
                    } else {
                        None
                    };
                    theme::highlighted_card_frame(scol, BG_CARD).show(ui, |ui| {
                        ui.set_max_width(ui.available_width());
                        let mut open_wl_left = false;
                        let mut open_wl_right = false;
                        // Top Row: Safe Split Header (Name + Key Badges | Clean Actions)
                        theme::split_header_row(
                            ui,
                            |ui| {
                                if ui
                                    .add(
                                        egui::Button::new(
                                            RichText::new(theme::truncate_ellipsis(&mask_str(&w.display_name, sm), 28))
                                                .size(12.8)
                                                .strong()
                                                .color(TEXT_MAIN),
                                        )
                                        .frame(false),
                                    )
                                    .clicked()
                                    && w.entity_type == "user"
                                {
                                    open_wl_left = true;
                                }
                                theme::badge_pill(ui, &format!("P{}", w.priority), scol);
                                if w.entity_type != "user" {
                                    theme::badge_pill(ui, &w.entity_type.to_uppercase(), ACCENT_BLUE);
                                }
                                if let Some(ref info) = intel {
                                    if info.is_in_instance {
                                        theme::badge_pill(ui, "IN INSTANCE", SEV_CRITICAL);
                                    } else if info.is_online {
                                        theme::badge_pill(ui, "ONLINE", SEV_TRUSTED);
                                    }
                                    if info.is_friend {
                                        theme::badge_pill(ui, "Friend", SEV_TRUSTED);
                                    }
                                    if let Some(ref tr) = info.trust_rank {
                                        theme::badge_pill(ui, tr, trust_rank_color(Some(tr)));
                                    }
                                    if let Some(age) = info.account_age_days {
                                        theme::badge_pill(
                                            ui,
                                            &format!("{}d", age),
                                            Color32::from_rgb(148, 163, 184),
                                        );
                                    }
                                } else if w.last_known_state == "online" || w.last_known_state == "active" {
                                    theme::badge_pill(ui, &w.last_known_state.to_uppercase(), SEV_TRUSTED);
                                }
                            },
                            |ui| {
                                if theme::danger_button(ui, "Remove").clicked() {
                                    engine.delete_watchlist(&w.id);
                                }
                                let mut toggled = w.clone();
                                if ui.small_button(if w.silent { "Unmute" } else { "Mute" }).clicked() {
                                    toggled.silent = !w.silent;
                                    engine.upsert_watchlist(toggled);
                                }
                                if w.entity_type == "user" {
                                    if ui.small_button("Inspect").clicked() {
                                        open_wl_right = true;
                                    }
                                    if let Some(uid) = intel.as_ref().and_then(|i| i.user_id.as_deref()) {
                                        if snap.auth.status == crate::models::AuthStatus::Authenticated
                                            && !snap.api_offline_mode
                                            && ui
                                                .small_button("Sync")
                                                .on_hover_text("Fetch latest groups & mutuals from VRChat API")
                                                .clicked()
                                        {
                                            engine.enrich_player_now(uid.to_string(), w.display_name.clone());
                                        }
                                    }
                                } else if w.entity_type == "group" && w.target_value.starts_with("grp_") {
                                    ui.menu_button("Tag All", |ui| {
                                        for ct in &snap.custom_tags {
                                            let c = theme::parse_hex_color(&ct.color, ACCENT_CYAN);
                                            if ui.button(RichText::new(&ct.name).color(c)).clicked() {
                                                engine.bulk_tag_group_members(
                                                    &w.target_value,
                                                    &w.display_name,
                                                    &ct.name,
                                                    &ct.color,
                                                );
                                                ui.close_menu();
                                            }
                                        }
                                    });
                                }
                            },
                        );
                        if open_wl_left || open_wl_right {
                            *modal = Some(PlayerModalTarget::open_basic(
                                w.target_value.to_ascii_lowercase(),
                                intel.as_ref().and_then(|i| i.user_id.clone()).or_else(|| {
                                    if w.target_value.starts_with("usr_") {
                                        Some(w.target_value.clone())
                                    } else {
                                        None
                                    }
                                }),
                                w.display_name.clone(),
                            ));
                        }

                        // Meta line (usr_... • Encounters • Avatar • Location)
                        ui.horizontal_wrapped(|ui| {
                            ui.label(
                                RichText::new(mask_str(&w.target_value, sm))
                                    .monospace()
                                    .size(9.8)
                                    .color(TEXT_DIM),
                            );
                            if let Some(ref info) = intel {
                                ui.label(
                                    RichText::new(format!("Encounters: {}", info.encounter_count))
                                        .size(10.2)
                                        .color(TEXT_MUTED),
                                );
                                if let Some(ref av) = info.last_avatar_name {
                                    ui.label(
                                        RichText::new(format!("Avatar: {}", mask_str(av, sm)))
                                            .size(10.2)
                                            .color(TEXT_MAIN),
                                    );
                                }
                            }
                            if let Some(loc) = &w.last_known_location {
                                ui.label(
                                    RichText::new(format!("Location: {}", mask_str(loc, sm)))
                                        .size(10.0)
                                        .color(ACCENT_CYAN),
                                );
                            }
                        });

                        // Ban-Evader Branching controls & visible tags
                        if w.entity_type == "user" {
                            let branched = w.is_ban_evader_branched();
                            let mut aliases = w.branch_aliases();
                            ui.horizontal_wrapped(|ui| {
                                if theme::pill_toggle_button(
                                    ui,
                                    if branched {
                                        "Ban-Evader Branch: ON"
                                    } else {
                                        "Branch Ban Evaders"
                                    },
                                    branched,
                                    ACCENT_CYAN,
                                )
                                .on_hover_text("Automatically flag leet-speak / confusable skeleton name variants & listed branch aliases")
                                .clicked()
                                {
                                    let mut updated = w.clone();
                                    updated.set_ban_evader_branch(!branched);
                                    engine.upsert_watchlist(updated);
                                }
                                if ui
                                    .small_button("AI Check Occurrences")
                                    .on_hover_text("Check VRChat API, local variants & AI web analysis for multi-account occurrences")
                                    .clicked()
                                {
                                    engine.investigate_watchlist_username(w.display_name.clone());
                                }
                                for al in &aliases {
                                    theme::badge_pill(ui, &format!("Alias: {}", al), ACCENT_GOLD);
                                }
                                let buf = state.alias_edit_buf.entry(w.id.clone()).or_default();
                                ui.add(
                                    egui::TextEdit::singleline(buf)
                                        .desired_width(120.0)
                                        .hint_text("+ Add alias..."),
                                );
                                if ui.small_button("Add Alias").clicked() {
                                    let val = buf.trim().to_string();
                                    if !val.is_empty() {
                                        if !aliases.iter().any(|x| x.eq_ignore_ascii_case(&val)) {
                                            aliases.push(val);
                                        }
                                        let mut updated = w.clone();
                                        updated.set_ban_evader_branch(true);
                                        updated.set_branch_aliases(aliases.clone());
                                        engine.upsert_watchlist(updated);
                                        buf.clear();
                                    }
                                }
                            });
                        }

                        // Visible Watchlist tags + attached Entity Tags
                        let vis_tags = w.visible_tags();
                        if !vis_tags.is_empty() {
                            ui.horizontal_wrapped(|ui| {
                                for t in &vis_tags {
                                    let col = snap
                                        .custom_tags
                                        .iter()
                                        .find(|ct| ct.name.eq_ignore_ascii_case(t))
                                        .map(|ct| theme::parse_hex_color(&ct.color, ACCENT_PURPLE))
                                        .unwrap_or(ACCENT_PURPLE);
                                    theme::badge_pill(ui, t, col);
                                }
                            });
                        }
                        if let Some(ref info) = intel {
                            let eid = info.user_id.as_deref().unwrap_or(&w.target_value);
                            render_entity_tag_chips(
                                ui,
                                &info.entity_tags,
                                &snap.custom_tags,
                                NoteEntityType::User,
                                eid,
                                &w.display_name,
                                engine,
                            );
                            render_associate_and_cluster_pills(
                                ui,
                                &info.associate_links,
                                &info.co_clusters,
                                sm,
                            );
                        }

                        if !w.notes.is_empty() {
                            ui.horizontal_wrapped(|ui| {
                                theme::badge_pill(ui, "NOTE", ACCENT_CYAN);
                                ui.label(RichText::new(&w.notes).size(10.8).color(TEXT_MAIN));
                            });
                        } else if let Some(first_note) = intel.as_ref().and_then(|i| i.notes.first()) {
                            ui.horizontal_wrapped(|ui| {
                                theme::badge_pill(ui, &first_note.category_tag, ACCENT_CYAN);
                                ui.label(RichText::new(&first_note.content).size(10.8).color(TEXT_MAIN));
                            });
                        }

                        // Expandable Groups + Friends + Known Relations + Shared Instances
                        if let Some(ref info) = intel {
                            let ukey = info
                                .user_id
                                .as_deref()
                                .unwrap_or(&w.target_value)
                                .to_ascii_lowercase();
                            render_expandable_card_intel(
                                ui,
                                &format!("wl-{}", w.id),
                                &mut state.expanded_cards,
                                &w.display_name,
                                &ukey,
                                info.user_id.as_deref(),
                                info.is_friend,
                                &info.groups,
                                &info.mutual_friends,
                                &info.mutual_groups,
                                &info.associate_links,
                                &info.co_links,
                                &info.co_clusters,
                                Some(&info.shared_instances),
                                &snap.custom_tags,
                                sm,
                                engine,
                            );
                        }
                    });
                    ui.add_space(4.0);
                }
            });
        }
        1 => {
            theme::card_frame().show(ui, |ui| {
                ui.label(
                    RichText::new("Create Custom Tag (Shared across Notes, Watchlist, Players & Groups)")
                        .size(12.0)
                        .strong()
                        .color(ACCENT_PURPLE),
                );
                ui.horizontal_wrapped(|ui| {
                    ui.add(
                        egui::TextEdit::singleline(&mut state.new_tag_name)
                            .desired_width(150.0)
                            .hint_text("Tag name"),
                    );
                    ui.add(
                        egui::TextEdit::singleline(&mut state.new_tag_color)
                            .desired_width(76.0)
                            .hint_text("#22d3ee"),
                    );
                    for pcol in ["#ef4444", "#f97316", "#eab308", "#22d3ee", "#a78bfa", "#10b981", "#ec4899"] {
                        let c = theme::parse_hex_color(pcol, ACCENT_CYAN);
                        if theme::clickable_badge(ui, "■", c, state.new_tag_color == pcol).clicked() {
                            state.new_tag_color = pcol.to_string();
                        }
                    }
                    ui.add(
                        egui::TextEdit::singleline(&mut state.new_tag_desc)
                            .desired_width(210.0)
                            .hint_text("Description"),
                    );
                    ui.checkbox(&mut state.new_tag_alert_on_join, "Alert on Join");
                    if ui.button("Save Tag").clicked() && !state.new_tag_name.trim().is_empty() {
                        let name = state.new_tag_name.trim().to_string();
                        engine.upsert_custom_tag(CustomTag {
                            id: format!("tag-{}", name.to_ascii_lowercase().replace(' ', "-")),
                            name,
                            color: state.new_tag_color.clone(),
                            description: state.new_tag_desc.trim().to_string(),
                            default_priority: state.new_tag_prio,
                            alert_on_join: state.new_tag_alert_on_join,
                            created_at: 0,
                        });
                        state.new_tag_name.clear();
                        state.new_tag_desc.clear();
                    }
                });
            });
            ui.add_space(5.0);
            egui::ScrollArea::vertical()
                .id_salt("tag_reg_scroll")
                .auto_shrink([false, false])
                .show(ui, |ui| {
                    ui.set_max_width(ui.available_width());
                    for ct in &snap.custom_tags {
                        let c = theme::parse_hex_color(&ct.color, ACCENT_CYAN);
                        theme::highlighted_card_frame(c, BG_CARD_ALT).show(ui, |ui| {
                            ui.set_max_width(ui.available_width());
                            theme::split_header_row(
                                ui,
                                |ui| {
                                    theme::badge_pill(ui, &ct.name, c);
                                    theme::badge_pill(ui, &format!("P{}", ct.default_priority), TEXT_MUTED);
                                    ui.label(
                                        RichText::new(theme::truncate_ellipsis(&ct.description, 48))
                                            .size(10.8)
                                            .color(TEXT_MUTED),
                                    );
                                },
                                |ui| {
                                    if theme::danger_button(ui, "Delete").clicked() {
                                        engine.delete_custom_tag(&ct.id);
                                    }
                                    let aj_lbl = if ct.alert_on_join {
                                        "Join Alert: ON"
                                    } else {
                                        "Join Alert: OFF"
                                    };
                                    if theme::pill_toggle_button(ui, aj_lbl, ct.alert_on_join, SEV_WARNING)
                                        .clicked()
                                    {
                                        let mut next = ct.clone();
                                        next.alert_on_join = !next.alert_on_join;
                                        engine.upsert_custom_tag(next);
                                    }
                                },
                            );
                        });
                        ui.add_space(2.5);
                    }
                });
        }
        2 => {
            egui::ScrollArea::vertical().id_salt("prof_changes_scroll").show(ui, |ui| {
                if snap.profile_changes.is_empty() {
                    theme::card_frame().show(ui, |ui| {
                        ui.label(
                            RichText::new("No bio, status, or group membership diffs recorded yet.")
                                .size(11.5)
                                .color(TEXT_DIM),
                        );
                    });
                }
                for pc in &snap.profile_changes {
                    theme::card_frame().show(ui, |ui| {
                        ui.horizontal(|ui| {
                            ui.label(RichText::new(mask_str(&pc.display_name, sm)).strong().color(TEXT_MAIN));
                            theme::badge_pill(ui, &pc.field, ACCENT_BLUE);
                            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                ui.label(RichText::new(fmt_ts(pc.timestamp)).size(10.0).color(TEXT_DIM));
                            });
                        });
                        ui.label(RichText::new(format!("Old: {}", pc.old_value)).size(10.8).color(TEXT_DIM));
                        ui.label(RichText::new(format!("New: {}", pc.new_value)).size(10.8).color(TEXT_MAIN));
                    });
                    ui.add_space(3.0);
                }
            });
        }
        _ => {
            theme::card_frame().show(ui, |ui| {
                ui.label(
                    RichText::new("Add Remote Blocklist / .vrcwatch Feed")
                        .size(12.0)
                        .strong()
                        .color(ACCENT_CYAN),
                );
                ui.horizontal_wrapped(|ui| {
                    ui.add(
                        egui::TextEdit::singleline(&mut state.sub_name)
                            .desired_width(150.0)
                            .hint_text("Feed name"),
                    );
                    ui.add(
                        egui::TextEdit::singleline(&mut state.sub_url)
                            .desired_width(280.0)
                            .hint_text("https://.../list.vrcwatch"),
                    );
                    if ui.button("Subscribe").clicked() && !state.sub_url.trim().is_empty() {
                        let sub = WatchlistSubscription {
                            id: Uuid::new_v4().to_string(),
                            name: if state.sub_name.trim().is_empty() {
                                "Shared Feed".to_string()
                            } else {
                                state.sub_name.trim().to_string()
                            },
                            source_url: state.sub_url.trim().to_string(),
                            mode: "merge".to_string(),
                            enabled: true,
                            last_synced_at: None,
                            last_count: None,
                            last_error: None,
                        };
                        let id = sub.id.clone();
                        engine.upsert_subscription(sub);
                        engine.sync_subscription_now(&id);
                        state.sub_name.clear();
                        state.sub_url.clear();
                    }
                });
            });
            ui.add_space(5.0);
            egui::ScrollArea::vertical().id_salt("subs_scroll").show(ui, |ui| {
                for sub in &snap.watchlist_subscriptions {
                    theme::card_frame().show(ui, |ui| {
                        ui.horizontal(|ui| {
                            ui.label(RichText::new(&sub.name).strong().color(TEXT_MAIN));
                            if let Some(cnt) = sub.last_count {
                                theme::badge_pill(ui, &format!("{} entries", cnt), ACCENT_CYAN);
                            }
                            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                if theme::danger_button(ui, "Delete").clicked() {
                                    engine.delete_subscription(&sub.id);
                                }
                                if ui.small_button("Sync Now").clicked() {
                                    engine.sync_subscription_now(&sub.id);
                                }
                            });
                        });
                        ui.label(RichText::new(&sub.source_url).size(10.5).color(TEXT_DIM));
                        if let Some(err) = &sub.last_error {
                            ui.label(RichText::new(err).size(10.5).color(SEV_HIGH));
                        }
                    });
                    ui.add_space(3.0);
                }
            });
        }
    }
}

pub fn render_alerts_page(
    ui: &mut Ui,
    state: &mut WatchlistViewState,
    snap: &Snapshot,
    engine: &SentinelEngine,
    modal: &mut Option<PlayerModalTarget>,
) {
    let unread = snap.alerts.iter().filter(|a| !a.acknowledged).count();

    theme::split_header_row(
        ui,
        |ui| {
            ui.label(
                RichText::new(format!(
                    "Alerts & Incident Feed ({} total | {} unread)",
                    snap.alerts.len(),
                    unread
                ))
                .size(13.0)
                .strong()
                .color(TEXT_MAIN),
            );
        },
        |ui| {
            if ui.small_button("Acknowledge All").clicked() {
                engine.acknowledge_all_alerts();
            }
            if ui.small_button("Test Alert").clicked() {
                engine.test_alert_popup();
            }
            if theme::danger_button(ui, "Clear Alerts DB").clicked() {
                engine.clear_alerts_only();
            }
        },
    );

    ui.add_space(4.0);

    // Search + Severity + Grouped Real Category Filter Bar
    theme::card_frame().show(ui, |ui| {
        ui.horizontal_wrapped(|ui| {
            ui.label(RichText::new("Search:").size(10.5).color(TEXT_MUTED));
            ui.add(
                egui::TextEdit::singleline(&mut state.alert_search)
                    .desired_width(300.0)
                    .hint_text("Search username, UID, message, title, world, note, or tag..."),
            );
            if !state.alert_search.is_empty() && ui.small_button("Clear").clicked() {
                state.alert_search.clear();
            }
            ui.separator();
            ui.label(RichText::new("Severity:").size(10.5).color(TEXT_DIM));
            for (sk, lbl, col) in [
                ("all", "All", ACCENT_CYAN),
                ("critical", "Critical", SEV_CRITICAL),
                ("high", "High", SEV_HIGH),
                ("warning", "Warning", SEV_WARNING),
                ("info", "Info", ACCENT_BLUE),
            ] {
                if theme::pill_toggle_button(ui, lbl, state.alert_sev_filter == sk, col).clicked() {
                    state.alert_sev_filter = sk.to_string();
                }
            }
        });
        ui.add_space(4.0);
        ui.horizontal_wrapped(|ui| {
            ui.label(RichText::new("Category:").size(10.5).color(TEXT_DIM));
            for (k, lbl) in [
                ("all", "All Categories"),
                ("watchlist", "Watchlist & Groups"),
                ("people_notes", "Notes, Associates & Alts"),
                ("keywords_mod", "Keywords, Speech & Mod"),
                ("bot_crash", "Bot Raids & Assets"),
                ("system", "System & Instance"),
            ] {
                if theme::pill_toggle_button(ui, lbl, state.alert_cat_filter == k, ACCENT_CYAN)
                    .clicked()
                {
                    state.alert_cat_filter = k.to_string();
                }
            }
        });
    });

    ui.add_space(5.0);

    let fq = state.alert_search.trim().to_ascii_lowercase();
    egui::ScrollArea::vertical()
        .id_salt("alerts_page_scroll")
        .auto_shrink([false, false])
        .show(ui, |ui| {
            ui.set_max_width(ui.available_width());
            let mut shown = 0usize;
            for a in &snap.alerts {
                let cat_ok = match state.alert_cat_filter.as_str() {
                    "all" => true,
                    "watchlist" => matches!(
                        a.category.as_str(),
                        "watchlist" | "watchlist_online" | "flagged_group"
                    ),
                    "people_notes" => matches!(
                        a.category.as_str(),
                        "player" | "associate_link" | "multi_account" | "profile_change" | "new_account"
                    ),
                    "keywords_mod" => matches!(
                        a.category.as_str(),
                        "keyword_alert"
                            | "keyword_filter"
                            | "keyword_assigned"
                            | "automod"
                            | "automod_chat_keyword"
                            | "automod_rule"
                            | "moderation"
                            | "mod_warn"
                            | "incident_report"
                    ),
                    "bot_crash" => matches!(
                        a.category.as_str(),
                        "bot_raid" | "ai_avatar_risk" | "crash_forensic"
                    ),
                    "system" => matches!(
                        a.category.as_str(),
                        "system" | "instance" | "instance_guard"
                    ),
                    other => a.category.eq_ignore_ascii_case(other),
                };
                if !cat_ok {
                    continue;
                }

                let sev_ok = match state.alert_sev_filter.as_str() {
                    "all" => true,
                    "critical" => matches!(a.severity, Severity::Critical),
                    "high" => matches!(a.severity, Severity::High),
                    "warning" => matches!(a.severity, Severity::Warning),
                    "info" => matches!(a.severity, Severity::Info | Severity::Trusted),
                    _ => true,
                };
                if !sev_ok {
                    continue;
                }

                if !fq.is_empty() {
                    let hit = a.title.to_ascii_lowercase().contains(&fq)
                        || a.message.to_ascii_lowercase().contains(&fq)
                        || a.category.to_ascii_lowercase().contains(&fq)
                        || a.display_name
                            .as_deref()
                            .unwrap_or("")
                            .to_ascii_lowercase()
                            .contains(&fq)
                        || a.user_id
                            .as_deref()
                            .unwrap_or("")
                            .to_ascii_lowercase()
                            .contains(&fq)
                        || a.world_name
                            .as_deref()
                            .unwrap_or("")
                            .to_ascii_lowercase()
                            .contains(&fq)
                        || a.location
                            .as_deref()
                            .unwrap_or("")
                            .to_ascii_lowercase()
                            .contains(&fq)
                        || a.note_preview
                            .as_deref()
                            .unwrap_or("")
                            .to_ascii_lowercase()
                            .contains(&fq)
                        || a.tags.iter().any(|t| t.to_ascii_lowercase().contains(&fq))
                        || a.evidence.iter().any(|e| e.to_ascii_lowercase().contains(&fq));
                    if !hit {
                        continue;
                    }
                }

                shown += 1;
                let col = theme::sev_color(a.severity);
                let bg = if a.acknowledged {
                    BG_CARD
                } else {
                    theme::sev_bg(a.severity)
                };
                theme::highlighted_card_frame(col, bg).show(ui, |ui| {
                    ui.set_max_width(ui.available_width());
                    theme::split_header_row(
                        ui,
                        |ui| {
                            theme::badge_pill(ui, a.severity.label(), col);
                            theme::badge_pill(ui, &a.category, ACCENT_BLUE);
                            ui.label(
                                RichText::new(theme::truncate_ellipsis(&a.title, 48))
                                    .size(11.8)
                                    .strong()
                                    .color(TEXT_MAIN),
                            );
                        },
                        |ui| {
                            if !a.acknowledged && ui.small_button("Ack").clicked() {
                                engine.acknowledge_alert(&a.id);
                            }
                            if let Some(dn) = &a.display_name {
                                if ui.small_button("Inspect").clicked() {
                                    *modal = Some(PlayerModalTarget::open_basic(
                                        a.user_id
                                            .clone()
                                            .unwrap_or_else(|| dn.to_ascii_lowercase()),
                                        a.user_id.clone(),
                                        dn.clone(),
                                    ));
                                }
                                if ui.small_button("Trust").clicked() {
                                    engine.trust_ignore_user(a.user_id.as_deref(), dn);
                                }
                            }
                            ui.label(RichText::new(fmt_rel_ago(a.timestamp)).size(10.0).color(TEXT_DIM));
                        },
                    );
                    ui.label(RichText::new(&a.message).size(11.0).color(TEXT_MUTED));
                    if let Some(wn) = &a.world_name {
                        ui.label(RichText::new(format!("World: {}", wn)).size(10.0).color(TEXT_DIM));
                    }
                    if !a.tags.is_empty() {
                        ui.horizontal_wrapped(|ui| {
                            for tg in &a.tags {
                                theme::badge_pill(ui, tg, SEV_WARNING);
                            }
                        });
                    }
                    if !a.evidence.is_empty() {
                        ui.label(
                            RichText::new(format!("Evidence: {}", a.evidence.join(" | ")))
                                .size(10.0)
                                .color(TEXT_DIM),
                        );
                    }
                    if let Some(np) = &a.note_preview {
                        ui.label(RichText::new(format!("Note: {}", np)).size(10.5).color(ACCENT_CYAN));
                    }
                });
                ui.add_space(3.0);
            }
            if shown == 0 {
                theme::card_frame().show(ui, |ui| {
                    ui.label(
                        RichText::new("No alerts matching this search or category filter.")
                            .size(11.5)
                            .color(TEXT_DIM),
                    );
                });
            }
        });
}
