use crate::engine::{SentinelEngine, Snapshot};
use crate::models::{LocalFavoriteItem, Severity};
use crate::theme::{
    self, ACCENT_BLUE, ACCENT_CYAN, ACCENT_PURPLE, BG_CARD, SEV_HIGH, SEV_TRUSTED, SEV_WARNING,
    TEXT_DIM, TEXT_MAIN, TEXT_MUTED,
};
use crate::ui::helpers::{fmt_rel_ago, mask_str, trust_rank_color, PlayerModalTarget};
use egui::{RichText, Ui};
use uuid::Uuid;

pub struct SocialViewState {
    pub subtab: u8, // 0=Friends, 1=Feed, 2=FriendLog, 3=Inbox, 4=Favorites, 5=Moderations, 6=InviteMsgs, 7=Calendar/Groups, 8=AvatarMods/MyAvatars, 9=Prints/Reports
    pub friend_filter: String,
    pub friend_state_filter: u8, // 0=Online+Active, 1=All, 2=Offline
    pub friends_grouped_by_world: bool,
    pub feed_filter: String,
    pub fav_type_new: String,
    pub fav_id_new: String,
    pub fav_name_new: String,
    pub fav_folder_new: String,
    pub vrc_fav_tag: String,
    pub invite_msg_type: String,
    pub invite_msg_slot: i32,
    pub invite_msg_draft: String,
    pub calendar_mode: String,
    pub block_group_id_input: String,
    pub hide_av_id_input: String,
    pub report_target_id: String,
    pub report_type: String,
    pub report_cat: String,
    pub report_reason: String,
}

impl Default for SocialViewState {
    fn default() -> Self {
        Self {
            subtab: 0,
            friend_filter: String::new(),
            friend_state_filter: 0,
            friends_grouped_by_world: true,
            feed_filter: String::new(),
            fav_type_new: "avatar".to_string(),
            fav_id_new: String::new(),
            fav_name_new: String::new(),
            fav_folder_new: "Default".to_string(),
            vrc_fav_tag: "worlds1".to_string(),
            invite_msg_type: "message".to_string(),
            invite_msg_slot: 0,
            invite_msg_draft: String::new(),
            calendar_mode: "all".to_string(),
            block_group_id_input: String::new(),
            hide_av_id_input: String::new(),
            report_target_id: String::new(),
            report_type: "user".to_string(),
            report_cat: "behavior".to_string(),
            report_reason: String::new(),
        }
    }
}

pub fn render(
    ui: &mut Ui,
    state: &mut SocialViewState,
    snap: &Snapshot,
    engine: &SentinelEngine,
    modal: &mut Option<PlayerModalTarget>,
) {
    let sm = snap.settings.streamer_mode_enabled;
    let online_cnt = snap.friends.iter().filter(|f| f.state != "offline").count();

    ui.horizontal_wrapped(|ui| {
        for (idx, lbl) in [
            (0u8, format!("Friends ({}/{})", online_cnt, snap.friends.len())),
            (1u8, format!("Feed ({})", snap.social_feed.len())),
            (2u8, format!("Friend Log ({})", snap.friend_log.len())),
            (3u8, format!("Inbox ({})", snap.notifications.len())),
            (4u8, format!("Favorites ({})", snap.stats.5)),
            (5u8, format!("Mods ({})", snap.player_moderations.len())),
            (6u8, "Invite Msgs".to_string()),
            (7u8, format!("Calendar & Invites ({})", snap.group_invites.len())),
            (8u8, format!("Avatars ({})", snap.own_avatars.len())),
            (9u8, format!("Prints ({})", snap.user_prints.len())),
        ] {
            if theme::pill_toggle_button(ui, &lbl, state.subtab == idx, ACCENT_CYAN).clicked() {
                state.subtab = idx;
                if !snap.api_offline_mode && snap.api_cooldown_secs == 0 {
                    match idx {
                        6 => engine.refresh_invite_messages(&state.invite_msg_type),
                        7 => {
                            engine.refresh_calendar_events(&state.calendar_mode);
                            engine.refresh_group_invites_and_blocked();
                        }
                        8 => {
                            engine.refresh_avatar_moderations();
                            engine.refresh_own_avatars();
                        }
                        9 => {
                            engine.refresh_user_prints();
                            engine.refresh_moderation_reports();
                        }
                        _ => {}
                    }
                }
            }
        }
        if !snap.api_offline_mode && snap.api_cooldown_secs == 0 {
            if ui.small_button("Sync Social").clicked() {
                engine.sync_social_now();
            }
        }
    });
    ui.add_space(6.0);

    match state.subtab {
        0 => render_friends_tab(ui, state, snap, engine, modal, sm),
        1 => render_feed_tab(ui, state, snap, modal, sm),
        2 => render_friend_log_tab(ui, snap, modal, sm),
        3 => render_notifications_tab(ui, snap, engine, sm),
        4 => render_favorites_tab(ui, state, snap, engine),
        5 => render_moderations_tab(ui, snap, engine, sm),
        6 => render_invite_messages_tab(ui, state, snap, engine),
        7 => render_calendar_and_groups_tab(ui, state, snap, engine),
        8 => render_avatars_and_mods_tab(ui, state, snap, engine),
        _ => render_prints_and_reports_tab(ui, state, snap, engine),
    }
}

