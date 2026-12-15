use crate::engine::{SentinelEngine, Snapshot};
use crate::models::{EncounterRecord, EntityTagRecord, NoteEntityType, Severity};
use crate::theme::{
    self, ACCENT_BLUE, ACCENT_CYAN, ACCENT_PURPLE, BG_CARD, BG_CARD_ALT, BORDER_CRISP,
    SEV_HIGH, SEV_TRUSTED, TEXT_DIM, TEXT_MAIN, TEXT_MUTED,
};
use crate::ui::helpers::{
    fmt_duration, fmt_rel_ago, fmt_ts, mask_str, render_entity_tag_chips,
    render_past_seen_by_instance, trust_rank_color, PastSeenByInstanceCache, PlayerModalTarget,
};
use egui::{Color32, Pos2, RichText, Stroke, Ui};
use std::collections::HashMap;
use uuid::Uuid;

pub struct NotesConnectionsViewState {
    pub subtab: u8, // 0=Notes Vault, 1=Encounters Directory, 2=Known Groups Index, 3=Associate Graph Explorer
    pub notes_q: String,
    pub notes_filter: Option<NoteEntityType>,
    pub edit_note_id: Option<String>,
    pub edit_etype: NoteEntityType,
    pub edit_eid: String,
    pub edit_ename: String,
    pub edit_cat: String,
    pub edit_sev: Severity,
    pub edit_text: String,
    pub edit_pinned: bool,
    pub edit_join: bool,
    pub enc_q: String,
    pub enc_by_instance: bool,
    pub past_seen_cache: PastSeenByInstanceCache,
    pub enc_cache_q: String,
    pub enc_cache_at: Option<std::time::Instant>,
    pub enc_cache_list: Vec<EncounterRecord>,
    pub enc_cache_tags: HashMap<String, Vec<EntityTagRecord>>,
    pub group_q: String,
    pub selected_group_id: Option<String>,
    pub graph_target_key: String,
    pub graph_target_uid: Option<String>,
    pub graph_target_name: String,
}

impl Default for NotesConnectionsViewState {
    fn default() -> Self {
        Self {
            subtab: 0,
            notes_q: String::new(),
            notes_filter: None,
            edit_note_id: None,
            edit_etype: NoteEntityType::User,
            edit_eid: String::new(),
            edit_ename: String::new(),
            edit_cat: "General".to_string(),
            edit_sev: Severity::Info,
            edit_text: String::new(),
            edit_pinned: true,
            edit_join: true,
            enc_q: String::new(),
            enc_by_instance: true,
            past_seen_cache: PastSeenByInstanceCache::default(),
            enc_cache_q: String::new(),
            enc_cache_at: None,
            enc_cache_list: Vec::new(),
            enc_cache_tags: HashMap::new(),
            group_q: String::new(),
            selected_group_id: None,
            graph_target_key: String::new(),
            graph_target_uid: None,
            graph_target_name: String::new(),
        }
    }
}

pub fn render(
    ui: &mut Ui,
    state: &mut NotesConnectionsViewState,
    snap: &Snapshot,
    engine: &SentinelEngine,
    modal: &mut Option<PlayerModalTarget>,
) {
    let sm = snap.settings.streamer_mode_enabled;

    ui.horizontal_wrapped(|ui| {
        for (idx, lbl) in [
            (0u8, format!("Persistent Notes Vault ({})", snap.stats.0)),
            (1u8, format!("Encounters ({})", snap.stats.1)),
            (2u8, "Cached Groups Index".to_string()),
            (3u8, "Associate Network Graph".to_string()),
            (4u8, format!("Online Tracker & AI Reports ({})", snap.ai_reports.len())),
        ] {
            if theme::pill_toggle_button(ui, &lbl, state.subtab == idx, ACCENT_CYAN).clicked() {
                state.subtab = idx;
            }
        }
    });
    ui.add_space(6.0);

    match state.subtab {
        0 => render_notes_vault(ui, state, snap, engine, modal, sm),
        1 => render_encounters_tab(ui, state, snap, engine, modal, sm),
        2 => render_known_groups_tab(ui, state, engine, modal, sm),
        3 => render_associate_graph_tab(ui, state, engine, modal, sm),
        _ => render_online_tracker_and_ai_tab(ui, state, snap, engine, modal, sm),
    }
}

