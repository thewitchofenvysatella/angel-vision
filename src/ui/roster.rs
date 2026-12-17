use crate::detection::{matches_confusable_search, recommend_moderation_target};
use crate::engine::{SentinelEngine, Snapshot};
use crate::models::{NoteEntityType, Severity, WatchlistEntry};
use crate::theme::{
    self, ACCENT_BLUE, ACCENT_CYAN, ACCENT_GOLD, ACCENT_PURPLE, BG_CARD, BG_CARD_ALT, SEV_CRITICAL,
    SEV_HIGH, SEV_TRUSTED, SEV_WARNING, TEXT_DIM, TEXT_MAIN, TEXT_MUTED,
};
use crate::ui::helpers::{
    fmt_duration, fmt_rel_ago, fmt_ts_short, mask_str, quick_watchlist_upsert,
    render_associate_and_cluster_pills, render_entity_tag_chips, render_expandable_card_intel,
    render_past_seen_by_instance, trust_rank_color, PastSeenByInstanceCache, PlayerModalTarget,
};
use egui::{Color32, RichText, Ui};
use std::collections::HashSet;

#[derive(Default)]
pub struct RosterViewState {
    pub subtab: u8, // 0=Roster, 1=Groups, 2=Associates & Links, 3=Telemetry, 4=Past Seen (By Instance)
    pub filter_text: String,
    pub only_flagged_or_noted: bool,
    pub only_untrusted: bool,
    pub table_view: bool,
    pub world_note_draft: String,
    pub editing_world_note: bool,
    pub group_filter: String,
    pub group_subview: u8, // 0=By Group, 1=Groups in Common w/ Users, 2=By User (List All Groups)
    pub expanded_cards: HashSet<String>,
    pub past_seen_cache: PastSeenByInstanceCache,
}

pub fn render(
    ui: &mut Ui,
    state: &mut RosterViewState,
    snap: &Snapshot,
    engine: &SentinelEngine,
    modal: &mut Option<PlayerModalTarget>,
) {
    let sm = snap.settings.streamer_mode_enabled;
    let total_players = snap.players.len();
    let flagged_count = snap
        .players
        .iter()
        .filter(|p| !p.trusted_ignored && p.highest_severity().map(|s| s >= Severity::Warning).unwrap_or(false))
        .count();
    let noted_count = snap.players.iter().filter(|p| p.note_count() > 0).count();
    let unack_alerts = snap.alerts.iter().filter(|a| !a.acknowledged).count();

    // KPI Strip
    ui.columns(4, |cols| {
        theme::kpi_card(
            &mut cols[0],
            "LIVE LOBBY",
            &total_players.to_string(),
            &format!("{} recent departures", snap.recent_left.len()),
            ACCENT_CYAN,
        );
        theme::kpi_card(
            &mut cols[1],
            "FLAGGED / WATCHED",
            &flagged_count.to_string(),
            "Watchlist + factual flags",
            if flagged_count > 0 { SEV_CRITICAL } else { SEV_TRUSTED },
        );
        theme::kpi_card(
            &mut cols[2],
            "PERSISTENT NOTES",
            &noted_count.to_string(),
            &format!("{} total vault notes", snap.stats.0),
            ACCENT_PURPLE,
        );
        theme::kpi_card(
            &mut cols[3],
            "UNREAD ALERTS",
            &unack_alerts.to_string(),
            &format!("{} lobby groups seen", snap.instance_groups.len()),
            if unack_alerts > 0 { SEV_WARNING } else { TEXT_MUTED },
        );
    });

    ui.add_space(6.0);

    // Subtab Header + Safe Scan Action (no nested right_to_left inside horizontal_wrapped!)
    theme::split_header_row(
        ui,
        |ui| {
            for (idx, lbl) in [
                (0u8, format!("Live Roster ({})", total_players)),
                (4u8, "Past Seen (By Instance)".to_string()),
                (1u8, format!("Lobby Groups ({})", snap.instance_groups.len())),
                (2u8, "Associates & Co-Seen".to_string()),
                (3u8, format!("Telemetry ({})", snap.recent_telemetry.len())),
            ] {
                if theme::pill_toggle_button(ui, &lbl, state.subtab == idx, ACCENT_CYAN).clicked() {
                    state.subtab = idx;
                }
            }
        },
        |ui| {
            if snap.auth.status == crate::models::AuthStatus::Authenticated && !snap.api_offline_mode {
                let busy = snap.api_cooldown_secs > 0;
                let uncached_cnt = snap
                    .players
                    .iter()
                    .filter(|p| !p.is_local_player && !p.api_enriched)
                    .count();
                let lbl = if busy {
                    format!("API Cooldown ({}s)", snap.api_cooldown_secs)
                } else if snap.lobby_scan_active {
                    format!(
                        "Scanning Lobby ({}/{})...",
                        snap.lobby_scan_done,
                        snap.lobby_scan_total.max(1)
                    )
                } else if uncached_cnt > 0 {
                    format!("Scan Full Lobby ({} left)", uncached_cnt)
                } else {
                    "Re-Scan Full Lobby".to_string()
                };
                if ui
                    .add_enabled(!busy, egui::Button::new(RichText::new(lbl).size(10.5)))
                    .on_hover_text("Concurrent 3-worker VRChat API scan across ALL players in the lobby (profiles, groups, and mutuals)")
                    .clicked()
                {
                    engine.scan_lobby_profiles();
                }
            }
            let raid_cnt = snap
                .players
                .iter()
                .filter(|p| {
                    !p.trusted_ignored
                        && p.bot_risk_score >= snap.settings.bot_raid_action_threshold.clamp(55, 98)
                })
                .count();
            if raid_cnt > 0
                && theme::danger_button(ui, &format!("Flag Raid Wave ({})", raid_cnt))
                    .on_hover_text("Add all suspected Bot/Raid accounts in this wave to Watchlist & probe their VRChat groups")
                    .clicked()
            {
                engine.flag_suspected_raid_wave();
            }
        },
    );

    ui.add_space(5.0);

    // Current Instance World Header + World Notes
    if snap.instance.world_id.is_some() || !snap.world_notes.is_empty() {
        theme::glass_card_frame(ACCENT_BLUE).show(ui, |ui| {
            ui.set_max_width(ui.available_width());
            theme::split_header_row(
                ui,
                |ui| {
                    ui.label(
                        RichText::new(theme::truncate_ellipsis(
                            &mask_str(
                                snap.instance.world_name.as_deref().unwrap_or("Unknown World"),
                                sm,
                            ),
                            38,
                        ))
                        .size(13.0)
                        .strong()
                        .color(TEXT_MAIN),
                    );
                    if let Some(wd) = &snap.current_world_detail {
                        if wd.capacity > 0 {
                            theme::badge_pill(
                                ui,
                                &format!("{}/{}", total_players, wd.capacity),
                                ACCENT_CYAN,
                            );
                        }
                        if wd.is_pc {
                            theme::badge_pill(ui, "PC", ACCENT_BLUE);
                        }
                        if wd.is_quest {
                            theme::badge_pill(ui, "Quest", SEV_TRUSTED);
                        }
                    }
                    if snap.instance.is_age_gated {
                        theme::badge_pill(ui, "18+", ACCENT_CYAN);
                    }
                    if snap.instance.is_instance_master {
                        theme::badge_pill(ui, "Master", SEV_TRUSTED);
                    }
                },
                |ui| {
                    if ui.small_button(if state.editing_world_note { "Close" } else { "+ Note" }).clicked() {
                        state.editing_world_note = !state.editing_world_note;
                    }
                    if let Some(loc) = &snap.instance.location {
                        if ui.small_button("Copy Loc").clicked() {
                            ui.ctx().copy_text(loc.clone());
                        }
                    }
                    if let (Some(wid), Some(iid)) = (&snap.instance.world_id, &snap.instance.instance_id) {
                        if ui.small_button("Self-Invite").clicked() {
                            engine.self_invite(wid.clone(), iid.clone());
                        }
                    }
                    if let Some(wid) = &snap.instance.world_id {
                        if ui.small_button("Inspect").clicked() {
                            engine.inspect_world(wid);
                        }
                    }
                },
            );
            for wn in &snap.world_notes {
                ui.horizontal(|ui| {
                    theme::badge_pill(ui, &wn.category_tag, theme::sev_color(wn.severity));
                    ui.label(RichText::new(&wn.content).size(11.5).color(TEXT_MAIN));
                });
            }
            if state.editing_world_note {
                ui.horizontal_wrapped(|ui| {
                    let w = (ui.available_width() - 140.0).clamp(160.0, 420.0);
                    ui.add(
                        egui::TextEdit::singleline(&mut state.world_note_draft)
                            .desired_width(w)
                            .hint_text("Attach persistent note to current world..."),
                    );
                    if ui.small_button("Save World Note").clicked() && !state.world_note_draft.trim().is_empty() {
                        let wid = snap.instance.world_id.clone().unwrap_or_default();
                        let wname = snap.instance.world_name.clone().unwrap_or_else(|| wid.clone());
                        engine.save_note(
                            None,
                            NoteEntityType::World,
                            &wid,
                            &wname,
                            "World",
                            Severity::Info,
                            state.world_note_draft.trim(),
                            true,
                            true,
                        );
                        state.world_note_draft.clear();
                        state.editing_world_note = false;
                    }
                });
            }
        });
        ui.add_space(6.0);
    }

    match state.subtab {
        0 => render_roster_tab(ui, state, snap, engine, modal, sm),
        1 => render_groups_tab(ui, state, snap, engine, modal, sm),
        2 => render_associates_tab(ui, snap, modal, sm),
        4 => render_past_seen_by_instance(ui, &mut state.past_seen_cache, snap, engine, modal, sm, "roster_tab"),
        _ => render_telemetry_tab(ui, snap, sm),
    }
}