fn render_friends_tab(
    ui: &mut Ui,
    state: &mut SocialViewState,
    snap: &Snapshot,
    engine: &SentinelEngine,
    modal: &mut Option<PlayerModalTarget>,
    sm: bool,
) {
    ui.horizontal_wrapped(|ui| {
        ui.add(
            egui::TextEdit::singleline(&mut state.friend_filter)
                .desired_width(220.0)
                .hint_text("Filter friends by name or world..."),
        );
        for (i, lbl) in [(0u8, "Online / Active"), (1u8, "All Friends"), (2u8, "Offline")] {
            if theme::pill_toggle_button(ui, lbl, state.friend_state_filter == i, ACCENT_BLUE).clicked() {
                state.friend_state_filter = i;
            }
        }
        if theme::pill_toggle_button(
            ui,
            if state.friends_grouped_by_world { "Grouped by World" } else { "Flat List" },
            state.friends_grouped_by_world,
            ACCENT_PURPLE,
        )
        .clicked()
        {
            state.friends_grouped_by_world = !state.friends_grouped_by_world;
        }
    });
    ui.add_space(6.0);

    let q = state.friend_filter.trim().to_ascii_lowercase();
    egui::ScrollArea::vertical().id_salt("friends_scroll").show(ui, |ui| {
        if snap.friends.is_empty() {
            theme::card_frame().show(ui, |ui| {
                ui.label(RichText::new("No friends synced yet — click 'Sign In VRChat' in the top bar.").color(TEXT_DIM));
            });
            return;
        }
        if state.friends_grouped_by_world && state.friend_state_filter == 0 {
            let mut by_loc: std::collections::BTreeMap<String, Vec<&crate::models::VrcFriend>> =
                std::collections::BTreeMap::new();
            for f in &snap.friends {
                if f.state == "offline" {
                    continue;
                }
                if !q.is_empty()
                    && !f.display_name.to_ascii_lowercase().contains(&q)
                    && !f.world_name.as_deref().unwrap_or("").to_ascii_lowercase().contains(&q)
                {
                    continue;
                }
                let key = if f.state == "active" {
                    "Active on Website / Mobile".to_string()
                } else {
                    f.world_name
                        .clone()
                        .or_else(|| {
                            f.location.as_deref().map(|l| {
                                if l == "private" {
                                    "Private Instance".to_string()
                                } else {
                                    l.to_string()
                                }
                            })
                        })
                        .unwrap_or_else(|| "Private Instance".to_string())
                };
                by_loc.entry(key).or_default().push(f);
            }
            for (loc_label, grp) in by_loc {
                let first_wid = grp.first().and_then(|f| f.world_id.as_deref());
                let first_iid = grp.first().and_then(|f| f.instance_id.as_deref());
                theme::glass_card_frame(ACCENT_CYAN).show(ui, |ui| {
                    ui.horizontal_wrapped(|ui| {
                        ui.label(
                            RichText::new(format!("{} ({})", mask_str(&loc_label, sm), grp.len()))
                                .size(13.5)
                                .strong()
                                .color(ACCENT_CYAN),
                        );
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            if let Some(wid) = first_wid {
                                if wid.starts_with("wrld_") {
                                    if ui.small_button("Join Instance").clicked() {
                                        engine.launch_world_with_options(wid, first_iid);
                                    }
                                    if ui.small_button("Inspect World").clicked() {
                                        engine.inspect_world(wid);
                                    }
                                }
                            }
                        });
                    });
                    ui.add_space(4.0);
                    ui.horizontal_wrapped(|ui| {
                        for f in grp {
                            let dot = crate::ui::vrcx_panels::vrc_status_color(f.status.as_deref(), &f.state);
                            if theme::clickable_badge(ui, &mask_str(&f.display_name, sm), dot, true)
                                .on_hover_text(f.status_description.as_deref().unwrap_or(&f.trust_rank))
                                .clicked()
                            {
                                *modal = Some(PlayerModalTarget::open_basic(
                                    f.id.to_ascii_lowercase(),
                                    Some(f.id.clone()),
                                    f.display_name.clone(),
                                ));
                            }
                        }
                    });
                });
                ui.add_space(4.0);
            }
            return;
        }
        for f in &snap.friends {
            match state.friend_state_filter {
                0 if f.state == "offline" => continue,
                2 if f.state != "offline" => continue,
                _ => {}
            }
            if !q.is_empty()
                && !f.display_name.to_ascii_lowercase().contains(&q)
                && !f.world_name.as_deref().unwrap_or("").to_ascii_lowercase().contains(&q)
            {
                continue;
            }
            let scol = match f.state.as_str() {
                "online" => SEV_TRUSTED,
                "active" => ACCENT_CYAN,
                _ => TEXT_DIM,
            };
            theme::highlighted_card_frame(
                if f.state == "online" { SEV_TRUSTED } else { crate::theme::BORDER_CRISP },
                BG_CARD,
            )
            .show(ui, |ui| {
                ui.horizontal_wrapped(|ui| {
                    theme::badge_pill(ui, &f.state.to_uppercase(), scol);
                    if ui
                        .add(
                            egui::Button::new(
                                RichText::new(mask_str(&f.display_name, sm))
                                    .strong()
                                    .color(TEXT_MAIN),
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
                    theme::badge_pill(ui, &f.trust_rank, trust_rank_color(Some(&f.trust_rank)));
                    if let Some(st) = &f.status {
                        theme::badge_pill(ui, st, ACCENT_BLUE);
                    }
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if theme::danger_button(ui, "Unfriend").clicked() {
                            engine.unfriend_user(f.id.clone());
                        }
                        if ui.small_button("Req Invite").clicked() {
                            engine.send_request_invite(f.id.clone());
                        }
                        if let Some(loc) = &snap.instance.location {
                            if ui.small_button("Invite").clicked() {
                                engine.send_invite(f.id.clone(), loc.clone());
                            }
                        }
                        if let (Some(wid), Some(iid)) = (&f.world_id, &f.instance_id) {
                            if ui.small_button("Self-Invite").clicked() {
                                engine.self_invite(wid.clone(), iid.clone());
                            }
                        }
                    });
                });
                if let Some(wn) = &f.world_name {
                    ui.label(RichText::new(format!("Location: {}", mask_str(wn, sm))).size(11.0).color(ACCENT_CYAN));
                } else if let Some(loc) = &f.location {
                    if !loc.is_empty() && loc != "offline" {
                        ui.label(RichText::new(format!("Location: {}", loc)).size(11.0).color(TEXT_MUTED));
                    }
                }
                if let Some(sd) = &f.status_description {
                    if !sd.trim().is_empty() {
                        ui.label(RichText::new(sd).size(10.5).color(TEXT_MUTED));
                    }
                }
            });
            ui.add_space(2.0);
        }
    });
}