fn render_notes_vault(
    ui: &mut Ui,
    state: &mut NotesConnectionsViewState,
    snap: &Snapshot,
    engine: &SentinelEngine,
    modal: &mut Option<PlayerModalTarget>,
    sm: bool,
) {
    ui.columns(2, |cols| {
        // Left: Editor form
        {
            let ui = &mut cols[0];
            theme::card_frame().show(ui, |ui| {
                ui.label(
                    RichText::new(if state.edit_note_id.is_some() {
                        "Edit Persistent Note"
                    } else {
                        "Create Persistent Note (User / Group / Avatar / World)"
                    })
                    .strong()
                    .color(ACCENT_CYAN),
                );
                ui.horizontal_wrapped(|ui| {
                    for et in [
                        NoteEntityType::User,
                        NoteEntityType::Group,
                        NoteEntityType::Avatar,
                        NoteEntityType::World,
                    ] {
                        if theme::pill_toggle_button(ui, et.label(), state.edit_etype == et, ACCENT_BLUE).clicked() {
                            state.edit_etype = et;
                        }
                    }
                });
                ui.horizontal(|ui| {
                    ui.add(egui::TextEdit::singleline(&mut state.edit_eid).desired_width(180.0).hint_text("ID (usr_ / grp_ / avtr_ / wrld_)"));
                    ui.add(egui::TextEdit::singleline(&mut state.edit_ename).desired_width(160.0).hint_text("Display / Name"));
                });
                ui.horizontal_wrapped(|ui| {
                    ui.add(egui::TextEdit::singleline(&mut state.edit_cat).desired_width(110.0).hint_text("Tag/Category"));
                    for sv in [Severity::Info, Severity::Warning, Severity::High, Severity::Critical, Severity::Trusted] {
                        if theme::pill_toggle_button(ui, sv.label(), state.edit_sev == sv, theme::sev_color(sv)).clicked() {
                            state.edit_sev = sv;
                        }
                    }
                });
                ui.add(
                    egui::TextEdit::multiline(&mut state.edit_text)
                        .desired_rows(4)
                        .desired_width(f32::INFINITY)
                        .hint_text("Write persistent note — automatically pops up on join banners when 'Show on Join' is enabled!"),
                );
                ui.horizontal(|ui| {
                    ui.checkbox(&mut state.edit_pinned, "Pinned");
                    ui.checkbox(&mut state.edit_join, "Show Join Banner & Alert");
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if ui.button("Clear").clicked() {
                            state.edit_note_id = None;
                            state.edit_eid.clear();
                            state.edit_ename.clear();
                            state.edit_text.clear();
                        }
                        if ui.button("Save Note").clicked() && !state.edit_text.trim().is_empty() {
                            let eid = if state.edit_eid.trim().is_empty() {
                                state.edit_ename.trim().to_ascii_lowercase()
                            } else {
                                state.edit_eid.trim().to_string()
                            };
                            let ename = if state.edit_ename.trim().is_empty() {
                                eid.clone()
                            } else {
                                state.edit_ename.trim().to_string()
                            };
                            engine.save_note(
                                state.edit_note_id.as_deref().or(Some(&Uuid::new_v4().to_string())),
                                state.edit_etype,
                                &eid,
                                &ename,
                                &state.edit_cat,
                                state.edit_sev,
                                state.edit_text.trim(),
                                state.edit_pinned,
                                state.edit_join,
                            );
                            state.edit_note_id = None;
                            state.edit_eid.clear();
                            state.edit_ename.clear();
                            state.edit_text.clear();
                        }
                    });
                });
            });
        }

        // Right: Search & Vault List
        {
            let ui = &mut cols[1];
            ui.horizontal_wrapped(|ui| {
                ui.add(
                    egui::TextEdit::singleline(&mut state.notes_q)
                        .desired_width(180.0)
                        .hint_text("Search notes..."),
                );
                if theme::pill_toggle_button(ui, "All", state.notes_filter.is_none(), ACCENT_CYAN).clicked() {
                    state.notes_filter = None;
                }
                for et in [
                    NoteEntityType::User,
                    NoteEntityType::Group,
                    NoteEntityType::Avatar,
                    NoteEntityType::World,
                ] {
                    if theme::pill_toggle_button(ui, et.label(), state.notes_filter == Some(et), ACCENT_BLUE).clicked() {
                        state.notes_filter = Some(et);
                    }
                }
            });
            ui.add_space(4.0);
            let notes = engine.list_notes(&state.notes_q, state.notes_filter);
            egui::ScrollArea::vertical()
                .id_salt("notes_vault_scroll")
                .auto_shrink([false, false])
                .show(ui, |ui| {
                    ui.set_max_width(ui.available_width());
                    for n in notes {
                        let scol = theme::sev_color(n.severity);
                        theme::highlighted_card_frame(scol, BG_CARD).show(ui, |ui| {
                            ui.set_max_width(ui.available_width());
                            theme::split_header_row(
                                ui,
                                |ui| {
                                    theme::badge_pill(ui, n.entity_type.label(), ACCENT_BLUE);
                                    theme::badge_pill(ui, &n.category_tag, scol);
                                    if n.pinned {
                                        theme::badge_pill(ui, "PIN", ACCENT_CYAN);
                                    }
                                    if n.show_on_join {
                                        theme::badge_pill(ui, "JOIN", theme::SEV_WARNING);
                                    }
                                    if ui
                                        .add(
                                            egui::Button::new(
                                                RichText::new(theme::truncate_ellipsis(&mask_str(&n.entity_name, sm), 24))
                                                    .strong()
                                                    .color(TEXT_MAIN),
                                            )
                                            .frame(false),
                                        )
                                        .clicked()
                                        && n.entity_type == NoteEntityType::User
                                    {
                                        *modal = Some(PlayerModalTarget::open_basic(
                                            n.entity_id.to_ascii_lowercase(),
                                            if n.entity_id.starts_with("usr_") { Some(n.entity_id.clone()) } else { None },
                                            n.entity_name.clone(),
                                        ));
                                    }
                                },
                                |ui| {
                                    if theme::danger_button(ui, "Delete").clicked() {
                                        engine.delete_note(&n.id);
                                    }
                                    if ui.small_button("Edit").clicked() {
                                        state.edit_note_id = Some(n.id.clone());
                                        state.edit_etype = n.entity_type;
                                        state.edit_eid = n.entity_id.clone();
                                        state.edit_ename = n.entity_name.clone();
                                        state.edit_cat = n.category_tag.clone();
                                        state.edit_sev = n.severity;
                                        state.edit_text = n.content.clone();
                                        state.edit_pinned = n.pinned;
                                        state.edit_join = n.show_on_join;
                                    }
                                    ui.label(RichText::new(fmt_ts(n.updated_at)).size(10.0).color(TEXT_DIM));
                                },
                            );
                        ui.label(RichText::new(&n.content).size(11.5).color(TEXT_MAIN));
                    });
                    ui.add_space(3.0);
                }
            });
            let _ = snap;
        }
    });
}

