use crate::engine::{SentinelEngine, Snapshot};
use crate::models::{AuthStatus, NoteEntityType, Severity, WatchlistEntry};
use crate::theme::{
    self, ACCENT_BLUE, ACCENT_CYAN, ACCENT_PURPLE, BG_CARD, BG_CARD_ALT, SEV_CRITICAL, SEV_HIGH,
    SEV_TRUSTED, SEV_WARNING, TEXT_DIM, TEXT_MAIN, TEXT_MUTED,
};
use crate::ui::helpers::{mask_str, PlayerModalTarget};
use egui::{RichText, Ui};

pub struct GroupsViewState {
    pub subtab: u8, // 0=Scanner & Roster, 1=Audit & Bans & Announce, 2=Directory Search, 3=Guards & Policies
    pub username: String,
    pub password: String,
    pub twofa_code: String,
    pub selected_2fa_method: String,
    pub member_scan_limit: usize,
    pub group_search_q: String,
    pub announce_title: String,
    pub announce_body: String,
    pub announce_notify: bool,
    pub ban_user_id_input: String,
    pub world_guard_add: String,
    pub audit_filter: String,
    pub autoban_gid_input: String,
}

impl Default for GroupsViewState {
    fn default() -> Self {
        Self {
            subtab: 0,
            username: String::new(),
            password: String::new(),
            twofa_code: String::new(),
            selected_2fa_method: "totp".to_string(),
            member_scan_limit: 200,
            group_search_q: String::new(),
            announce_title: String::new(),
            announce_body: String::new(),
            announce_notify: false,
            ban_user_id_input: String::new(),
            world_guard_add: String::new(),
            audit_filter: String::new(),
            autoban_gid_input: String::new(),
        }
    }
}

