use crate::models::Severity;
use eframe::egui::{self, Color32, Margin, RichText, Rounding, Stroke};

// Angel Vision — Celestial Obsidian Dark Palette: deep midnight glass, cyan-violet luminescence, high legibility
pub const BG_ROOT: Color32 = Color32::from_rgb(5, 7, 13);
pub const BG_PANEL: Color32 = Color32::from_rgb(8, 12, 21);
pub const BG_CARD: Color32 = Color32::from_rgb(13, 18, 30);
pub const BG_CARD_ALT: Color32 = Color32::from_rgb(18, 24, 40);
pub const BG_INPUT: Color32 = Color32::from_rgb(7, 9, 17);
pub const BORDER_SUBTLE: Color32 = Color32::from_rgb(31, 41, 66);
pub const BORDER_CRISP: Color32 = BORDER_SUBTLE;
pub const BORDER_GLASS: Color32 = Color32::from_rgb(40, 53, 84);
pub const BORDER_ACCENT: Color32 = Color32::from_rgb(56, 189, 248);
pub const TEXT_MAIN: Color32 = Color32::from_rgb(236, 241, 250);
pub const TEXT_MUTED: Color32 = Color32::from_rgb(154, 168, 194);
pub const TEXT_DIM: Color32 = Color32::from_rgb(102, 118, 148);

pub const ACCENT_CYAN: Color32 = Color32::from_rgb(34, 211, 238);
pub const ACCENT_BLUE: Color32 = Color32::from_rgb(56, 189, 248);
pub const ACCENT_PURPLE: Color32 = Color32::from_rgb(167, 139, 250);
pub const ACCENT_GOLD: Color32 = Color32::from_rgb(245, 200, 92);

pub const SEV_CRITICAL: Color32 = Color32::from_rgb(244, 63, 94);
pub const SEV_HIGH: Color32 = Color32::from_rgb(251, 146, 60);
pub const SEV_WARNING: Color32 = Color32::from_rgb(251, 191, 36);
pub const SEV_INFO: Color32 = Color32::from_rgb(56, 189, 248);
pub const SEV_TRUSTED: Color32 = Color32::from_rgb(16, 185, 129);

/// Forces the Obsidian Dark theme on the given `egui::Context` if Windows Light Mode
/// or a newly spawned secondary viewport reset `ThemePreference` or `Visuals`.
pub fn ensure_black_theme(ctx: &egui::Context) {
    let needs_apply = ctx.options(|o| o.theme_preference != egui::ThemePreference::Dark)
        || !ctx.style().visuals.dark_mode
        || ctx.style().visuals.panel_fill != BG_PANEL
        || ctx.style().visuals.window_fill != BG_ROOT;
    if needs_apply {
        apply_black_theme(ctx);
    }
}