fn render_feed_tab(
    ui: &mut Ui,
    state: &mut SocialViewState,
    snap: &Snapshot,
    modal: &mut Option<PlayerModalTarget>,
    sm: bool,
) {
    ui.horizontal(|ui| {
        ui.add(
            egui::TextEdit::singleline(&mut state.feed_filter)
                .desired_width(240.0)
                .hint_text("Filter GPS / status feed..."),
        );
    });
    ui.add_space(6.0);
    let q = state.feed_filter.trim().to_ascii_lowercase();
    egui::ScrollArea::vertical().id_salt("feed_scroll").show(ui, |ui| {
        for ev in &snap.social_feed {
            if !q.is_empty()
                && !ev.display_name.to_ascii_lowercase().contains(&q)
                && !ev.detail.to_ascii_lowercase().contains(&q)
            {
                continue;
            }
            let col = match ev.feed_type.as_str() {
                "online" => SEV_TRUSTED,
                "offline" => TEXT_DIM,
                "location" | "gps" => ACCENT_CYAN,
                _ => ACCENT_BLUE,
            };
            theme::card_frame().show(ui, |ui| {
                ui.horizontal_wrapped(|ui| {
                    theme::badge_pill(ui, &ev.feed_type, col);
                    if ui
                        .add(
                            egui::Button::new(
                                RichText::new(mask_str(&ev.display_name, sm))
                                    .strong()
                                    .color(TEXT_MAIN),
                            )
                            .frame(false),
                        )
                        .clicked()
                    {
                        *modal = Some(PlayerModalTarget::open_basic(
                            ev.user_id.to_ascii_lowercase(),
                            Some(ev.user_id.clone()),
                            ev.display_name.clone(),
                        ));
                    }
                    ui.label(RichText::new(&ev.detail).size(11.5).color(TEXT_MUTED));
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        ui.label(RichText::new(fmt_rel_ago(ev.timestamp)).size(10.0).color(TEXT_DIM));
                    });
                });
            });
            ui.add_space(2.0);
        }
    });
}