pub fn render(
    ui: &mut Ui,
    state: &mut GroupsViewState,
    snap: &Snapshot,
    engine: &SentinelEngine,
    modal: &mut Option<PlayerModalTarget>,
) {
    let sm = snap.settings.streamer_mode_enabled;

    // Auth Panel / Account Header
    theme::card_frame().show(ui, |ui| {
        ui.set_max_width(ui.available_width());
        match snap.auth.status {
            AuthStatus::Authenticated => {
                theme::split_header_row(
                    ui,
                    |ui| {
                        theme::badge_pill(ui, "Signed In", SEV_TRUSTED);
                        ui.label(
                            RichText::new(theme::truncate_ellipsis(
                                &mask_str(snap.auth.display_name.as_deref().unwrap_or("User"), sm),
                                24,
                            ))
                            .strong()
                            .color(TEXT_MAIN),
                        );
                        if snap.auth.is_vrc_plus {
                            theme::badge_pill(ui, "VRC+", ACCENT_PURPLE);
                        }
                        theme::badge_pill(
                            ui,
                            if snap.api_offline_mode {
                                "Local Only"
                            } else if snap.auth.pipeline_connected {
                                "Pipeline LIVE"
                            } else {
                                "Pipeline Idle"
                            },
                            if snap.api_offline_mode {
                                SEV_WARNING
                            } else if snap.auth.pipeline_connected {
                                ACCENT_CYAN
                            } else {
                                SEV_WARNING
                            },
                        );
                    },
                    |ui| {
                        if theme::danger_button(ui, "Sign Out").clicked() {
                            engine.logout();
                        }
                        if !snap.api_offline_mode && ui.small_button("Sync Group").clicked() {
                            engine.sync_group_intel(snap.settings.selected_group_id.clone());
                        }
                    },
                );
            }
            AuthStatus::Requires2FA => {
                if !snap.auth.two_factor_methods.is_empty()
                    && !snap
                        .auth
                        .two_factor_methods
                        .iter()
                        .any(|m| m.eq_ignore_ascii_case(&state.selected_2fa_method))
                {
                    state.selected_2fa_method = snap.auth.two_factor_methods[0].clone();
                }
                ui.label(RichText::new("VRChat Two-Factor Authentication Required").strong().color(SEV_WARNING));
                if let Some(err) = &snap.auth.error {
                    ui.label(RichText::new(err).size(11.0).color(SEV_CRITICAL));
                }
                ui.horizontal(|ui| {
                    for m in &snap.auth.two_factor_methods {
                        if theme::pill_toggle_button(ui, m, state.selected_2fa_method.eq_ignore_ascii_case(m), ACCENT_CYAN).clicked() {
                            state.selected_2fa_method = m.clone();
                        }
                    }
                });
                ui.horizontal(|ui| {
                    let resp = ui.add(egui::TextEdit::singleline(&mut state.twofa_code).desired_width(140.0).hint_text("6-digit 2FA / Email code"));
                    let enter = resp.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
                    if (ui.button("Verify 2FA").clicked() || enter) && !state.twofa_code.trim().is_empty() {
                        engine.verify_2fa(state.selected_2fa_method.clone(), state.twofa_code.trim().to_string());
                        state.twofa_code.clear();
                    }
                    if ui.small_button("Sign Out / Retry").clicked() {
                        engine.logout();
                    }
                });
            }
            _ => {
                ui.horizontal_wrapped(|ui| {
                    ui.label(RichText::new("Connect Official VRChat API Session (Encrypted via Windows DPAPI)").strong().color(ACCENT_CYAN));
                    if ui.small_button("Sign In via VRChat.com Browser").clicked() {
                        engine.start_device_login();
                    }
                });
                if let Some(dev) = &snap.device_login {
                    ui.horizontal(|ui| {
                        ui.label(RichText::new(format!("Browser approval code: {}", dev.user_code)).strong().color(ACCENT_CYAN));
                        if ui.small_button("Open Link").clicked() {
                            crate::win32::open_external_url(&dev.verification_url);
                        }
                        if ui.small_button("Cancel").clicked() {
                            engine.cancel_device_login();
                        }
                    });
                }
                if let Some(ds) = &snap.device_login_status {
                    ui.label(RichText::new(ds).size(11.0).color(SEV_WARNING));
                }
                ui.label(
                    RichText::new("Unlocks live group scanning, mutuals/groups profile intel, friend locations, group audit logs, moderation actions, and VRC+ persona presets.")
                        .size(11.0)
                        .color(TEXT_MUTED),
                );
                if let Some(err) = &snap.auth.error {
                    ui.label(RichText::new(err).size(11.0).color(SEV_HIGH));
                }
                ui.horizontal_wrapped(|ui| {
                    ui.add(egui::TextEdit::singleline(&mut state.username).desired_width(180.0).hint_text("VRChat username / email"));
                    ui.add(egui::TextEdit::singleline(&mut state.password).password(true).desired_width(180.0).hint_text("Password"));
                    if ui.button("Sign In").clicked() && !state.username.trim().is_empty() && !state.password.is_empty() {
                        engine.login(state.username.trim().to_string(), state.password.clone());
                        state.password.clear();
                    }
                });
            }
        }
    });

    ui.add_space(6.0);

    // Subtab Row
    ui.horizontal_wrapped(|ui| {
        for (idx, lbl) in [
            (0u8, "Managed Groups & Member Scanner"),
            (1u8, &format!("Audit Logs ({}) & Bans ({})", snap.selected_group_audits.len(), snap.selected_group_bans.len())),
            (2u8, "Group Directory Search"),
            (3u8, "18+ / World / Auto-Ban Guards"),
        ] {
            if theme::pill_toggle_button(ui, lbl, state.subtab == idx, ACCENT_CYAN).clicked() {
                state.subtab = idx;
            }
        }
    });
    ui.add_space(6.0);

    // Selected Managed Group Selector Bar
    if !snap.my_groups.is_empty() {
        ui.horizontal_wrapped(|ui| {
            ui.label(RichText::new("Active Group:").color(TEXT_MUTED));
            for g in &snap.my_groups {
                let sel = snap.settings.selected_group_id == g.id;
                if theme::pill_toggle_button(
                    ui,
                    &format!("{} ({})", g.name, g.short_code.as_deref().unwrap_or("")),
                    sel,
                    ACCENT_BLUE,
                )
                .clicked()
                {
                    let mut next = snap.settings.clone();
                    next.selected_group_id = g.id.clone();
                    engine.update_settings(next);
                    engine.sync_group_intel(g.id.clone());
                }
            }
        });
        ui.add_space(4.0);
    }

    match state.subtab {
        0 => render_scanner_tab(ui, state, snap, engine, modal, sm),
        1 => render_audit_bans_tab(ui, state, snap, engine, modal, sm),
        2 => render_directory_search_tab(ui, state, snap, engine),
        _ => render_guards_tab(ui, state, snap, engine),
    }
}

