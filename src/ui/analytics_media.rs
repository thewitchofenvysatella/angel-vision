use crate::engine::{SentinelEngine, Snapshot};
use crate::models::{
    InstanceActionLog, InstanceHistoryRecord, InstanceParticipantRecord, LocalFavoriteItem,
    NoteEntityType, Severity,
};
use crate::theme::{
    self, ACCENT_BLUE, ACCENT_CYAN, ACCENT_PURPLE, BG_CARD, BG_CARD_ALT, BORDER_CRISP,
    SEV_CRITICAL, SEV_HIGH, SEV_TRUSTED, SEV_WARNING, TEXT_DIM, TEXT_MAIN, TEXT_MUTED,
};
use crate::ui::helpers::{
    fmt_duration, fmt_ts, format_participant_time_out, mask_str, quick_watchlist_upsert,
    PlayerModalTarget, TextureCache,
};
use egui::{Color32, Pos2, Rect, RichText, Stroke, Ui};
use uuid::Uuid;

pub struct AnalyticsMediaState {
    pub hist_subtab: u8, // 0=Instance History, 1=Seen Avatars, 2=Charts, 3=Crash Forensics, 4=Resources, 5=VRCX Game Log
    pub selected_instance_id: Option<String>,
    pub avatar_q: String,
    pub avtrdb_q: String,
    pub action_cat_filter: String,
    pub gamelog_search: String,
    pub gamelog_type_filter: String,
    pub shot_q: String,
    pub selected_shot_idx: Option<usize>,
    pub inst_cache_at: Option<std::time::Instant>,
    pub inst_cache_sel: Option<String>,
    pub inst_hist_cache: Vec<InstanceHistoryRecord>,
    pub inst_part_cache: Vec<InstanceParticipantRecord>,
    pub inst_act_cache: Vec<InstanceActionLog>,
}

impl Default for AnalyticsMediaState {
    fn default() -> Self {
        Self {
            hist_subtab: 0,
            selected_instance_id: None,
            avatar_q: String::new(),
            avtrdb_q: String::new(),
            action_cat_filter: String::new(),
            gamelog_search: String::new(),
            gamelog_type_filter: "all".to_string(),
            shot_q: String::new(),
            selected_shot_idx: None,
            inst_cache_at: None,
            inst_cache_sel: None,
            inst_hist_cache: Vec::new(),
            inst_part_cache: Vec::new(),
            inst_act_cache: Vec::new(),
        }
    }
}

pub fn render_history_charts(
    ui: &mut Ui,
    ctx: &egui::Context,
    state: &mut AnalyticsMediaState,
    snap: &Snapshot,
    engine: &SentinelEngine,
    textures: &mut TextureCache,
    modal: &mut Option<PlayerModalTarget>,
) {
    let sm = snap.settings.streamer_mode_enabled;

    ui.horizontal_wrapped(|ui| {
        for (idx, lbl) in [
            (0u8, format!("Instances ({})", snap.stats.2)),
            (5u8, "Game Log".to_string()),
            (1u8, format!("Avatars ({})", snap.stats.4)),
            (2u8, "Charts & Worlds".to_string()),
            (6u8, format!("Screenshots ({})", snap.screenshots.len())),
            (3u8, format!("Crashes ({})", snap.crash_snapshots.len())),
            (4u8, format!("Media Loads ({})", snap.resource_loads.len())),
        ] {
            if theme::pill_toggle_button(ui, &lbl, state.hist_subtab == idx, ACCENT_CYAN).clicked() {
                state.hist_subtab = idx;
            }
        }
    });
    ui.add_space(5.0);

    match state.hist_subtab {
        0 => render_instances_and_actions(ui, state, snap, engine, modal, sm),
        1 => render_avatars_tab(ui, state, snap, engine),
        2 => render_charts_tab(ui, snap),
        3 => render_crash_forensics_tab(ui, snap, sm),
        4 => render_resources_and_nowplaying_tab(ui, snap),
        6 => render_screenshots_view(ui, ctx, state, snap, engine, textures, modal),
        _ => render_vrcx_gamelog_tab(ui, state, engine, modal, sm),
    }
}

