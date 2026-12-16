use crate::engine::{SentinelEngine, Snapshot};
use crate::models::{
    AutoShieldFlags, CustomTag, FieldModReport, Severity, WatchlistEntry, MODERATION_REASON_CODES,
};
use crate::theme::{
    self, ACCENT_BLUE, ACCENT_CYAN, ACCENT_GOLD, ACCENT_PURPLE, BG_CARD, BG_CARD_ALT,
    BORDER_CRISP, SEV_CRITICAL, SEV_TRUSTED, TEXT_DIM, TEXT_MAIN, TEXT_MUTED,
};
use crate::ui::helpers::mask_str;
use crate::ui::overlays::{hud_begin_frame, hud_drag_grip, hud_finish_frame, hud_prepare_viewport, OverlayState};
use eframe::egui;
use egui::{Color32, Pos2, RichText, Stroke, Ui, ViewportBuilder, ViewportId};
use std::collections::{BTreeSet, HashSet};
use uuid::Uuid;

#[derive(Debug, Clone)]
struct RadialCandidate {
    user_id: Option<String>,
    display_name: String,
    subtitle: String,
    accent: Color32,
}

pub struct RadialReportState {
    pub step: u8, // 0 = Radial Username Wheel, 1 = Reason Codes (01-40) + Clip + Comments + Tags
    pub user_search: String,
    pub wheel_page: usize,
    pub manual_name: String,
    pub manual_uid: String,
    pub selected_uid: Option<String>,
    pub selected_name: String,
    pub selected_codes: BTreeSet<String>,
    pub code_search: String,
    pub video_clip_link: String,
    pub comments: String,
    pub selected_tags: Vec<String>,
    pub new_tag_name: String,
    pub new_tag_color: String,
    pub status_banner: Option<String>,
}

impl Default for RadialReportState {
    fn default() -> Self {
        Self {
            step: 0,
            user_search: String::new(),
            wheel_page: 0,
            manual_name: String::new(),
            manual_uid: String::new(),
            selected_uid: None,
            selected_name: String::new(),
            selected_codes: BTreeSet::new(),
            code_search: String::new(),
            video_clip_link: String::new(),
            comments: String::new(),
            selected_tags: Vec::new(),
            new_tag_name: String::new(),
            new_tag_color: "#ef4444".to_string(),
            status_banner: None,
        }
    }
}

impl RadialReportState {
    pub fn select_target(&mut self, user_id: Option<String>, display_name: String) {
        self.selected_uid = user_id.filter(|u| !u.trim().is_empty());
        self.selected_name = display_name;
        self.step = 1;
        self.status_banner = None;
    }

    pub fn build_report(&self, snap: &Snapshot) -> FieldModReport {
        let now = chrono::Utc::now();
        let uid = self.selected_uid.clone().filter(|u| !u.trim().is_empty());
        let profile_url = if let Some(ref u) = uid {
            format!("https://vrchat.com/home/user/{}", u)
        } else {
            format!(
                "https://vrchat.com/home/search/{}",
                self.selected_name.trim().replace(' ', "%20")
            )
        };
        FieldModReport {
            id: Uuid::new_v4().to_string(),
            timestamp: now.timestamp_millis(),
            day_key: now.format("%Y-%m-%d").to_string(),
            instance_location: snap.instance.location.clone(),
            world_name: snap.instance.world_name.clone(),
            target_display_name: self.selected_name.clone(),
            target_user_id: uid,
            profile_url,
            codes: self.selected_codes.iter().cloned().collect(),
            video_clip_link: self.video_clip_link.trim().to_string(),
            comments: self.comments.trim().to_string(),
            tags: self.selected_tags.clone(),
        }
    }
}

fn sev_order_score(s: Severity) -> u8 {
    match s {
        Severity::Critical => 4,
        Severity::High => 3,
        Severity::Warning => 2,
        Severity::Info => 1,
        Severity::Trusted => 0,
    }
}