fn render_scanner_tab(
    ui: &mut Ui,
    state: &mut GroupsViewState,
    snap: &Snapshot,
    engine: &SentinelEngine,
    modal: &mut Option<PlayerModalTarget>,
    sm: bool,
) {
    let active_gid = snap.settings.selected_group_id.clone();
    let active_group = snap.my_groups.iter().find(|g| g.id == active_gid);

    ui.columns(2, |cols| {
        // Left: Role/Permissions + Instances + Member Scanner Controls
        {
            let ui = &mut cols[0];
            if let Some(ag) = active_group {
                theme::card_frame().show(ui, |ui| {
                    ui.horizontal(|ui| {
                        ui.label(RichText::new(&ag.name).size(14.5).strong().color(TEXT_MAIN));
                        if ag.is_owner {
                            theme::badge_pill(ui, "OWNER", ACCENT_PURPLE);
                        }
                        if let Some(mc) = ag.member_count {
                            theme::badge_pill(ui, &format!("{} members", mc), ACCENT_CYAN);
                        }
                        if let Some(ref js) = ag.join_state {
                            let jcol = if js == "open" { SEV_WARNING } else { SEV_TRUSTED };
                            theme::badge_pill(ui, &format!("Join: {}", js.to_uppercase()), jcol);
                        }
                    });
                    ui.horizontal_wrapped(|ui| {
                        ui.label(RichText::new("Roles:").size(11.0).color(TEXT_DIM));
                        for r in &ag.my_role_names {
                            theme::badge_pill(ui, r, ACCENT_BLUE);
                        }
                    });
                    if ag.has_perm("group-data-manage") {
                        ui.add_space(3.0);
                        ui.horizontal_wrapped(|ui| {
                            ui.label(RichText::new("Group Gate:").size(11.0).color(TEXT_MUTED));
                            if ui.small_button("Lock -> Request").on_hover_text("Require moderator approval to join group").clicked() {
                                engine.set_group_join_state(ag.id.clone(), "request".to_string());
                            }
                            if ui.small_button("Invite-Only").clicked() {
                                engine.set_group_join_state(ag.id.clone(), "invite".to_string());
                            }
                            if ui.small_button("Set Open").clicked() {
                                engine.set_group_join_state(ag.id.clone(), "open".to_string());
                            }
                        });
                    }
                    ui.add_space(4.0);
                    ui.horizontal_wrapped(|ui| {
                        ui.label("Scan Limit:");
                        for cnt in [100usize, 200, 400] {
                            if theme::pill_toggle_button(ui, &cnt.to_string(), state.member_scan_limit == cnt, ACCENT_CYAN).clicked() {
                                state.member_scan_limit = cnt;
                            }
                        }
                        if ui.button("Scan Group Members").clicked() {
                            engine.scan_group_members(ag.id.clone(), state.member_scan_limit);
                        }
                        ui.menu_button("Tag ALL Members ->", |ui| {
                            for ct in &snap.custom_tags {
                                let col = theme::parse_hex_color(&ct.color, ACCENT_CYAN);
                                if ui.button(RichText::new(&ct.name).color(col)).clicked() {
                                    engine.bulk_tag_group_members(&ag.id, &ag.name, &ct.name, &ct.color);
                                    ui.close_menu();
                                }
                            }
                        });
                        if ui.small_button("Watchlist ALL Members (P2)").clicked() {
                            engine.bulk_watchlist_group_members(
                                &ag.id,
                                &ag.name,
                                2,
                                Severity::High,
                                "GroupWatch",
                            );
                        }
                    });
                    if let Some(st) = &snap.group_scan_status {
                        ui.label(RichText::new(st).size(11.0).color(ACCENT_CYAN));
                    }
                });
            } else {
                theme::card_frame().show(ui, |ui| {
                    ui.label(RichText::new("Select or sign in to view your Managed VRChat Groups.").color(TEXT_DIM));
                });
            }

            ui.add_space(6.0);
            ui.label(
                RichText::new(format!("Active Group Instances ({})", snap.selected_group_instances.len()))
                    .strong()
                    .color(ACCENT_CYAN),
            );
            egui::ScrollArea::vertical().id_salt("grp_inst_scroll").show(ui, |ui| {
                for inst in &snap.selected_group_instances {
                    theme::card_frame().show(ui, |ui| {
                        ui.horizontal(|ui| {
                            ui.label(
                                RichText::new(inst.world_name.as_deref().unwrap_or(&inst.world_id))
                                    .strong()
                                    .color(TEXT_MAIN),
                            );
                            if inst.age_gate {
                                theme::badge_pill(ui, "18+ Gate", ACCENT_CYAN);
                            }
                            if let Some(uc) = inst.user_count {
                                theme::badge_pill(ui, &format!("{} players", uc), ACCENT_BLUE);
                            }
                            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                if theme::danger_button(ui, "Close").clicked() {
                                    engine.close_instance(inst.world_id.clone(), inst.instance_id.clone());
                                }
                                if ui.small_button("Self-Invite").clicked() {
                                    engine.self_invite(inst.world_id.clone(), inst.instance_id.clone());
                                }
                            });
                        });
                        ui.label(RichText::new(&inst.location).size(10.0).color(TEXT_DIM));
                    });
                    ui.add_space(3.0);
                }
            });

            if let Some(ag) = active_group {
                ui.add_space(6.0);
                let live_or_mem: &[crate::models::LivePlayer] = if !snap.players.is_empty() {
                    &snap.players
                } else if let Some(ref mem) = snap.last_disconnected_instance {
                    &mem.players
                } else {
                    &[]
                };
                let wave_ban_targets: Vec<(String, String)> = live_or_mem
                    .iter()
                    .filter(|p| {
                        !p.is_local_player
                            && !p.is_friend
                            && !p.trusted_ignored
                            && (p.bot_lead_score >= 55 || p.bot_risk_score >= 45)
                    })
                    .filter_map(|p| p.user_id.as_ref().map(|u| (u.clone(), p.display_name.clone())))
                    .collect();

                theme::highlighted_card_frame(SEV_CRITICAL, BG_CARD_ALT).show(ui, |ui| {
                    ui.label(RichText::new("One-Motion Raid Defense & Purge").strong().color(SEV_CRITICAL));
                    ui.horizontal_wrapped(|ui| {
                        if ag.has_perm("group-bans-manage") && !wave_ban_targets.is_empty() {
                            if theme::danger_button(
                                ui,
                                &format!("Ban Wave + Lead ({})", wave_ban_targets.len()),
                            )
                            .on_hover_text("Rate-safe batch Group Ban for all suspected wave bots & lead anchor in lobby")
                            .clicked()
                            {
                                engine.batch_ban_group_members(ag.id.clone(), wave_ban_targets.clone());
                            }
                        }
                        if ui.small_button("Copy Raid Evidence (vrch.at)").clicked() {
                            let report = engine.export_raid_evidence_markdown();
                            ui.ctx().copy_text(report);
                            engine.set_status_message("Copied raid/moderation evidence markdown to clipboard!".to_string());
                        }
                    });
                    if ag.has_perm("group-instance-manage") {
                        if let Some(ref wid) = snap.instance.world_id {
                            if theme::danger_button(ui, "Close & Reopen Safe 18+ Group+ Lobby")
                                .on_hover_text("Locks group -> request, hard-closes compromised instance, opens 18+ Group+ replacement & self-invites")
                                .clicked()
                            {
                                engine.emergency_close_and_reopen_safe_instance(
                                    ag.id.clone(),
                                    wid.clone(),
                                    snap.instance.instance_id.clone(),
                                    "plus".to_string(),
                                    "us".to_string(),
                                    true,
                                    ag.has_perm("group-data-manage"),
                                    ag.has_perm("group-announcement-manage") || ag.is_owner,
                                );
                            }
                        }
                    }
                    ui.separator();
                    ui.horizontal(|ui| {
                        ui.label(RichText::new(format!("Pending Join Requests ({})", snap.selected_group_requests.len())).size(11.0).strong().color(ACCENT_CYAN));
                        if ui.small_button("Screen Join Requests").clicked() {
                            engine.refresh_group_join_requests(ag.id.clone());
                        }
                        let sus_reqs: Vec<(String, String)> = snap
                            .selected_group_requests
                            .iter()
                            .filter(|r| r.is_suspect_bot)
                            .map(|r| (r.user_id.clone(), r.display_name.clone()))
                            .collect();
                        if !sus_reqs.is_empty() && theme::danger_button(ui, &format!("Deny Suspects ({})", sus_reqs.len())).clicked() {
                            engine.respond_group_join_requests_batch(ag.id.clone(), sus_reqs, false);
                        }
                    });
                    for req in snap.selected_group_requests.iter().take(6) {
                        ui.horizontal_wrapped(|ui| {
                            let col = if req.is_suspect_bot { SEV_HIGH } else { TEXT_MAIN };
                            ui.label(RichText::new(mask_str(&req.display_name, sm)).size(10.5).color(col));
                            theme::badge_pill(ui, &req.trust_rank, if req.is_suspect_bot { SEV_HIGH } else { TEXT_DIM });
                            if let Some(age) = req.account_age_days {
                                theme::badge_pill(ui, &format!("{}d", age), if age <= 7 { SEV_CRITICAL } else { TEXT_DIM });
                            }
                            if !req.reasons.is_empty() {
                                ui.label(RichText::new(req.reasons.join(", ")).size(9.5).color(TEXT_MUTED));
                            }
                        });
                    }
                });
            }
        }

        // Right: Group Member Scan Results (Watchlist & Notes Flagged First!)
        {
            let ui = &mut cols[1];
            if !snap.sleeper_bot_clusters.is_empty() && !active_gid.is_empty() {
                theme::highlighted_card_frame(SEV_HIGH, BG_CARD_ALT).show(ui, |ui| {
                    ui.label(
                        RichText::new(format!(
                            "Sleeper Bot Join Clusters in Group ({})",
                            snap.sleeper_bot_clusters.len()
                        ))
                        .strong()
                        .color(SEV_HIGH),
                    );
                    for cl in snap.sleeper_bot_clusters.iter().take(3) {
                        ui.horizontal_wrapped(|ui| {
                            theme::badge_pill(ui, &format!("{} joined <=10m", cl.count), SEV_CRITICAL);
                            ui.label(RichText::new(&cl.window_label).size(10.5).color(TEXT_MAIN));
                            let ban_list: Vec<(String, String)> = cl
                                .user_ids
                                .iter()
                                .cloned()
                                .zip(cl.display_names.iter().cloned())
                                .collect();
                            if active_group.is_some_and(|g| g.has_perm("group-bans-manage"))
                                && theme::danger_button(ui, &format!("Ban Cluster ({})", cl.count)).clicked()
                            {
                                engine.batch_ban_group_members(active_gid.clone(), ban_list);
                            }
                        });
                    }
                });
                ui.add_space(4.0);
            }
            ui.label(
                RichText::new(format!(
                    "Member Scan Cross-Check ({} rows)",
                    snap.selected_group_scan_rows.len()
                ))
                .strong()
                .color(ACCENT_CYAN),
            );
            egui::ScrollArea::vertical().id_salt("grp_scan_scroll").show(ui, |ui| {
                for row in &snap.selected_group_scan_rows {
                    let sev = if row.flagged_watchlist {
                        SEV_CRITICAL
                    } else if row.note_count > 0 || !row.tag_names.is_empty() {
                        SEV_WARNING
                    } else {
                        crate::theme::BORDER_CRISP
                    };
                    theme::highlighted_card_frame(sev, BG_CARD).show(ui, |ui| {
                        ui.horizontal_wrapped(|ui| {
                            if ui
                                .add(
                                    egui::Button::new(
                                        RichText::new(mask_str(&row.display_name, sm))
                                            .strong()
                                            .color(TEXT_MAIN),
                                    )
                                    .frame(false),
                                )
                                .clicked()
                            {
                                *modal = Some(PlayerModalTarget::open_basic(
                                    row.user_id.to_ascii_lowercase(),
                                    Some(row.user_id.clone()),
                                    row.display_name.clone(),
                                ));
                            }
                            if row.flagged_watchlist {
                                theme::badge_pill(ui, "WATCHLIST MATCH", SEV_CRITICAL);
                            }
                            if row.note_count > 0 {
                                theme::badge_pill(ui, &format!("{} Notes", row.note_count), ACCENT_CYAN);
                            }
                            for tn in &row.tag_names {
                                theme::badge_pill(ui, tn, ACCENT_PURPLE);
                            }
                            for rn in &row.role_names {
                                theme::badge_pill(ui, rn, TEXT_MUTED);
                            }
                            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                if !active_gid.is_empty() {
                                    if theme::danger_button(ui, "Ban").clicked() {
                                        engine.ban_group_member(active_gid.clone(), row.user_id.clone(), row.display_name.clone());
                                    }
                                    if ui.small_button("Kick").clicked() {
                                        engine.kick_group_member(active_gid.clone(), row.user_id.clone(), row.display_name.clone());
                                    }
                                }
                                ui.menu_button("+ Tag", |ui| {
                                    for ct in &snap.custom_tags {
                                        let col = theme::parse_hex_color(&ct.color, ACCENT_CYAN);
                                        if ui.button(RichText::new(&ct.name).color(col)).clicked() {
                                            engine.attach_entity_tag(
                                                NoteEntityType::User,
                                                &row.user_id,
                                                &row.display_name,
                                                &ct.name,
                                                &ct.color,
                                            );
                                            ui.close_menu();
                                        }
                                    }
                                });
                                if !row.flagged_watchlist && ui.small_button("+ Watch").clicked() {
                                    engine.upsert_watchlist(WatchlistEntry {
                                        id: format!("wl-user-{}", row.user_id.to_ascii_lowercase()),
                                        entity_type: "user".to_string(),
                                        target_value: row.user_id.clone(),
                                        display_name: row.display_name.clone(),
                                        severity: Severity::High,
                                        priority: 2,
                                        tags: vec!["GroupMember".to_string()],
                                        notes: format!("Watchlisted from group {}", active_gid),
                                        alert_on_join: true,
                                        alert_on_online: true,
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
                            });
                        });
                    });
                    ui.add_space(2.0);
                }
            });
        }
    });
}