fn render_friend_log_tab(
    ui: &mut Ui,
    snap: &Snapshot,
    modal: &mut Option<PlayerModalTarget>,
    sm: bool,
) {
    egui::ScrollArea::vertical().id_salt("friend_log_scroll").show(ui, |ui| {
        if snap.friend_log.is_empty() {
            theme::card_frame().show(ui, |ui| {
                ui.label(RichText::new("No friend additions, removals, renames, or trust changes logged yet.").color(TEXT_DIM));
            });
            return;
        }
        for fl in &snap.friend_log {
            let col = match fl.log_type.as_str() {
                "friend-added" => SEV_TRUSTED,
                "friend-removed" => SEV_HIGH,
                "display-name-changed" => SEV_WARNING,
                _ => ACCENT_PURPLE,
            };
            theme::card_frame().show(ui, |ui| {
                ui.horizontal_wrapped(|ui| {
                    theme::badge_pill(ui, &fl.log_type, col);
                    if ui.small_button(mask_str(&fl.display_name, sm)).clicked() {
                        *modal = Some(PlayerModalTarget::open_basic(
                            fl.user_id.to_ascii_lowercase(),
                            Some(fl.user_id.clone()),
                            fl.display_name.clone(),
                        ));
                    }
                    if let (Some(p), Some(n)) = (&fl.previous_value, &fl.new_value) {
                        ui.label(RichText::new(format!("{} -> {}", p, n)).size(11.0).color(TEXT_MAIN));
                    } else if let Some(p) = &fl.previous_value {
                        ui.label(RichText::new(format!("Previous: {}", p)).size(11.0).color(TEXT_MUTED));
                    }
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        ui.label(RichText::new(fmt_rel_ago(fl.timestamp)).size(10.0).color(TEXT_DIM));
                    });
                });
            });
            ui.add_space(2.0);
        }
    });
}

fn render_notifications_tab(ui: &mut Ui, snap: &Snapshot, engine: &SentinelEngine, sm: bool) {
    egui::ScrollArea::vertical().id_salt("notifs_scroll").show(ui, |ui| {
        if snap.notifications.is_empty() {
            theme::card_frame().show(ui, |ui| {
                ui.label(RichText::new("Inbox empty.").color(TEXT_DIM));
            });
            return;
        }
        for n in &snap.notifications {
            theme::card_frame().show(ui, |ui| {
                ui.horizontal_wrapped(|ui| {
                    theme::badge_pill(ui, &n.notif_type, ACCENT_CYAN);
                    ui.label(
                        RichText::new(mask_str(n.sender_username.as_deref().unwrap_or("VRChat"), sm))
                            .strong()
                            .color(TEXT_MAIN),
                    );
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if ui.small_button("Dismiss").clicked() {
                            engine.hide_notification(n.id.clone());
                        }
                        if n.notif_type == "friendRequest" {
                            if ui.small_button("Accept Friend").clicked() {
                                engine.accept_friend_req(n.id.clone());
                            }
                        }
                    });
                });
                if let Some(m) = &n.message {
                    if !m.trim().is_empty() {
                        ui.label(RichText::new(m).size(11.5).color(TEXT_MUTED));
                    }
                }
            });
            ui.add_space(2.0);
        }
    });
}

fn render_favorites_tab(
    ui: &mut Ui,
    state: &mut SocialViewState,
    snap: &Snapshot,
    engine: &SentinelEngine,
) {
    theme::card_frame().show(ui, |ui| {
        ui.label(RichText::new("Unlimited Local Vault Favorites + VRChat Account Favorites").strong().color(ACCENT_PURPLE));
        ui.horizontal_wrapped(|ui| {
            for t in ["avatar", "world", "player"] {
                if theme::pill_toggle_button(ui, t, state.fav_type_new == t, ACCENT_BLUE).clicked() {
                    state.fav_type_new = t.to_string();
                }
            }
            ui.add(egui::TextEdit::singleline(&mut state.fav_id_new).desired_width(180.0).hint_text("avtr_ / wrld_ / usr_"));
            ui.add(egui::TextEdit::singleline(&mut state.fav_name_new).desired_width(140.0).hint_text("Name"));
            ui.add(egui::TextEdit::singleline(&mut state.fav_folder_new).desired_width(100.0).hint_text("Folder"));
            if ui.button("Save Local Favorite").clicked() && !state.fav_id_new.trim().is_empty() {
                engine.upsert_favorite(LocalFavoriteItem {
                    id: Uuid::new_v4().to_string(),
                    fav_type: state.fav_type_new.clone(),
                    target_id: state.fav_id_new.trim().to_string(),
                    name: if state.fav_name_new.trim().is_empty() {
                        state.fav_id_new.trim().to_string()
                    } else {
                        state.fav_name_new.trim().to_string()
                    },
                    author_name: None,
                    folder: state.fav_folder_new.trim().to_string(),
                    thumbnail_url: None,
                    notes: String::new(),
                    created_at: 0,
                });
                state.fav_id_new.clear();
                state.fav_name_new.clear();
            }
            if ui.button("+ VRChat API Favorite").clicked() && !state.fav_id_new.trim().is_empty() {
                let api_type = match state.fav_type_new.as_str() {
                    "player" => "friend",
                    other => other,
                };
                let api_tag = match api_type {
                    "friend" => "group_0",
                    "avatar" => "avatars1",
                    _ => state.vrc_fav_tag.as_str(),
                };
                engine.add_vrc_favorite(api_type, state.fav_id_new.trim(), api_tag);
            }
        });
    });

    ui.add_space(6.0);
    let local_favs = engine.list_favorites();
    ui.columns(2, |cols| {
        cols[0].label(RichText::new(format!("Local Unlimited Vault ({})", local_favs.len())).strong().color(ACCENT_CYAN));
        egui::ScrollArea::vertical().id_salt("loc_fav_scroll").show(&mut cols[0], |ui| {
            for f in local_favs {
                theme::card_frame().show(ui, |ui| {
                    ui.horizontal(|ui| {
                        theme::badge_pill(ui, &f.fav_type, ACCENT_PURPLE);
                        theme::badge_pill(ui, &f.folder, ACCENT_BLUE);
                        ui.label(RichText::new(&f.name).strong().color(TEXT_MAIN));
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            if theme::danger_button(ui, "Del").clicked() {
                                engine.delete_favorite(&f.id);
                            }
                            if f.fav_type == "avatar" && f.target_id.starts_with("avtr_") {
                                if ui.small_button("Equip").clicked() {
                                    engine.select_avatar(f.target_id.clone());
                                }
                            } else if f.fav_type == "world" && f.target_id.starts_with("wrld_") {
                                if ui.small_button("Launch").clicked() {
                                    engine.launch_world_with_options(&f.target_id, None);
                                }
                            }
                        });
                    });
                });
                ui.add_space(2.0);
            }
        });

        cols[1].label(RichText::new(format!("VRChat API Favorites ({})", snap.vrc_favorites.len())).strong().color(ACCENT_BLUE));
        egui::ScrollArea::vertical().id_salt("api_fav_scroll").show(&mut cols[1], |ui| {
            for vf in &snap.vrc_favorites {
                theme::card_frame().show(ui, |ui| {
                    ui.horizontal(|ui| {
                        theme::badge_pill(ui, &vf.fav_type, ACCENT_CYAN);
                        ui.label(RichText::new(&vf.favorite_id).size(11.0).color(TEXT_MAIN));
                        for t in &vf.tags {
                            theme::badge_pill(ui, t, TEXT_MUTED);
                        }
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            if theme::danger_button(ui, "Unfav").clicked() {
                                engine.delete_vrc_favorite(&vf.favorite_id);
                            }
                            if vf.fav_type == "world" && vf.favorite_id.starts_with("wrld_") {
                                if ui.small_button("Inspect").clicked() {
                                    engine.inspect_world(&vf.favorite_id);
                                }
                                if ui.small_button("Launch").clicked() {
                                    engine.launch_world_with_options(&vf.favorite_id, None);
                                }
                            } else if vf.fav_type == "avatar" && vf.favorite_id.starts_with("avtr_") {
                                if ui.small_button("Equip").clicked() {
                                    engine.select_avatar(vf.favorite_id.clone());
                                }
                            }
                        });
                    });
                });
                ui.add_space(2.0);
            }
        });
    });
}