fn collect_radial_candidates(snap: &Snapshot) -> Vec<RadialCandidate> {
    let mut out = Vec::new();
    let mut seen: HashSet<String> = HashSet::new();

    // 1. Progressive AI Speaker Trace suspects first
    for s in &snap.speaker_suspect_tallies {
        let k = s.display_name.trim().to_ascii_lowercase();
        if !k.is_empty() && seen.insert(k) {
            out.push(RadialCandidate {
                user_id: s.user_id.clone(),
                display_name: s.display_name.clone(),
                subtitle: format!("AI Mic Trace ({}x | {} mic)", s.hit_count, s.talking_badge_hits),
                accent: SEV_CRITICAL,
            });
        }
    }

    // 2. Active lobby players (flagged/warned first, then normal)
    let mut lobby: Vec<_> = snap
        .players
        .iter()
        .filter(|p| !p.is_local_player)
        .collect();
    lobby.sort_by(|a, b| {
        let sa = a.highest_severity().map(sev_order_score).unwrap_or(0);
        let sb = b.highest_severity().map(sev_order_score).unwrap_or(0);
        sb.cmp(&sa)
            .then_with(|| a.display_name.to_ascii_lowercase().cmp(&b.display_name.to_ascii_lowercase()))
    });
    for p in lobby {
        let k = p.display_name.trim().to_ascii_lowercase();
        if !k.is_empty() && seen.insert(k) {
            let sev = p.highest_severity();
            let accent = sev.map(theme::sev_color).unwrap_or(ACCENT_CYAN);
            let av = p.current_avatar_name.as_deref().unwrap_or("Lobby User");
            let tr = p.trust_rank.as_deref().unwrap_or("User");
            out.push(RadialCandidate {
                user_id: p.user_id.clone(),
                display_name: p.display_name.clone(),
                subtitle: format!("{} · {}", tr, theme::truncate_ellipsis(av, 20)),
                accent,
            });
        }
    }

    // 3. Recent leavers (in case offender left or dropped portal right after slur)
    for p in snap.recent_left.iter().take(16) {
        let k = p.display_name.trim().to_ascii_lowercase();
        if !k.is_empty() && seen.insert(k) {
            let tr = p.trust_rank.as_deref().unwrap_or("User");
            out.push(RadialCandidate {
                user_id: p.user_id.clone(),
                display_name: p.display_name.clone(),
                subtitle: format!("Recent Leaver · {}", tr),
                accent: ACCENT_PURPLE,
            });
        }
    }

    out
}