fn render_audit_bans_tab(
    ui: &mut Ui,
    state: &mut GroupsViewState,
    snap: &Snapshot,
    engine: &SentinelEngine,
    modal: &mut Option<PlayerModalTarget>,
    sm: bool,
) {
    let gid = snap.settings.selected_group_id.clone();

    ui.columns(2, |cols| {
        // Left: Audit Logs
        {
            let ui = &mut cols[0];
            ui.horizontal(|ui| {
                ui.label(RichText::new("Group Audit Log").strong().color(ACCENT_CYAN));
                ui.add(egui::TextEdit::singleline(&mut state.audit_filter).desired_width(170.0).hint_text("Filter type/user..."));
                if !gid.is_empty() && ui.small_button("Refresh").clicked() {
                    engine.sync_group_intel(gid.clone());
                }
            });
            ui.add_space(4.0);
            let q = state.audit_filter.trim().to_ascii_lowercase();
            egui::ScrollArea::vertical().id_salt("grp_audit_scroll").show(ui, |ui| {
                for a in &snap.selected_group_audits {
                    if !q.is_empty()
                        && !a.event_type.to_ascii_lowercase().contains(&q)
                        && !a.description.as_deref().unwrap_or("").to_ascii_lowercase().contains(&q)
                        && !a.target_display_name.as_deref().unwrap_or("").to_ascii_lowercase().contains(&q)
                    {
                        continue;
                    }
                    let col = if a.event_type.contains("ban") {
                        SEV_CRITICAL
                    } else if a.event_type.contains("kick") || a.event_type.contains("warn") {
                        SEV_HIGH
                    } else {
                        ACCENT_BLUE
                    };
                    theme::card_frame().show(ui, |ui| {
                        ui.set_max_width(ui.available_width());
                        theme::split_header_row(
                            ui,
                            |ui| {
                                theme::badge_pill(ui, &a.event_type, col);
                                if let Some(tn) = &a.target_display_name {
                                    if ui.small_button(theme::truncate_ellipsis(&mask_str(tn, sm), 24)).clicked() {
                                        *modal = Some(PlayerModalTarget::open_basic(
                                            a.target_id.clone().unwrap_or_else(|| tn.to_ascii_lowercase()),
                                            a.target_id.clone(),
                                            tn.clone(),
                                        ));
                                    }
                                }
                            },
                            |ui| {
                                ui.label(RichText::new(&a.created_at).size(9.8).color(TEXT_DIM));
                            },
                        );
                        if let Some(desc) = &a.description {
                            ui.label(RichText::new(desc).size(11.0).color(TEXT_MUTED));
                        }
                    });
                    ui.add_space(2.0);
                }
            });
        }

        // Right: Suggested Repeat-Offender Bans, Group Bans, Announcements
        {
            let ui = &mut cols[1];
            theme::card_frame().show(ui, |ui| {
                ui.label(RichText::new("Post Group Announcement").strong().color(ACCENT_PURPLE));
                ui.horizontal(|ui| {
                    ui.add(egui::TextEdit::singleline(&mut state.announce_title).desired_width(240.0).hint_text("Announcement title"));
                    ui.checkbox(&mut state.announce_notify, "Notify Members");
                });
                ui.add(egui::TextEdit::multiline(&mut state.announce_body).desired_rows(2).desired_width(f32::INFINITY).hint_text("Announcement text..."));
                if !gid.is_empty() && ui.button("Post Announcement").clicked() && !state.announce_title.trim().is_empty() {
                    engine.send_group_announcement(
                        gid.clone(),
                        state.announce_title.trim().to_string(),
                        state.announce_body.trim().to_string(),
                        state.announce_notify,
                    );
                    state.announce_title.clear();
                    state.announce_body.clear();
                }
            });

            ui.add_space(6.0);
            if !snap.suggested_bans.is_empty() {
                theme::highlighted_card_frame(SEV_HIGH, BG_CARD_ALT).show(ui, |ui| {
                    ui.label(
                        RichText::new(format!(
                            "Suggested Repeat-Offender Bans ({})",
                            snap.suggested_bans.len()
                        ))
                        .strong()
                        .color(SEV_HIGH),
                    );
                    for sb in &snap.suggested_bans {
                        ui.horizontal(|ui| {
                            ui.label(RichText::new(mask_str(&sb.display_name, sm)).strong().color(TEXT_MAIN));
                            theme::badge_pill(ui, &format!("{}x kicks/warns", sb.kick_count), SEV_HIGH);
                            if let (Some(u), false) = (&sb.user_id, gid.is_empty()) {
                                if theme::danger_button(ui, "Ban Now").clicked() {
                                    engine.ban_group_member(gid.clone(), u.clone(), sb.display_name.clone());
                                }
                            }
                        });
                    }
                });
                ui.add_space(6.0);
            }

            if !snap.outstanding_moderations.is_empty() {
                ui.label(
                    RichText::new(format!(
                        "Recent Kicks / Warnings (14d): {}",
                        snap.outstanding_moderations.len()
                    ))
                    .strong()
                    .color(SEV_WARNING),
                );
            }

            ui.horizontal(|ui| {
                ui.label(RichText::new(format!("Group Bans ({})", snap.selected_group_bans.len())).strong().color(SEV_CRITICAL));
                ui.add(egui::TextEdit::singleline(&mut state.ban_user_id_input).desired_width(180.0).hint_text("usr_... to ban"));
                if !gid.is_empty() && theme::danger_button(ui, "Ban ID").clicked() && state.ban_user_id_input.trim().starts_with("usr_") {
                    engine.ban_group_member(gid.clone(), state.ban_user_id_input.trim().to_string(), state.ban_user_id_input.trim().to_string());
                    state.ban_user_id_input.clear();
                }
            });
            egui::ScrollArea::vertical().id_salt("grp_bans_scroll").show(ui, |ui| {
                for b in &snap.selected_group_bans {
                    theme::card_frame().show(ui, |ui| {
                        ui.horizontal(|ui| {
                            ui.label(RichText::new(mask_str(&b.display_name, sm)).strong().color(TEXT_MAIN));
                            ui.label(RichText::new(&b.user_id).size(10.0).color(TEXT_DIM));
                            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                if !gid.is_empty() && ui.small_button("Unban").clicked() {
                                    engine.unban_group_member(gid.clone(), b.user_id.clone(), b.display_name.clone());
                                }
                            });
                        });
                    });
                    ui.add_space(2.0);
                }
            });
        }
    });
}