fn render_roster_tab(
    ui: &mut Ui,
    state: &mut RosterViewState,
    snap: &Snapshot,
    engine: &SentinelEngine,
    modal: &mut Option<PlayerModalTarget>,
    sm: bool,
) {
    ui.horizontal_wrapped(|ui| {
        ui.add(
            egui::TextEdit::singleline(&mut state.filter_text)
                .desired_width(240.0)
                .hint_text("Search player / note / tag / group (confusable-aware)..."),
        );
        ui.checkbox(&mut state.only_flagged_or_noted, "Flagged / Noted Only");
        ui.checkbox(&mut state.only_untrusted, "Hide Friends & Trusted");
        if theme::pill_toggle_button(
            ui,
            if state.table_view { "Table View" } else { "Card View" },
            state.table_view,
            ACCENT_PURPLE,
        )
        .clicked()
        {
            state.table_view = !state.table_view;
        }
        if ui.small_button("Reset").clicked() {
            state.filter_text.clear();
            state.only_flagged_or_noted = false;
            state.only_untrusted = false;
        }
    });
    ui.add_space(6.0);

    // Kick / Prevention Triage Panel (only urgent P1 threats; softer Investigate cues appear cleanly as cards/badges)
    let mut kick_recs: Vec<(&crate::models::LivePlayer, crate::detection::ModerationRecommendation)> =
        snap.players
            .iter()
            .filter_map(|p| recommend_moderation_target(p, &snap.settings).map(|r| (p, r)))
            .filter(|(_, r)| r.priority <= 1)
            .collect();
    let inv_count = snap
        .players
        .iter()
        .filter(|p| {
            !p.trusted_ignored
                && p.bot_risk_score >= snap.settings.bot_investigate_threshold
                && p.bot_risk_score < snap.settings.bot_raid_action_threshold
        })
        .count();
    kick_recs.sort_by(|(pa, ra), (pb, rb)| {
        ra.priority
            .cmp(&rb.priority)
            .then_with(|| pb.bot_risk_score.cmp(&pa.bot_risk_score))
    });
    if inv_count > 0 && kick_recs.is_empty() {
        theme::highlighted_card_frame(SEV_WARNING, BG_CARD_ALT).show(ui, |ui| {
            ui.horizontal_wrapped(|ui| {
                theme::badge_pill(ui, &format!("🔍 INVESTIGATE QUEUE: {}", inv_count), SEV_WARNING);
                ui.label(
                    RichText::new("Users with mild signals flagged for manual review (no KICK REC — click Clear/Trust or Inspect on any card).")
                        .size(10.8)
                        .color(TEXT_MUTED),
                );
            });
        });
        ui.add_space(4.0);
    }
    if !kick_recs.is_empty() {
        let can_group_ban = snap
            .instance
            .active_group_id
            .as_ref()
            .map(|agid| {
                snap.my_groups
                    .iter()
                    .any(|g| &g.id == agid && g.has_perm("group-bans-manage"))
            })
            .unwrap_or(false);
        theme::highlighted_card_frame(SEV_CRITICAL, BG_CARD_ALT).show(ui, |ui| {
            theme::split_header_row(
                ui,
                |ui| {
                    theme::badge_pill(
                        ui,
                        &format!("KICK / BAN TRIAGE: {}", kick_recs.len()),
                        SEV_CRITICAL,
                    );
                    ui.label(
                        RichText::new("Accounts recommended to kick, block, or group-ban based on raid/watchlist signals")
                            .size(10.8)
                            .color(TEXT_MUTED),
                    );
                },
                |ui| {
                    if ui
                        .small_button("Shield/Mute All")
                        .on_hover_text("Rate-safe VRChat PlayerModeration: hides avatar & mutes all urgent targets")
                        .clicked()
                    {
                        engine.protect_lobby_from_bots(true, false, false);
                    }
                    if theme::danger_button(ui, "Block All")
                        .on_hover_text("Rate-safe VRChat PlayerModeration block for all urgent targets")
                        .clicked()
                    {
                        engine.protect_lobby_from_bots(false, true, false);
                    }
                    if can_group_ban
                        && theme::danger_button(ui, "Group-Ban All")
                            .on_hover_text("Bans urgent bot/raid targets from your active instance Group (blocks rejoin)")
                            .clicked()
                    {
                        engine.protect_lobby_from_bots(false, true, true);
                    }
                },
            );
            ui.add_space(3.0);
            for (p, rec) in kick_recs.iter().take(10) {
                let rcol = theme::sev_color(rec.severity);
                ui.horizontal_wrapped(|ui| {
                    theme::badge_pill(ui, &rec.action, rcol);
                    if ui
                        .small_button(mask_str(&p.display_name, sm))
                        .on_hover_text("Open Player Inspector")
                        .clicked()
                    {
                        *modal = Some(PlayerModalTarget::open_for(p));
                    }
                    if let Some(age) = p.account_age_days {
                        theme::badge_pill(
                            ui,
                            &format!("{}d", age),
                            if age <= snap.settings.new_account_flag_days.max(1) {
                                SEV_WARNING
                            } else {
                                TEXT_DIM
                            },
                        );
                    }
                    if p.bot_risk_score > 0 {
                        theme::badge_pill(ui, &format!("BOT {}", p.bot_risk_score), rcol);
                    }
                    ui.label(
                        RichText::new(theme::truncate_ellipsis(&rec.reasons.join(" • "), 78))
                            .size(10.5)
                            .color(TEXT_MUTED),
                    );
                    if ui
                        .small_button("Safe (Trust)")
                        .on_hover_text("False positive? Exempt & mute alerts for this user")
                        .clicked()
                    {
                        engine.trust_ignore_user(p.user_id.as_deref(), &p.display_name);
                    }
                });
            }
            if kick_recs.len() > 10 {
                ui.label(
                    RichText::new(format!("+{} more in list & Single Instance HUD -> Kick Recs tab", kick_recs.len() - 10))
                        .size(10.0)
                        .color(TEXT_DIM),
                );
            }
        });
        ui.add_space(6.0);
    }

    let q = state.filter_text.trim();
    let filtered: Vec<_> = snap
        .players
        .iter()
        .filter(|p| {
            if state.only_untrusted && (p.trusted_ignored || p.is_friend) {
                return false;
            }
            if state.only_flagged_or_noted
                && p.note_count() == 0
                && p.watchlist_matches.is_empty()
                && p.flag_reasons.is_empty()
                && p.entity_tags.is_empty()
            {
                return false;
            }
            if q.is_empty() {
                return true;
            }
            matches_confusable_search(&p.display_name, q)
                || p.user_id.as_deref().map(|u| u.to_ascii_lowercase().contains(&q.to_ascii_lowercase())).unwrap_or(false)
                || p.notes.iter().any(|n| n.content.to_ascii_lowercase().contains(&q.to_ascii_lowercase()))
                || p.entity_tags.iter().any(|t| t.tag_name.to_ascii_lowercase().contains(&q.to_ascii_lowercase()))
                || p.groups.iter().any(|g| g.name.to_ascii_lowercase().contains(&q.to_ascii_lowercase()))
        })
        .collect();

    egui::ScrollArea::vertical()
        .id_salt("live_roster_scroll")
        .auto_shrink([false, false])
        .show(ui, |ui| {
            ui.set_max_width(ui.available_width());
            if filtered.is_empty() {
                theme::card_frame().show(ui, |ui| {
                    ui.label(RichText::new("No matching players currently in instance.").color(TEXT_DIM));
                    ui.label(
                        RichText::new(
                            "Launch or join a VRChat world — Live Roster automatically tracks VRChat's local logs and cross-references Watchlists, Notes, Custom Tags, and cached groups.",
                        )
                        .size(10.8)
                        .color(TEXT_MUTED),
                    );
                });
                return;
            }

            if state.table_view {
                egui::ScrollArea::horizontal()
                    .id_salt("live_roster_table_hscroll")
                    .show(ui, |ui| {
                        egui::Grid::new("vrcx_player_table_grid")
                            .striped(true)
                            .spacing([10.0, 4.0])
                            .show(ui, |ui| {
                                for hdr in ["Player", "Rank / Age", "Avatar", "Notes / Tags / Relations", "Seen", "Actions"] {
                                    ui.label(RichText::new(hdr).size(10.8).strong().color(ACCENT_CYAN));
                                }
                                ui.end_row();
                                for p in &filtered {
                                    let sev = if p.trusted_ignored { None } else { p.highest_severity() };
                                    let col = sev.map(theme::sev_color).unwrap_or(TEXT_MAIN);
                                    let row_hl = crate::ui::helpers::mod_hl_tuple(
                                        snap,
                                        p.user_id.as_deref(),
                                        Some(&p.key),
                                        &p.display_name,
                                    );
                                    ui.horizontal(|ui| {
                                        if theme::highlighted_username_button(
                                            ui,
                                            &theme::truncate_ellipsis(&mask_str(&p.display_name, sm), 24),
                                            row_hl,
                                            col,
                                            11.5,
                                        )
                                        .clicked()
                                        {
                                            *modal = Some(PlayerModalTarget::open_for(p));
                                        }
                                    });
                                    let rk = p.trust_rank.as_deref().unwrap_or("—");
                                    let age = p.account_age_days.map(|d| format!(" ({}d)", d)).unwrap_or_default();
                                    ui.label(RichText::new(format!("{}{}", rk, age)).size(10.5).color(trust_rank_color(p.trust_rank.as_deref())));
                                    ui.label(
                                        RichText::new(theme::truncate_ellipsis(&mask_str(p.current_avatar_name.as_deref().unwrap_or("—"), sm), 26))
                                            .size(10.5)
                                            .color(TEXT_MUTED),
                                    );
                                    let summary = p
                                        .primary_note_text()
                                        .map(|n| n.to_string())
                                        .or_else(|| p.associate_links.first().map(|a| a.detail.clone()))
                                        .or_else(|| p.flag_reasons.first().map(|f| f.label.clone()))
                                        .unwrap_or_else(|| format!("{} groups", p.groups.len()));
                                    ui.label(RichText::new(theme::truncate_ellipsis(&summary, 42)).size(10.5).color(col));
                                    ui.label(RichText::new(format!("{}x", p.encounter_count)).size(10.0).color(TEXT_DIM));
                                    ui.horizontal(|ui| {
                                        if ui.small_button("Inspect").clicked() {
                                            *modal = Some(PlayerModalTarget::open_for(p));
                                        }
                                        if !p.trusted_ignored && !p.is_local_player {
                                            if ui.small_button("Trust").clicked() {
                                                engine.trust_ignore_user(p.user_id.as_deref(), &p.display_name);
                                            }
                                        }
                                    });
                                    ui.end_row();
                                }
                            });
                    });
                return;
            }

            for p in filtered {
                let sev = if p.trusted_ignored {
                    None
                } else {
                    p.highest_severity()
                };
                let border = sev
                    .map(theme::sev_color)
                    .unwrap_or_else(|| Color32::from_rgb(38, 46, 68));
                let bg = if p.trusted_ignored {
                    BG_CARD
                } else {
                    sev.map(theme::sev_bg).unwrap_or(BG_CARD)
                };

                let card_frame = if snap.settings.ui_compact_cards && sev.is_none() {
                    theme::compact_card_frame()
                } else {
                    theme::highlighted_card_frame(border, bg)
                };
                card_frame.show(ui, |ui| {
                    ui.set_max_width(ui.available_width());
                    let mut open_left = false;
                    let mut open_right = false;
                    // ROW 1: Clean Non-Overflowing Split Header (Name + Actions)
                    theme::split_header_row(
                        ui,
                        |ui| {
                            let name_col = sev.map(theme::sev_color).unwrap_or(TEXT_MAIN);
                            let card_hl = crate::ui::helpers::mod_hl_tuple(
                                snap,
                                p.user_id.as_deref(),
                                Some(&p.key),
                                &p.display_name,
                            );
                            if theme::highlighted_username_button(
                                ui,
                                &theme::truncate_ellipsis(&mask_str(&p.display_name, sm), 28),
                                card_hl,
                                name_col,
                                13.0,
                            )
                            .clicked()
                            {
                                open_left = true;
                            }
                            if p.is_local_player {
                                theme::badge_pill(ui, "YOU", ACCENT_CYAN);
                            }
                            if p.is_friend {
                                theme::badge_pill(ui, "Friend", SEV_TRUSTED);
                            }
                            if p.trusted_ignored {
                                theme::badge_pill(ui, "Trusted", SEV_TRUSTED);
                            }
                            if let Some(tr) = &p.trust_rank {
                                theme::badge_pill(ui, tr, trust_rank_color(Some(tr)));
                            }
                            if let Some(age) = p.account_age_days {
                                let new_thresh = snap.settings.new_account_flag_days.max(1);
                                if age <= new_thresh {
                                    let col = if age <= 7 { SEV_CRITICAL } else { SEV_WARNING };
                                    theme::badge_pill(ui, &format!("NEW {}d", age), col);
                                } else {
                                    theme::badge_pill(ui, &format!("{}d", age), Color32::from_rgb(148, 163, 184));
                                }
                            }
                            let confirm_t = snap.settings.bot_raid_action_threshold.clamp(55, 98);
                            let inv_t = snap
                                .settings
                                .bot_investigate_threshold
                                .min(confirm_t.saturating_sub(5))
                                .clamp(25, 80);
                            if !p.trusted_ignored && p.bot_risk_score >= confirm_t {
                                theme::badge_pill(
                                    ui,
                                    &format!("🤖 BOT {}", p.bot_risk_score),
                                    SEV_CRITICAL,
                                );
                            } else if !p.trusted_ignored && p.bot_risk_score >= inv_t {
                                theme::badge_pill(
                                    ui,
                                    &format!("🔍 INVESTIGATE {}", p.bot_risk_score),
                                    SEV_WARNING,
                                );
                            }
                            if let Some(rec) = recommend_moderation_target(p, &snap.settings) {
                                if rec.priority <= 1 {
                                    theme::badge_pill(ui, "KICK REC", SEV_CRITICAL);
                                }
                            }
                        },
                        |ui| {
                            if !p.is_local_player {
                                if !p.trusted_ignored
                                    && p.bot_risk_score >= snap.settings.bot_investigate_threshold
                                    && p.bot_risk_score < snap.settings.bot_raid_action_threshold
                                {
                                    if ui
                                        .small_button("Human / Clear")
                                        .on_hover_text("Mark this user Trusted/Human to clear Investigate warning & alerts")
                                        .clicked()
                                    {
                                        engine.trust_ignore_user(p.user_id.as_deref(), &p.display_name);
                                    }
                                }
                                ui.menu_button(RichText::new("•••").size(10.5).color(TEXT_MUTED), |ui| {
                                    ui.set_min_width(165.0);
                                    if ui.button("AI Background Check").clicked() {
                                        engine.run_account_bg_check(
                                            p.key.clone(),
                                            p.user_id.clone(),
                                            p.display_name.clone(),
                                        );
                                        ui.close_menu();
                                    }
                                    if let Some(uid) = p.user_id.as_deref() {
                                        if ui.button("Refresh API Profile").clicked() {
                                            engine.enrich_player_now(uid.to_string(), p.display_name.clone());
                                            ui.close_menu();
                                        }
                                        if ui.button(if p.is_staff { "Remove Staff Mark" } else { "Mark as Staff" }).clicked() {
                                            let mut next = snap.settings.clone();
                                            if p.is_staff {
                                                next.staff_user_ids.retain(|s| !s.eq_ignore_ascii_case(uid));
                                            } else if !next.staff_user_ids.iter().any(|s| s.eq_ignore_ascii_case(uid)) {
                                                next.staff_user_ids.push(uid.to_string());
                                            }
                                            engine.update_settings(next);
                                            ui.close_menu();
                                        }
                                    }
                                    if p.trusted_ignored {
                                        if ui.button("Remove Trust / Ignore").clicked() {
                                            engine.untrust_user(p.user_id.as_deref(), &p.display_name);
                                            ui.close_menu();
                                        }
                                    } else if ui.button("Trust / Ignore Alerts").clicked() {
                                        engine.trust_ignore_user(p.user_id.as_deref(), &p.display_name);
                                        ui.close_menu();
                                    }
                                });
                            }
                            if ui.small_button("Inspect").clicked() {
                                open_right = true;
                            }
                            if !p.is_local_player {
                                if ui.small_button("Watch").clicked() {
                                    quick_watchlist_upsert(
                                        engine,
                                        p.user_id.as_deref(),
                                        &p.display_name,
                                        snap.instance.location.as_deref(),
                                        false,
                                        "Watch",
                                        "Added via Quick P2 Watch",
                                    );
                                }
                                if theme::danger_button(ui, "P1 Flag").clicked() {
                                    quick_watchlist_upsert(
                                        engine,
                                        p.user_id.as_deref(),
                                        &p.display_name,
                                        snap.instance.location.as_deref(),
                                        true,
                                        "Flagged",
                                        "Manually flagged P1 via Live Roster",
                                    );
                                }
                            }
                        },
                    );
                    if open_left || open_right {
                        *modal = Some(PlayerModalTarget::open_for(p));
                    }
                    if p.age_verified || p.is_vrc_plus || p.is_staff || !p.watchlist_matches.is_empty() {
                        ui.horizontal_wrapped(|ui| {
                            if p.age_verified {
                                theme::badge_pill(ui, "18+", ACCENT_CYAN);
                            }
                            if p.is_vrc_plus {
                                theme::badge_pill(ui, "VRC+", ACCENT_PURPLE);
                            }
                            if p.is_staff {
                                theme::badge_pill(ui, "Staff", ACCENT_CYAN);
                            }
                            for w in &p.watchlist_matches {
                                let wl_txt = if w.entity_type == "avatar" {
                                    format!("👁 P{} AVI: {}", w.priority, w.display_name)
                                } else {
                                    format!("P{} {}", w.priority, w.display_name)
                                };
                                theme::badge_pill(
                                    ui,
                                    &wl_txt,
                                    theme::sev_color(w.severity),
                                );
                            }
                        });
                    }

                // ROW 2: Monospace Meta Line (usr_... • Encounters: N • Avatar: ... by ...)
                ui.horizontal_wrapped(|ui| {
                    if let Some(uid) = &p.user_id {
                        ui.label(
                            RichText::new(mask_str(uid, sm))
                                .monospace()
                                .size(10.5)
                                .color(TEXT_DIM),
                        );
                    }
                    ui.label(
                        RichText::new(format!(
                            "Encounters: {} ({})",
                            p.encounter_count,
                            fmt_duration(p.total_seen_seconds)
                        ))
                        .size(10.5)
                        .color(TEXT_MUTED),
                    );
                    if let Some(av) = &p.current_avatar_name {
                        let author_suffix = p
                            .current_avatar_author
                            .as_deref()
                            .filter(|a| !a.trim().is_empty())
                            .map(|a| format!(" by {}", mask_str(a, sm)))
                            .unwrap_or_default();
                        ui.label(
                            RichText::new(format!("Avatar: {}{}", mask_str(av, sm), author_suffix))
                                .size(10.5)
                                .color(TEXT_MAIN),
                        );
                        if let Some(ref rep) = p.avatar_ai_report {
                            let col = match rep.verdict.as_str() {
                                "CRASHER_RISK" => SEV_CRITICAL,
                                "HEAVY_FX" | "SUSPICIOUS" => SEV_WARNING,
                                "SAFE" => SEV_TRUSTED,
                                _ => ACCENT_BLUE,
                            };
                            let hover = format!(
                                "AI Avatar Report ({} / {})\nVerdict: {}\n{}\n{}",
                                rep.provider,
                                rep.model,
                                rep.verdict,
                                rep.summary,
                                if rep.sources.is_empty() {
                                    String::new()
                                } else {
                                    format!("Sources: {}", rep.sources.join(", "))
                                }
                            );
                            if theme::clickable_badge(ui, &format!("AI Avi: {}", rep.verdict), col, true)
                                .on_hover_text(hover)
                                .clicked()
                            {
                                *modal = Some(PlayerModalTarget::open_for(p));
                            }
                        } else if ui
                            .small_button("AI Check Avi")
                            .on_hover_text("Ask Gemini (with Google Search) what this avatar is & if it is a heavy FX / crasher risk")
                            .clicked()
                        {
                            engine.run_avatar_ai_check(
                                av.clone(),
                                p.current_avatar_author.clone(),
                                p.current_avatar_id.clone(),
                                p.display_name.clone(),
                                p.user_id.clone(),
                                p.last_avatar_size_mb,
                                None,
                            );
                        }
                        let av_watched = crate::ui::helpers::is_avatar_watched(
                            snap,
                            p.current_avatar_id.as_deref(),
                            av,
                        );
                        if theme::pill_toggle_button(
                            ui,
                            if av_watched { "Watching Avi" } else { "+ Watch Avi" },
                            av_watched,
                            ACCENT_PURPLE,
                        )
                        .on_hover_text("Watch this avatar: alert immediately if anyone joins or switches into it")
                        .clicked()
                        {
                            crate::ui::helpers::toggle_watch_avatar(
                                engine,
                                snap,
                                p.current_avatar_id.as_deref(),
                                av,
                                p.current_avatar_author.as_deref(),
                            );
                        }
                        let av_flagged_p1 = crate::ui::avatars::is_avatar_flagged_p1(
                            snap,
                            p.current_avatar_id.as_deref(),
                            av,
                        );
                        if theme::pill_toggle_button(
                            ui,
                            if av_flagged_p1 { "Flagged Avi" } else { "Flag Avi" },
                            av_flagged_p1,
                            SEV_CRITICAL,
                        )
                        .on_hover_text("Flag/unflag this avatar as inappropriate / crasher (P1 Critical)")
                        .clicked()
                        {
                            if av_flagged_p1 {
                                if let Some(w) = crate::ui::avatars::matching_avatar_watchlist(
                                    snap,
                                    p.current_avatar_id.as_deref(),
                                    av,
                                ) {
                                    engine.delete_watchlist(&w.id);
                                }
                            } else {
                                crate::ui::avatars::upsert_avatar_watchlist(
                                    engine,
                                    snap,
                                    p.current_avatar_id.as_deref(),
                                    av,
                                    p.current_avatar_author.as_deref(),
                                    "Crasher",
                                    Severity::Critical,
                                    1,
                                    "",
                                    true,
                                    true,
                                );
                            }
                        }
                        if let Some(ref av_note) = p.recent_avatar_notice {
                            theme::badge_pill(
                                ui,
                                &format!("Avi Note: {}", theme::truncate_ellipsis(av_note, 36)),
                                ACCENT_GOLD,
                            );
                        }
                    }
                    if let Some(ref ap) = p.activity_profile {
                        if !ap.peak_hours.is_empty() {
                            let days_s = if ap.peak_days.is_empty() {
                                String::new()
                            } else {
                                format!("{} ", ap.peak_days.join("/"))
                            };
                            ui.label(
                                RichText::new(format!(
                                    "• Active: {}~{:02}:00 ({}w/{}d)",
                                    days_s, ap.peak_hours[0], ap.distinct_worlds, ap.distinct_days
                                ))
                                .size(10.0)
                                .color(ACCENT_BLUE),
                            );
                        }
                    }
                    if let Some(rep) = p.groups.iter().find(|g| g.is_representing) {
                        ui.label(
                            RichText::new(format!("• Rep: {}", rep.name))
                                .size(10.5)
                                .color(ACCENT_CYAN),
                        );
                    }
                    if let Some(pn) = p.pronouns.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
                        let pn_flag = p.flag_reasons.iter().find(|f| f.code == "pronoun_flagged");
                        let pn_col = pn_flag
                            .map(|f| theme::sev_color(f.severity))
                            .unwrap_or(ACCENT_CYAN);
                        let pn_txt = if pn_flag.is_some() {
                            format!("⚠ Pronouns: {}", theme::truncate_ellipsis(pn, 32))
                        } else {
                            format!("Pronouns: {}", theme::truncate_ellipsis(pn, 28))
                        };
                        theme::badge_pill(ui, &pn_txt, pn_col);
                    }
                    if let Some(st) = p
                        .status_description
                        .as_deref()
                        .map(str::trim)
                        .filter(|s| !s.is_empty())
                    {
                        let st_flag = p.flag_reasons.iter().find(|f| f.code == "status_flagged");
                        let st_col = st_flag
                            .map(|f| theme::sev_color(f.severity))
                            .unwrap_or(TEXT_MUTED);
                        ui.label(
                            RichText::new(format!("• Status: \"{}\"", theme::truncate_ellipsis(st, 56)))
                                .size(10.5)
                                .color(st_col),
                        );
                    }
                });

                // ROW 3: Custom Tag Chips (+ inline Tag picker)
                let eid = p.user_id.as_deref().unwrap_or(&p.key);
                render_entity_tag_chips(
                    ui,
                    &p.entity_tags,
                    &snap.custom_tags,
                    NoteEntityType::User,
                    eid,
                    &p.display_name,
                    engine,
                );

                // ROW 4: Vivid Screenshot-Style Associate Link, Multi-Place & Multi-Person Cluster Pills
                render_associate_and_cluster_pills(ui, &p.associate_links, &p.co_clusters, sm);

                // Multi-Place / Multi-Day Friends & Repeat-Offender Alt Pattern Pills + AI BG Verdict
                if !p.multi_place_links.is_empty() || !p.alt_pattern_matches.is_empty() || p.account_ai_report.is_some() {
                    ui.horizontal_wrapped(|ui| {
                        for mpl in p.multi_place_links.iter().filter(|m| m.distinct_worlds >= 2).take(4) {
                            theme::badge_pill(
                                ui,
                                &format!(
                                    "↔ Multi-Place ({} worlds / {} days) w/ {}",
                                    mpl.distinct_worlds,
                                    mpl.distinct_days,
                                    mask_str(&mpl.other_display_name, sm)
                                ),
                                ACCENT_BLUE,
                            );
                        }
                        for alt in p.alt_pattern_matches.iter().take(3) {
                            let col = if alt.is_flagged_offender {
                                SEV_CRITICAL
                            } else if alt.confidence_level == "Medium" || alt.confidence_level == "High" {
                                SEV_WARNING
                            } else {
                                ACCENT_BLUE
                            };
                            let prefix = if alt.is_flagged_offender {
                                "⚠ Flagged Alt Link"
                            } else {
                                "🔍 Shared Trait"
                            };
                            let full = format!(
                                "{} -> {} ({})",
                                prefix,
                                mask_str(&alt.matched_display_name, sm),
                                alt.reasons.join("; ")
                            );
                            let short = format!(
                                "{} -> {}",
                                prefix,
                                theme::truncate_ellipsis(&mask_str(&alt.matched_display_name, sm), 20)
                            );
                            theme::clickable_badge(ui, &short, col, alt.is_flagged_offender)
                                .on_hover_text(full);
                        }
                        if let Some(ref bg_rep) = p.account_ai_report {
                            let col = match bg_rep.verdict.as_str() {
                                "REPEAT_OFFENDER_PATTERN" => SEV_CRITICAL,
                                "POSSIBLE_ALT" | "SUSPICIOUS" => SEV_WARNING,
                                "SAFE" => SEV_TRUSTED,
                                _ => ACCENT_PURPLE,
                            };
                            let hover = format!(
                                "AI Account Background Check ({} / {})\nVerdict: {}\n{}\nVariants: {}",
                                bg_rep.provider,
                                bg_rep.model,
                                bg_rep.verdict,
                                bg_rep.summary,
                                bg_rep.matched_variants.join(", ")
                            );
                            if theme::clickable_badge(ui, &format!("AI BG: {}", bg_rep.verdict), col, true)
                                .on_hover_text(hover)
                                .clicked()
                            {
                                *modal = Some(PlayerModalTarget::open_for(p));
                            }
                        }
                    });
                }

                // Persistent Note Highlight Line
                if let Some(note_txt) = p.primary_note_text() {
                    ui.horizontal_wrapped(|ui| {
                        theme::badge_pill(ui, "NOTE", ACCENT_CYAN);
                        ui.label(RichText::new(note_txt).size(11.5).color(Color32_NOTE()));
                    });
                }

                // Other verifiable flags (deduplicated against inline Alt Pattern pills above, wrapped safely)
                let extra_flags: Vec<_> = p
                    .flag_reasons
                    .iter()
                    .filter(|f| {
                        !f.code.starts_with("assoc_")
                            && !f.code.starts_with("wl_")
                            && f.code != "multi_account_pattern"
                    })
                    .collect();
                if !extra_flags.is_empty() && !p.trusted_ignored {
                    ui.horizontal_wrapped(|ui| {
                        for f in extra_flags.iter().take(4) {
                            let full = format!("[{}] {}", f.source_basis, f.label);
                            theme::badge_pill(ui, &full, theme::sev_color(f.severity));
                        }
                        if extra_flags.len() > 4 {
                            theme::badge_pill(
                                ui,
                                &format!("+{} more flags (Inspect)", extra_flags.len() - 4),
                                TEXT_MUTED,
                            );
                        }
                    });
                }

                // ROW 5: Screenshot-Style Bottom Expandable Groups + Friends + Relations + Shared Instances Strip
                render_expandable_card_intel(
                    ui,
                    &format!("roster-{}", p.key),
                    &mut state.expanded_cards,
                    &p.display_name,
                    &p.key,
                    p.user_id.as_deref(),
                    p.is_friend,
                    &p.groups,
                    &p.mutual_friends,
                    &p.mutual_groups,
                    &p.associate_links,
                    &p.co_instance_links,
                    &p.co_clusters,
                    None,
                    &snap.custom_tags,
                    sm,
                    engine,
                );
            });
            ui.add_space(4.0);
        }

        if !snap.recent_left.is_empty() {
            ui.add_space(10.0);
            ui.label(
                RichText::new(format!("Recent Departures ({})", snap.recent_left.len()))
                    .strong()
                    .color(TEXT_MUTED),
            );
            egui::ScrollArea::vertical()
                .id_salt("recent_left_roster_scroll")
                .max_height(210.0)
                .show(ui, |ui| {
                    for r in snap.recent_left.iter().take(80) {
                        theme::card_frame().show(ui, |ui| {
                            ui.horizontal_wrapped(|ui| {
                                let left_hl = crate::ui::helpers::mod_hl_tuple(
                                    snap,
                                    r.user_id.as_deref(),
                                    Some(&r.key),
                                    &r.display_name,
                                );
                                if theme::highlighted_username_button(
                                    ui,
                                    &mask_str(&r.display_name, sm),
                                    left_hl,
                                    TEXT_MUTED,
                                    11.5,
                                )
                                .clicked()
                                {
                                    *modal = Some(PlayerModalTarget::open_for(r));
                                }
                                if !r.watchlist_matches.is_empty() {
                                    theme::badge_pill(ui, "WATCHED", SEV_CRITICAL);
                                }
                                if !r.trusted_ignored && r.bot_risk_score >= 45 {
                                    theme::badge_pill(ui, &format!("BOT {}", r.bot_risk_score), SEV_HIGH);
                                }
                                if let Some(d) = r.account_age_days {
                                    if d <= snap.settings.new_account_flag_days.max(1) {
                                        theme::badge_pill(ui, &format!("{}d old", d), SEV_WARNING);
                                    }
                                }
                                if let Some(n) = r.primary_note_text() {
                                    theme::badge_pill(ui, n, ACCENT_CYAN);
                                }
                                if !r.is_local_player {
                                    if ui.small_button("Watch").clicked() {
                                        quick_watchlist_upsert(
                                            engine,
                                            r.user_id.as_deref(),
                                            &r.display_name,
                                            snap.instance.location.as_deref(),
                                            false,
                                            "Watch",
                                            "Added via Recent Departures",
                                        );
                                    }
                                    if theme::danger_button(ui, "P1 Flag").clicked() {
                                        quick_watchlist_upsert(
                                            engine,
                                            r.user_id.as_deref(),
                                            &r.display_name,
                                            snap.instance.location.as_deref(),
                                            true,
                                            "Flagged",
                                            "Flagged P1 via Recent Departures",
                                        );
                                    }
                                }
                                ui.label(
                                    RichText::new(fmt_rel_ago(r.last_seen_at))
                                        .size(10.5)
                                        .color(TEXT_DIM),
                                );
                            });
                        });
                        ui.add_space(2.0);
                    }
                });
        }

        if let Some(mem) = &snap.last_disconnected_instance {
            ui.add_space(10.0);
            let mem_group_id: Option<String> = snap
                .instance
                .active_group_id
                .clone()
                .or_else(|| {
                    mem.location
                        .split("~group(")
                        .nth(1)
                        .and_then(|s| s.split(')').next())
                        .filter(|s| s.starts_with("grp_"))
                        .map(|s| s.to_string())
                });
            let can_mem_group_ban = mem_group_id
                .as_deref()
                .map(|agid| {
                    snap.my_groups
                        .iter()
                        .any(|g| g.id == agid && g.has_perm("group-bans-manage"))
                })
                .unwrap_or(false);
            let q = state.filter_text.trim();
            let q_skel = crate::detection::to_leet_skeleton(q);
            let mem_filtered: Vec<_> = mem
                .players
                .iter()
                .filter(|p| {
                    if state.only_untrusted && (p.trusted_ignored || p.is_friend) {
                        return false;
                    }
                    if state.only_flagged_or_noted
                        && p.note_count() == 0
                        && p.watchlist_matches.is_empty()
                        && p.flag_reasons.is_empty()
                        && p.bot_risk_score < 45
                    {
                        return false;
                    }
                    if q.is_empty() {
                        return true;
                    }
                    let ql = q.to_ascii_lowercase();
                    p.display_name.to_ascii_lowercase().contains(&ql)
                        || p.user_id
                            .as_deref()
                            .map(|u| u.to_ascii_lowercase().contains(&ql))
                            .unwrap_or(false)
                        || (!q_skel.is_empty()
                            && crate::detection::to_leet_skeleton(&p.display_name).contains(&q_skel))
                        || p.current_avatar_name
                            .as_deref()
                            .map(|a| a.to_ascii_lowercase().contains(&ql))
                            .unwrap_or(false)
                        || p.groups.iter().any(|g| g.name.to_ascii_lowercase().contains(&ql))
                })
                .collect();
            let bot_cnt = mem
                .players
                .iter()
                .filter(|p| !p.is_local_player && !p.trusted_ignored && p.bot_risk_score >= 45)
                .count();

            theme::highlighted_card_frame(ACCENT_PURPLE, BG_CARD_ALT).show(ui, |ui| {
                theme::split_header_row(
                    ui,
                    |ui| {
                        let wname = mem.world_name.as_deref().unwrap_or(&mem.world_id);
                        ui.label(
                            RichText::new(format!(
                                "Last Disconnected Instance Memory ({}) — {}",
                                mem.players.len(),
                                mask_str(wname, sm)
                            ))
                            .strong()
                            .color(ACCENT_PURPLE),
                        );
                        theme::badge_pill(
                            ui,
                            if mem.restored_from_db { "RESTORED FROM DB" } else { "DISCONNECTED MEM" },
                            ACCENT_CYAN,
                        );
                        theme::badge_pill(ui, &fmt_rel_ago(mem.ended_at), TEXT_DIM);
                    },
                    |ui| {
                        if ui.small_button("Rejoin Instance").clicked() {
                            engine.rejoin_disconnected_instance();
                        }
                        if bot_cnt > 0 && theme::danger_button(ui, &format!("Flag Bots ({})", bot_cnt)).clicked() {
                            engine.flag_disconnected_lobby_bots();
                        }
                        if ui.small_button("Clear Memory").clicked() {
                            engine.clear_last_disconnected_instance();
                        }
                    },
                );
                ui.label(
                    RichText::new(format!(
                        "Reason: {} · Preserved {} players (showing {}) so you can watchlist, group-ban, or inspect after crash/disconnect.",
                        mem.disconnect_reason,
                        mem.players.len(),
                        mem_filtered.len()
                    ))
                    .size(11.0)
                    .color(TEXT_MUTED),
                );
                ui.add_space(4.0);
                egui::ScrollArea::vertical()
                    .id_salt("disconnected_instance_mem_scroll")
                    .max_height(310.0)
                    .show(ui, |ui| {
                        for p in mem_filtered {
                            theme::card_frame().show(ui, |ui| {
                                ui.horizontal_wrapped(|ui| {
                                    let name_col = if !p.watchlist_matches.is_empty() {
                                        SEV_CRITICAL
                                    } else if !p.trusted_ignored && p.bot_risk_score >= 45 {
                                        SEV_HIGH
                                    } else if p.is_friend {
                                        SEV_TRUSTED
                                    } else {
                                        TEXT_MAIN
                                    };
                                    if ui
                                        .add(
                                            egui::Button::new(
                                                RichText::new(mask_str(&p.display_name, sm))
                                                    .strong()
                                                    .color(name_col),
                                            )
                                            .frame(false),
                                        )
                                        .clicked()
                                    {
                                        *modal = Some(PlayerModalTarget::open_for(p));
                                    }
                                    if p.is_local_player {
                                        theme::badge_pill(ui, "YOU", ACCENT_CYAN);
                                    }
                                    if p.is_friend {
                                        theme::badge_pill(ui, "FRIEND", SEV_TRUSTED);
                                    }
                                    if !p.watchlist_matches.is_empty() {
                                        let p1 = p.watchlist_matches.iter().any(|w| w.priority <= 1);
                                        theme::badge_pill(
                                            ui,
                                            if p1 { "P1 WATCH" } else { "WATCHED" },
                                            SEV_CRITICAL,
                                        );
                                    }
                                    if !p.trusted_ignored && p.bot_risk_score >= 45 {
                                        theme::badge_pill(ui, &format!("BOT {}", p.bot_risk_score), SEV_HIGH);
                                    }
                                    if let Some(d) = p.account_age_days {
                                        if d <= snap.settings.new_account_flag_days.max(1) {
                                            theme::badge_pill(ui, &format!("{}d old", d), SEV_WARNING);
                                        }
                                    }
                                    if let Some(rank) = p.trust_rank.as_deref() {
                                        theme::badge_pill(ui, rank, trust_rank_color(Some(rank)));
                                    }
                                    if let Some(n) = p.primary_note_text() {
                                        theme::badge_pill(ui, n, ACCENT_CYAN);
                                    }
                                });
                                ui.horizontal_wrapped(|ui| {
                                    if let Some(uid) = p.user_id.as_deref() {
                                        ui.label(RichText::new(mask_str(uid, sm)).size(10.0).color(TEXT_DIM));
                                    }
                                    if let Some(avi) = p.current_avatar_name.as_deref() {
                                        ui.label(
                                            RichText::new(format!("Avatar: {}", theme::truncate_ellipsis(avi, 26)))
                                                .size(10.5)
                                                .color(ACCENT_PURPLE),
                                        );
                                    }
                                    if let Some(auth) = p.current_avatar_author.as_deref() {
                                        ui.label(RichText::new(format!("by {}", auth)).size(10.0).color(TEXT_DIM));
                                    }
                                    if !p.groups.is_empty() {
                                        let glbl: Vec<String> = p
                                            .groups
                                            .iter()
                                            .take(3)
                                            .map(|g| {
                                                g.short_code
                                                    .as_deref()
                                                    .map(|sc| format!("{} [{}]", g.name, sc))
                                                    .unwrap_or_else(|| g.name.clone())
                                            })
                                            .collect();
                                        ui.label(
                                            RichText::new(format!("Groups({}): {}", p.groups.len(), glbl.join(", ")))
                                                .size(10.0)
                                                .color(TEXT_DIM),
                                        );
                                    }
                                    if !p.is_local_player {
                                        if ui.small_button("Watch").clicked() {
                                            quick_watchlist_upsert(
                                                engine,
                                                p.user_id.as_deref(),
                                                &p.display_name,
                                                Some(&mem.location),
                                                false,
                                                "Watch",
                                                "Added from Disconnected Instance Memory",
                                            );
                                        }
                                        if theme::danger_button(ui, "P1 Flag").clicked() {
                                            quick_watchlist_upsert(
                                                engine,
                                                p.user_id.as_deref(),
                                                &p.display_name,
                                                Some(&mem.location),
                                                true,
                                                "Flagged",
                                                "Flagged P1 from Disconnected Instance Memory",
                                            );
                                        }
                                        if can_mem_group_ban {
                                            if let (Some(gid), Some(uid)) = (mem_group_id.as_deref(), p.user_id.as_deref()) {
                                                if theme::danger_button(ui, "Group Ban").clicked() {
                                                    engine.ban_group_member(
                                                        gid.to_string(),
                                                        uid.to_string(),
                                                        p.display_name.clone(),
                                                    );
                                                }
                                            }
                                        }
                                        if !p.trusted_ignored && ui.small_button("Trust").clicked() {
                                            engine.trust_ignore_user(p.user_id.as_deref(), &p.display_name);
                                        }
                                    }
                                    if ui.small_button("Inspect").clicked() {
                                        *modal = Some(PlayerModalTarget::open_for(p));
                                    }
                                });
                            });
                            ui.add_space(2.0);
                        }
                    });
            });
        }
    });
}