fn render_encounters_tab(
    ui: &mut Ui,
    state: &mut NotesConnectionsViewState,
    snap: &Snapshot,
    engine: &SentinelEngine,
    modal: &mut Option<PlayerModalTarget>,
    sm: bool,
) {
    ui.horizontal_wrapped(|ui| {
        if theme::pill_toggle_button(
            ui,
            "By Instance (Time In / Out)",
            state.enc_by_instance,
            ACCENT_CYAN,
        )
        .clicked()
        {
            state.enc_by_instance = true;
        }
        if theme::pill_toggle_button(ui, "All Players (Flat)", !state.enc_by_instance, ACCENT_PURPLE).clicked() {
            state.enc_by_instance = false;
        }
    });
    ui.add_space(5.0);

    if state.enc_by_instance {
        render_past_seen_by_instance(
            ui,
            &mut state.past_seen_cache,
            snap,
            engine,
            modal,
            sm,
            "enc_tab",
        );
        return;
    }

    ui.horizontal(|ui| {
        ui.add(
            egui::TextEdit::singleline(&mut state.enc_q)
                .desired_width(280.0)
                .hint_text("Search encountered users by display name, ID, world, or note..."),
        );
    });
    ui.add_space(6.0);
    let need_reload = state.enc_cache_q != state.enc_q
        || state
            .enc_cache_at
            .map(|t| t.elapsed().as_secs_f32() >= 2.5)
            .unwrap_or(true);
    if need_reload {
        state.enc_cache_q = state.enc_q.clone();
        state.enc_cache_at = Some(std::time::Instant::now());
        state.enc_cache_list = engine.search_encounters(&state.enc_q);
        state.enc_cache_tags.clear();
        for e in state.enc_cache_list.iter().take(120) {
            let eid = e.user_id.as_deref().unwrap_or(&e.user_key);
            state.enc_cache_tags.insert(
                e.user_key.clone(),
                engine.list_tags_for_entity(Some(NoteEntityType::User), Some(eid), Some(&e.display_name)),
            );
        }
    }
    let list = state.enc_cache_list.clone();
    egui::ScrollArea::vertical().id_salt("encounters_scroll").show(ui, |ui| {
        for e in list {
            let eid = e.user_id.as_deref().unwrap_or(&e.user_key);
            let tags = state
                .enc_cache_tags
                .get(&e.user_key)
                .cloned()
                .unwrap_or_default();
            theme::card_frame().show(ui, |ui| {
                ui.horizontal_wrapped(|ui| {
                    if ui
                        .add(
                            egui::Button::new(
                                RichText::new(mask_str(&e.display_name, sm))
                                    .strong()
                                    .color(TEXT_MAIN),
                            )
                            .frame(false),
                        )
                        .clicked()
                    {
                        *modal = Some(PlayerModalTarget::open_basic(
                            e.user_key.clone(),
                            e.user_id.clone(),
                            e.display_name.clone(),
                        ));
                    }
                    if let Some(tr) = &e.trust_rank {
                        theme::badge_pill(ui, tr, trust_rank_color(Some(tr)));
                    }
                    theme::badge_pill(ui, &format!("{}x seen", e.encounter_count), ACCENT_CYAN);
                    theme::badge_pill(ui, &fmt_duration(e.total_seconds), ACCENT_BLUE);
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if ui.small_button("Graph").clicked() {
                            state.graph_target_key = e.user_key.clone();
                            state.graph_target_uid = e.user_id.clone();
                            state.graph_target_name = e.display_name.clone();
                            state.subtab = 3;
                        }
                        if ui.small_button("Dossier").clicked() {
                            *modal = Some(PlayerModalTarget::open_basic(
                                e.user_key.clone(),
                                e.user_id.clone(),
                                e.display_name.clone(),
                            ));
                        }
                        ui.label(RichText::new(fmt_rel_ago(e.last_seen)).size(10.0).color(TEXT_DIM));
                    });
                });
                render_entity_tag_chips(
                    ui,
                    &tags,
                    &snap.custom_tags,
                    NoteEntityType::User,
                    eid,
                    &e.display_name,
                    engine,
                );
                if !e.notes.trim().is_empty() {
                    ui.label(RichText::new(format!("Memo: {}", e.notes)).size(11.5).color(ACCENT_CYAN));
                }
                if let Some(w) = &e.last_world_name {
                    ui.label(RichText::new(format!("Last world: {}", w)).size(10.0).color(TEXT_DIM));
                }
            });
            ui.add_space(3.0);
        }
    });
}