pub fn render_radial_report_viewport(
    ctx: &egui::Context,
    overlay_state: &mut OverlayState,
    state: &mut RadialReportState,
    snap: &Snapshot,
    engine: &SentinelEngine,
) {
    if let Some((uid, dn)) = overlay_state.f12_preselect_user.take() {
        state.select_target(uid, dn);
        overlay_state.show_f12_report_overlay = true;
    }

    if !overlay_state.show_f12_report_overlay {
        return;
    }

    let vp_id = ViewportId::from_hash_of("angel_vision_f12_radial_report");
    let monitor = ctx
        .input(|i| i.viewport().monitor_size)
        .unwrap_or(egui::vec2(1920.0, 1080.0));
    let win_w = if state.step == 0 { 660.0 } else { 780.0 };
    let win_h = if state.step == 0 { 670.0 } else { 700.0 };
    let default_pos = egui::pos2(
        ((monitor.x - win_w) * 0.5).max(24.0),
        ((monitor.y - win_h) * 0.5).max(24.0),
    );

    let base_builder = ViewportBuilder::default()
        .with_title("Angel Vision — F12 Radial Moderation Report Menu")
        .with_inner_size([win_w, win_h])
        .with_decorations(false)
        .with_transparent(true)
        .with_always_on_top()
        .with_taskbar(true)
        .with_resizable(true);

    let (builder, snap_pos) = hud_prepare_viewport(ctx, vp_id, base_builder, default_pos);
    let sm = snap.settings.streamer_mode_enabled;

    ctx.show_viewport_immediate(vp_id, builder, |ui_ctx, _class| {
        hud_begin_frame(ui_ctx, snap_pos);
        if ui_ctx.input(|i| i.viewport().close_requested())
            || (!ui_ctx.wants_keyboard_input() && ui_ctx.input(|i| i.key_pressed(egui::Key::Escape)))
        {
            overlay_state.show_f12_report_overlay = false;
        }

        let border_col = if state.step == 0 { ACCENT_CYAN } else { ACCENT_GOLD };
        egui::CentralPanel::default()
            .frame(
                egui::Frame::none()
                    .fill(Color32::from_rgba_unmultiplied(7, 9, 14, 244))
                    .stroke(Stroke::new(1.5_f32, border_col))
                    .rounding(14.0)
                    .inner_margin(egui::Margin::same(12.0)),
            )
            .show(ui_ctx, |ui| {
                // Header Bar
                ui.horizontal(|ui| {
                    hud_drag_grip(ui, ui_ctx, true);
                    theme::badge_pill(ui, "F12 RADIAL REPORT", ACCENT_GOLD);
                    if let Some(wn) = &snap.instance.world_name {
                        theme::badge_pill(
                            ui,
                            &theme::truncate_ellipsis(&mask_str(wn, sm), 24),
                            ACCENT_CYAN,
                        );
                    }
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if theme::danger_button(ui, "✕ Close [F12]").clicked() {
                            overlay_state.show_f12_report_overlay = false;
                        }
                        if state.step == 1 && ui.small_button("← Radial User Wheel").clicked() {
                            state.step = 0;
                        }
                    });
                });
                ui.separator();

                if state.step == 0 {
                    render_radial_wheel_step(ui, state, snap, sm);
                } else {
                    render_codes_and_output_step(ui, state, snap, engine, sm);
                }
            });

        hud_finish_frame(ctx, ui_ctx, vp_id, true);
    });
}