fn render_directory_search_tab(
    ui: &mut Ui,
    state: &mut GroupsViewState,
    snap: &Snapshot,
    engine: &SentinelEngine,
) {
    ui.horizontal(|ui| {
        ui.add(
            egui::TextEdit::singleline(&mut state.group_search_q)
                .desired_width(280.0)
                .hint_text("Search VRChat Groups Directory..."),
        );
        if ui.button("Search Groups").clicked() && !state.group_search_q.trim().is_empty() {
            engine.search_groups(state.group_search_q.trim().to_string());
        }
    });
    ui.add_space(6.0);
    egui::ScrollArea::vertical().id_salt("grp_dir_scroll").show(ui, |ui| {
        for g in &snap.group_search_results {
            theme::card_frame().show(ui, |ui| {
                ui.horizontal_wrapped(|ui| {
                    ui.label(RichText::new(&g.name).strong().color(TEXT_MAIN));
                    if let Some(sc) = &g.short_code {
                        theme::badge_pill(ui, sc, ACCENT_BLUE);
                    }
                    if let Some(mc) = g.member_count {
                        theme::badge_pill(ui, &format!("{} members", mc), TEXT_MUTED);
                    }
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        ui.menu_button("Tag ALL Members", |ui| {
                            for ct in &snap.custom_tags {
                                let col = theme::parse_hex_color(&ct.color, ACCENT_CYAN);
                                if ui.button(RichText::new(&ct.name).color(col)).clicked() {
                                    engine.bulk_tag_group_members(&g.id, &g.name, &ct.name, &ct.color);
                                    ui.close_menu();
                                }
                            }
                        });
                        if ui.small_button("Watchlist ALL Members").clicked() {
                            engine.bulk_watchlist_group_members(
                                &g.id,
                                &g.name,
                                2,
                                Severity::High,
                                "GroupWatch",
                            );
                        }
                        if ui.small_button("Scan Members").clicked() {
                            engine.scan_group_members(g.id.clone(), state.member_scan_limit);
                            state.subtab = 0;
                        }
                        if ui.small_button("+ Flag Watchlist").clicked() {
                            engine.upsert_watchlist(WatchlistEntry {
                                id: format!("wl-group-{}", g.id),
                                entity_type: "group".to_string(),
                                target_value: g.id.clone(),
                                display_name: g.name.clone(),
                                severity: Severity::High,
                                priority: 2,
                                tags: vec!["GroupWatch".to_string()],
                                notes: "Flagged via Group Directory Search".to_string(),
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
                        if ui.small_button("+ Persistent Note").clicked() {
                            engine.save_note(
                                None,
                                NoteEntityType::Group,
                                &g.id,
                                &g.name,
                                "Group",
                                Severity::Info,
                                g.description.as_deref().unwrap_or("Group directory note"),
                                true,
                                true,
                            );
                        }
                    });
                });
                if let Some(desc) = &g.description {
                    ui.label(RichText::new(desc).size(11.0).color(TEXT_MUTED));
                }
                ui.label(RichText::new(&g.id).size(10.0).color(TEXT_DIM));
            });
            ui.add_space(3.0);
        }
    });
}

fn render_guards_tab(
    ui: &mut Ui,
    state: &mut GroupsViewState,
    snap: &Snapshot,
    engine: &SentinelEngine,
) {
    let mut s = snap.settings.clone();
    let mut changed = false;

    theme::card_frame().show(ui, |ui| {
        ui.label(RichText::new("18+ & Age-Gated Group Instance Guard").strong().color(ACCENT_CYAN));
        changed |= ui
            .checkbox(
                &mut s.instance_guard_18_plus,
                "Warn if joining a Group instance that is NOT Age-Gated (~ageGate)",
            )
            .changed();
        ui.separator();
        ui.label(RichText::new("World Policy Guard").strong().color(ACCENT_BLUE));
        ui.horizontal(|ui| {
            for m in ["disabled", "blacklist", "whitelist"] {
                if theme::pill_toggle_button(ui, m, s.instance_guard_world_mode == m, ACCENT_BLUE).clicked() {
                    s.instance_guard_world_mode = m.to_string();
                    changed = true;
                }
            }
        });
        ui.horizontal(|ui| {
            ui.add(egui::TextEdit::singleline(&mut state.world_guard_add).desired_width(240.0).hint_text("wrld_... world ID"));
            if ui.button("Add World ID").clicked() && state.world_guard_add.trim().starts_with("wrld_") {
                s.instance_guard_world_list.push(state.world_guard_add.trim().to_string());
                state.world_guard_add.clear();
                changed = true;
            }
        });
        ui.horizontal_wrapped(|ui| {
            let mut rem = None;
            for (i, wid) in s.instance_guard_world_list.iter().enumerate() {
                if theme::clickable_badge(ui, &format!("{} ×", wid), ACCENT_BLUE, true).clicked() {
                    rem = Some(i);
                }
            }
            if let Some(i) = rem {
                s.instance_guard_world_list.remove(i);
                changed = true;
            }
        });

        ui.separator();
        ui.label(RichText::new("Auto-Ban Group Blacklist (When Hosting Managed Group Instance)").strong().color(SEV_CRITICAL));
        changed |= ui
            .checkbox(
                &mut s.auto_ban_groups_enabled,
                "Automatically Group-Ban joining players who belong to listed grp_ IDs (requires ban perm)",
            )
            .changed();
        ui.horizontal(|ui| {
            ui.add(egui::TextEdit::singleline(&mut state.autoban_gid_input).desired_width(240.0).hint_text("grp_... ID to auto-ban"));
            if ui.button("Add Group ID").clicked() && state.autoban_gid_input.trim().starts_with("grp_") {
                s.auto_ban_group_ids.push(state.autoban_gid_input.trim().to_string());
                state.autoban_gid_input.clear();
                changed = true;
            }
        });
        ui.horizontal_wrapped(|ui| {
            let mut rem = None;
            for (i, gid) in s.auto_ban_group_ids.iter().enumerate() {
                if theme::clickable_badge(ui, &format!("{} ×", gid), SEV_CRITICAL, true).clicked() {
                    rem = Some(i);
                }
            }
            if let Some(i) = rem {
                s.auto_ban_group_ids.remove(i);
                changed = true;
            }
        });
    });

    if changed {
        engine.update_settings(s);
    }
}
