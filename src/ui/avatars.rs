use crate::engine::{SentinelEngine, Snapshot};
use crate::models::{
    AvatarHistoryRecord, LivePlayer, NoteEntityType, PersistentNote, Severity, WatchlistEntry,
};
use crate::theme::{
    self, ACCENT_BLUE, ACCENT_CYAN, ACCENT_GOLD, ACCENT_PURPLE, BG_CARD, BG_CARD_ALT, BORDER_CRISP,
    SEV_CRITICAL, SEV_HIGH, SEV_TRUSTED, SEV_WARNING, TEXT_DIM, TEXT_MAIN, TEXT_MUTED,
};
use crate::ui::helpers::{
    fmt_ts, fmt_ts_short, is_avatar_watched, mask_str, mod_hl_tuple, toggle_watch_avatar,
    PlayerModalTarget,
};
use egui::{Color32, RichText, Ui};
use std::collections::HashSet;
use uuid::Uuid;

pub struct AvatarsViewState {
    pub form_name: String,
    pub form_id: String,
    pub form_author: String,
    pub form_category: String,
    pub form_severity: Severity,
    pub form_note: String,
    pub form_pinned: bool,
    pub form_alert_on_join: bool,
    pub form_sound_on_hit: bool,
    pub form_editing_note_id: Option<String>,
    pub form_status: Option<String>,

    pub live_q: String,
    pub live_only_flagged: bool,
    pub right_tab: u8, // 0 = Flagged & Watched, 1 = Avatar Notes, 2 = Seen Avatar History
    pub right_q: String,

    pub notes_cache: Vec<PersistentNote>,
    pub notes_dirty: bool,
    pub notes_fetched_at: Option<std::time::Instant>,

    pub hist_cache: Vec<AvatarHistoryRecord>,
    pub hist_cache_q: String,
    pub hist_fetched_at: Option<std::time::Instant>,
}

impl Default for AvatarsViewState {
    fn default() -> Self {
        Self {
            form_name: String::new(),
            form_id: String::new(),
            form_author: String::new(),
            form_category: "Crasher".to_string(),
            form_severity: Severity::Critical,
            form_note: String::new(),
            form_pinned: true,
            form_alert_on_join: true,
            form_sound_on_hit: true,
            form_editing_note_id: None,
            form_status: None,

            live_q: String::new(),
            live_only_flagged: false,
            right_tab: 0,
            right_q: String::new(),

            notes_cache: Vec::new(),
            notes_dirty: true,
            notes_fetched_at: None,

            hist_cache: Vec::new(),
            hist_cache_q: String::new(),
            hist_fetched_at: None,
        }
    }
}

fn norm_avatar_key(s: &str) -> String {
    s.trim().to_ascii_lowercase()
}

pub fn matching_avatar_watchlist<'a>(
    snap: &'a Snapshot,
    avatar_id: Option<&str>,
    avatar_name: &str,
) -> Option<&'a WatchlistEntry> {
    let id_low = avatar_id.unwrap_or("").trim().to_ascii_lowercase();
    let name_low = avatar_name.trim().to_ascii_lowercase();
    snap.watchlist
        .iter()
        .filter(|w| w.entity_type == "avatar")
        .filter(|w| {
            let t = w.target_value.trim().to_ascii_lowercase();
            let d = w.display_name.trim().to_ascii_lowercase();
            (!id_low.is_empty() && !t.is_empty() && t == id_low)
                || (!name_low.is_empty()
                    && ((!t.is_empty()
                        && (name_low == t || (t.len() >= 3 && name_low.contains(&t))))
                        || (!d.is_empty()
                            && (name_low == d || (d.len() >= 3 && name_low.contains(&d))))))
        })
        .min_by_key(|w| w.priority)
}

pub fn is_avatar_flagged_p1(
    snap: &Snapshot,
    avatar_id: Option<&str>,
    avatar_name: &str,
) -> bool {
    matching_avatar_watchlist(snap, avatar_id, avatar_name)
        .map(|w| w.priority <= 1 || w.severity >= Severity::Critical)
        .unwrap_or(false)
}

pub fn count_live_flagged_or_heavy(snap: &Snapshot) -> usize {
    snap.players
        .iter()
        .filter(|p| {
            let av_name = p.current_avatar_name.as_deref().unwrap_or("");
            let wl_hit = p
                .watchlist_matches
                .iter()
                .any(|w| w.entity_type == "avatar")
                || (!av_name.is_empty()
                    && is_avatar_watched(snap, p.current_avatar_id.as_deref(), av_name));
            let ai_hit = p
                .avatar_ai_report
                .as_ref()
                .map(|r| r.verdict == "CRASHER_RISK" || r.verdict == "HEAVY_FX")
                .unwrap_or(false);
            let particle_hit = p.last_avatar_particles.unwrap_or(0) >= 25
                || p.last_avatar_size_mb.unwrap_or(0.0) >= 80.0;
            let note_hit = p.recent_avatar_notice.is_some();
            wl_hit || ai_hit || particle_hit || note_hit
        })
        .count()
}