#[allow(non_snake_case)]
fn Color32_NOTE() -> egui::Color32 {
    egui::Color32::from_rgb(207, 250, 254)
}

fn render_groups_tab(
    ui: &mut Ui,
    state: &mut RosterViewState,
    snap: &Snapshot,
    engine: &SentinelEngine,
    modal: &mut Option<PlayerModalTarget>,
    sm: bool,
) {
    let my_group_ids: HashSet<String> = snap
        .my_groups
        .iter()
        .map(|g| g.id.to_ascii_lowercase())
        .collect();

    ui.horizontal_wrapped(|ui| {
        ui.add(
            egui::TextEdit::singleline(&mut state.group_filter)
                .desired_width(240.0)
                .hint_text("Filter by group name, grp_ ID, or player..."),
        );
        for (idx, lbl) in [
            (0u8, format!("By Group ({})", snap.instance_groups.len())),
            (1u8, "Groups in Common (Users)".to_string()),
            (2u8, "By Player (List All Groups)".to_string()),
        ] {
            if theme::pill_toggle_button(ui, &lbl, state.group_subview == idx, ACCENT_CYAN).clicked() {
                state.group_subview = idx;
            }
        }
        if snap.auth.status == crate::models::AuthStatus::Authenticated {
            if ui.button("Scan Lobby Players' Groups Now").clicked() {
                engine.scan_lobby_profiles();
            }
        }
    });
    ui.add_space(6.0);

    // Split lobby into Flagged vs Non-Flagged Group Representation + Cards
    let active_gid = snap.instance.active_group_id.as_deref();
    if let Some(gid) = active_gid {
        let in_group: Vec<_> = snap
            .players
            .iter()
            .filter(|p| p.groups.iter().any(|g| g.id == gid))
            .collect();
        let not_in_group: Vec<_> = snap
            .players
            .iter()
            .filter(|p| p.api_enriched && !p.groups.iter().any(|g| g.id == gid))
            .collect();
        theme::highlighted_card_frame(ACCENT_CYAN, BG_CARD_ALT).show(ui, |ui| {
            ui.label(
                RichText::new(format!("Active Instance Group Audit ({})", gid))
                    .strong()
                    .color(ACCENT_CYAN),
            );
            ui.columns(2, |cols| {
                cols[0].label(
                    RichText::new(format!("In Group ({})", in_group.len()))
                        .strong()
                        .color(SEV_TRUSTED),
                );
                for p in &in_group {
                    if cols[0].small_button(mask_str(&p.display_name, sm)).clicked() {
                        *modal = Some(PlayerModalTarget::open_for(p));
                    }
                }
                cols[1].label(
                    RichText::new(format!("Not in Group / Visitors ({})", not_in_group.len()))
                        .strong()
                        .color(SEV_WARNING),
                );
                for p in &not_in_group {
                    if cols[1].small_button(mask_str(&p.display_name, sm)).clicked() {
                        *modal = Some(PlayerModalTarget::open_for(p));
                    }
                }
            });
        });
        ui.add_space(6.0);
    }

    let q = state.group_filter.trim().to_ascii_lowercase();
    if state.group_subview == 1 {
        // List out every user-to-user & user-to-you group overlap explicitly!
        egui::ScrollArea::vertical().id_salt("common_groups_scroll").show(ui, |ui| {
            let mut rows: Vec<(String, String, Vec<String>, bool, usize)> = Vec::new();
            // 1. Groups in common with YOU
            for p in &snap.players {
                if p.is_local_player {
                    continue;
                }
                let common_you: Vec<String> = if !p.mutual_groups.is_empty() {
                    p.mutual_groups.iter().map(|m| m.name.clone()).collect()
                } else {
                    p.groups
                        .iter()
                        .filter(|g| my_group_ids.contains(&g.id.to_ascii_lowercase()))
                        .map(|g| g.name.clone())
                        .collect()
                };
                if !common_you.is_empty() {
                    rows.push((
                        p.display_name.clone(),
                        "YOU".to_string(),
                        common_you,
                        !p.watchlist_matches.is_empty(),
                        0,
                    ));
                }
            }
            // 2. Groups in common with other players currently in the lobby
            for i in 0..snap.players.len() {
                let pa = &snap.players[i];
                if pa.is_local_player || pa.groups.is_empty() {
                    continue;
                }
                let a_ids: HashSet<String> = pa.groups.iter().map(|g| g.id.to_ascii_lowercase()).collect();
                for pb in snap.players.iter().skip(i + 1) {
                    if pb.is_local_player || pb.groups.is_empty() {
                        continue;
                    }
                    let shared: Vec<String> = pb
                        .groups
                        .iter()
                        .filter(|g| a_ids.contains(&g.id.to_ascii_lowercase()))
                        .map(|g| {
                            g.short_code
                                .as_deref()
                                .filter(|sc| !sc.trim().is_empty())
                                .map(|sc| format!("{} [{}]", g.name, sc.trim()))
                                .unwrap_or_else(|| g.name.clone())
                        })
                        .collect();
                    if !shared.is_empty() {
                        let flagged = !pa.watchlist_matches.is_empty() || !pb.watchlist_matches.is_empty();
                        rows.push((
                            pa.display_name.clone(),
                            pb.display_name.clone(),
                            shared,
                            flagged,
                            1,
                        ));
                    }
                }
                // 3. Groups in common with Watchlisted / Offline associates
                for link in &pa.associate_links {
                    if (link.relation_type == "shared_group" || link.relation_type == "shared_mutual_group")
                        && !link.shared_items.is_empty()
                    {
                        rows.push((
                            pa.display_name.clone(),
                            link.target_display_name.clone(),
                            link.shared_items.clone(),
                            true,
                            0,
                        ));
                    }
                }
            }
            rows.sort_by(|a, b| b.3.cmp(&a.3).then_with(|| a.4.cmp(&b.4)).then_with(|| b.2.len().cmp(&a.2.len())));

            let mut any = false;
            for (u1, u2, shared, flagged, _) in rows {
                if !q.is_empty()
                    && !u1.to_ascii_lowercase().contains(&q)
                    && !u2.to_ascii_lowercase().contains(&q)
                    && !shared.iter().any(|g| g.to_ascii_lowercase().contains(&q))
                {
                    continue;
                }
                any = true;
                theme::highlighted_card_frame(if flagged { SEV_HIGH } else { ACCENT_BLUE }, BG_CARD).show(ui, |ui| {
                    ui.set_max_width(ui.available_width());
                    ui.horizontal_wrapped(|ui| {
                        theme::badge_pill(
                            ui,
                            &format!("{} in common", shared.len()),
                            if flagged { SEV_HIGH } else { ACCENT_CYAN },
                        );
                        ui.label(
                            RichText::new(format!(
                                "{}  ↔  {}:",
                                mask_str(&u1, sm),
                                if u2 == "YOU" { "YOU".to_string() } else { mask_str(&u2, sm) }
                            ))
                            .strong()
                            .color(TEXT_MAIN),
                        );
                        for gname in &shared {
                            theme::badge_pill(ui, gname, ACCENT_BLUE);
                        }
                    });
                });
                ui.add_space(3.0);
            }
            if !any {
                theme::card_frame().show(ui, |ui| {
                    ui.label(RichText::new("No common groups found between cached lobby users yet.").color(TEXT_DIM));
                });
            }
        });
        return;
    }

    if state.group_subview == 2 {
        // List every user in the lobby and list out all groups they belong to!
        egui::ScrollArea::vertical().id_salt("player_groups_list_scroll").show(ui, |ui| {
            let mut shown = false;
            for p in &snap.players {
                if p.groups.is_empty() {
                    continue;
                }
                let matches_q = q.is_empty()
                    || p.display_name.to_ascii_lowercase().contains(&q)
                    || p.groups
                        .iter()
                        .any(|g| g.name.to_ascii_lowercase().contains(&q) || g.id.to_ascii_lowercase().contains(&q));
                if !matches_q {
                    continue;
                }
                shown = true;
                theme::card_frame().show(ui, |ui| {
                    ui.set_max_width(ui.available_width());
                    ui.horizontal_wrapped(|ui| {
                        let pg_hl = crate::ui::helpers::mod_hl_tuple(
                            snap,
                            p.user_id.as_deref(),
                            Some(&p.key),
                            &p.display_name,
                        );
                        if theme::highlighted_username_button(
                            ui,
                            &mask_str(&p.display_name, sm),
                            pg_hl,
                            TEXT_MAIN,
                            12.0,
                        )
                        .clicked()
                        {
                            *modal = Some(PlayerModalTarget::open_for(p));
                        }
                        theme::badge_pill(ui, &format!("{} groups", p.groups.len()), ACCENT_CYAN);
                        if !p.mutual_groups.is_empty() {
                            theme::badge_pill(
                                ui,
                                &format!("{} common w/ you", p.mutual_groups.len()),
                                ACCENT_BLUE,
                            );
                        }
                    });
                    ui.horizontal_wrapped(|ui| {
                        for g in &p.groups {
                            crate::ui::helpers::render_group_pill_with_menu(
                                ui,
                                g,
                                &snap.custom_tags,
                                &p.display_name,
                                engine,
                            );
                        }
                    });
                });
                ui.add_space(3.0);
            }
            if !shown {
                theme::card_frame().show(ui, |ui| {
                    ui.label(RichText::new("No player groups cached yet — click 'Scan Lobby Players' Groups Now' while signed in.").color(TEXT_DIM));
                });
            }
        });
        return;
    }

    egui::ScrollArea::vertical().id_salt("lobby_groups_scroll").show(ui, |ui| {
        if snap.instance_groups.is_empty() {
            theme::card_frame().show(ui, |ui| {
                ui.label(RichText::new("No lobby groups scanned yet.").color(TEXT_DIM));
                ui.label(
                    RichText::new(
                        "Sign in on 'Group Ops & Scanner' and click 'Scan Lobby Profiles' (or leave Auto-Scan enabled) to fetch group rosters of players in your lobby.",
                    )
                    .size(11.0)
                    .color(TEXT_MUTED),
                );
            });
            return;
        }
        for gd in &snap.instance_groups {
            if !q.is_empty()
                && !gd.name.to_ascii_lowercase().contains(&q)
                && !gd.group_id.to_ascii_lowercase().contains(&q)
                && !gd.members_in_instance.iter().any(|m| m.display_name.to_ascii_lowercase().contains(&q))
            {
                continue;
            }
            let in_common_with_you = my_group_ids.contains(&gd.group_id.to_ascii_lowercase());
            let border = gd
                .watchlist_match
                .as_ref()
                .map(|w| theme::sev_color(w.severity))
                .unwrap_or_else(|| {
                    if in_common_with_you {
                        ACCENT_BLUE
                    } else {
                        crate::theme::BORDER_CRISP
                    }
                });
            theme::highlighted_card_frame(border, BG_CARD).show(ui, |ui| {
                ui.set_max_width(ui.available_width());
                theme::split_header_row(
                    ui,
                    |ui| {
                        ui.label(RichText::new(theme::truncate_ellipsis(&gd.name, 34)).strong().color(TEXT_MAIN));
                        if let Some(sc) = &gd.short_code {
                            theme::badge_pill(ui, sc, ACCENT_BLUE);
                        }
                        if in_common_with_you {
                            theme::badge_pill(ui, "✓ COMMON W/ YOU", ACCENT_BLUE);
                        }
                        theme::badge_pill(
                            ui,
                            &format!("{} here", gd.members_in_instance.len()),
                            ACCENT_CYAN,
                        );
                        if gd.members_in_instance.len() >= 2 {
                            theme::badge_pill(ui, "SHARED IN LOBBY", ACCENT_PURPLE);
                        }
                        if let Some(wl) = &gd.watchlist_match {
                            theme::badge_pill(
                                ui,
                                &format!("WL P{}", wl.priority),
                                theme::sev_color(wl.severity),
                            );
                        }
                    },
                    |ui| {
                        ui.menu_button("Tag All", |ui| {
                            for ct in &snap.custom_tags {
                                let col = theme::parse_hex_color(&ct.color, ACCENT_CYAN);
                                if ui.button(RichText::new(&ct.name).color(col)).clicked() {
                                    engine.bulk_tag_group_members(&gd.group_id, &gd.name, &ct.name, &ct.color);
                                    ui.close_menu();
                                }
                            }
                        });
                        if ui.small_button("Watch All").clicked() {
                            engine.bulk_watchlist_group_members(
                                &gd.group_id,
                                &gd.name,
                                2,
                                Severity::High,
                                "GroupWatch",
                            );
                        }
                        if gd.watchlist_match.is_none() {
                            if ui.small_button("+ Watch Group").clicked() {
                                engine.upsert_watchlist(WatchlistEntry {
                                    id: format!("wl-group-{}", gd.group_id),
                                    entity_type: "group".to_string(),
                                    target_value: gd.group_id.clone(),
                                    display_name: gd.name.clone(),
                                    severity: Severity::High,
                                    priority: 2,
                                    tags: vec!["FlaggedGroup".to_string()],
                                    notes: "Flagged from Lobby Group Scan".to_string(),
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
                                });
                            }
                        }
                        if ui.small_button("+ Note").clicked() {
                            engine.save_note(
                                None,
                                NoteEntityType::Group,
                                &gd.group_id,
                                &gd.name,
                                "Group",
                                Severity::Info,
                                &format!("Observed {} member(s) in {}", gd.members_in_instance.len(), snap.instance.world_name.as_deref().unwrap_or("instance")),
                                true,
                                true,
                            );
                        }
                    },
                );

                render_entity_tag_chips(
                    ui,
                    &gd.tags,
                    &snap.custom_tags,
                    NoteEntityType::Group,
                    &gd.group_id,
                    &gd.name,
                    engine,
                );

                if !gd.note.is_empty() {
                    ui.label(RichText::new(format!("Group Note: {}", gd.note)).size(11.0).color(ACCENT_CYAN));
                }

                ui.horizontal_wrapped(|ui| {
                    for m in &gd.members_in_instance {
                        let m_hl = crate::ui::helpers::mod_hl_tuple(
                            snap,
                            m.user_id.as_deref(),
                            Some(&m.user_key),
                            &m.display_name,
                        );
                        let col = if let Some((_, hl_col, _)) = m_hl {
                            hl_col
                        } else if m.flagged {
                            SEV_HIGH
                        } else if m.is_representing {
                            ACCENT_CYAN
                        } else {
                            TEXT_MUTED
                        };
                        if theme::highlighted_username_button(
                            ui,
                            &mask_str(&m.display_name, sm),
                            m_hl,
                            col,
                            10.8,
                        )
                        .on_hover_text(if m.is_representing { "Representing this group" } else { "Member" })
                        .clicked()
                        {
                            if let Some(lp) = snap
                                .players
                                .iter()
                                .find(|p| p.key == m.user_key)
                                .or_else(|| snap.recent_left.iter().find(|p| p.key == m.user_key))
                                .or_else(|| {
                                    snap.last_disconnected_instance
                                        .as_ref()
                                        .and_then(|mem| mem.players.iter().find(|p| p.key == m.user_key))
                                })
                            {
                                *modal = Some(PlayerModalTarget::open_for(lp));
                            } else {
                                *modal = Some(PlayerModalTarget::open_basic(
                                    m.user_key.clone(),
                                    m.user_id.clone(),
                                    m.display_name.clone(),
                                ));
                            }
                        }
                        let _ = col;
                    }
                });
            });
            ui.add_space(4.0);
        }
    });
}