fn render_instances_and_actions(
    ui: &mut Ui,
    state: &mut AnalyticsMediaState,
    snap: &Snapshot,
    engine: &SentinelEngine,
    modal: &mut Option<PlayerModalTarget>,
    sm: bool,
) {
    let need_hist_reload = state
        .inst_cache_at
        .map(|t| t.elapsed().as_secs_f32() >= 2.5)
        .unwrap_or(true);
    if need_hist_reload {
        state.inst_hist_cache = engine.list_instance_history();
        state.inst_cache_at = Some(std::time::Instant::now());
    }
    if state.selected_instance_id.is_none() {
        state.selected_instance_id = state.inst_hist_cache.first().map(|i| i.id.clone());
    }
    if state.inst_cache_sel != state.selected_instance_id || need_hist_reload {
        state.inst_cache_sel = state.selected_instance_id.clone();
        state.inst_part_cache = state
            .selected_instance_id
            .as_deref()
            .map(|id| engine.list_instance_participants(id))
            .unwrap_or_default();
        state.inst_act_cache = engine.list_action_logs(state.selected_instance_id.as_deref());
    }
    let instances = state.inst_hist_cache.clone();
    let sel_inst_left_at = state
        .selected_instance_id
        .as_deref()
        .and_then(|sid| instances.iter().find(|i| i.id == sid))
        .and_then(|i| i.left_at);

    ui.columns(2, |cols| {
        cols[0].label(RichText::new("Visited Instances Timeline").strong().color(ACCENT_CYAN));
        egui::ScrollArea::vertical().id_salt("inst_hist_scroll").show(&mut cols[0], |ui| {
            for inst in &instances {
                let sel = state.selected_instance_id.as_deref() == Some(inst.id.as_str());
                theme::highlighted_card_frame(
                    if sel { ACCENT_CYAN } else { BORDER_CRISP },
                    if sel { BG_CARD_ALT } else { BG_CARD },
                )
                .show(ui, |ui| {
                    ui.horizontal(|ui| {
                        if ui
                            .add(
                                egui::Button::new(
                                    RichText::new(mask_str(&inst.world_name, sm))
                                        .strong()
                                        .color(TEXT_MAIN),
                                )
                                .frame(false),
                            )
                            .clicked()
                        {
                            state.selected_instance_id = Some(inst.id.clone());
                        }
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            theme::badge_pill(ui, &format!("{} peak", inst.peak_players), ACCENT_BLUE);
                        });
                    });
                    let out_s = inst.left_at.map(fmt_ts).unwrap_or_else(|| "Active".to_string());
                    ui.label(
                        RichText::new(format!(
                            "In: {} -> Out: {} ({})",
                            fmt_ts(inst.joined_at),
                            out_s,
                            fmt_duration(inst.duration_seconds)
                        ))
                            .size(10.5)
                            .color(TEXT_DIM),
                    );
                });
                ui.add_space(2.0);
            }
        });

        let ui = &mut cols[1];
        let participants = state.inst_part_cache.clone();
        let actions = state.inst_act_cache.clone();

        theme::split_header_row(
            ui,
            |ui| {
                ui.label(
                    RichText::new(format!("Participants ({})", participants.len()))
                        .strong()
                        .color(ACCENT_PURPLE),
                );
            },
            |ui| {
                if let Some(sel_id) = state.selected_instance_id.as_deref() {
                    if ui
                        .small_button("Copy Shift Summary")
                        .on_hover_text("Copy Markdown instance shift summary (peak, unique visitors, mod actions, noted players)")
                        .clicked()
                    {
                        let md = engine.build_instance_shift_summary(sel_id);
                        ui.ctx().copy_text(md);
                    }
                    if ui
                        .small_button("Discord")
                        .on_hover_text("Send shift summary to configured Discord Webhook")
                        .clicked()
                    {
                        let md = engine.build_instance_shift_summary(sel_id);
                        engine.send_report_to_discord("Instance Shift Summary".to_string(), md);
                    }
                }
            },
        );
        egui::ScrollArea::vertical()
            .id_salt("inst_part_scroll")
            .max_height(210.0)
            .show(ui, |ui| {
                let inst_loc = snap
                    .instance
                    .location
                    .as_deref()
                    .or_else(|| {
                        snap.last_disconnected_instance
                            .as_ref()
                            .map(|m| m.location.as_str())
                    });
                for pt in participants {
                    theme::card_frame().show(ui, |ui| {
                        ui.horizontal_wrapped(|ui| {
                            if ui
                                .add(
                                    egui::Button::new(
                                        RichText::new(mask_str(&pt.display_name, sm))
                                            .strong()
                                            .color(TEXT_MAIN),
                                    )
                                    .frame(false),
                                )
                                .clicked()
                            {
                                *modal = Some(PlayerModalTarget::open_basic(
                                    pt.user_key.clone(),
                                    pt.user_id.clone(),
                                    pt.display_name.clone(),
                                ));
                            }
                            theme::badge_pill(
                                ui,
                                &pt.status,
                                if pt.status == "present" { SEV_TRUSTED } else { TEXT_DIM },
                            );
                            if let Some(rank) = pt.trust_rank.as_deref() {
                                theme::badge_pill(ui, rank, ACCENT_BLUE);
                            }
                            if let Some(avi) = pt.last_avatar_name.as_deref() {
                                theme::badge_pill(
                                    ui,
                                    &theme::truncate_ellipsis(avi, 22),
                                    ACCENT_PURPLE,
                                );
                            }
                            ui.label(
                                RichText::new(format!(
                                    "In: {} -> Out: {} ({})",
                                    fmt_ts(pt.joined_at),
                                    format_participant_time_out(sel_inst_left_at, &pt),
                                    fmt_duration(pt.dwell_seconds)
                                ))
                                .size(10.5)
                                .color(ACCENT_CYAN),
                            );
                            if ui.small_button("Watch").clicked() {
                                quick_watchlist_upsert(
                                    engine,
                                    pt.user_id.as_deref(),
                                    &pt.display_name,
                                    inst_loc,
                                    false,
                                    "Watch",
                                    "Added via Instance History Participants",
                                );
                            }
                            if theme::danger_button(ui, "P1 Flag").clicked() {
                                quick_watchlist_upsert(
                                    engine,
                                    pt.user_id.as_deref(),
                                    &pt.display_name,
                                    inst_loc,
                                    true,
                                    "Flagged",
                                    "Flagged P1 via Instance History Participants",
                                );
                            }
                        });
                    });
                    ui.add_space(2.0);
                }
            });

        ui.add_space(6.0);
        ui.horizontal(|ui| {
            ui.label(
                RichText::new(format!("Instance Action & Mod Logs ({})", actions.len()))
                    .strong()
                    .color(SEV_WARNING),
            );
            ui.add(egui::TextEdit::singleline(&mut state.action_cat_filter).desired_width(140.0).hint_text("Filter kick/ban/portal..."));
        });
        let af = state.action_cat_filter.trim().to_ascii_lowercase();
        egui::ScrollArea::vertical().id_salt("inst_act_scroll").show(ui, |ui| {
            for act in actions {
                if !af.is_empty()
                    && !act.action_type.to_ascii_lowercase().contains(&af)
                    && !act.detail.to_ascii_lowercase().contains(&af)
                {
                    continue;
                }
                ui.horizontal_wrapped(|ui| {
                    ui.label(RichText::new(fmt_ts(act.timestamp)).size(10.0).color(TEXT_DIM));
                    theme::badge_pill(ui, &act.action_type, theme::sev_color(act.severity));
                    ui.label(RichText::new(&act.detail).size(11.0).color(TEXT_MAIN));
                });
            }
        });
    });
}