pub fn upsert_avatar_watchlist(
    engine: &SentinelEngine,
    snap: &Snapshot,
    avatar_id: Option<&str>,
    avatar_name: &str,
    author: Option<&str>,
    category: &str,
    severity: Severity,
    priority: u8,
    custom_note: &str,
    alert_on_join: bool,
    sound_enabled: bool,
) {
    let clean_name = avatar_name.trim();
    let clean_id = avatar_id.map(|s| s.trim()).filter(|s| !s.is_empty());
    let target = clean_id.unwrap_or(clean_name);
    if target.is_empty() {
        return;
    }

    let existing = matching_avatar_watchlist(snap, clean_id, clean_name);
    let entry_id = existing
        .map(|w| w.id.clone())
        .unwrap_or_else(|| format!("wl-avatar-{}", norm_avatar_key(target)));

    let mut tags: Vec<String> = Vec::new();
    let cat_clean = category.trim();
    if !cat_clean.is_empty() {
        tags.push(cat_clean.to_string());
    }
    if priority <= 1 || severity >= Severity::Critical {
        if !tags.iter().any(|t| t.eq_ignore_ascii_case("AvatarFlag")) {
            tags.push("AvatarFlag".to_string());
        }
        if cat_clean.to_ascii_lowercase().contains("crasher")
            && !tags.iter().any(|t| t.eq_ignore_ascii_case("Crasher"))
        {
            tags.push("Crasher".to_string());
        }
    } else if !tags.iter().any(|t| t.eq_ignore_ascii_case("AvatarWatch")) {
        tags.push("AvatarWatch".to_string());
    }

    let author_label = author
        .map(|s| s.trim())
        .filter(|s| !s.is_empty())
        .unwrap_or("unknown author");
    let notes_str = if !custom_note.trim().is_empty() {
        custom_note.trim().to_string()
    } else if priority <= 1 || severity >= Severity::Critical {
        format!(
            "Flagged [{}] avatar \"{}\" (by {})",
            if cat_clean.is_empty() { "Inappropriate" } else { cat_clean },
            if clean_name.is_empty() { target } else { clean_name },
            author_label
        )
    } else {
        format!("Watched avatar by {}", author_label)
    };

    let now = chrono::Utc::now().timestamp_millis();
    engine.upsert_watchlist(WatchlistEntry {
        id: entry_id,
        entity_type: "avatar".to_string(),
        target_value: target.to_string(),
        display_name: if clean_name.is_empty() {
            target.to_string()
        } else {
            clean_name.to_string()
        },
        severity,
        priority,
        tags,
        notes: notes_str,
        alert_on_join,
        alert_on_online: false,
        alert_on_offline: false,
        sound_enabled,
        tts_enabled: priority <= 1 || severity >= Severity::Critical,
        silent: false,
        auto_shield: Default::default(),
        last_known_state: "unknown".to_string(),
        last_known_location: None,
        last_status_change: None,
        created_at: existing.map(|w| w.created_at).unwrap_or(now),
        updated_at: now,
    });
}

fn ensure_notes_cache(state: &mut AvatarsViewState, engine: &SentinelEngine) {
    let stale = state.notes_dirty
        || state
            .notes_fetched_at
            .map(|t| t.elapsed().as_secs_f32() >= 1.2)
            .unwrap_or(true);
    if stale {
        state.notes_cache = engine.list_notes("", Some(NoteEntityType::Avatar));
        state.notes_dirty = false;
        state.notes_fetched_at = Some(std::time::Instant::now());
    }
}

fn ensure_history_cache(state: &mut AvatarsViewState, engine: &SentinelEngine) {
    let stale = state.hist_cache_q != state.right_q
        || state
            .hist_fetched_at
            .map(|t| t.elapsed().as_secs_f32() >= 2.0)
            .unwrap_or(true);
    if stale {
        state.hist_cache = engine.list_avatars(&state.right_q);
        state.hist_cache_q = state.right_q.clone();
        state.hist_fetched_at = Some(std::time::Instant::now());
    }
}