fn render_radial_wheel_step(
    ui: &mut Ui,
    state: &mut RadialReportState,
    snap: &Snapshot,
    sm: bool,
) {
    let all_candidates = collect_radial_candidates(snap);
    let fq = state.user_search.trim().to_ascii_lowercase();
    let filtered: Vec<RadialCandidate> = all_candidates
        .into_iter()
        .filter(|c| {
            fq.is_empty()
                || c.display_name.to_ascii_lowercase().contains(&fq)
                || c.user_id
                    .as_deref()
                    .unwrap_or("")
                    .to_ascii_lowercase()
                    .contains(&fq)
                || c.subtitle.to_ascii_lowercase().contains(&fq)
        })
        .collect();

    const PAGE_SIZE: usize = 12;
    let total_pages = (filtered.len().max(1) + PAGE_SIZE - 1) / PAGE_SIZE;
    if state.wheel_page >= total_pages {
        state.wheel_page = 0;
    }
    let slice_start = state.wheel_page * PAGE_SIZE;
    let page_items: Vec<RadialCandidate> = filtered
        .iter()
        .skip(slice_start)
        .take(PAGE_SIZE)
        .cloned()
        .collect();

    ui.horizontal_wrapped(|ui| {
        ui.label(
            RichText::new("Select Target User on Wheel or Search:")
                .size(11.5)
                .strong()
                .color(TEXT_MAIN),
        );
        ui.add(
            egui::TextEdit::singleline(&mut state.user_search)
                .desired_width(210.0)
                .hint_text("Filter player name / UID..."),
        );
        if total_pages > 1 {
            if ui.small_button("◀ Prev 12").clicked() {
                state.wheel_page = if state.wheel_page == 0 {
                    total_pages - 1
                } else {
                    state.wheel_page - 1
                };
            }
            theme::badge_pill(
                ui,
                &format!("Ring {}/{}", state.wheel_page + 1, total_pages),
                ACCENT_CYAN,
            );
            if ui.small_button("Next 12 ▶").clicked() {
                state.wheel_page = (state.wheel_page + 1) % total_pages;
            }
        }
    });

    ui.add_space(4.0);

    // Radial Ring Visualization
    let wheel_dim = 408.0_f32;
    let mut clicked_candidate: Option<RadialCandidate> = None;
    ui.vertical_centered(|ui| {
        let (rect, resp) = ui.allocate_exact_size(
            egui::vec2(wheel_dim, wheel_dim),
            egui::Sense::click_and_drag(),
        );
        let painter = ui.painter_at(rect);
        let center = rect.center();
        let outer_r = wheel_dim * 0.48;
        let inner_r = 68.0_f32;

        // Outer ambient obsidian glow
        painter.circle_filled(center, outer_r, Color32::from_rgba_unmultiplied(11, 16, 26, 232));
        painter.circle_stroke(center, outer_r, Stroke::new(1.5_f32, ACCENT_CYAN));
        painter.circle_stroke(center, (outer_r + inner_r) * 0.5, Stroke::new(0.6_f32, BORDER_CRISP));

        let n = page_items.len().max(1);
        let step_angle = std::f32::consts::TAU / (n as f32);
        let hover_pos = resp.hover_pos();
        let mut hovered_idx: Option<usize> = None;

        if let Some(hp) = hover_pos {
            let v = hp - center;
            let dist = v.length();
            if dist >= inner_r && dist <= outer_r && !page_items.is_empty() {
                let mut ang = v.y.atan2(v.x) + std::f32::consts::FRAC_PI_2;
                if ang < 0.0 {
                    ang += std::f32::consts::TAU;
                }
                let shifted = (ang + step_angle * 0.5) % std::f32::consts::TAU;
                hovered_idx = Some(((shifted / step_angle).floor() as usize).min(page_items.len() - 1));
            }
        }

        if let Some(hi) = hovered_idx {
            ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
            if resp.clicked() {
                clicked_candidate = Some(page_items[hi].clone());
            }
        }

        for i in 0..n {
            let a_mid = -std::f32::consts::FRAC_PI_2 + (i as f32) * step_angle;
            let a_div = a_mid - step_angle * 0.5;
            let p_in = center + egui::vec2(a_div.cos(), a_div.sin()) * inner_r;
            let p_out = center + egui::vec2(a_div.cos(), a_div.sin()) * outer_r;
            painter.line_segment([p_in, p_out], Stroke::new(1.0_f32, BORDER_CRISP));

            if let Some(cand) = page_items.get(i) {
                let is_hov = hovered_idx == Some(i);
                let label_r = (inner_r + outer_r) * 0.53;
                let lp = center + egui::vec2(a_mid.cos(), a_mid.sin()) * label_r;
                let fill_col = if is_hov {
                    Color32::from_rgba_unmultiplied(cand.accent.r(), cand.accent.g(), cand.accent.b(), 64)
                } else {
                    Color32::from_rgba_unmultiplied(16, 22, 34, 215)
                };
                let stroke_w = if is_hov { 1.8_f32 } else { 1.0_f32 };
                let chip_rect = egui::Rect::from_center_size(lp, egui::vec2(108.0, 32.0));
                painter.rect(
                    chip_rect,
                    8.0,
                    fill_col,
                    Stroke::new(stroke_w, if is_hov { ACCENT_GOLD } else { cand.accent }),
                );
                let disp = theme::truncate_ellipsis(&mask_str(&cand.display_name, sm), 13);
                painter.text(
                    Pos2::new(lp.x, lp.y - 5.0),
                    egui::Align2::CENTER_CENTER,
                    disp,
                    egui::FontId::proportional(11.0),
                    if is_hov { Color32::WHITE } else { TEXT_MAIN },
                );
                let sub_short = theme::truncate_ellipsis(&cand.subtitle, 16);
                painter.text(
                    Pos2::new(lp.x, lp.y + 7.0),
                    egui::Align2::CENTER_CENTER,
                    sub_short,
                    egui::FontId::proportional(8.8),
                    cand.accent,
                );
            }
        }

        // Center Hub
        let hub_col = if hovered_idx.is_some() { ACCENT_GOLD } else { ACCENT_CYAN };
        painter.circle_filled(center, inner_r, Color32::from_rgb(10, 14, 24));
        painter.circle_stroke(center, inner_r, Stroke::new(1.8_f32, hub_col));

        if let Some(cand) = hovered_idx.and_then(|idx| page_items.get(idx)) {
            painter.text(
                Pos2::new(center.x, center.y - 12.0),
                egui::Align2::CENTER_CENTER,
                "CLICK TO REPORT",
                egui::FontId::proportional(9.5),
                ACCENT_GOLD,
            );
            painter.text(
                Pos2::new(center.x, center.y + 4.0),
                egui::Align2::CENTER_CENTER,
                theme::truncate_ellipsis(&mask_str(&cand.display_name, sm), 15),
                egui::FontId::proportional(12.0),
                TEXT_MAIN,
            );
            painter.text(
                Pos2::new(center.x, center.y + 20.0),
                egui::Align2::CENTER_CENTER,
                theme::truncate_ellipsis(&cand.subtitle, 18),
                egui::FontId::proportional(9.0),
                cand.accent,
            );
        } else {
            painter.text(
                Pos2::new(center.x, center.y - 8.0),
                egui::Align2::CENTER_CENTER,
                if page_items.is_empty() { "NO USERS" } else { "SELECT USER" },
                egui::FontId::proportional(11.5),
                ACCENT_CYAN,
            );
            painter.text(
                Pos2::new(center.x, center.y + 10.0),
                egui::Align2::CENTER_CENTER,
                format!("{} in queue", filtered.len()),
                egui::FontId::proportional(9.5),
                TEXT_DIM,
            );
        }
    });

    if let Some(c) = clicked_candidate {
        state.select_target(c.user_id, c.display_name);
        return;
    }

    ui.add_space(4.0);
    // Quick Click Pills + Manual Entry Fallback
    theme::card_frame().show(ui, |ui| {
        ui.horizontal_wrapped(|ui| {
            ui.label(RichText::new("Manual / Off-Lobby Target:").size(10.5).color(TEXT_DIM));
            ui.add(
                egui::TextEdit::singleline(&mut state.manual_name)
                    .desired_width(170.0)
                    .hint_text("VRChat DisplayName"),
            );
            ui.add(
                egui::TextEdit::singleline(&mut state.manual_uid)
                    .desired_width(190.0)
                    .hint_text("Optional usr_..."),
            );
            if ui.button("Next: Codes →").clicked() && !state.manual_name.trim().is_empty() {
                state.select_target(
                    Some(state.manual_uid.trim().to_string()),
                    state.manual_name.trim().to_string(),
                );
            }
        });
    });
}