fn render_moderations_tab(ui: &mut Ui, snap: &Snapshot, engine: &SentinelEngine, sm: bool) {
    let _ = Severity::Info;
    ui.horizontal_wrapped(|ui| {
        theme::badge_pill(
            ui,
            &format!("VRChat API Mods: {}", snap.player_moderations.len()),
            ACCENT_BLUE,
        );
        theme::badge_pill(
            ui,
            &format!("Local .vrcset Disk Cache: {}", snap.local_vrcset_moderations.len()),
            ACCENT_PURPLE,
        );
    });
    ui.add_space(4.0);

    ui.columns(2, |cols| {
        cols[0].label(RichText::new("VRChat Active Player Moderations").strong().color(ACCENT_CYAN));
        egui::ScrollArea::vertical().id_salt("pmods_scroll").max_height(430.0).show(&mut cols[0], |ui| {
            if snap.player_moderations.is_empty() {
                theme::card_frame().show(ui, |ui| {
                    ui.label(RichText::new("No player moderations (blocks, mutes, hideAvatar) loaded.").color(TEXT_DIM));
                });
            } else {
                for m in &snap.player_moderations {
                    let col = match m.mod_type.as_str() {
                        "block" => SEV_HIGH,
                        "mute" => SEV_WARNING,
                        _ => ACCENT_BLUE,
                    };
                    theme::card_frame().show(ui, |ui| {
                        ui.horizontal(|ui| {
                            theme::badge_pill(ui, &m.mod_type.to_uppercase(), col);
                            ui.label(RichText::new(mask_str(&m.target_display_name, sm)).strong().color(TEXT_MAIN));
                            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                if ui.small_button("Undo").clicked() {
                                    engine.unmoderate_player(m.target_user_id.clone(), m.mod_type.clone());
                                }
                                ui.label(RichText::new(&m.created).size(10.0).color(TEXT_DIM));
                            });
                        });
                    });
                    ui.add_space(2.0);
                }
            }
        });

        cols[1].label(RichText::new("VRChat Local .vrcset Avatar Overrides (Read-Only Cache)").strong().color(ACCENT_PURPLE));
        egui::ScrollArea::vertical().id_salt("vrcset_cache_scroll").max_height(430.0).show(&mut cols[1], |ui| {
            if snap.local_vrcset_moderations.is_empty() {
                theme::card_frame().show(ui, |ui| {
                    ui.label(RichText::new("No local VRChat .vrcset avatar hide/show overrides detected on disk.").color(TEXT_DIM));
                });
            } else {
                for (uid, code) in snap.local_vrcset_moderations.iter().take(120) {
                    let (lbl, col) = match *code {
                        4 => ("HIDE AVATAR", SEV_HIGH),
                        5 => ("SHOW AVATAR", SEV_TRUSTED),
                        _ => ("CUSTOM", TEXT_MUTED),
                    };
                    theme::card_frame().show(ui, |ui| {
                        ui.horizontal(|ui| {
                            theme::badge_pill(ui, lbl, col);
                            ui.label(RichText::new(mask_str(uid, sm)).monospace().size(11.0).color(TEXT_MAIN));
                        });
                    });
                    ui.add_space(2.0);
                }
            }
        });
    });
}