pub fn render(
    ui: &mut Ui,
    state: &mut AvatarsViewState,
    snap: &Snapshot,
    engine: &SentinelEngine,
    modal: &mut Option<PlayerModalTarget>,
) {
    let sm = snap.settings.streamer_mode_enabled;
    ensure_notes_cache(state, engine);
    if state.right_tab == 2 {
        ensure_history_cache(state, engine);
    }

    let watched_avatars: Vec<&WatchlistEntry> = snap
        .watchlist
        .iter()
        .filter(|w| w.entity_type == "avatar")
        .collect();
    let flagged_p1_count = watched_avatars
        .iter()
        .filter(|w| w.priority <= 1 || w.severity >= Severity::Critical)
        .count();

    let (live_source_players, using_disconnected_fallback): (Vec<&LivePlayer>, bool) =
        if !snap.players.is_empty() {
            (snap.players.iter().collect(), false)
        } else if let Some(ref mem) = snap.last_disconnected_instance {
            (mem.players.iter().collect(), true)
        } else {
            (Vec::new(), false)
        };

    let worn_count = live_source_players
        .iter()
        .filter(|p| p.current_avatar_name.is_some())
        .count();
    let distinct_worn: HashSet<String> = live_source_players
        .iter()
        .filter_map(|p| {
            p.current_avatar_name
                .as_deref()
                .map(norm_avatar_key)
                .filter(|s| !s.is_empty())
        })
        .collect();
    let live_risk_count = count_live_flagged_or_heavy(snap);

    // KPI strip
    ui.columns(4, |cols| {
        theme::kpi_card(
            &mut cols[0],
            if using_disconnected_fallback {
                "LAST LOBBY AVATARS"
            } else {
                "INSTANCE AVATARS"
            },
            &format!("{} ({} unique)", worn_count, distinct_worn.len()),
            "Currently worn in lobby",
            ACCENT_CYAN,
        );
        theme::kpi_card(
            &mut cols[1],
            "LIVE FLAGGED / HEAVY",
            &live_risk_count.to_string(),
            "Watched, AI risk, or heavy FX",
            if live_risk_count > 0 {
                SEV_CRITICAL
            } else {
                SEV_TRUSTED
            },
        );
        theme::kpi_card(
            &mut cols[2],
            "FLAGGED / WATCHED DB",
            &format!("{} ({} P1)", watched_avatars.len(), flagged_p1_count),
            "Match by avatar name or ID",
            ACCENT_PURPLE,
        );
        theme::kpi_card(
            &mut cols[3],
            "AVATAR NOTES SAVED",
            &state.notes_cache.len().to_string(),
            "Persistent avatar notes & alerts",
            ACCENT_BLUE,
        );
    });
    ui.add_space(6.0);

    // Top Form: Add / Flag / Note an Avatar manually (works by Avatar Name alone!)
    theme::highlighted_card_frame(Color32::from_rgb(56, 70, 108), BG_CARD).show(ui, |ui| {
        ui.set_max_width(ui.available_width());
        let header_txt = if state.form_editing_note_id.is_some() {
            "Edit Saved Avatar Note / Flag"
        } else {
            "Add, Flag Inappropriate, or Note an Avatar (Works by Avatar Name or avtr_... ID)"
        };
        ui.horizontal_wrapped(|ui| {
            ui.label(RichText::new(header_txt).strong().size(13.0).color(ACCENT_CYAN));
            if let Some(ref st) = state.form_status {
                theme::badge_pill(ui, st, SEV_TRUSTED);
            }
        });
        ui.add_space(4.0);

        ui.horizontal_wrapped(|ui| {
            ui.label(RichText::new("Avatar Name:").size(11.0).color(TEXT_MUTED));
            ui.add(
                egui::TextEdit::singleline(&mut state.form_name)
                    .desired_width(210.0)
                    .hint_text("Required e.g. Green Crasher v2"),
            );
            ui.label(RichText::new("Avatar ID (optional):").size(11.0).color(TEXT_MUTED));
            ui.add(
                egui::TextEdit::singleline(&mut state.form_id)
                    .desired_width(230.0)
                    .hint_text("avtr_... (optional)"),
            );
            ui.label(RichText::new("Author (optional):").size(11.0).color(TEXT_MUTED));
            ui.add(
                egui::TextEdit::singleline(&mut state.form_author)
                    .desired_width(150.0)
                    .hint_text("Creator name"),
            );
        });
        ui.add_space(3.0);

        ui.horizontal_wrapped(|ui| {
            ui.label(RichText::new("Category:").size(11.0).color(TEXT_MUTED));
            for (cat, def_sev) in [
                ("Crasher", Severity::Critical),
                ("Heavy FX", Severity::High),
                ("Audio Earrape", Severity::High),
                ("Inappropriate / NSFW", Severity::Critical),
                ("Ripper / Client", Severity::High),
                ("Safe / Verified", Severity::Trusted),
            ] {
                let active = state.form_category.eq_ignore_ascii_case(cat);
                let col = if def_sev == Severity::Critical {
                    SEV_CRITICAL
                } else if def_sev == Severity::Trusted {
                    SEV_TRUSTED
                } else {
                    SEV_HIGH
                };
                if theme::pill_toggle_button(ui, cat, active, col).clicked() {
                    state.form_category = cat.to_string();
                    state.form_severity = def_sev;
                }
            }
            ui.add_space(6.0);
            ui.label(RichText::new("Severity:").size(11.0).color(TEXT_MUTED));
            for sv in [
                Severity::Info,
                Severity::Warning,
                Severity::High,
                Severity::Critical,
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
        ui.add_space(3.0);

        ui.horizontal(|ui| {
            ui.add(
                egui::TextEdit::multiline(&mut state.form_note)
                    .desired_rows(2)
                    .desired_width((ui.available_width() - 360.0).max(200.0))
                    .hint_text("Reason / avatar note (e.g. crasher shader, earrape music, particle flood — shown on join/swap)"),
            );
            ui.vertical(|ui| {
                ui.horizontal_wrapped(|ui| {
                    ui.checkbox(&mut state.form_alert_on_join, "Alert when worn");
                    ui.checkbox(&mut state.form_sound_on_hit, "Sound alert");
                    ui.checkbox(&mut state.form_pinned, "Pin note");
                });
                ui.horizontal_wrapped(|ui| {
                    let has_name_or_id =
                        !state.form_name.trim().is_empty() || !state.form_id.trim().is_empty();
                    if theme::danger_button(ui, "Flag Inappropriate / Crasher (P1)")
                        .on_hover_text("Flag this avatar as inappropriate/crasher (P1 Critical) so you get an instant alert whenever anyone wears or unpacks it")
                        .clicked()
                    {
                        if has_name_or_id {
                            let av_name = if state.form_name.trim().is_empty() {
                                state.form_id.trim().to_string()
                            } else {
                                state.form_name.trim().to_string()
                            };
                            let flag_sev = if state.form_severity == Severity::Trusted {
                                Severity::Critical
                            } else {
                                state.form_severity.max(Severity::High)
                            };
                            upsert_avatar_watchlist(
                                engine,
                                snap,
                                Some(state.form_id.trim()),
                                &av_name,
                                Some(state.form_author.trim()),
                                &state.form_category,
                                flag_sev,
                                1,
                                &state.form_note,
                                state.form_alert_on_join,
                                state.form_sound_on_hit,
                            );
                            if !state.form_note.trim().is_empty() {
                                let eid = if state.form_id.trim().is_empty() {
                                    norm_avatar_key(&av_name)
                                } else {
                                    state.form_id.trim().to_string()
                                };
                                engine.save_note(
                                    state.form_editing_note_id.as_deref(),
                                    NoteEntityType::Avatar,
                                    &eid,
                                    &av_name,
                                    &state.form_category,
                                    flag_sev,
                                    state.form_note.trim(),
                                    state.form_pinned,
                                    state.form_alert_on_join,
                                );
                                state.notes_dirty = true;
                            }
                            state.form_status = Some(format!("Flagged \"{}\"", av_name));
                            state.form_editing_note_id = None;
                        } else {
                            state.form_status = Some("Enter an avatar name or ID first".to_string());
                        }
                    }

                    if theme::pill_toggle_button(ui, "Watch Avatar (P2)", false, ACCENT_PURPLE)
                        .on_hover_text("Watch this avatar on your P2 watchlist without marking it Critical P1")
                        .clicked()
                    {
                        if has_name_or_id {
                            let av_name = if state.form_name.trim().is_empty() {
                                state.form_id.trim().to_string()
                            } else {
                                state.form_name.trim().to_string()
                            };
                            upsert_avatar_watchlist(
                                engine,
                                snap,
                                Some(state.form_id.trim()),
                                &av_name,
                                Some(state.form_author.trim()),
                                &state.form_category,
                                Severity::High,
                                2,
                                &state.form_note,
                                state.form_alert_on_join,
                                state.form_sound_on_hit,
                            );
                            state.form_status = Some(format!("Watching \"{}\"", av_name));
                        } else {
                            state.form_status = Some("Enter an avatar name or ID first".to_string());
                        }
                    }

                    let save_lbl = if state.form_editing_note_id.is_some() {
                        "Update Avatar Note"
                    } else {
                        "Save Avatar Note"
                    };
                    if theme::pill_toggle_button(ui, save_lbl, false, ACCENT_CYAN)
                        .on_hover_text("Save a persistent note on this avatar name/ID")
                        .clicked()
                    {
                        if !has_name_or_id {
                            state.form_status = Some("Enter an avatar name or ID first".to_string());
                        } else if state.form_note.trim().is_empty() {
                            state.form_status = Some("Write a note or use Flag/Watch".to_string());
                        } else {
                            let av_name = if state.form_name.trim().is_empty() {
                                state.form_id.trim().to_string()
                            } else {
                                state.form_name.trim().to_string()
                            };
                            let eid = if state.form_id.trim().is_empty() {
                                norm_avatar_key(&av_name)
                            } else {
                                state.form_id.trim().to_string()
                            };
                            let note_id = state
                                .form_editing_note_id
                                .as_deref()
                                .or(Some(&Uuid::new_v4().to_string()))
                                .map(|s| s.to_string());
                            engine.save_note(
                                note_id.as_deref(),
                                NoteEntityType::Avatar,
                                &eid,
                                &av_name,
                                &state.form_category,
                                state.form_severity,
                                state.form_note.trim(),
                                state.form_pinned,
                                state.form_alert_on_join,
                            );
                            state.notes_dirty = true;
                            state.form_editing_note_id = None;
                            state.form_status = Some(format!("Saved note for \"{}\"", av_name));
                        }
                    }

                    if ui.button("Clear").clicked() {
                        state.form_name.clear();
                        state.form_id.clear();
                        state.form_author.clear();
                        state.form_note.clear();
                        state.form_editing_note_id = None;
                        state.form_status = None;
                    }
                });
            });
        });
    });
    ui.add_space(6.0);

    // Main Split: Left = Avatars Currently On in Instance | Right = Flagged/Watched Avatars, Notes & Seen History
    ui.columns(2, |cols| {
        // LEFT COLUMN: Live Instance Avatars
        {
            let ui = &mut cols[0];
            theme::card_frame().show(ui, |ui| {
                ui.set_max_width(ui.available_width());
                ui.horizontal_wrapped(|ui| {
                    ui.label(
                        RichText::new(if using_disconnected_fallback {
                            "Avatars From Last Disconnected Lobby"
                        } else {
                            "Avatars Currently On In Instance"
                        })
                        .strong()
                        .size(13.5)
                        .color(ACCENT_CYAN),
                    );
                    if let Some(ref wname) = snap.instance.world_name {
                        if !using_disconnected_fallback {
                            theme::badge_pill(
                                ui,
                                &theme::truncate_ellipsis(wname, 26),
                                ACCENT_BLUE,
                            );
                        }
                    }
                });
                ui.horizontal_wrapped(|ui| {
                    ui.add(
                        egui::TextEdit::singleline(&mut state.live_q)
                            .desired_width(210.0)
                            .hint_text("Search avatar, author, wearer, avtr_..."),
                    );
                    if theme::pill_toggle_button(
                        ui,
                        "Flagged / Heavy Only",
                        state.live_only_flagged,
                        SEV_CRITICAL,
                    )
                    .clicked()
                    {
                        state.live_only_flagged = !state.live_only_flagged;
                    }
                });
                ui.add_space(4.0);

                let q = state.live_q.trim().to_ascii_lowercase();
                let mut rows: Vec<&LivePlayer> = live_source_players
                    .iter()
                    .copied()
                    .filter(|p| {
                        let av_name = p.current_avatar_name.as_deref().unwrap_or("");
                        let av_id = p.current_avatar_id.as_deref().unwrap_or("");
                        let av_auth = p.current_avatar_author.as_deref().unwrap_or("");
                        if p.current_avatar_name.is_none() && p.current_avatar_id.is_none() {
                            return false;
                        }
                        if state.live_only_flagged {
                            let wl = p.watchlist_matches.iter().any(|w| w.entity_type == "avatar")
                                || is_avatar_watched(snap, p.current_avatar_id.as_deref(), av_name);
                            let ai_bad = p
                                .avatar_ai_report
                                .as_ref()
                                .map(|r| r.verdict == "CRASHER_RISK" || r.verdict == "HEAVY_FX")
                                .unwrap_or(false);
                            let heavy = p.last_avatar_particles.unwrap_or(0) >= 25
                                || p.last_avatar_size_mb.unwrap_or(0.0) >= 80.0;
                            let has_note = p.recent_avatar_notice.is_some();
                            if !wl && !ai_bad && !heavy && !has_note {
                                return false;
                            }
                        }
                        if q.is_empty() {
                            return true;
                        }
                        av_name.to_ascii_lowercase().contains(&q)
                            || av_id.to_ascii_lowercase().contains(&q)
                            || av_auth.to_ascii_lowercase().contains(&q)
                            || p.display_name.to_ascii_lowercase().contains(&q)
                    })
                    .collect();

                // Rank risky / flagged / noted avatars first, then most recently seen / wearer name
                rows.sort_by(|a, b| {
                    let score = |p: &LivePlayer| -> u8 {
                        let avn = p.current_avatar_name.as_deref().unwrap_or("");
                        if is_avatar_flagged_p1(snap, p.current_avatar_id.as_deref(), avn) {
                            4
                        } else if p.watchlist_matches.iter().any(|w| w.entity_type == "avatar")
                            || is_avatar_watched(snap, p.current_avatar_id.as_deref(), avn)
                        {
                            3
                        } else if p
                            .avatar_ai_report
                            .as_ref()
                            .map(|r| r.verdict == "CRASHER_RISK" || r.verdict == "HEAVY_FX")
                            .unwrap_or(false)
                            || p.last_avatar_particles.unwrap_or(0) >= 25
                            || p.last_avatar_size_mb.unwrap_or(0.0) >= 80.0
                        {
                            2
                        } else if p.recent_avatar_notice.is_some() {
                            1
                        } else {
                            0
                        }
                    };
                    score(b)
                        .cmp(&score(a))
                        .then_with(|| b.last_avatar_particles.unwrap_or(0).cmp(&a.last_avatar_particles.unwrap_or(0)))
                        .then_with(|| a.display_name.to_ascii_lowercase().cmp(&b.display_name.to_ascii_lowercase()))
                });

                let pending_unpack = live_source_players
                    .iter()
                    .filter(|p| p.current_avatar_name.is_none() && p.current_avatar_id.is_none())
                    .count();

                if rows.is_empty() {
                    ui.label(
                        RichText::new(if live_source_players.is_empty() {
                            "No players currently detected in VRChat instance. You can still manually add, flag, or note any avatar name above."
                        } else {
                            "No worn avatars match your current filter."
                        })
                        .size(11.5)
                        .color(TEXT_DIM),
                    );
                } else {
                    egui::ScrollArea::vertical()
                        .id_salt("avatars_live_scroll")
                        .max_height((ui.available_height() - 28.0).max(260.0))
                        .show(ui, |ui| {
                            for p in rows {
                                let av_name = p
                                    .current_avatar_name
                                    .as_deref()
                                    .or(p.current_avatar_id.as_deref())
                                    .unwrap_or("Unknown Avatar");
                                let av_id = p.current_avatar_id.as_deref();
                                let av_auth = p.current_avatar_author.as_deref();
                                let wl_hit = matching_avatar_watchlist(snap, av_id, av_name);
                                let flagged_p1 = wl_hit
                                    .map(|w| w.priority <= 1 || w.severity >= Severity::Critical)
                                    .unwrap_or(false);
                                let watched_any = wl_hit.is_some();
                                let ai_bad = p
                                    .avatar_ai_report
                                    .as_ref()
                                    .map(|r| r.verdict == "CRASHER_RISK" || r.verdict == "HEAVY_FX")
                                    .unwrap_or(false);
                                let heavy = p.last_avatar_particles.unwrap_or(0) >= 25
                                    || p.last_avatar_size_mb.unwrap_or(0.0) >= 80.0;

                                let (border, fill) = if flagged_p1 {
                                    (SEV_CRITICAL, Color32::from_rgb(38, 16, 24))
                                } else if watched_any || ai_bad {
                                    (ACCENT_PURPLE, Color32::from_rgb(26, 20, 42))
                                } else if heavy || p.recent_avatar_notice.is_some() {
                                    (SEV_WARNING, Color32::from_rgb(34, 28, 16))
                                } else {
                                    (BORDER_CRISP, BG_CARD_ALT)
                                };

                                let mut do_toggle_flag = false;
                                let mut do_toggle_watch = false;
                                let mut do_prefill_note = false;
                                let mut do_ai_check = false;
                                let mut do_hide_avi = false;

                                theme::highlighted_card_frame(border, fill).show(ui, |ui| {
                                    ui.set_max_width(ui.available_width());
                                    theme::split_header_row(
                                        ui,
                                        |ui| {
                                            let title_col = if flagged_p1 {
                                                SEV_CRITICAL
                                            } else if watched_any {
                                                ACCENT_PURPLE
                                            } else if ai_bad || heavy {
                                                SEV_WARNING
                                            } else {
                                                TEXT_MAIN
                                            };
                                            ui.label(
                                                RichText::new(av_name)
                                                    .strong()
                                                    .size(12.5)
                                                    .color(title_col),
                                            );
                                            if flagged_p1 {
                                                theme::badge_pill(ui, "FLAGGED P1", SEV_CRITICAL);
                                            } else if watched_any {
                                                theme::badge_pill(ui, "WATCHED", ACCENT_PURPLE);
                                            }
                                            if p.shield_hide_avatar {
                                                theme::badge_pill(ui, "AVI HIDDEN", SEV_HIGH);
                                            }
                                        },
                                        |ui| {
                                            if let Some(uid) = p.user_id.as_deref() {
                                                if !p.is_local_player
                                                    && theme::shield_toggle_pill(
                                                        ui,
                                                        if p.shield_hide_avatar {
                                                            "Show Avi"
                                                        } else {
                                                            "Hide Avi"
                                                        },
                                                        p.shield_hide_avatar,
                                                        SEV_HIGH,
                                                    )
                                                    .clicked()
                                                {
                                                    do_hide_avi = true;
                                                }
                                                let _ = uid;
                                            }
                                            if ui
                                                .small_button("AI Check")
                                                .on_hover_text("Ask AI whether this avatar is known for heavy FX or crashers")
                                                .clicked()
                                            {
                                                do_ai_check = true;
                                            }
                                            if ui
                                                .small_button("+ Note")
                                                .on_hover_text("Load this avatar into the Add / Flag / Note form above")
                                                .clicked()
                                            {
                                                do_prefill_note = true;
                                            }
                                            if theme::pill_toggle_button(
                                                ui,
                                                if watched_any { "Watching" } else { "Watch" },
                                                watched_any,
                                                ACCENT_PURPLE,
                                            )
                                            .clicked()
                                            {
                                                do_toggle_watch = true;
                                            }
                                            if flagged_p1 {
                                                if theme::pill_toggle_button(
                                                    ui,
                                                    "Unflag",
                                                    true,
                                                    SEV_CRITICAL,
                                                )
                                                .clicked()
                                                {
                                                    do_toggle_flag = true;
                                                }
                                            } else if theme::danger_button(ui, "Flag").clicked() {
                                                do_toggle_flag = true;
                                            }
                                        },
                                    );

                                    // Wearer + Avatar specs line
                                    ui.horizontal_wrapped(|ui| {
                                        ui.label(
                                            RichText::new("Wearer:").size(10.5).color(TEXT_DIM),
                                        );
                                        if theme::highlighted_username_button(
                                            ui,
                                            &mask_str(&p.display_name, sm),
                                            mod_hl_tuple(
                                                snap,
                                                p.user_id.as_deref(),
                                                Some(&p.key),
                                                &p.display_name,
                                            ),
                                            ACCENT_BLUE,
                                            11.0,
                                        )
                                        .on_hover_text("Click to open wearer dossier / kick / shield controls")
                                        .clicked()
                                        {
                                            *modal = Some(PlayerModalTarget::open_for(p));
                                        }
                                        if p.is_local_player {
                                            theme::badge_pill(ui, "YOU", ACCENT_CYAN);
                                        }
                                        if let Some(auth) = av_auth {
                                            ui.label(
                                                RichText::new(format!("• by {}", mask_str(auth, sm)))
                                                    .size(10.5)
                                                    .color(TEXT_MUTED),
                                            );
                                        }
                                        if let Some(aid) = av_id {
                                            ui.label(
                                                RichText::new(format!("• {}", aid))
                                                    .size(9.8)
                                                    .color(TEXT_DIM),
                                            );
                                        }
                                    });

                                    // Telemetry / AI / Avatar Notes line
                                    ui.horizontal_wrapped(|ui| {
                                        if let Some(mb) = p.last_avatar_size_mb {
                                            let col = if mb >= 80.0 { SEV_WARNING } else { TEXT_DIM };
                                            ui.label(
                                                RichText::new(format!("Size: {:.1} MB", mb))
                                                    .size(10.0)
                                                    .color(col),
                                            );
                                        }
                                        if let Some(pt) = p.last_avatar_particles {
                                            let col = if pt >= 25 { SEV_WARNING } else { TEXT_DIM };
                                            ui.label(
                                                RichText::new(format!("• Particles: {}", pt))
                                                    .size(10.0)
                                                    .color(col),
                                            );
                                        }
                                        if let Some(au) = p.last_avatar_audio_sources {
                                            let col = if au >= 12 { SEV_WARNING } else { TEXT_DIM };
                                            ui.label(
                                                RichText::new(format!("• Audio: {}", au))
                                                    .size(10.0)
                                                    .color(col),
                                            );
                                        }
                                        if let Some(co) = p.last_avatar_colliders {
                                            ui.label(
                                                RichText::new(format!("• Colliders: {}", co))
                                                    .size(10.0)
                                                    .color(TEXT_DIM),
                                            );
                                        }
                                        if let Some(ref rep) = p.avatar_ai_report {
                                            let col = if rep.verdict == "CRASHER_RISK" {
                                                SEV_CRITICAL
                                            } else if rep.verdict == "HEAVY_FX" {
                                                SEV_WARNING
                                            } else {
                                                SEV_TRUSTED
                                            };
                                            theme::badge_pill(
                                                ui,
                                                &format!("AI: {}", rep.verdict),
                                                col,
                                            );
                                        }
                                    });

                                    if let Some(ref w) = wl_hit {
                                        if !w.notes.trim().is_empty() {
                                            ui.label(
                                                RichText::new(format!("Flag reason: {}", w.notes.trim()))
                                                    .size(10.5)
                                                    .color(if flagged_p1 { SEV_CRITICAL } else { ACCENT_PURPLE }),
                                            );
                                        }
                                    }
                                    if let Some(ref note_txt) = p.recent_avatar_notice {
                                        ui.label(
                                            RichText::new(format!("Avatar note: {}", note_txt))
                                                .size(10.5)
                                                .color(ACCENT_GOLD),
                                        );
                                    }
                                });

                                if do_toggle_flag {
                                    if flagged_p1 {
                                        if let Some(w) = wl_hit {
                                            engine.delete_watchlist(&w.id);
                                            state.form_status = Some(format!("Removed flag on \"{}\"", av_name));
                                        }
                                    } else {
                                        upsert_avatar_watchlist(
                                            engine,
                                            snap,
                                            av_id,
                                            av_name,
                                            av_auth,
                                            "Crasher",
                                            Severity::Critical,
                                            1,
                                            "",
                                            true,
                                            true,
                                        );
                                        state.form_status = Some(format!("Flagged \"{}\"", av_name));
                                    }
                                }
                                if do_toggle_watch {
                                    toggle_watch_avatar(engine, snap, av_id, av_name, av_auth);
                                }
                                if do_prefill_note {
                                    state.form_name = av_name.to_string();
                                    state.form_id = av_id.unwrap_or("").to_string();
                                    state.form_author = av_auth.unwrap_or("").to_string();
                                    state.form_editing_note_id = None;
                                    state.form_status =
                                        Some(format!("Loaded \"{}\" into editor", av_name));
                                }
                                if do_ai_check {
                                    engine.run_avatar_ai_check(
                                        av_name.to_string(),
                                        av_auth.map(|s| s.to_string()),
                                        av_id.map(|s| s.to_string()),
                                        p.display_name.clone(),
                                        p.user_id.clone(),
                                        p.last_avatar_size_mb,
                                        None,
                                    );
                                }
                                if do_hide_avi {
                                    if let Some(uid) = p.user_id.as_deref() {
                                        engine.toggle_player_shield(
                                            uid,
                                            "hideAvatar",
                                            p.shield_hide_avatar,
                                        );
                                    }
                                }
                                ui.add_space(4.0);
                            }
                        });
                }

                if pending_unpack > 0 {
                    ui.add_space(2.0);
                    ui.label(
                        RichText::new(format!(
                            "{} lobby player(s) have not unpacked an avatar log event yet.",
                            pending_unpack
                        ))
                        .size(10.0)
                        .color(TEXT_DIM),
                    );
                }
            });
        }

        // RIGHT COLUMN: Flagged/Watched Avatars, Avatar Notes, Seen History
        {
            let ui = &mut cols[1];
            theme::card_frame().show(ui, |ui| {
                ui.set_max_width(ui.available_width());
                ui.horizontal_wrapped(|ui| {
                    for (idx, lbl) in [
                        (0u8, format!("Flagged & Watched ({})", watched_avatars.len())),
                        (1u8, format!("Avatar Notes ({})", state.notes_cache.len())),
                        (2u8, format!("Seen History ({})", state.hist_cache.len())),
                    ] {
                        if theme::pill_toggle_button(ui, &lbl, state.right_tab == idx, ACCENT_PURPLE)
                            .clicked()
                        {
                            state.right_tab = idx;
                        }
                    }
                });
                ui.horizontal(|ui| {
                    ui.add(
                        egui::TextEdit::singleline(&mut state.right_q)
                            .desired_width((ui.available_width() - 90.0).max(160.0))
                            .hint_text("Filter saved avatars, tags, notes, or history..."),
                    );
                    if ui.button("Refresh").clicked() {
                        state.notes_dirty = true;
                        state.hist_fetched_at = None;
                    }
                });
                ui.add_space(4.0);

                let rq = state.right_q.trim().to_ascii_lowercase();
                let scroll_h = (ui.available_height() - 16.0).max(260.0);
                egui::ScrollArea::vertical()
                    .id_salt("avatars_saved_scroll")
                    .max_height(scroll_h)
                    .show(ui, |ui| match state.right_tab {
                        0 => {
                            let mut items: Vec<&WatchlistEntry> = watched_avatars
                                .iter()
                                .copied()
                                .filter(|w| {
                                    if rq.is_empty() {
                                        return true;
                                    }
                                    w.display_name.to_ascii_lowercase().contains(&rq)
                                        || w.target_value.to_ascii_lowercase().contains(&rq)
                                        || w.notes.to_ascii_lowercase().contains(&rq)
                                        || w.tags
                                            .iter()
                                            .any(|t| t.to_ascii_lowercase().contains(&rq))
                                })
                                .collect();
                            items.sort_by(|a, b| {
                                a.priority
                                    .cmp(&b.priority)
                                    .then_with(|| b.severity.cmp(&a.severity))
                                    .then_with(|| b.updated_at.cmp(&a.updated_at))
                            });
                            if items.is_empty() {
                                ui.label(
                                    RichText::new("No flagged or watched avatars match your filter.")
                                        .size(11.5)
                                        .color(TEXT_DIM),
                                );
                            }
                            for w in items {
                                let is_p1 = w.priority <= 1 || w.severity >= Severity::Critical;
                                let col = if is_p1 {
                                    SEV_CRITICAL
                                } else {
                                    theme::sev_color(w.severity)
                                };
                                let worn_now_by: Vec<&str> = snap
                                    .players
                                    .iter()
                                    .filter(|p| {
                                        let avn = p.current_avatar_name.as_deref().unwrap_or("");
                                        let avid = p.current_avatar_id.as_deref().unwrap_or("");
                                        let t = w.target_value.trim().to_ascii_lowercase();
                                        let d = w.display_name.trim().to_ascii_lowercase();
                                        (!avid.is_empty() && avid.eq_ignore_ascii_case(&t))
                                            || (!avn.is_empty()
                                                && (avn.eq_ignore_ascii_case(&t)
                                                    || (t.len() >= 3 && avn.to_ascii_lowercase().contains(&t))
                                                    || avn.eq_ignore_ascii_case(&d)
                                                    || (d.len() >= 3 && avn.to_ascii_lowercase().contains(&d))))
                                    })
                                    .map(|p| p.display_name.as_str())
                                    .collect();

                                let mut do_load = false;
                                let mut do_toggle_prio = false;
                                let mut do_delete = false;

                                theme::highlighted_card_frame(col, BG_CARD_ALT).show(ui, |ui| {
                                    ui.set_max_width(ui.available_width());
                                    theme::split_header_row(
                                        ui,
                                        |ui| {
                                            ui.label(
                                                RichText::new(if w.display_name.trim().is_empty() {
                                                    &w.target_value
                                                } else {
                                                    &w.display_name
                                                })
                                                .strong()
                                                .size(12.0)
                                                .color(col),
                                            );
                                            theme::badge_pill(
                                                ui,
                                                &format!("P{} {}", w.priority, w.severity.label()),
                                                col,
                                            );
                                            if !worn_now_by.is_empty() {
                                                theme::badge_pill(
                                                    ui,
                                                    &format!("LIVE ({})", worn_now_by.len()),
                                                    SEV_CRITICAL,
                                                );
                                            }
                                        },
                                        |ui| {
                                            if ui.small_button("Edit").clicked() {
                                                do_load = true;
                                            }
                                            if ui
                                                .small_button(if is_p1 { "Set P2" } else { "Flag P1" })
                                                .clicked()
                                            {
                                                do_toggle_prio = true;
                                            }
                                            if theme::danger_button(ui, "Remove").clicked() {
                                                do_delete = true;
                                            }
                                        },
                                    );
                                    ui.horizontal_wrapped(|ui| {
                                        if w.target_value != w.display_name {
                                            ui.label(
                                                RichText::new(format!("Target: {}", w.target_value))
                                                    .size(10.0)
                                                    .color(TEXT_DIM),
                                            );
                                        }
                                        for t in &w.tags {
                                            theme::badge_pill(ui, t, ACCENT_BLUE);
                                        }
                                    });
                                    if !w.notes.trim().is_empty() {
                                        ui.label(
                                            RichText::new(w.notes.trim())
                                                .size(10.5)
                                                .color(TEXT_MUTED),
                                        );
                                    }
                                    if !worn_now_by.is_empty() {
                                        let masked: Vec<String> = worn_now_by
                                            .iter()
                                            .map(|n| mask_str(n, sm))
                                            .collect();
                                        ui.label(
                                            RichText::new(format!(
                                                "Currently worn in lobby by: {}",
                                                masked.join(", ")
                                            ))
                                            .size(10.5)
                                            .color(SEV_CRITICAL),
                                        );
                                    }
                                });

                                if do_load {
                                    let is_id = w.target_value.starts_with("avtr_");
                                    state.form_name = w.display_name.clone();
                                    state.form_id = if is_id { w.target_value.clone() } else { String::new() };
                                    state.form_author.clear();
                                    state.form_severity = w.severity;
                                    state.form_note = w.notes.clone();
                                    state.form_alert_on_join = w.alert_on_join;
                                    state.form_sound_on_hit = w.sound_enabled;
                                    state.form_editing_note_id = None;
                                }
                                if do_toggle_prio {
                                    let mut updated = w.clone();
                                    if is_p1 {
                                        updated.priority = 2;
                                        updated.severity = Severity::High;
                                    } else {
                                        updated.priority = 1;
                                        updated.severity = Severity::Critical;
                                        if !updated.tags.iter().any(|t| t.eq_ignore_ascii_case("AvatarFlag")) {
                                            updated.tags.push("AvatarFlag".to_string());
                                        }
                                    }
                                    updated.updated_at = chrono::Utc::now().timestamp_millis();
                                    engine.upsert_watchlist(updated);
                                }
                                if do_delete {
                                    engine.delete_watchlist(&w.id);
                                }
                                ui.add_space(4.0);
                            }
                        }
                        1 => {
                            let filtered: Vec<PersistentNote> = state
                                .notes_cache
                                .iter()
                                .filter(|n| {
                                    if rq.is_empty() {
                                        return true;
                                    }
                                    n.entity_name.to_ascii_lowercase().contains(&rq)
                                        || n.entity_id.to_ascii_lowercase().contains(&rq)
                                        || n.category_tag.to_ascii_lowercase().contains(&rq)
                                        || n.content.to_ascii_lowercase().contains(&rq)
                                })
                                .cloned()
                                .collect();
                            if filtered.is_empty() {
                                ui.label(
                                    RichText::new("No saved avatar notes yet. Use the form above or click '+ Note' on any live avatar.")
                                        .size(11.5)
                                        .color(TEXT_DIM),
                                );
                            }
                            for n in filtered {
                                let col = theme::sev_color(n.severity);
                                let mut do_edit = false;
                                let mut do_flag_from_note = false;
                                let mut do_del_note = false;

                                theme::highlighted_card_frame(col, BG_CARD_ALT).show(ui, |ui| {
                                    ui.set_max_width(ui.available_width());
                                    theme::split_header_row(
                                        ui,
                                        |ui| {
                                            ui.label(
                                                RichText::new(&n.entity_name)
                                                    .strong()
                                                    .size(12.0)
                                                    .color(TEXT_MAIN),
                                            );
                                            theme::badge_pill(ui, n.severity.label(), col);
                                            if !n.category_tag.trim().is_empty() {
                                                theme::badge_pill(ui, &n.category_tag, ACCENT_BLUE);
                                            }
                                            if n.show_on_join {
                                                theme::badge_pill(ui, "ALERT ON WEAR", SEV_WARNING);
                                            }
                                        },
                                        |ui| {
                                            if ui.small_button("Edit").clicked() {
                                                do_edit = true;
                                            }
                                            if theme::danger_button(ui, "Flag P1").clicked() {
                                                do_flag_from_note = true;
                                            }
                                            if ui.small_button("Delete").clicked() {
                                                do_del_note = true;
                                            }
                                        },
                                    );
                                    if !n.entity_id.trim().is_empty()
                                        && n.entity_id != norm_avatar_key(&n.entity_name)
                                    {
                                        ui.label(
                                            RichText::new(format!("ID: {}", n.entity_id))
                                                .size(10.0)
                                                .color(TEXT_DIM),
                                        );
                                    }
                                    ui.label(RichText::new(&n.content).size(11.0).color(TEXT_MUTED));
                                    ui.label(
                                        RichText::new(format!("Updated {}", fmt_ts(n.updated_at)))
                                            .size(9.5)
                                            .color(TEXT_DIM),
                                    );
                                });

                                if do_edit {
                                    state.form_editing_note_id = Some(n.id.clone());
                                    state.form_name = n.entity_name.clone();
                                    state.form_id = if n.entity_id.starts_with("avtr_") {
                                        n.entity_id.clone()
                                    } else {
                                        String::new()
                                    };
                                    state.form_category = if n.category_tag.trim().is_empty() {
                                        "Crasher".to_string()
                                    } else {
                                        n.category_tag.clone()
                                    };
                                    state.form_severity = n.severity;
                                    state.form_note = n.content.clone();
                                    state.form_pinned = n.pinned;
                                    state.form_alert_on_join = n.show_on_join;
                                    state.form_status = Some(format!("Editing note for \"{}\"", n.entity_name));
                                }
                                if do_flag_from_note {
                                    let av_id_opt = n.entity_id.starts_with("avtr_").then_some(n.entity_id.as_str());
                                    upsert_avatar_watchlist(
                                        engine,
                                        snap,
                                        av_id_opt,
                                        &n.entity_name,
                                        None,
                                        &n.category_tag,
                                        Severity::Critical,
                                        1,
                                        &n.content,
                                        true,
                                        true,
                                    );
                                }
                                if do_del_note {
                                    engine.delete_note(&n.id);
                                    state.notes_dirty = true;
                                }
                                ui.add_space(4.0);
                            }
                        }
                        _ => {
                            let items: Vec<AvatarHistoryRecord> =
                                state.hist_cache.iter().take(120).cloned().collect();
                            if items.is_empty() {
                                ui.label(
                                    RichText::new("No avatar unpack/switch events recorded yet.")
                                        .size(11.5)
                                        .color(TEXT_DIM),
                                );
                            }
                            for h in items {
                                let av_id = h.avatar_id.as_deref();
                                let is_p1 = is_avatar_flagged_p1(snap, av_id, &h.avatar_name);
                                let is_w = is_avatar_watched(snap, av_id, &h.avatar_name);
                                let col = if is_p1 {
                                    SEV_CRITICAL
                                } else if is_w {
                                    ACCENT_PURPLE
                                } else {
                                    BORDER_CRISP
                                };
                                let mut do_flag = false;
                                let mut do_watch = false;
                                let mut do_note = false;

                                theme::highlighted_card_frame(col, BG_CARD_ALT).show(ui, |ui| {
                                    ui.set_max_width(ui.available_width());
                                    theme::split_header_row(
                                        ui,
                                        |ui| {
                                            ui.label(
                                                RichText::new(&h.avatar_name)
                                                    .strong()
                                                    .size(11.5)
                                                    .color(if is_p1 { SEV_CRITICAL } else { TEXT_MAIN }),
                                            );
                                            if is_p1 {
                                                theme::badge_pill(ui, "FLAGGED", SEV_CRITICAL);
                                            } else if is_w {
                                                theme::badge_pill(ui, "WATCHED", ACCENT_PURPLE);
                                            }
                                        },
                                        |ui| {
                                            if ui.small_button("+ Note").clicked() {
                                                do_note = true;
                                            }
                                            if theme::pill_toggle_button(
                                                ui,
                                                if is_w { "Watching" } else { "Watch" },
                                                is_w,
                                                ACCENT_PURPLE,
                                            )
                                            .clicked()
                                            {
                                                do_watch = true;
                                            }
                                            if theme::danger_button(
                                                ui,
                                                if is_p1 { "Unflag" } else { "Flag P1" },
                                            )
                                            .clicked()
                                            {
                                                do_flag = true;
                                            }
                                        },
                                    );
                                    ui.horizontal_wrapped(|ui| {
                                        ui.label(
                                            RichText::new(fmt_ts_short(h.timestamp))
                                                .size(10.0)
                                                .color(TEXT_DIM),
                                        );
                                        if let Some(ref w) = h.wearer_display_name {
                                            ui.label(
                                                RichText::new(format!("• Worn by {}", mask_str(w, sm)))
                                                    .size(10.0)
                                                    .color(TEXT_MUTED),
                                            );
                                        }
                                        if let Some(ref a) = h.author_name {
                                            ui.label(
                                                RichText::new(format!("• by {}", mask_str(a, sm)))
                                                    .size(10.0)
                                                    .color(TEXT_DIM),
                                            );
                                        }
                                        if let Some(mb) = h.size_mb {
                                            ui.label(
                                                RichText::new(format!("• {:.1} MB", mb))
                                                    .size(10.0)
                                                    .color(TEXT_DIM),
                                            );
                                        }
                                        if let Some(pt) = h.particle_systems {
                                            ui.label(
                                                RichText::new(format!("• {} ptc", pt))
                                                    .size(10.0)
                                                    .color(TEXT_DIM),
                                            );
                                        }
                                    });
                                });

                                if do_flag {
                                    if is_p1 {
                                        if let Some(w) =
                                            matching_avatar_watchlist(snap, av_id, &h.avatar_name)
                                        {
                                            engine.delete_watchlist(&w.id);
                                        }
                                    } else {
                                        upsert_avatar_watchlist(
                                            engine,
                                            snap,
                                            av_id,
                                            &h.avatar_name,
                                            h.author_name.as_deref(),
                                            "Crasher",
                                            Severity::Critical,
                                            1,
                                            "",
                                            true,
                                            true,
                                        );
                                    }
                                }
                                if do_watch {
                                    toggle_watch_avatar(
                                        engine,
                                        snap,
                                        av_id,
                                        &h.avatar_name,
                                        h.author_name.as_deref(),
                                    );
                                }
                                if do_note {
                                    state.form_name = h.avatar_name.clone();
                                    state.form_id = h.avatar_id.clone().unwrap_or_default();
                                    state.form_author = h.author_name.clone().unwrap_or_default();
                                    state.form_editing_note_id = None;
                                    state.form_status =
                                        Some(format!("Loaded \"{}\" into editor", h.avatar_name));
                                }
                                ui.add_space(4.0);
                            }
                        }
                    });
            });
        }
    });
}