fn render_avatars_tab(
    ui: &mut Ui,
    state: &mut AnalyticsMediaState,
    snap: &Snapshot,
    engine: &SentinelEngine,
) {
    ui.columns(2, |cols| {
        {
            let ui = &mut cols[0];
            ui.horizontal(|ui| {
                ui.label(RichText::new("Seen Avatars History").strong().color(ACCENT_CYAN));
                ui.add(egui::TextEdit::singleline(&mut state.avatar_q).desired_width(180.0).hint_text("Filter name/author/wearer..."));
            });
            let list = engine.list_avatars(&state.avatar_q);
            egui::ScrollArea::vertical().id_salt("av_hist_scroll").show(ui, |ui| {
                for av in list {
                    theme::card_frame().show(ui, |ui| {
                        ui.horizontal(|ui| {
                            ui.label(RichText::new(&av.avatar_name).strong().color(TEXT_MAIN));
                            if let Some(auth) = &av.author_name {
                                ui.label(RichText::new(format!("by {}", auth)).size(10.5).color(TEXT_MUTED));
                            }
                            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                if let Some(aid) = &av.avatar_id {
                                    if ui.small_button("Equip").clicked() {
                                        engine.select_avatar(aid.clone());
                                    }
                                    let av_w = crate::ui::helpers::is_avatar_watched(snap, Some(aid.as_str()), &av.avatar_name);
                                    if theme::pill_toggle_button(ui, if av_w { "👁 Watching" } else { "+ Watch" }, av_w, ACCENT_PURPLE).clicked() {
                                        crate::ui::helpers::toggle_watch_avatar(engine, snap, Some(aid.as_str()), &av.avatar_name, av.author_name.as_deref());
                                    }
                                    if ui.small_button("+ Fav").clicked() {
                                        engine.upsert_favorite(LocalFavoriteItem {
                                            id: Uuid::new_v4().to_string(),
                                            fav_type: "avatar".to_string(),
                                            target_id: aid.clone(),
                                            name: av.avatar_name.clone(),
                                            author_name: av.author_name.clone(),
                                            folder: "Seen Avatars".to_string(),
                                            thumbnail_url: None,
                                            notes: String::new(),
                                            created_at: 0,
                                        });
                                    }
                                    if ui.small_button("+ Note").clicked() {
                                        engine.save_note(
                                            None,
                                            NoteEntityType::Avatar,
                                            aid,
                                            &av.avatar_name,
                                            "Avatar",
                                            Severity::Info,
                                            &format!("Worn by {}", av.wearer_display_name.as_deref().unwrap_or("unknown")),
                                            true,
                                            true,
                                        );
                                    }
                                }
                            });
                        });
                        if let Some(w) = &av.wearer_display_name {
                            ui.label(RichText::new(format!("Wearer: {} | {}", w, fmt_ts(av.timestamp))).size(10.0).color(TEXT_DIM));
                        }
                    });
                    ui.add_space(2.0);
                }
            });
        }

        {
            let ui = &mut cols[1];
            ui.horizontal(|ui| {
                ui.label(RichText::new("Public AvtrDB Search").strong().color(ACCENT_PURPLE));
                ui.add(egui::TextEdit::singleline(&mut state.avtrdb_q).desired_width(180.0).hint_text("Search avatar name / author..."));
                if ui.button("Search").clicked() && !state.avtrdb_q.trim().is_empty() {
                    engine.search_avtrdb(state.avtrdb_q.trim().to_string());
                }
            });
            egui::ScrollArea::vertical().id_salt("avtrdb_scroll").show(ui, |ui| {
                for hit in &snap.avtrdb_results {
                    theme::card_frame().show(ui, |ui| {
                        ui.horizontal(|ui| {
                            ui.label(RichText::new(&hit.name).strong().color(TEXT_MAIN));
                            if !hit.author_name.is_empty() {
                                ui.label(RichText::new(format!("by {}", hit.author_name)).size(10.5).color(TEXT_MUTED));
                            }
                            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                if ui.small_button("Equip").clicked() {
                                    engine.select_avatar(hit.id.clone());
                                }
                                let av_w = crate::ui::helpers::is_avatar_watched(snap, Some(hit.id.as_str()), &hit.name);
                                if theme::pill_toggle_button(ui, if av_w { "👁 Watching" } else { "+ Watch" }, av_w, ACCENT_PURPLE).clicked() {
                                    crate::ui::helpers::toggle_watch_avatar(engine, snap, Some(hit.id.as_str()), &hit.name, Some(hit.author_name.as_str()));
                                }
                                if ui.small_button("+ Save Vault").clicked() {
                                    engine.upsert_favorite(LocalFavoriteItem {
                                        id: Uuid::new_v4().to_string(),
                                        fav_type: "avatar".to_string(),
                                        target_id: hit.id.clone(),
                                        name: hit.name.clone(),
                                        author_name: Some(hit.author_name.clone()),
                                        folder: "AvtrDB".to_string(),
                                        thumbnail_url: None,
                                        notes: String::new(),
                                        created_at: 0,
                                    });
                                }
                            });
                        });
                        ui.label(RichText::new(&hit.id).size(10.0).color(TEXT_DIM));
                    });
                    ui.add_space(2.0);
                }
            });
        }
    });
}