fn render_known_groups_tab(
    ui: &mut Ui,
    state: &mut NotesConnectionsViewState,
    engine: &SentinelEngine,
    modal: &mut Option<PlayerModalTarget>,
    sm: bool,
) {
    ui.horizontal(|ui| {
        ui.add(
            egui::TextEdit::singleline(&mut state.group_q)
                .desired_width(260.0)
                .hint_text("Search all cached groups across encountered players..."),
        );
    });
    ui.add_space(6.0);
    let groups = engine.list_known_groups(&state.group_q);
    ui.columns(2, |cols| {
        cols[0].label(RichText::new(format!("Cached Groups ({})", groups.len())).strong().color(ACCENT_CYAN));
        egui::ScrollArea::vertical().id_salt("known_grp_list").show(&mut cols[0], |ui| {
            for (g, mem_cnt) in groups {
                let sel = state.selected_group_id.as_deref() == Some(g.id.as_str());
                theme::highlighted_card_frame(
                    if sel { ACCENT_CYAN } else { BORDER_CRISP },
                    if sel { BG_CARD_ALT } else { BG_CARD },
                )
                .show(ui, |ui| {
                    ui.horizontal(|ui| {
                        if ui
                            .add(egui::Button::new(RichText::new(&g.name).strong().color(TEXT_MAIN)).frame(false))
                            .clicked()
                        {
                            state.selected_group_id = Some(g.id.clone());
                        }
                        if let Some(sc) = &g.short_code {
                            theme::badge_pill(ui, sc, ACCENT_BLUE);
                        }
                        theme::badge_pill(ui, &format!("{} seen", mem_cnt), ACCENT_PURPLE);
                    });
                });
                ui.add_space(2.0);
            }
        });

        cols[1].label(RichText::new("Known Members in Selected Group").strong().color(ACCENT_PURPLE));
        if let Some(gid) = &state.selected_group_id {
            let members = engine.list_cached_group_members(gid);
            egui::ScrollArea::vertical().id_salt("known_grp_members").show(&mut cols[1], |ui| {
                for (uid, dn, rank) in members {
                    theme::card_frame().show(ui, |ui| {
                        ui.horizontal(|ui| {
                            if ui
                                .add(
                                    egui::Button::new(
                                        RichText::new(mask_str(&dn, sm)).strong().color(TEXT_MAIN),
                                    )
                                    .frame(false),
                                )
                                .clicked()
                            {
                                *modal = Some(PlayerModalTarget::open_basic(
                                    uid.to_ascii_lowercase(),
                                    Some(uid.clone()),
                                    dn.clone(),
                                ));
                            }
                            if let Some(r) = &rank {
                                theme::badge_pill(ui, r, trust_rank_color(Some(r)));
                            }
                        });
                    });
                    ui.add_space(2.0);
                }
            });
        } else {
            cols[1].label(RichText::new("Select a group on the left to inspect its cached members.").color(TEXT_DIM));
        }
    });
}