pub fn apply_black_theme(ctx: &egui::Context) {
    ctx.set_theme(egui::ThemePreference::Dark);

    let mut visuals = egui::Visuals::dark();
    visuals.dark_mode = true;
    visuals.override_text_color = Some(TEXT_MAIN);
    visuals.panel_fill = BG_PANEL;
    visuals.window_fill = BG_ROOT;
    visuals.faint_bg_color = BG_CARD;
    visuals.extreme_bg_color = BG_INPUT;
    visuals.code_bg_color = BG_CARD_ALT;

    visuals.window_stroke = Stroke::new(1.0_f32, Color32::from_rgb(38, 46, 68));
    visuals.window_rounding = Rounding::same(8.0);
    visuals.menu_rounding = Rounding::same(7.0);
    visuals.window_shadow = egui::epaint::Shadow::NONE;
    visuals.popup_shadow = egui::epaint::Shadow::NONE;

    visuals.widgets.noninteractive.bg_fill = BG_CARD;
    visuals.widgets.noninteractive.weak_bg_fill = BG_CARD;
    visuals.widgets.noninteractive.bg_stroke = Stroke::new(1.0_f32, BORDER_SUBTLE);
    visuals.widgets.noninteractive.fg_stroke = Stroke::new(1.0_f32, TEXT_MAIN);
    visuals.widgets.noninteractive.rounding = Rounding::same(5.0);

    visuals.widgets.inactive.bg_fill = Color32::from_rgb(19, 23, 33);
    visuals.widgets.inactive.weak_bg_fill = Color32::from_rgb(16, 20, 29);
    visuals.widgets.inactive.bg_stroke = Stroke::new(1.0_f32, Color32::from_rgb(38, 45, 62));
    visuals.widgets.inactive.fg_stroke = Stroke::new(1.0_f32, TEXT_MAIN);
    visuals.widgets.inactive.rounding = Rounding::same(5.0);

    visuals.widgets.hovered.bg_fill = Color32::from_rgb(22, 38, 54);
    visuals.widgets.hovered.weak_bg_fill = Color32::from_rgb(22, 38, 54);
    visuals.widgets.hovered.bg_stroke = Stroke::new(1.0_f32, ACCENT_CYAN);
    visuals.widgets.hovered.fg_stroke = Stroke::new(1.2_f32, Color32::WHITE);
    visuals.widgets.hovered.rounding = Rounding::same(5.0);

    visuals.widgets.active.bg_fill = Color32::from_rgb(20, 54, 74);
    visuals.widgets.active.weak_bg_fill = Color32::from_rgb(20, 54, 74);
    visuals.widgets.active.bg_stroke = Stroke::new(1.0_f32, ACCENT_CYAN);
    visuals.widgets.active.fg_stroke = Stroke::new(1.2_f32, Color32::WHITE);
    visuals.widgets.active.rounding = Rounding::same(5.0);

    visuals.widgets.open.bg_fill = BG_CARD_ALT;
    visuals.widgets.open.weak_bg_fill = BG_CARD_ALT;
    visuals.widgets.open.bg_stroke = Stroke::new(1.0_f32, ACCENT_CYAN);
    visuals.widgets.open.fg_stroke = Stroke::new(1.2_f32, Color32::WHITE);
    visuals.widgets.open.rounding = Rounding::same(5.0);

    visuals.selection.bg_fill = Color32::from_rgba_unmultiplied(34, 211, 238, 44);
    visuals.selection.stroke = Stroke::new(1.0_f32, ACCENT_CYAN);

    // Apply Obsidian Dark to BOTH Dark and Light style slots so Windows Light Mode
    // or secondary viewport initialization can never revert any panel or popup to white.
    ctx.set_visuals_of(egui::Theme::Dark, visuals.clone());
    ctx.set_visuals_of(egui::Theme::Light, visuals.clone());
    ctx.set_visuals(visuals);

    let mut style = (*ctx.style()).clone();
    style.wrap_mode = Some(egui::TextWrapMode::Wrap);
    style.spacing.item_spacing = egui::vec2(5.0, 4.0);
    style.spacing.button_padding = egui::vec2(6.5, 2.5);
    style.spacing.window_margin = Margin::same(8.0);
    style.spacing.indent = 14.0;
    style.interaction.tooltip_delay = 0.22;
    for (text_style, font_id) in style.text_styles.iter_mut() {
        match text_style {
            egui::TextStyle::Small => font_id.size = 9.8,
            egui::TextStyle::Body => font_id.size = 11.2,
            egui::TextStyle::Button => font_id.size = 10.8,
            egui::TextStyle::Heading => font_id.size = 14.0,
            egui::TextStyle::Monospace => font_id.size = 10.2,
            _ => {}
        }
    }
    ctx.set_style(style);
}

pub fn sev_color(s: Severity) -> Color32 {
    match s {
        Severity::Critical => SEV_CRITICAL,
        Severity::High => SEV_HIGH,
        Severity::Warning => SEV_WARNING,
        Severity::Info => SEV_INFO,
        Severity::Trusted => SEV_TRUSTED,
    }
}

pub fn sev_bg(s: Severity) -> Color32 {
    match s {
        Severity::Critical => Color32::from_rgb(26, 11, 17),
        Severity::High => Color32::from_rgb(26, 16, 11),
        Severity::Warning => Color32::from_rgb(25, 20, 11),
        Severity::Info => Color32::from_rgb(12, 20, 29),
        Severity::Trusted => Color32::from_rgb(10, 23, 19),
    }
}