fn render_associates_tab(
    ui: &mut Ui,
    snap: &Snapshot,
    modal: &mut Option<PlayerModalTarget>,
    sm: bool,
) {
    egui::ScrollArea::vertical().id_salt("lobby_assoc_scroll").show(ui, |ui| {
        let linked: Vec<_> = snap
            .players
            .iter()
            .filter(|p| !p.associate_links.is_empty())
            .collect();
        if linked.is_empty() {
            theme::card_frame().show(ui, |ui| {
                ui.label(
                    RichText::new("No lobby players currently linked to Watchlist targets.")
                        .color(TEXT_DIM),
                );
                ui.label(
                    RichText::new(
                        "Matches appear automatically from mutual friends, mutual groups, shared small groups (<500 members), and repeated co-instance history.",
                    )
                    .size(11.0)
                    .color(TEXT_MUTED),
                );
            });
            return;
        }
        for p in linked {
            theme::highlighted_card_frame(ACCENT_PURPLE, BG_CARD_ALT).show(ui, |ui| {
                ui.horizontal(|ui| {
                    if ui
                        .add(
                            egui::Button::new(
                                RichText::new(mask_str(&p.display_name, sm))
                                    .strong()
                                    .color(TEXT_MAIN),
                            )
                            .frame(false),
                        )
                        .clicked()
                    {
                        *modal = Some(PlayerModalTarget::open_for(p));
                    }
                    theme::badge_pill(
                        ui,
                        &format!("{} connections", p.associate_links.len()),
                        ACCENT_PURPLE,
                    );
                });
                for link in &p.associate_links {
                    ui.horizontal_wrapped(|ui| {
                        theme::badge_pill(ui, &link.relation_type, theme::sev_color(link.severity));
                        ui.label(
                            RichText::new(format!(
                                "-> {} ({})",
                                mask_str(&link.target_display_name, sm),
                                link.detail
                            ))
                            .size(11.5)
                            .color(TEXT_MAIN),
                        );
                    });
                }
            });
            ui.add_space(4.0);
        }
    });
}

fn render_telemetry_tab(ui: &mut Ui, snap: &Snapshot, sm: bool) {
    egui::ScrollArea::vertical().id_salt("raw_tel_scroll").show(ui, |ui| {
        for t in &snap.recent_telemetry {
            ui.horizontal_wrapped(|ui| {
                ui.label(RichText::new(fmt_ts_short(t.timestamp)).size(10.5).color(TEXT_DIM));
                theme::badge_pill(ui, &t.event_type, theme::sev_color(t.severity));
                let summary = if sm {
                    mask_str(&t.summary, false)
                } else {
                    t.summary.clone()
                };
                ui.label(RichText::new(summary).size(11.0).color(TEXT_MAIN));
            });
        }
    });
}