fn render_associate_graph_tab(
    ui: &mut Ui,
    state: &mut NotesConnectionsViewState,
    engine: &SentinelEngine,
    modal: &mut Option<PlayerModalTarget>,
    sm: bool,
) {
    if state.graph_target_key.is_empty() {
        let encs = engine.search_encounters("");
        if let Some(first) = encs.first() {
            state.graph_target_key = first.user_key.clone();
            state.graph_target_uid = first.user_id.clone();
            state.graph_target_name = first.display_name.clone();
        }
    }

    ui.horizontal(|ui| {
        ui.label(RichText::new("Co-Instance & Associate Network for:").strong().color(ACCENT_CYAN));
        ui.label(RichText::new(mask_str(&state.graph_target_name, sm)).strong().color(TEXT_MAIN));
        if !state.graph_target_name.is_empty() && ui.small_button("Open Dossier").clicked() {
            *modal = Some(PlayerModalTarget::open_basic(
                state.graph_target_key.clone(),
                state.graph_target_uid.clone(),
                state.graph_target_name.clone(),
            ));
        }
    });

    if state.graph_target_key.is_empty() {
        ui.label(RichText::new("No encounter records available yet.").color(TEXT_DIM));
        return;
    }

    let links = engine.co_instance_links(&state.graph_target_key, state.graph_target_uid.as_deref());

    // Custom interactive radial graph canvas rendered with egui Painter!
    let (resp, painter) = ui.allocate_painter(egui::vec2(ui.available_width(), 290.0), egui::Sense::hover());
    let rect = resp.rect;
    painter.rect_filled(rect, 10.0, Color32::from_rgb(5, 5, 9));
    painter.rect_stroke(rect, 10.0, Stroke::new(1.0_f32, BORDER_CRISP));

    let center = rect.center();
    let max_nodes = links.len().min(14);
    let radius = (rect.height() * 0.37).min(rect.width() * 0.36);

    for (idx, link) in links.iter().take(max_nodes).enumerate() {
        let angle = (idx as f32 / max_nodes.max(1) as f32) * std::f32::consts::TAU - std::f32::consts::FRAC_PI_2;
        let nx = center.x + radius * angle.cos();
        let ny = center.y + radius * angle.sin();
        let npos = Pos2::new(nx, ny);
        let weight = (link.shared_instances as f32).clamp(1.0, 10.0);
        let line_col = if link.shared_instances >= 4 {
            SEV_HIGH
        } else if link.shared_instances >= 2 {
            ACCENT_PURPLE
        } else {
            Color32::from_rgb(55, 65, 85)
        };
        painter.line_segment([center, npos], Stroke::new(1.0 + weight * 0.25, line_col));
        painter.circle_filled(npos, 16.0, BG_CARD_ALT);
        painter.circle_stroke(npos, 16.0, Stroke::new(1.5_f32, line_col));
        painter.text(
            Pos2::new(nx, ny + 22.0),
            egui::Align2::CENTER_TOP,
            format!("{} ({}x)", mask_str(&link.other_display_name, sm), link.shared_instances),
            egui::FontId::proportional(10.5),
            TEXT_MAIN,
        );
    }

    // Center hub node
    painter.circle_filled(center, 24.0, Color32::from_rgb(10, 35, 48));
    painter.circle_stroke(center, 24.0, Stroke::new(2.0_f32, ACCENT_CYAN));
    painter.text(
        center,
        egui::Align2::CENTER_CENTER,
        mask_str(&state.graph_target_name, sm),
        egui::FontId::proportional(11.5),
        TEXT_MAIN,
    );

    ui.add_space(6.0);
    egui::ScrollArea::vertical().id_salt("co_links_list").show(ui, |ui| {
        for l in links {
            theme::card_frame().show(ui, |ui| {
                ui.horizontal(|ui| {
                    if ui
                        .add(
                            egui::Button::new(
                                RichText::new(mask_str(&l.other_display_name, sm))
                                    .strong()
                                    .color(TEXT_MAIN),
                            )
                            .frame(false),
                        )
                        .clicked()
                    {
                        state.graph_target_key = l.other_key.clone();
                        state.graph_target_uid = l.other_user_id.clone();
                        state.graph_target_name = l.other_display_name.clone();
                    }
                    theme::badge_pill(
                        ui,
                        &format!("{} shared instances", l.shared_instances),
                        if l.shared_instances >= 4 { SEV_TRUSTED } else { ACCENT_CYAN },
                    );
                    if let Some(w) = &l.last_world_name {
                        ui.label(RichText::new(format!("Last: {}", w)).size(11.0).color(TEXT_MUTED));
                    }
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        ui.label(RichText::new(fmt_rel_ago(l.last_shared_at)).size(10.0).color(TEXT_DIM));
                    });
                });
            });
            ui.add_space(2.0);
        }
    });
}