fn render_charts_tab(ui: &mut Ui, snap: &Snapshot) {
    let ab = &snap.analytics;
    theme::card_frame().show(ui, |ui| {
        ui.label(RichText::new("Hourly Encounters & Alert Density (24h Distribution)").strong().color(ACCENT_CYAN));
        let (resp, painter) = ui.allocate_painter(egui::vec2(ui.available_width(), 170.0), egui::Sense::hover());
        let rect = resp.rect;
        painter.rect_filled(rect, 8.0, Color32::from_rgb(5, 5, 9));
        let max_v = ab
            .hourly_encounters
            .iter()
            .chain(ab.hourly_alerts.iter())
            .copied()
            .max()
            .unwrap_or(1)
            .max(1) as f32;
        let bar_w = (rect.width() - 24.0) / 24.0;
        for h in 0..24 {
            let x0 = rect.left() + 12.0 + (h as f32) * bar_w;
            let enc_h = ((ab.hourly_encounters[h] as f32) / max_v) * (rect.height() - 32.0);
            let al_h = ((ab.hourly_alerts[h] as f32) / max_v) * (rect.height() - 32.0);
            if enc_h > 0.5 {
                painter.rect_filled(
                    Rect::from_min_max(
                        Pos2::new(x0 + 2.0, rect.bottom() - 18.0 - enc_h),
                        Pos2::new(x0 + bar_w * 0.52, rect.bottom() - 18.0),
                    ),
                    2.0,
                    ACCENT_CYAN,
                );
            }
            if al_h > 0.5 {
                painter.rect_filled(
                    Rect::from_min_max(
                        Pos2::new(x0 + bar_w * 0.54, rect.bottom() - 18.0 - al_h),
                        Pos2::new(x0 + bar_w - 2.0, rect.bottom() - 18.0),
                    ),
                    2.0,
                    SEV_HIGH,
                );
            }
            if h % 3 == 0 {
                painter.text(
                    Pos2::new(x0 + bar_w * 0.4, rect.bottom() - 14.0),
                    egui::Align2::CENTER_TOP,
                    format!("{:02}h", h),
                    egui::FontId::proportional(9.5),
                    TEXT_DIM,
                );
            }
        }
    });

    ui.add_space(6.0);
    ui.columns(2, |cols| {
        cols[0].label(RichText::new("Most Visited Worlds").strong().color(ACCENT_BLUE));
        egui::ScrollArea::vertical().id_salt("top_w_scroll").show(&mut cols[0], |ui| {
            for w in &ab.top_worlds {
                theme::card_frame().show(ui, |ui| {
                    ui.horizontal(|ui| {
                        ui.label(RichText::new(&w.world_name).strong().color(TEXT_MAIN));
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            theme::badge_pill(ui, &format!("{} visits", w.visit_count), ACCENT_CYAN);
                            theme::badge_pill(ui, &fmt_duration(w.total_seconds), ACCENT_BLUE);
                        });
                    });
                });
                ui.add_space(2.0);
            }
        });

        cols[1].label(RichText::new("Most Encountered Players").strong().color(ACCENT_PURPLE));
        egui::ScrollArea::vertical().id_salt("top_e_scroll").show(&mut cols[1], |ui| {
            for e in &ab.top_encounters {
                theme::card_frame().show(ui, |ui| {
                    ui.horizontal(|ui| {
                        ui.label(RichText::new(&e.display_name).strong().color(TEXT_MAIN));
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            theme::badge_pill(ui, &format!("{}x seen", e.encounter_count), ACCENT_PURPLE);
                            theme::badge_pill(ui, &fmt_duration(e.total_seconds), TEXT_MUTED);
                        });
                    });
                });
                ui.add_space(2.0);
            }
        });
    });
    let _ = (Stroke::NONE, SEV_WARNING);
}