pub fn parse_hex_color(hex: &str, fallback: Color32) -> Color32 {
    let clean = hex.trim().trim_start_matches('#');
    if clean.len() == 6 {
        if let (Ok(r), Ok(g), Ok(b)) = (
            u8::from_str_radix(&clean[0..2], 16),
            u8::from_str_radix(&clean[2..4], 16),
            u8::from_str_radix(&clean[4..6], 16),
        ) {
            return Color32::from_rgb(r, g, b);
        }
    }
    fallback
}

pub fn card_frame() -> egui::Frame {
    egui::Frame::none()
        .fill(BG_CARD)
        .stroke(Stroke::new(1.0_f32, BORDER_GLASS))
        .rounding(Rounding::same(9.0))
        .inner_margin(Margin::symmetric(10.0, 8.0))
}

pub fn compact_card_frame() -> egui::Frame {
    egui::Frame::none()
        .fill(BG_CARD)
        .stroke(Stroke::new(1.0_f32, BORDER_SUBTLE))
        .rounding(Rounding::same(8.0))
        .inner_margin(Margin::symmetric(9.0, 6.0))
}

pub fn glass_card_frame(accent: Color32) -> egui::Frame {
    let border = Color32::from_rgba_unmultiplied(accent.r(), accent.g(), accent.b(), 105);
    let fill = Color32::from_rgb(11, 15, 26);
    egui::Frame::none()
        .fill(fill)
        .stroke(Stroke::new(1.0_f32, border))
        .rounding(Rounding::same(9.0))
        .inner_margin(Margin::symmetric(10.0, 8.0))
}

pub fn status_dot(ui: &mut egui::Ui, color: Color32, size: f32) {
    let (rect, _) = ui.allocate_exact_size(egui::vec2(size, size), egui::Sense::hover());
    ui.painter().circle_filled(rect.center(), size * 0.5, color);
}

pub fn vu_meter_bar(ui: &mut egui::Ui, level_pct: u8, active: bool, accent: Color32) {
    let desired = egui::vec2(ui.available_width().clamp(80.0, 190.0), 8.0);
    let (rect, _) = ui.allocate_exact_size(desired, egui::Sense::hover());
    let painter = ui.painter();
    painter.rect_filled(rect, Rounding::same(4.0), Color32::from_rgb(18, 22, 31));
    painter.rect_stroke(rect, Rounding::same(4.0), Stroke::new(1.0_f32, BORDER_SUBTLE));
    if active && level_pct > 0 {
        let frac = (level_pct.min(100) as f32) / 100.0;
        let fill_w = (rect.width() * frac).max(5.0);
        let fill_rect = egui::Rect::from_min_size(rect.min, egui::vec2(fill_w, rect.height()));
        let col = if level_pct > 82 { SEV_WARNING } else { accent };
        painter.rect_filled(fill_rect, Rounding::same(4.0), col);
    }
}

pub fn shield_toggle_pill(
    ui: &mut egui::Ui,
    label: &str,
    active: bool,
    active_col: Color32,
) -> egui::Response {
    let fill = if active {
        Color32::from_rgba_unmultiplied(active_col.r(), active_col.g(), active_col.b(), 52)
    } else {
        Color32::from_rgb(17, 21, 30)
    };
    let stroke = if active { active_col } else { Color32::from_rgb(38, 44, 58) };
    let fg = if active { Color32::WHITE } else { TEXT_DIM };
    ui.add(
        egui::Button::new(RichText::new(label).size(10.0).strong().color(fg))
            .fill(fill)
            .stroke(Stroke::new(1.0_f32, stroke))
            .rounding(Rounding::same(5.0)),
    )
}

pub fn highlighted_card_frame(border: Color32, fill: Color32) -> egui::Frame {
    let soft_border = Color32::from_rgba_unmultiplied(border.r(), border.g(), border.b(), 115);
    egui::Frame::none()
        .fill(fill)
        .stroke(Stroke::new(1.0_f32, soft_border))
        .rounding(Rounding::same(7.0))
        .inner_margin(Margin::symmetric(9.0, 7.0))
}