fn render_codes_and_output_step(
    ui: &mut Ui,
    state: &mut RadialReportState,
    snap: &Snapshot,
    engine: &SentinelEngine,
    sm: bool,
) {
    let draft_report = state.build_report(snap);

    // Target Summary Header
    theme::highlighted_card_frame(ACCENT_GOLD, BG_CARD_ALT).show(ui, |ui| {
        ui.horizontal_wrapped(|ui| {
            ui.label(
                RichText::new(format!("Target: {}", mask_str(&draft_report.target_display_name, sm)))
                    .size(13.0)
                    .strong()
                    .color(TEXT_MAIN),
            );
            if let Some(uid) = &draft_report.target_user_id {
                theme::badge_pill(ui, uid, ACCENT_BLUE);
            }
            if ui.small_button("Open VRC Link").clicked() {
                crate::win32::open_external_url(&draft_report.profile_url);
            }
            ui.label(RichText::new(format!("Codes: {}", draft_report.format_codes_only())).strong().color(ACCENT_GOLD));
        });
    });

    ui.add_space(4.0);

    // Scrollable Body: Tags + Reason Codes (01-40) + Video Clip + Comments + Live Preview
    egui::ScrollArea::vertical()
        .id_salt("radial_step2_scroll")
        .max_height(500.0)
        .show(ui, |ui| {
            // 1. Selectable & Addable Tags (persisted for future use)
            theme::card_frame().show(ui, |ui| {
                ui.horizontal_wrapped(|ui| {
                    ui.label(RichText::new("Tags:").size(10.8).strong().color(ACCENT_PURPLE));
                    for ct in snap.custom_tags.iter().take(18) {
                        let sel = state.selected_tags.iter().any(|t| t.eq_ignore_ascii_case(&ct.name));
                        let col = theme::parse_hex_color(&ct.color, ACCENT_PURPLE);
                        if theme::clickable_badge(ui, &ct.name, col, sel).clicked() {
                            if sel {
                                state.selected_tags.retain(|t| !t.eq_ignore_ascii_case(&ct.name));
                            } else {
                                state.selected_tags.push(ct.name.clone());
                            }
                        }
                    }
                });
                ui.horizontal_wrapped(|ui| {
                    ui.add(
                        egui::TextEdit::singleline(&mut state.new_tag_name)
                            .desired_width(160.0)
                            .hint_text("New tag for future use..."),
                    );
                    for col_hex in ["#ef4444", "#f97316", "#eab308", "#22d3ee", "#a78bfa", "#10b981"] {
                        let col = theme::parse_hex_color(col_hex, ACCENT_CYAN);
                        if theme::clickable_badge(ui, "●", col, state.new_tag_color == col_hex).clicked() {
                            state.new_tag_color = col_hex.to_string();
                        }
                    }
                    if ui.small_button("+ Save & Select Tag").clicked()
                        && !state.new_tag_name.trim().is_empty()
                    {
                        let tname = state.new_tag_name.trim().to_string();
                        engine.upsert_custom_tag(CustomTag {
                            id: format!("tag-{}", tname.to_ascii_lowercase().replace(' ', "-")),
                            name: tname.clone(),
                            color: state.new_tag_color.clone(),
                            description: "Added from F12 Radial Report Menu".to_string(),
                            default_priority: 2,
                            alert_on_join: true,
                            created_at: 0,
                        });
                        if !state.selected_tags.iter().any(|t| t.eq_ignore_ascii_case(&tname)) {
                            state.selected_tags.push(tname);
                        }
                        state.new_tag_name.clear();
                    }
                });
            });

            ui.add_space(4.0);

            // 2. Reason Codes 01 - 40
            theme::card_frame().show(ui, |ui| {
                ui.horizontal_wrapped(|ui| {
                    ui.label(
                        RichText::new("Select Reason Code(s) [01–40]:")
                            .size(11.2)
                            .strong()
                            .color(ACCENT_CYAN),
                    );
                    ui.add(
                        egui::TextEdit::singleline(&mut state.code_search)
                            .desired_width(240.0)
                            .hint_text("Filter code # or description (e.g. 05, racism, bos)..."),
                    );
                    if !state.selected_codes.is_empty() && ui.small_button("Clear Codes").clicked() {
                        state.selected_codes.clear();
                    }
                });
                ui.add_space(3.0);
                let cq = state.code_search.trim().to_ascii_lowercase();
                ui.columns(2, |cols| {
                    let matching: Vec<_> = MODERATION_REASON_CODES
                        .iter()
                        .filter(|(c, d)| {
                            cq.is_empty()
                                || c.to_ascii_lowercase().contains(&cq)
                                || d.to_ascii_lowercase().contains(&cq)
                        })
                        .collect();
                    let mid = (matching.len() + 1) / 2;
                    for (col_idx, slice) in matching.chunks(mid.max(1)).enumerate() {
                        let ui = &mut cols[col_idx.min(1)];
                        for (code, desc) in slice {
                            let sel = state.selected_codes.contains(*code);
                            let lbl = format!("{} ┃ {}", code, desc);
                            if theme::pill_toggle_button(
                                ui,
                                &lbl,
                                sel,
                                if sel { SEV_CRITICAL } else { ACCENT_BLUE },
                            )
                            .clicked()
                            {
                                if sel {
                                    state.selected_codes.remove(*code);
                                } else {
                                    state.selected_codes.insert((*code).to_string());
                                }
                            }
                        }
                    }
                });
            });

            ui.add_space(4.0);

            // 3. Video Clip Link & Comments
            theme::card_frame().show(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.label(RichText::new("Video Clip Link:").size(10.8).color(TEXT_MUTED));
                    ui.add(
                        egui::TextEdit::singleline(&mut state.video_clip_link)
                            .desired_width(f32::INFINITY)
                            .hint_text("https://... (Medal, Streamable, YouTube, Discord CDN...)"),
                    );
                });
                ui.label(RichText::new("Comments:").size(10.8).color(TEXT_MUTED));
                ui.add(
                    egui::TextEdit::multiline(&mut state.comments)
                        .desired_rows(2)
                        .desired_width(f32::INFINITY)
                        .hint_text("Incident context, timestamps, exact quotes, witnesses..."),
                );
            });

            ui.add_space(4.0);

            // 4. Exact Copy Preview
            let preview_txt = state.build_report(snap).format_structured_report();
            theme::highlighted_card_frame(BORDER_CRISP, BG_CARD).show(ui, |ui| {
                ui.label(RichText::new("Formatted Report Output Preview:").size(10.0).color(TEXT_DIM));
                ui.label(RichText::new(&preview_txt).size(10.5).monospace().color(TEXT_MAIN));
            });
        });

    ui.add_space(4.0);
    if let Some(ref st) = state.status_banner {
        ui.label(RichText::new(st).size(10.8).strong().color(SEV_TRUSTED));
    }

    ui.horizontal_wrapped(|ui| {
        if ui.button("Copy Codes Only").clicked() {
            let codes = draft_report.format_codes_only();
            ui.ctx().copy_text(codes.clone());
            state.status_banner = Some(format!("Copied codes: {}", codes));
        }
        if ui.button("Copy Full Info").clicked() {
            let full = draft_report.format_structured_report();
            ui.ctx().copy_text(full);
            state.status_banner = Some("Copied full structured report to clipboard.".to_string());
        }
        if ui.button("Save Report to Archive").clicked() {
            engine.save_field_mod_report(draft_report.clone());
            state.status_banner = Some("Saved report to F12 Reports Archive.".to_string());
        }
        if ui.button("Save & Copy Full Info").clicked() {
            let full = draft_report.format_structured_report();
            ui.ctx().copy_text(full);
            engine.save_field_mod_report(draft_report.clone());
            state.status_banner = Some("Saved to Archive AND copied full info!".to_string());
        }
        if ui.small_button("Save + Watchlist (Evader Branched)").clicked() {
            let full = draft_report.format_structured_report();
            ui.ctx().copy_text(full);
            let mut wl = WatchlistEntry {
                id: format!(
                    "wl-user-{}",
                    draft_report
                        .target_user_id
                        .as_deref()
                        .unwrap_or(&draft_report.target_display_name)
                        .to_ascii_lowercase()
                ),
                entity_type: "user".to_string(),
                target_value: draft_report
                    .target_user_id
                    .clone()
                    .unwrap_or_else(|| draft_report.target_display_name.clone()),
                display_name: draft_report.target_display_name.clone(),
                severity: Severity::High,
                priority: 1,
                tags: draft_report.tags.clone(),
                notes: format!(
                    "[Codes {}] {}",
                    draft_report.format_codes_only(),
                    draft_report.comments
                ),
                alert_on_join: true,
                alert_on_online: true,
                alert_on_offline: false,
                sound_enabled: true,
                tts_enabled: true,
                silent: false,
                auto_shield: AutoShieldFlags::default(),
                last_known_state: "unknown".to_string(),
                last_known_location: draft_report.instance_location.clone(),
                last_status_change: None,
                created_at: draft_report.timestamp,
                updated_at: draft_report.timestamp,
            };
            wl.set_ban_evader_branch(true);
            engine.upsert_watchlist(wl);
            engine.save_field_mod_report(draft_report);
            state.status_banner = Some("Saved Report + Copied + Added Branched Watchlist!".to_string());
        }
    });
}