fn render_crash_forensics_tab(ui: &mut Ui, snap: &Snapshot, sm: bool) {
    egui::ScrollArea::vertical().id_salt("crash_snap_scroll").show(ui, |ui| {
        if snap.crash_snapshots.is_empty() {
            theme::card_frame().show(ui, |ui| {
                ui.label(RichText::new("No crash / freeze forensics captured yet.").color(TEXT_DIM));
            });
            return;
        }
        for cs in &snap.crash_snapshots {
            theme::highlighted_card_frame(SEV_CRITICAL, BG_CARD_ALT).show(ui, |ui| {
                ui.horizontal(|ui| {
                    theme::badge_pill(ui, "CRASH SNAPSHOT", SEV_CRITICAL);
                    ui.label(RichText::new(&cs.reason).strong().color(TEXT_MAIN));
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        ui.label(RichText::new(fmt_ts(cs.timestamp)).size(10.0).color(TEXT_DIM));
                    });
                });
                if let Some(wn) = &cs.world_name {
                    ui.label(RichText::new(format!("World: {}", mask_str(wn, sm))).size(11.0).color(ACCENT_CYAN));
                }
                ui.label(RichText::new("Players Present Before Crash:").size(10.5).color(TEXT_MUTED));
                for j in &cs.recent_joiners {
                    ui.label(RichText::new(format!("  • {}", j)).size(10.5).color(TEXT_MAIN));
                }
            });
            ui.add_space(4.0);
        }
    });
}