pub fn badge_pill(ui: &mut egui::Ui, label: &str, fg: Color32) {
    let bg = Color32::from_rgba_unmultiplied(fg.r(), fg.g(), fg.b(), 26);
    let border = Color32::from_rgba_unmultiplied(fg.r(), fg.g(), fg.b(), 95);
    let max_chars = 56usize;
    let shown = truncate_ellipsis(label, max_chars);
    let resp = egui::Frame::none()
        .fill(bg)
        .stroke(Stroke::new(1.0_f32, border))
        .rounding(Rounding::same(8.0))
        .inner_margin(Margin::symmetric(5.5, 1.0))
        .show(ui, |ui| {
            ui.style_mut().wrap_mode = Some(egui::TextWrapMode::Truncate);
            ui.label(RichText::new(&shown).size(9.8).strong().color(fg));
        })
        .response;
    if label.chars().count() > max_chars {
        resp.on_hover_text(label);
    }
}

pub fn clickable_badge(ui: &mut egui::Ui, label: &str, fg: Color32, active: bool) -> egui::Response {
    let fill = if active {
        Color32::from_rgba_unmultiplied(fg.r(), fg.g(), fg.b(), 44)
    } else {
        Color32::from_rgb(17, 20, 29)
    };
    let stroke_col = if active {
        Color32::from_rgba_unmultiplied(fg.r(), fg.g(), fg.b(), 150)
    } else {
        BORDER_SUBTLE
    };
    let text_col = if active { Color32::WHITE } else { TEXT_MUTED };
    let shown = truncate_ellipsis(label, 52);
    let resp = ui.scope(|ui| {
        ui.style_mut().wrap_mode = Some(egui::TextWrapMode::Truncate);
        ui.add(
            egui::Button::new(RichText::new(&shown).size(10.0).strong().color(text_col))
                .fill(fill)
                .stroke(Stroke::new(1.0_f32, stroke_col))
                .rounding(Rounding::same(8.0)),
        )
    });
    if label.chars().count() > 52 {
        resp.inner.on_hover_text(label)
    } else {
        resp.inner
    }
}

pub fn pill_toggle_button(ui: &mut egui::Ui, label: &str, active: bool, active_col: Color32) -> egui::Response {
    let fill = if active {
        Color32::from_rgba_unmultiplied(active_col.r(), active_col.g(), active_col.b(), 36)
    } else {
        Color32::from_rgb(17, 21, 30)
    };
    let stroke = if active {
        Color32::from_rgba_unmultiplied(active_col.r(), active_col.g(), active_col.b(), 165)
    } else {
        BORDER_SUBTLE
    };
    let fg = if active { active_col } else { TEXT_MUTED };
    ui.add(
        egui::Button::new(RichText::new(label).size(10.5).strong().color(fg))
            .fill(fill)
            .stroke(Stroke::new(1.0_f32, stroke))
            .rounding(Rounding::same(6.0)),
    )
}

pub fn danger_button(ui: &mut egui::Ui, label: &str) -> egui::Response {
    ui.add(
        egui::Button::new(RichText::new(label).size(10.5).strong().color(Color32::from_rgb(254, 205, 211)))
            .fill(Color32::from_rgba_unmultiplied(244, 63, 94, 34))
            .stroke(Stroke::new(1.0_f32, Color32::from_rgba_unmultiplied(244, 63, 94, 155)))
            .rounding(Rounding::same(6.0)),
    )
}