fn render_online_tracker_and_ai_tab(
    ui: &mut Ui,
    state: &mut NotesConnectionsViewState,
    snap: &Snapshot,
    engine: &SentinelEngine,
    modal: &mut Option<PlayerModalTarget>,
    sm: bool,
) {
    const DOW: [&str; 7] = ["Mon", "Tue", "Wed", "Thu", "Fri", "Sat", "Sun"];
    ui.columns(2, |cols| {
        // Left: Historical Online Presence Log
        {
            let ui = &mut cols[0];
            ui.horizontal(|ui| {
                ui.label(
                    RichText::new(format!(
                        "Historical Online Presence DB ({})",
                        snap.recent_presence.len()
                    ))
                    .strong()
                    .color(ACCENT_CYAN),
                );
                ui.add(
                    egui::TextEdit::singleline(&mut state.enc_q)
                        .desired_width(180.0)
                        .hint_text("Filter user or world..."),
                );
            });
            ui.add_space(4.0);
            let rows = if state.enc_q.trim().is_empty() {
                snap.recent_presence.clone()
            } else {
                engine.list_online_presence(state.enc_q.trim())
            };
            egui::ScrollArea::vertical()
                .id_salt("online_presence_scroll")
                .show(ui, |ui| {
                    if rows.is_empty() {
                        theme::card_frame().show(ui, |ui| {
                            ui.label(
                                RichText::new("No presence logs yet — builds automatically as friends come online and players join instances.")
                                    .color(TEXT_DIM),
                            );
                        });
                    }
                    for pr in rows.iter().take(150) {
                        let scol = match pr.state.as_str() {
                            "in_instance" => ACCENT_CYAN,
                            "online" => SEV_TRUSTED,
                            "active" => ACCENT_BLUE,
                            _ => TEXT_DIM,
                        };
                        theme::card_frame().show(ui, |ui| {
                            ui.horizontal_wrapped(|ui| {
                                theme::badge_pill(ui, &pr.state.to_uppercase(), scol);
                                if ui
                                    .add(
                                        egui::Button::new(
                                            RichText::new(mask_str(&pr.display_name, sm))
                                                .strong()
                                                .color(TEXT_MAIN),
                                        )
                                        .frame(false),
                                    )
                                    .clicked()
                                {
                                    *modal = Some(PlayerModalTarget::open_basic(
                                        pr.user_id.to_ascii_lowercase(),
                                        if pr.user_id.starts_with("usr_") {
                                            Some(pr.user_id.clone())
                                        } else {
                                            None
                                        },
                                        pr.display_name.clone(),
                                    ));
                                }
                                theme::badge_pill(
                                    ui,
                                    &format!("{} {:02}:00", DOW[(pr.day_of_week as usize).min(6)], pr.hour_of_day),
                                    ACCENT_PURPLE,
                                );
                                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                    ui.label(RichText::new(fmt_ts(pr.timestamp)).size(10.0).color(TEXT_DIM));
                                });
                            });
                            if let Some(ref wn) = pr.world_name {
                                ui.label(
                                    RichText::new(format!("World: {}", mask_str(wn, sm)))
                                        .size(10.5)
                                        .color(TEXT_MUTED),
                                );
                            }
                        });
                        ui.add_space(2.0);
                    }
                });
        }

        // Right: Cached Gemini / AI Avatar & Account Background Check Reports
        {
            let ui = &mut cols[1];
            ui.horizontal(|ui| {
                ui.label(
                    RichText::new(format!("AI Avatar & Background Reports ({})", snap.ai_reports.len()))
                        .strong()
                        .color(ACCENT_PURPLE),
                );
                theme::badge_pill(
                    ui,
                    if snap.ai_api_key_configured {
                        "AI Key Ready"
                    } else {
                        "Add Gemini Key in Settings"
                    },
                    if snap.ai_api_key_configured { SEV_TRUSTED } else { SEV_HIGH },
                );
            });
            ui.add_space(4.0);
            egui::ScrollArea::vertical()
                .id_salt("ai_reports_scroll")
                .show(ui, |ui| {
                    if snap.ai_reports.is_empty() {
                        theme::card_frame().show(ui, |ui| {
                            ui.label(
                                RichText::new("No AI reports cached yet. Click 'AI Check Avi' or 'BG Check' on any player in Live Roster, or enable auto-checks in Settings -> AI Research.")
                                    .color(TEXT_DIM),
                            );
                        });
                    }
                    for rep in &snap.ai_reports {
                        let col = match rep.verdict.as_str() {
                            "CRASHER_RISK" | "REPEAT_OFFENDER_PATTERN" => crate::theme::SEV_CRITICAL,
                            "HEAVY_FX" | "POSSIBLE_ALT" | "SUSPICIOUS" => crate::theme::SEV_WARNING,
                            "SAFE" => SEV_TRUSTED,
                            _ => ACCENT_BLUE,
                        };
                        theme::highlighted_card_frame(col, BG_CARD_ALT).show(ui, |ui| {
                            ui.set_max_width(ui.available_width());
                            theme::split_header_row(
                                ui,
                                |ui| {
                                    theme::badge_pill(
                                        ui,
                                        if rep.report_type == "avatar_check" { "AVATAR" } else { "BG CHECK" },
                                        ACCENT_CYAN,
                                    );
                                    theme::badge_pill(ui, &rep.verdict, col);
                                    ui.label(
                                        RichText::new(theme::truncate_ellipsis(&mask_str(&rep.target_label, sm), 26))
                                            .strong()
                                            .color(TEXT_MAIN),
                                    );
                                },
                                |ui| {
                                    ui.label(RichText::new(fmt_rel_ago(rep.timestamp)).size(9.8).color(TEXT_DIM));
                                },
                            );
                            ui.label(RichText::new(&rep.summary).size(11.0).color(TEXT_MAIN));
                            if !rep.matched_variants.is_empty() {
                                ui.label(
                                    RichText::new(format!("Variants: {}", rep.matched_variants.join(", ")))
                                        .size(10.5)
                                        .color(crate::theme::SEV_WARNING),
                                );
                            }
                            for f in rep.findings.iter().take(4) {
                                ui.label(RichText::new(format!("• {}", f)).size(10.0).color(TEXT_MUTED));
                            }
                            if !rep.sources.is_empty() {
                                ui.label(
                                    RichText::new(format!("Sources: {}", rep.sources.join(" | ")))
                                        .size(9.5)
                                        .color(ACCENT_CYAN),
                                );
                            }
                        });
                        ui.add_space(3.0);
                    }
                });
        }
    });
}