fn render_resources_and_nowplaying_tab(ui: &mut Ui, snap: &Snapshot) {
    if let Some(np) = &snap.now_playing_text {
        theme::glass_card_frame(ACCENT_PURPLE).show(ui, |ui| {
            ui.horizontal(|ui| {
                theme::badge_pill(ui, "NOW PLAYING", ACCENT_PURPLE);
                ui.label(RichText::new(np).strong().color(TEXT_MAIN));
            });
        });
        ui.add_space(6.0);
    }

    egui::ScrollArea::vertical().id_salt("resource_loads_scroll").show(ui, |ui| {
        if snap.resource_loads.is_empty() {
            theme::card_frame().show(ui, |ui| {
                ui.label(RichText::new("No external string/image/video resource loads logged yet.").color(TEXT_DIM));
            });
            return;
        }
        for r in &snap.resource_loads {
            let (lbl, col) = match r.kind.as_str() {
                "string_load" => ("STRING", ACCENT_BLUE),
                "image_load" => ("IMAGE", ACCENT_PURPLE),
                "video_error" => ("VIDEO ERR", SEV_CRITICAL),
                "now_playing" => ("TRACK", SEV_TRUSTED),
                _ => ("VIDEO", ACCENT_CYAN),
            };
            theme::card_frame().show(ui, |ui| {
                ui.horizontal_wrapped(|ui| {
                    ui.label(RichText::new(fmt_ts(r.timestamp)).size(10.5).color(TEXT_DIM));
                    theme::badge_pill(ui, lbl, col);
                    if let Some(wn) = &r.world_name {
                        theme::badge_pill(ui, wn, TEXT_MUTED);
                    }
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if ui.small_button("Copy URL").clicked() {
                            ui.ctx().copy_text(r.url.clone());
                        }
                    });
                });
                ui.label(RichText::new(&r.url).size(11.5).color(TEXT_MAIN));
            });
            ui.add_space(2.0);
        }
    });
}