/// Renders a username clickable button that stands out in a high-contrast colored pill frame
/// whenever a moderation action (`kicked`, `banned`, `warned`, `muted`, `blocked`, etc.) exists on the user.
pub fn highlighted_username_button(
    ui: &mut egui::Ui,
    text: &str,
    highlight: Option<(&str, Color32, &str)>,
    fallback_color: Color32,
    font_size: f32,
) -> egui::Response {
    if let Some((badge, hl_col, detail)) = highlight {
        let fill = Color32::from_rgba_unmultiplied(hl_col.r(), hl_col.g(), hl_col.b(), 42);
        let stroke = Stroke::new(1.3_f32, hl_col);
        let resp = ui.add(
            egui::Button::new(RichText::new(text).size(font_size).strong().color(hl_col))
                .fill(fill)
                .stroke(stroke)
                .rounding(Rounding::same(6.0)),
        );
        badge_pill(ui, badge, hl_col);
        if !detail.trim().is_empty() {
            return resp.on_hover_text(format!("[{}] {}", badge, detail));
        }
        return resp;
    }
    ui.add(
        egui::Button::new(RichText::new(text).size(font_size).strong().color(fallback_color))
            .frame(false),
    )
}

pub fn truncate_ellipsis(s: &str, max_chars: usize) -> String {
    if max_chars < 2 {
        return s.to_string();
    }
    if s.chars().count() > max_chars {
        format!("{}…", s.chars().take(max_chars - 1).collect::<String>())
    } else {
        s.to_string()
    }
}

/// Renders a header with left content and right-aligned action buttons safely without
/// ever nesting `right_to_left` inside `horizontal_wrapped` (which breaks egui wrap bounds!).
pub fn split_header_row(
    ui: &mut egui::Ui,
    left: impl FnOnce(&mut egui::Ui),
    right: impl FnOnce(&mut egui::Ui),
) {
    let avail = ui.available_width();
    if avail < 520.0 {
        ui.horizontal_wrapped(left);
        ui.horizontal_wrapped(right);
    } else {
        ui.horizontal(|ui| {
            ui.set_max_width(avail);
            left(ui);
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), right);
        });
    }
}

pub fn kpi_card(ui: &mut egui::Ui, title: &str, value: &str, sub: &str, color: Color32) {
    let avail = ui.available_width();
    card_frame().show(ui, |ui| {
        let inner = (avail - 22.0).max(80.0);
        ui.set_min_width(inner);
        ui.set_max_width(inner);
        ui.label(RichText::new(title).size(9.2).strong().color(TEXT_DIM));
        ui.label(RichText::new(value).size(15.5).strong().color(color));
        ui.label(RichText::new(truncate_ellipsis(sub, 34)).size(9.2).color(TEXT_MUTED));
    });
}

/// Compact crisp sparkline chart used by Angel Vision FPS / Ping telemetry HUDs and panels.
pub fn sparkline_chart(
    ui: &mut egui::Ui,
    samples: &[f32],
    height: f32,
    line_col: Color32,
    min_span: f32,
) {
    let desired = egui::vec2(ui.available_width().max(70.0), height);
    let (rect, _) = ui.allocate_exact_size(desired, egui::Sense::hover());
    let painter = ui.painter();
    painter.rect_filled(rect, Rounding::same(5.0), BG_INPUT);
    painter.rect_stroke(rect, Rounding::same(5.0), Stroke::new(1.0_f32, BORDER_SUBTLE));
    if samples.len() < 2 {
        return;
    }
    let mut vmin = f32::INFINITY;
    let mut vmax = f32::NEG_INFINITY;
    for &v in samples {
        if v.is_finite() {
            vmin = vmin.min(v);
            vmax = vmax.max(v);
        }
    }
    if !vmin.is_finite() || !vmax.is_finite() {
        return;
    }
    let span = (vmax - vmin).max(min_span);
    let lo = (vmin - span * 0.1).max(0.0);
    let hi = lo + span * 1.2;
    let inner = rect.shrink2(egui::vec2(4.0, 4.0));
    let n = samples.len();
    let mut pts = Vec::with_capacity(n);
    for (idx, &v) in samples.iter().enumerate() {
        let t_x = idx as f32 / (n - 1) as f32;
        let t_y = ((v - lo) / (hi - lo).max(0.001)).clamp(0.0, 1.0);
        let x = inner.left() + t_x * inner.width();
        let y = inner.bottom() - t_y * inner.height();
        pts.push(egui::pos2(x, y));
    }
    if pts.len() >= 2 {
        painter.add(egui::Shape::line(pts, Stroke::new(1.6_f32, line_col)));
    }
}