fn render_invite_messages_tab(
    ui: &mut Ui,
    state: &mut SocialViewState,
    snap: &Snapshot,
    engine: &SentinelEngine,
) {
    ui.horizontal_wrapped(|ui| {
        for (mtype, lbl) in [
            ("message", "Invite Message"),
            ("request", "Invite Request"),
            ("response", "Invite Response"),
            ("requestResponse", "Request Response"),
        ] {
            if theme::pill_toggle_button(ui, lbl, state.invite_msg_type == mtype, ACCENT_CYAN)
                .clicked()
            {
                state.invite_msg_type = mtype.to_string();
                engine.refresh_invite_messages(mtype);
            }
        }
        if ui.button("Refresh Slots").clicked() {
            engine.refresh_invite_messages(&state.invite_msg_type);
        }
    });
    ui.add_space(6.0);

    theme::card_frame().show(ui, |ui| {
        ui.horizontal_wrapped(|ui| {
            ui.label(format!("Edit Slot #{}:", state.invite_msg_slot));
            let w = (ui.available_width() - 220.0).clamp(160.0, 400.0);
            ui.add(
                egui::TextEdit::singleline(&mut state.invite_msg_draft)
                    .desired_width(w)
                    .hint_text("Custom VRChat invite slot text (max 64 chars)..."),
            );
            if ui.small_button("Save Slot").clicked() {
                engine.edit_invite_message(
                    &state.invite_msg_type,
                    state.invite_msg_slot,
                    state.invite_msg_draft.clone(),
                );
            }
        });
    });
    ui.add_space(6.0);

    egui::ScrollArea::vertical().id_salt("invite_msgs_scroll").show(ui, |ui| {
        for msg in &snap.invite_messages {
            theme::card_frame().show(ui, |ui| {
                ui.horizontal(|ui| {
                    theme::badge_pill(ui, &format!("Slot #{}", msg.slot), ACCENT_BLUE);
                    ui.label(RichText::new(&msg.message).color(TEXT_MAIN));
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if ui.small_button("Edit").clicked() {
                            state.invite_msg_slot = msg.slot;
                            state.invite_msg_draft = msg.message.clone();
                        }
                        if msg.remaining_cooldown_minutes > 0 {
                            theme::badge_pill(
                                ui,
                                &format!("Cooldown {}m", msg.remaining_cooldown_minutes),
                                SEV_WARNING,
                            );
                        }
                    });
                });
            });
            ui.add_space(2.0);
        }
    });
}