fn render_vrcx_gamelog_tab(
    ui: &mut Ui,
    state: &mut AnalyticsMediaState,
    engine: &SentinelEngine,
    modal: &mut Option<PlayerModalTarget>,
    sm: bool,
) {
    ui.horizontal_wrapped(|ui| {
        ui.add(
            egui::TextEdit::singleline(&mut state.gamelog_search)
                .desired_width(220.0)
                .hint_text("Search Game Log (player, world, detail)..."),
        );
        for (k, lbl) in [
            ("all", "All"),
            ("world", "Worlds"),
            ("player", "Joins/Leaves"),
            ("moderation", "Moderation / VTK"),
            ("video", "Video / Media"),
            ("portal", "Portals / Props"),
        ] {
            if theme::pill_toggle_button(ui, lbl, state.gamelog_type_filter == k, ACCENT_CYAN)
                .clicked()
            {
                state.gamelog_type_filter = k.to_string();
            }
        }
    });
    ui.add_space(6.0);

    let logs = engine.list_action_logs(None);
    let q = state.gamelog_search.trim().to_ascii_lowercase();

    egui::ScrollArea::vertical()
        .id_salt("vrcx_gamelog_scroll")
        .show(ui, |ui| {
            let mut shown = 0usize;
            for a in logs.iter().take(400) {
                let matches_cat = match state.gamelog_type_filter.as_str() {
                    "world" => a.action_type.contains("world"),
                    "player" => a.category == "player",
                    "moderation" => a.category == "moderation",
                    "video" => a.action_type.contains("video"),
                    "portal" => {
                        a.action_type.contains("portal")
                            || a.action_type.contains("sticker")
                            || a.action_type.contains("prop")
                    }
                    _ => true,
                };
                if !matches_cat {
                    continue;
                }
                if !q.is_empty()
                    && !a.detail.to_ascii_lowercase().contains(&q)
                    && !a.action_type.to_ascii_lowercase().contains(&q)
                    && !a
                        .world_name
                        .as_deref()
                        .unwrap_or("")
                        .to_ascii_lowercase()
                        .contains(&q)
                    && !a
                        .actor_display_name
                        .as_deref()
                        .unwrap_or("")
                        .to_ascii_lowercase()
                        .contains(&q)
                    && !a
                        .target_display_name
                        .as_deref()
                        .unwrap_or("")
                        .to_ascii_lowercase()
                        .contains(&q)
                {
                    continue;
                }
                shown += 1;
                let col = match a.category.as_str() {
                    "moderation" => SEV_HIGH,
                    "player" => ACCENT_CYAN,
                    _ => ACCENT_BLUE,
                };
                egui::Frame::none()
                    .fill(BG_CARD)
                    .stroke(Stroke::new(1.0_f32, BORDER_CRISP))
                    .rounding(6.0)
                    .inner_margin(egui::Margin::symmetric(8.0, 4.0))
                    .show(ui, |ui| {
                        ui.horizontal_wrapped(|ui| {
                            ui.label(
                                RichText::new(fmt_ts(a.timestamp))
                                    .size(10.5)
                                    .color(TEXT_DIM),
                            );
                            theme::badge_pill(ui, &a.action_type.replace('_', " "), col);
                            if let Some(wn) = &a.world_name {
                                ui.label(
                                    RichText::new(mask_str(wn, sm))
                                        .size(10.5)
                                        .color(ACCENT_PURPLE),
                                );
                            }
                            if let Some(actor) = &a.actor_display_name {
                                if ui
                                    .add(
                                        egui::Button::new(
                                            RichText::new(mask_str(actor, sm))
                                                .size(11.0)
                                                .strong()
                                                .color(TEXT_MAIN),
                                        )
                                        .frame(false),
                                    )
                                    .clicked()
                                {
                                    let key = a
                                        .actor_user_id
                                        .clone()
                                        .unwrap_or_else(|| actor.to_ascii_lowercase());
                                    *modal = Some(PlayerModalTarget::open_basic(
                                        key.to_ascii_lowercase(),
                                        a.actor_user_id.clone(),
                                        actor.clone(),
                                    ));
                                }
                            }
                            ui.label(
                                RichText::new(mask_str(&a.detail, sm))
                                    .size(11.0)
                                    .color(TEXT_MUTED),
                            );
                        });
                    });
                ui.add_space(2.0);
            }
            if shown == 0 {
                theme::card_frame().show(ui, |ui| {
                    ui.label(RichText::new("No matching Game Log entries.").color(TEXT_DIM));
                });
            }
        });
}

pub fn render_screenshots_view(
    ui: &mut Ui,
    ctx: &egui::Context,
    state: &mut AnalyticsMediaState,
    snap: &Snapshot,
    engine: &SentinelEngine,
    textures: &mut TextureCache,
    modal: &mut Option<PlayerModalTarget>,
) {
    let sm = snap.settings.streamer_mode_enabled;
    ui.horizontal(|ui| {
        ui.add(
            egui::TextEdit::singleline(&mut state.shot_q)
                .desired_width(280.0)
                .hint_text("Search screenshots by world name, tagged player, or filename..."),
        );
        if ui.button("Rescan Pictures\\VRChat").clicked() {
            engine.refresh_screenshots();
        }
        ui.label(RichText::new(format!("{} screenshots indexed", snap.screenshots.len())).size(11.0).color(TEXT_DIM));
    });
    ui.add_space(6.0);

    let q = state.shot_q.trim().to_ascii_lowercase();
    let filtered: Vec<(usize, &_)> = snap
        .screenshots
        .iter()
        .enumerate()
        .filter(|(_, s)| {
            q.is_empty()
                || s.file_name.to_ascii_lowercase().contains(&q)
                || s.world_name.as_deref().unwrap_or("").to_ascii_lowercase().contains(&q)
                || s.players.iter().any(|p| p.name.to_ascii_lowercase().contains(&q))
        })
        .collect();

    ui.columns(2, |cols| {
        egui::ScrollArea::vertical().id_salt("shots_list_scroll").show(&mut cols[0], |ui| {
            if filtered.is_empty() {
                theme::card_frame().show(ui, |ui| {
                    ui.label(RichText::new("No VRChat screenshots found matching filter in Pictures\\VRChat.").color(TEXT_DIM));
                });
                return;
            }
            for (orig_idx, s) in &filtered {
                let sel = state.selected_shot_idx == Some(*orig_idx);
                theme::highlighted_card_frame(
                    if sel { ACCENT_CYAN } else { BORDER_CRISP },
                    if sel { BG_CARD_ALT } else { BG_CARD },
                )
                .show(ui, |ui| {
                    ui.horizontal(|ui| {
                        if ui
                            .add(
                                egui::Button::new(
                                    RichText::new(mask_str(s.world_name.as_deref().unwrap_or(&s.file_name), sm))
                                        .strong()
                                        .color(TEXT_MAIN),
                                )
                                .frame(false),
                            )
                            .clicked()
                        {
                            state.selected_shot_idx = Some(*orig_idx);
                        }
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            theme::badge_pill(
                                ui,
                                &s.metadata_source.to_uppercase(),
                                if s.metadata_source == "none" { TEXT_DIM } else { ACCENT_CYAN },
                            );
                        });
                    });
                    ui.label(
                        RichText::new(format!(
                            "{} • {} tagged players",
                            fmt_ts(s.taken_at),
                            s.players.len()
                        ))
                        .size(10.5)
                        .color(TEXT_MUTED),
                    );
                });
                ui.add_space(2.0);
            }
        });

        let ui = &mut cols[1];
        if let Some(idx) = state.selected_shot_idx {
            if let Some(s) = snap.screenshots.get(idx) {
                theme::card_frame().show(ui, |ui| {
                    if let Some(tex) = textures.get_file_thumbnail(ctx, &s.file_path, 480) {
                        let avail_w = ui.available_width().min(440.0);
                        let aspect = tex.aspect_ratio();
                        ui.add(egui::Image::new((tex.id(), egui::vec2(avail_w, avail_w / aspect.max(0.5)))));
                    }
                    ui.add_space(6.0);
                    ui.label(RichText::new(&s.file_name).strong().color(TEXT_MAIN));
                    if let Some(wn) = &s.world_name {
                        ui.horizontal(|ui| {
                            ui.label(RichText::new(format!("World: {}", mask_str(wn, sm))).color(ACCENT_CYAN));
                            if let Some(wid) = &s.world_id {
                                if ui.small_button("Launch World").clicked() {
                                    engine.launch_world_with_options(wid, None);
                                }
                            }
                        });
                    }
                    if !s.players.is_empty() {
                        ui.label(RichText::new("Players in Photo Metadata:").strong().color(ACCENT_PURPLE));
                        ui.horizontal_wrapped(|ui| {
                            for p in &s.players {
                                if ui.small_button(mask_str(&p.name, sm)).clicked() {
                                    *modal = Some(PlayerModalTarget::open_basic(
                                        p.id.to_ascii_lowercase(),
                                        if p.id.starts_with("usr_") { Some(p.id.clone()) } else { None },
                                        p.name.clone(),
                                    ));
                                }
                            }
                        });
                    }
                });
            }
        } else {
            ui.label(RichText::new("Select a screenshot to inspect its thumbnail & embedded PNG metadata.").color(TEXT_DIM));
        }
    });
}