fn render_calendar_and_groups_tab(
    ui: &mut Ui,
    state: &mut SocialViewState,
    snap: &Snapshot,
    engine: &SentinelEngine,
) {
    ui.columns(2, |cols| {
        // Left: VRChat Group Calendar Explorer
        theme::card_frame().show(&mut cols[0], |ui| {
            ui.horizontal_wrapped(|ui| {
                ui.label(RichText::new("VRChat Group Calendar Events").strong().color(ACCENT_CYAN));
                for (m, lbl) in [("all", "Today/All"), ("following", "Following"), ("featured", "Featured")] {
                    if theme::pill_toggle_button(ui, lbl, state.calendar_mode == m, ACCENT_BLUE)
                        .clicked()
                    {
                        state.calendar_mode = m.to_string();
                        engine.refresh_calendar_events(m);
                    }
                }
            });
            ui.separator();
            egui::ScrollArea::vertical()
                .id_salt("calendar_events_scroll")
                .max_height(430.0)
                .show(ui, |ui| {
                    if snap.calendar_events.is_empty() {
                        ui.label(RichText::new("No calendar events loaded. Click Following / Featured / Today above.").color(TEXT_DIM));
                    }
                    for ev in &snap.calendar_events {
                        theme::card_frame().show(ui, |ui| {
                            ui.horizontal_wrapped(|ui| {
                                if ev.featured {
                                    theme::badge_pill(ui, "FEATURED", ACCENT_PURPLE);
                                }
                                theme::badge_pill(ui, &ev.category, ACCENT_BLUE);
                                ui.label(RichText::new(&ev.title).strong().color(TEXT_MAIN));
                                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                    let lbl = if ev.user_followed { "Unfollow" } else { "Follow" };
                                    if theme::pill_toggle_button(ui, lbl, ev.user_followed, SEV_TRUSTED).clicked() {
                                        engine.follow_calendar_event(&ev.owner_id, &ev.id, !ev.user_followed);
                                    }
                                });
                            });
                            if !ev.starts_at.is_empty() {
                                ui.label(RichText::new(format!("Starts: {}", ev.starts_at)).size(10.5).color(ACCENT_CYAN));
                            }
                            if !ev.description.is_empty() {
                                ui.label(RichText::new(&ev.description).size(11.0).color(TEXT_MUTED));
                            }
                        });
                        ui.add_space(3.0);
                    }
                });
        });

        // Right: Group Invites + Blocked Groups
        theme::card_frame().show(&mut cols[1], |ui| {
            ui.horizontal(|ui| {
                ui.label(RichText::new("Pending Group Invites & Blocked Groups").strong().color(SEV_HIGH));
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if ui.small_button("Refresh").clicked() {
                        engine.refresh_group_invites_and_blocked();
                    }
                });
            });
            ui.horizontal(|ui| {
                ui.add(
                    egui::TextEdit::singleline(&mut state.block_group_id_input)
                        .desired_width(220.0)
                        .hint_text("grp_... to block group"),
                );
                if ui.button("Block Group").clicked() && state.block_group_id_input.trim().starts_with("grp_") {
                    engine.block_group(state.block_group_id_input.trim());
                    state.block_group_id_input.clear();
                }
            });
            ui.separator();
            egui::ScrollArea::vertical()
                .id_salt("group_invites_blocked_scroll")
                .max_height(400.0)
                .show(ui, |ui| {
                    ui.label(RichText::new(format!("Group Invites ({})", snap.group_invites.len())).strong().color(ACCENT_CYAN));
                    for inv in &snap.group_invites {
                        theme::card_frame().show(ui, |ui| {
                            ui.horizontal(|ui| {
                                ui.label(RichText::new(&inv.name).strong().color(TEXT_MAIN));
                                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                    if ui.small_button("Decline").clicked() {
                                        engine.decline_or_unblock_group(&inv.group_id);
                                    }
                                    if ui.small_button("Accept").clicked() {
                                        engine.accept_group_invite(&inv.group_id);
                                    }
                                });
                            });
                        });
                        ui.add_space(2.0);
                    }
                    ui.add_space(8.0);
                    ui.label(RichText::new(format!("Blocked Groups ({})", snap.blocked_groups.len())).strong().color(SEV_HIGH));
                    for bg in &snap.blocked_groups {
                        theme::card_frame().show(ui, |ui| {
                            ui.horizontal(|ui| {
                                ui.label(RichText::new(&bg.name).strong().color(TEXT_MAIN));
                                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                    if ui.small_button("Unblock").clicked() {
                                        engine.decline_or_unblock_group(&bg.group_id);
                                    }
                                });
                            });
                        });
                        ui.add_space(2.0);
                    }
                });
        });
    });
}

fn render_avatars_and_mods_tab(
    ui: &mut Ui,
    state: &mut SocialViewState,
    snap: &Snapshot,
    engine: &SentinelEngine,
) {
    ui.columns(2, |cols| {
        // Own Uploaded Avatars (VRCX My Avatars)
        theme::card_frame().show(&mut cols[0], |ui| {
            ui.horizontal(|ui| {
                ui.label(RichText::new(format!("My Uploaded Avatars ({})", snap.own_avatars.len())).strong().color(ACCENT_CYAN));
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if ui.small_button("Refresh").clicked() {
                        engine.refresh_own_avatars();
                    }
                });
            });
            ui.separator();
            egui::ScrollArea::vertical().id_salt("own_avs_scroll").max_height(430.0).show(ui, |ui| {
                for a in &snap.own_avatars {
                    theme::card_frame().show(ui, |ui| {
                        ui.horizontal(|ui| {
                            theme::badge_pill(
                                ui,
                                &a.release_status,
                                if a.release_status == "public" { SEV_TRUSTED } else { ACCENT_PURPLE },
                            );
                            ui.label(RichText::new(&a.name).strong().color(TEXT_MAIN));
                            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                if ui.small_button("Wear").clicked() {
                                    engine.select_avatar(a.id.clone());
                                }
                                if ui.small_button("Copy ID").clicked() {
                                    ui.ctx().copy_text(a.id.clone());
                                }
                            });
                        });
                        ui.label(RichText::new(format!("{} • v{}", a.id, a.version)).size(10.0).color(TEXT_DIM));
                    });
                    ui.add_space(2.0);
                }
            });
        });

        // Avatar Moderations (VRCX avatarModeration.ts)
        theme::card_frame().show(&mut cols[1], |ui| {
            ui.horizontal(|ui| {
                ui.label(RichText::new(format!("Hidden / Moderated Avatars ({})", snap.avatar_moderations.len())).strong().color(SEV_HIGH));
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if ui.small_button("Refresh").clicked() {
                        engine.refresh_avatar_moderations();
                    }
                });
            });
            ui.horizontal(|ui| {
                ui.add(
                    egui::TextEdit::singleline(&mut state.hide_av_id_input)
                        .desired_width(240.0)
                        .hint_text("avtr_... to block globally"),
                );
                if ui.button("Hide Avatar ID").clicked() && state.hide_av_id_input.trim().starts_with("avtr_") {
                    engine.send_avatar_moderation(state.hide_av_id_input.trim(), "block");
                    state.hide_av_id_input.clear();
                }
            });
            ui.separator();
            egui::ScrollArea::vertical().id_salt("av_mods_scroll").max_height(400.0).show(ui, |ui| {
                for am in &snap.avatar_moderations {
                    theme::card_frame().show(ui, |ui| {
                        ui.horizontal(|ui| {
                            theme::badge_pill(ui, &am.moderation_type.to_uppercase(), SEV_HIGH);
                            ui.label(RichText::new(&am.target_avatar_id).color(TEXT_MAIN));
                            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                if ui.small_button("Remove").clicked() {
                                    engine.delete_avatar_moderation(&am.target_avatar_id, &am.moderation_type);
                                }
                            });
                        });
                    });
                    ui.add_space(2.0);
                }
            });
        });
    });
}

fn render_prints_and_reports_tab(
    ui: &mut Ui,
    state: &mut SocialViewState,
    snap: &Snapshot,
    engine: &SentinelEngine,
) {
    ui.columns(2, |cols| {
        // VRC+ Prints Vault
        theme::card_frame().show(&mut cols[0], |ui| {
            ui.horizontal(|ui| {
                ui.label(RichText::new(format!("VRC+ Prints ({})", snap.user_prints.len())).strong().color(ACCENT_PURPLE));
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if ui.small_button("Refresh Prints").clicked() {
                        engine.refresh_user_prints();
                    }
                });
            });
            ui.separator();
            egui::ScrollArea::vertical().id_salt("prints_scroll").max_height(430.0).show(ui, |ui| {
                for pr in &snap.user_prints {
                    theme::card_frame().show(ui, |ui| {
                        ui.horizontal(|ui| {
                            ui.label(RichText::new(pr.world_name.as_deref().unwrap_or("VRChat Print")).strong().color(TEXT_MAIN));
                            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                if theme::danger_button(ui, "Delete").clicked() {
                                    engine.delete_print(&pr.id);
                                }
                            });
                        });
                        if let Some(note) = &pr.note {
                            if !note.trim().is_empty() {
                                ui.label(RichText::new(note).size(11.0).color(TEXT_MUTED));
                            }
                        }
                        ui.label(RichText::new(format!("By {} • {}", pr.author_name.as_deref().unwrap_or("—"), pr.created_at)).size(10.0).color(TEXT_DIM));
                    });
                    ui.add_space(2.0);
                }
            });
        });

        // Moderation Reports
        theme::card_frame().show(&mut cols[1], |ui| {
            ui.horizontal(|ui| {
                ui.label(RichText::new(format!("My Submitted Moderation Reports ({})", snap.moderation_reports.len())).strong().color(SEV_HIGH));
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if ui.small_button("Refresh").clicked() {
                        engine.refresh_moderation_reports();
                    }
                });
            });
            ui.horizontal(|ui| {
                for t in ["user", "world", "avatar", "group"] {
                    if theme::pill_toggle_button(ui, t, state.report_type == t, ACCENT_BLUE).clicked() {
                        state.report_type = t.to_string();
                    }
                }
            });
            ui.horizontal(|ui| {
                ui.add(egui::TextEdit::singleline(&mut state.report_target_id).desired_width(210.0).hint_text("usr_ / wrld_ / avtr_ / grp_"));
                ui.add(egui::TextEdit::singleline(&mut state.report_cat).desired_width(90.0).hint_text("category"));
            });
            ui.horizontal(|ui| {
                ui.add(egui::TextEdit::singleline(&mut state.report_reason).desired_width(240.0).hint_text("Factual report reason..."));
                if ui.button("Submit Report").clicked() && !state.report_target_id.trim().is_empty() && !state.report_reason.trim().is_empty() {
                    engine.submit_moderation_report(
                        state.report_target_id.trim(),
                        &state.report_type,
                        &state.report_cat,
                        state.report_reason.trim().to_string(),
                    );
                    state.report_reason.clear();
                }
            });
            ui.separator();
            egui::ScrollArea::vertical().id_salt("mod_reports_scroll").max_height(330.0).show(ui, |ui| {
                for r in &snap.moderation_reports {
                    theme::card_frame().show(ui, |ui| {
                        ui.horizontal(|ui| {
                            theme::badge_pill(ui, &r.report_type.to_uppercase(), SEV_HIGH);
                            ui.label(RichText::new(r.target_display_name.as_deref().unwrap_or(&r.target_id)).strong().color(TEXT_MAIN));
                        });
                        ui.label(RichText::new(&r.reason).size(11.0).color(TEXT_MUTED));
                        ui.label(RichText::new(&r.created_at).size(10.0).color(TEXT_DIM));
                    });
                    ui.add_space(2.0);
                }
            });
        });
    });
}
