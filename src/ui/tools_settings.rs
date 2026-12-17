use crate::engine::{SentinelEngine, Snapshot};
use crate::models::{
    AutoModRule, CustomOscToggle, PersonaPreset, VrcConfigSettings, MODERATION_REASON_CODES,
};
use crate::theme::{
    self, ACCENT_BLUE, ACCENT_CYAN, ACCENT_GOLD, ACCENT_PURPLE, BG_CARD, BG_CARD_ALT, SEV_CRITICAL,
    SEV_HIGH, SEV_TRUSTED, SEV_WARNING, TEXT_DIM, TEXT_MAIN, TEXT_MUTED,
};
use crate::ui::helpers::{fmt_rel_ago, fmt_ts_short, mask_str, mod_hl_tuple, PlayerModalTarget};
use crate::ui::overlays::{classify_mod_action_bucket, OverlayState};
use crate::vrc_system;
use egui::{Color32, RichText, Ui};
use uuid::Uuid;

pub struct ToolsSettingsState {
    // Moderation & Chat
    pub mod_subtab: u8, // 0=AutoMod Rules & Incidents, 1=Live OSC Chatbox Feed, 2=Instance Mod Actions Log, 3=Voice Speaker Trace, 4=F12 Reports Archive
    pub editing_rule_id: Option<String>,
    pub rule_name: String,
    pub rule_type: String,
    pub rule_param: String,
    pub rule_action: String,
    pub rule_osc_reply_enabled: bool,
    pub rule_osc_reply_template: String,
    pub rule_min_strikes: u32,
    pub rule_cooldown_secs: u64,
    pub rule_sfx_hotkey_input: String,
    pub mod_custom_term_input: String,
    pub osc_msg_draft: String,
    pub mod_log_only_current_inst: bool,
    pub mod_log_filter: String,
    pub mod_log_search: String,
    pub capturing_sfx_hotkey: bool,
    pub report_day_filter: String,
    pub report_instance_filter: String,
    pub report_code_filter: String,
    pub report_tag_filter: String,
    pub report_search: String,
    pub report_sort_by: String,
    pub trace_test_keyword: String,

    // VRC+ & Tools
    pub tools_subtab: u8, // 0=VRC+ Persona Presets, 1=Custom OSC Toggles, 2=World/User Search & Launcher
    pub preset_name: String,
    pub preset_status: String,
    pub preset_desc: String,
    pub preset_bio: String,
    pub osc_toggle_label: String,
    pub osc_toggle_param: String,
    pub osc_toggle_type: String,
    pub osc_toggle_val: String,
    pub world_search_q: String,
    pub user_search_q: String,
    pub manual_launch_world: String,
    pub manual_launch_inst: String,

    // Settings & VRCX Tools
    pub confirm_clear_db: bool,
    pub clear_keep_settings: bool,
    pub clear_keep_auth: bool,
    pub staff_id_input: String,
    pub status_feedback: Option<String>,
    pub vrc_cfg_draft: VrcConfigSettings,
    pub vrc_cfg_loaded: bool,
    pub sweep_days: u64,
    pub ai_api_key_draft: String,
}

impl Default for ToolsSettingsState {
    fn default() -> Self {
        Self {
            mod_subtab: 0,
            editing_rule_id: None,
            rule_name: String::new(),
            rule_type: "CHAT_KEYWORD".to_string(),
            rule_param: String::new(),
            rule_action: "WARN".to_string(),
            rule_osc_reply_enabled: true,
            rule_osc_reply_template: "[Mod Notice] {user} — language like ({keyword}) is not allowed here. Please keep chat respectful.".to_string(),
            rule_min_strikes: 1,
            rule_cooldown_secs: 20,
            rule_sfx_hotkey_input: String::new(),
            mod_custom_term_input: String::new(),
            osc_msg_draft: String::new(),
            mod_log_only_current_inst: true,
            mod_log_filter: "all".to_string(),
            mod_log_search: String::new(),
            capturing_sfx_hotkey: false,
            report_day_filter: String::new(),
            report_instance_filter: String::new(),
            report_code_filter: "all".to_string(),
            report_tag_filter: "all".to_string(),
            report_search: String::new(),
            report_sort_by: "newest".to_string(),
            trace_test_keyword: String::new(),
            tools_subtab: 0,
            preset_name: String::new(),
            preset_status: "active".to_string(),
            preset_desc: String::new(),
            preset_bio: String::new(),
            osc_toggle_label: String::new(),
            osc_toggle_param: String::new(),
            osc_toggle_type: "bool".to_string(),
            osc_toggle_val: "true".to_string(),
            world_search_q: String::new(),
            user_search_q: String::new(),
            manual_launch_world: String::new(),
            manual_launch_inst: String::new(),
            confirm_clear_db: false,
            clear_keep_settings: true,
            clear_keep_auth: true,
            staff_id_input: String::new(),
            status_feedback: None,
            vrc_cfg_draft: VrcConfigSettings::default(),
            vrc_cfg_loaded: false,
            sweep_days: 30,
            ai_api_key_draft: String::new(),
        }
    }
}

pub fn render_moderation_chat(
    ui: &mut Ui,
    state: &mut ToolsSettingsState,
    overlay_state: &mut OverlayState,
    snap: &Snapshot,
    engine: &SentinelEngine,
    modal: &mut Option<PlayerModalTarget>,
) {
    let sm = snap.settings.streamer_mode_enabled;
    let pending_lang = snap.keyword_mod_hits.iter().filter(|h| !h.acknowledged).count();
    let inst_mod_cnt = snap
        .recent_instance_actions
        .iter()
        .filter(|a| {
            a.category == "moderation"
                || classify_mod_action_bucket(&a.action_type) != "shield"
                || a.action_type.contains("block")
                || a.action_type.contains("mute")
        })
        .count();

    theme::split_header_row(
        ui,
        |ui| {
            if theme::pill_toggle_button(
                ui,
                &format!("Keyword & AutoMod Rules ({}) / Incidents ({})", snap.automod_rules.len(), snap.moderation_incidents.len()),
                state.mod_subtab == 0,
                ACCENT_CYAN,
            )
            .clicked()
            {
                state.mod_subtab = 0;
            }
            if theme::pill_toggle_button(
                ui,
                &format!("Live OSC Chatbox Feed ({})", snap.chat_messages.len()),
                state.mod_subtab == 1,
                ACCENT_PURPLE,
            )
            .clicked()
            {
                state.mod_subtab = 1;
            }
            if theme::pill_toggle_button(
                ui,
                &format!("Instance Mod Actions Log ({})", inst_mod_cnt),
                state.mod_subtab == 2,
                SEV_WARNING,
            )
            .clicked()
            {
                state.mod_subtab = 2;
            }
            if theme::pill_toggle_button(
                ui,
                &format!("Voice Speaker Trace ({})", snap.speaker_suspect_tallies.len()),
                state.mod_subtab == 3,
                ACCENT_CYAN,
            )
            .clicked()
            {
                state.mod_subtab = 3;
            }
            if theme::pill_toggle_button(
                ui,
                &format!("F12 Reports Archive ({})", snap.field_mod_reports.len()),
                state.mod_subtab == 4,
                ACCENT_GOLD,
            )
            .clicked()
            {
                state.mod_subtab = 4;
            }
        },
        |ui| {
            if theme::pill_toggle_button(
                ui,
                &format!("Language & Mod Queue HUD ({})", pending_lang),
                overlay_state.show_lang_mod_queue_hud,
                if pending_lang > 0 { SEV_CRITICAL } else { ACCENT_PURPLE },
            )
            .on_hover_text("Toggle floating Language & Moderation Queue HUD (1-click Warn/Mute/Kick & Ack)")
            .clicked()
            {
                overlay_state.show_lang_mod_queue_hud = !overlay_state.show_lang_mod_queue_hud;
            }
            if theme::pill_toggle_button(
                ui,
                &format!("Instance Mod Log HUD ({})", inst_mod_cnt),
                overlay_state.show_instance_mod_hud,
                ACCENT_CYAN,
            )
            .on_hover_text("Toggle floating Instance Mod Actions HUD (Vote Kicks, Kicks, Warnings Sent)")
            .clicked()
            {
                overlay_state.show_instance_mod_hud = !overlay_state.show_instance_mod_hud;
            }
            if theme::pill_toggle_button(
                ui,
                if snap.settings.rule_hotkey_sfx_enabled {
                    "Voicemod Rule SFX: ON"
                } else {
                    "Voicemod Rule SFX: OFF"
                },
                snap.settings.rule_hotkey_sfx_enabled,
                SEV_TRUSTED,
            )
            .on_hover_text("Toggle automatic Voicemod keyboard hotkey trigger when a rule is broken (also configurable at top of Settings)")
            .clicked()
            {
                let mut s = snap.settings.clone();
                s.rule_hotkey_sfx_enabled = !s.rule_hotkey_sfx_enabled;
                engine.update_settings(s);
            }
            if ui
                .small_button(format!("🔊 Play Voicemod SFX ({})", snap.settings.rule_hotkey_sfx_combo))
                .on_hover_text("Manually trigger your configured Voicemod soundboard hotkey right now")
                .clicked()
            {
                engine.test_voicemod_hotkey_now(None);
            }
        },
    );
    ui.add_space(6.0);

    if state.mod_subtab == 0 {
        ui.columns(2, |cols| {
            // Left: Per-Keyword / Batch AutoMod Rules & OSC Replies
            {
                let ui = &mut cols[0];
                let is_editing = state.editing_rule_id.is_some();
                theme::highlighted_card_frame(if is_editing { ACCENT_CYAN } else { ACCENT_BLUE }, BG_CARD_ALT).show(ui, |ui| {
                    ui.horizontal(|ui| {
                        ui.label(
                            RichText::new(if is_editing {
                                "Edit Keyword / AutoMod OSC Rule"
                            } else {
                                "Create Per-Keyword / Batch Moderation & OSC Rule"
                            })
                            .strong()
                            .color(ACCENT_CYAN),
                        );
                        if is_editing && ui.small_button("Cancel Edit").clicked() {
                            state.editing_rule_id = None;
                            state.rule_name.clear();
                            state.rule_param.clear();
                        }
                    });
                    ui.horizontal_wrapped(|ui| {
                        for rt in [
                            "CHAT_KEYWORD",
                            "KEYWORD_BLOCK",
                            "BOT_RAID_SCORE",
                            "MIN_ACCOUNT_AGE",
                            "MIN_TRUST_RANK",
                            "AGE_VERIFIED_ONLY",
                            "WATCHLIST_TAG",
                        ] {
                            if theme::pill_toggle_button(ui, rt, state.rule_type == rt, ACCENT_BLUE).clicked() {
                                state.rule_type = rt.to_string();
                            }
                        }
                    });
                    ui.horizontal_wrapped(|ui| {
                        ui.add(egui::TextEdit::singleline(&mut state.rule_name).desired_width(155.0).hint_text("Rule name (e.g. Slur Guard)"));
                        ui.add(
                            egui::TextEdit::singleline(&mut state.rule_param)
                                .desired_width((ui.available_width() - 8.0).clamp(160.0, 340.0))
                                .hint_text("Keyword or batch (e.g. word1, word2, /regex/)"),
                        );
                    });
                    ui.horizontal_wrapped(|ui| {
                        ui.label("Action:");
                        for act in ["NOTIFY_ONLY", "WARN", "MUTE", "HIDE_AVATAR", "BLOCK", "KICK", "BAN"] {
                            if theme::pill_toggle_button(ui, act, state.rule_action == act, SEV_WARNING).clicked() {
                                state.rule_action = act.to_string();
                            }
                        }
                    });
                    ui.add_space(3.0);
                    ui.checkbox(
                        &mut state.rule_osc_reply_enabled,
                        "Discourage via VRChat OSC Chatbox auto-reply when triggered",
                    );
                    if state.rule_osc_reply_enabled {
                        ui.add(
                            egui::TextEdit::multiline(&mut state.rule_osc_reply_template)
                                .desired_rows(2)
                                .desired_width(f32::INFINITY)
                                .hint_text("OSC message sent out (supports {user}, {keyword}, {strikes}, {rule})..."),
                        );
                        ui.horizontal_wrapped(|ui| {
                            ui.label(RichText::new("Templates:").size(10.0).color(TEXT_DIM));
                            for (lbl, tpl) in [
                                ("Polite Discourage", "[Mod Notice] {user} — please avoid {keyword}. Keep chat welcoming."),
                                ("Zero-Tolerance", "[MOD WARNING] {user} — slurs/hate speech ({keyword}) are prohibited here."),
                                ("Final Warning", "[FINAL WARNING] {user} ({strikes}x): stop using {keyword} or face kick/ban."),
                            ] {
                                if ui.small_button(lbl).clicked() {
                                    state.rule_osc_reply_template = tpl.to_string();
                                }
                            }
                        });
                        ui.horizontal_wrapped(|ui| {
                            ui.label(RichText::new("Trigger strike:").size(10.0).color(TEXT_MUTED));
                            for n in [1u32, 2, 3] {
                                if theme::pill_toggle_button(ui, &format!("{}x", n), state.rule_min_strikes == n, ACCENT_PURPLE).clicked() {
                                    state.rule_min_strikes = n;
                                }
                            }
                            ui.label(RichText::new("Cooldown:").size(10.0).color(TEXT_MUTED));
                            for sec in [10u64, 20, 45, 60] {
                                if theme::pill_toggle_button(ui, &format!("{}s", sec), state.rule_cooldown_secs == sec, ACCENT_CYAN).clicked() {
                                    state.rule_cooldown_secs = sec;
                                }
                            }
                        });
                    }
                    ui.horizontal_wrapped(|ui| {
                        ui.label(RichText::new("Voicemod SFX Hotkey Override (opt):").size(10.5).color(TEXT_MUTED));
                        ui.add(
                            egui::TextEdit::singleline(&mut state.rule_sfx_hotkey_input)
                                .desired_width(135.0)
                                .hint_text("Default from Settings (e.g. F10)"),
                        );
                    });
                    ui.add_space(4.0);
                    ui.horizontal_wrapped(|ui| {
                        let btn_lbl = if is_editing { "Save Rule Changes" } else { "Save / Add Rule" };
                        if ui.button(btn_lbl).clicked() && !state.rule_name.trim().is_empty() {
                            engine.upsert_automod_rule(AutoModRule {
                                id: state.editing_rule_id.clone().unwrap_or_else(|| Uuid::new_v4().to_string()),
                                name: state.rule_name.trim().to_string(),
                                enabled: true,
                                rule_type: state.rule_type.clone(),
                                param: state.rule_param.trim().to_string(),
                                action: state.rule_action.clone(),
                                osc_reply_enabled: state.rule_osc_reply_enabled,
                                osc_reply_template: state.rule_osc_reply_template.trim().to_string(),
                                min_strikes: state.rule_min_strikes.clamp(1, 10),
                                cooldown_secs: state.rule_cooldown_secs.clamp(3, 300),
                                sfx_hotkey_override: state.rule_sfx_hotkey_input.trim().to_string(),
                                created_at: 0,
                            });
                            state.editing_rule_id = None;
                            state.rule_name.clear();
                            state.rule_param.clear();
                            state.rule_sfx_hotkey_input.clear();
                        }
                        if ui
                            .small_button("Load Anti-Slur OSC Preset")
                            .on_hover_text("Pre-fills a racial/hate slur batch rule that discourages via OSC reply on 1st match")
                            .clicked()
                        {
                            state.rule_type = "CHAT_KEYWORD".to_string();
                            state.rule_name = "Hate Speech / Slur OSC Guard".to_string();
                            state.rule_param = "nigger, nigga, faggot, chink, spic, kike".to_string();
                            state.rule_action = "WARN".to_string();
                            state.rule_osc_reply_enabled = true;
                            state.rule_min_strikes = 1;
                            state.rule_cooldown_secs = 20;
                            state.rule_osc_reply_template = "[MOD WARNING] {user} — hate speech / slurs ({keyword}) are not allowed in this instance.".to_string();
                        }
                    });
                });
                ui.add_space(6.0);
                egui::ScrollArea::vertical().id_salt("am_rules_scroll").show(ui, |ui| {
                    for r in &snap.automod_rules {
                        theme::card_frame().show(ui, |ui| {
                            ui.horizontal_wrapped(|ui| {
                                theme::badge_pill(ui, &r.rule_type, ACCENT_BLUE);
                                theme::badge_pill(ui, &r.action, SEV_WARNING);
                                if r.osc_reply_enabled {
                                    theme::badge_pill(
                                        ui,
                                        &format!("OSC REPLY ({}x/{}s)", r.min_strikes.max(1), r.cooldown_secs.max(3)),
                                        ACCENT_PURPLE,
                                    );
                                }
                                if !r.sfx_hotkey_override.trim().is_empty() {
                                    theme::badge_pill(ui, &format!("SFX: {}", r.sfx_hotkey_override), SEV_HIGH);
                                }
                                ui.label(RichText::new(&r.name).strong().color(if r.enabled { TEXT_MAIN } else { TEXT_DIM }));
                                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                    if theme::danger_button(ui, "Del").clicked() {
                                        engine.delete_automod_rule(&r.id);
                                        if state.editing_rule_id.as_deref() == Some(r.id.as_str()) {
                                            state.editing_rule_id = None;
                                        }
                                    }
                                    if ui.small_button("Edit").clicked() {
                                        state.editing_rule_id = Some(r.id.clone());
                                        state.rule_name = r.name.clone();
                                        state.rule_type = r.rule_type.clone();
                                        state.rule_param = r.param.clone();
                                        state.rule_action = r.action.clone();
                                        state.rule_osc_reply_enabled = r.osc_reply_enabled;
                                        state.rule_osc_reply_template = r.osc_reply_template.clone();
                                        state.rule_min_strikes = r.min_strikes.max(1);
                                        state.rule_cooldown_secs = r.cooldown_secs.max(3);
                                        state.rule_sfx_hotkey_input = r.sfx_hotkey_override.clone();
                                    }
                                    let mut toggled = r.clone();
                                    if ui.small_button(if r.enabled { "Disable" } else { "Enable" }).clicked() {
                                        toggled.enabled = !r.enabled;
                                        engine.upsert_automod_rule(toggled);
                                    }
                                    if r.osc_reply_enabled && ui.small_button("Test OSC").clicked() {
                                        let sample = crate::detection::format_rule_osc_reply(
                                            &r.osc_reply_template,
                                            "User",
                                            &[r.param.split(',').next().unwrap_or("keyword").trim().to_string()],
                                            &r.name,
                                            1,
                                        );
                                        engine.send_osc_chatbox(&sample);
                                    }
                                });
                            });
                            if !r.param.is_empty() {
                                ui.label(RichText::new(format!("Keywords / Param: {}", r.param)).size(10.5).color(TEXT_MUTED));
                            }
                            if r.osc_reply_enabled && !r.osc_reply_template.trim().is_empty() {
                                ui.label(RichText::new(format!("OSC Reply: {}", r.osc_reply_template)).size(10.0).color(ACCENT_CYAN));
                            }
                        });
                        ui.add_space(2.0);
                    }
                });
            }

            // Right: Incidents + Custom Content Moderation Terms
            {
                let ui = &mut cols[1];
                let mut s = snap.settings.clone();
                let mut schanged = false;
                theme::card_frame().show(ui, |ui| {
                    ui.horizontal(|ui| {
                        ui.label(RichText::new("Text Content Moderation Scanner").strong().color(SEV_HIGH));
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            if ui.small_button("Open Language Queue HUD").clicked() {
                                overlay_state.show_lang_mod_queue_hud = true;
                            }
                        });
                    });
                    schanged |= ui
                        .checkbox(&mut s.content_moderation_enabled, "Enable text & OSC chatbox safety scanner")
                        .changed();
                    ui.horizontal(|ui| {
                        ui.add(egui::TextEdit::singleline(&mut state.mod_custom_term_input).desired_width(200.0).hint_text("Add blocked word(s) comma-separated..."));
                        if ui.small_button("Add Term(s)").clicked() && !state.mod_custom_term_input.trim().is_empty() {
                            for tok in state.mod_custom_term_input.split([',', ';']) {
                                let t = tok.trim();
                                if !t.is_empty() && !s.moderation_custom_terms.iter().any(|x| x.eq_ignore_ascii_case(t)) {
                                    s.moderation_custom_terms.push(t.to_string());
                                }
                            }
                            state.mod_custom_term_input.clear();
                            schanged = true;
                        }
                    });
                    ui.horizontal_wrapped(|ui| {
                        let mut rem = None;
                        for (i, t) in s.moderation_custom_terms.iter().enumerate() {
                            if theme::clickable_badge(ui, &format!("{} ×", t), SEV_HIGH, true).clicked() {
                                rem = Some(i);
                            }
                        }
                        if let Some(i) = rem {
                            s.moderation_custom_terms.remove(i);
                            schanged = true;
                        }
                    });
                });
                if schanged {
                    engine.update_settings(s);
                }

                ui.add_space(6.0);
                egui::ScrollArea::vertical().id_salt("mod_inc_scroll").show(ui, |ui| {
                    for inc in &snap.moderation_incidents {
                        theme::highlighted_card_frame(theme::sev_color(inc.severity), BG_CARD).show(ui, |ui| {
                            ui.horizontal_wrapped(|ui| {
                                theme::badge_pill(ui, &inc.category_label, theme::sev_color(inc.severity));
                                let hl = mod_hl_tuple(snap, inc.user_id.as_deref(), None, &inc.display_name);
                                if theme::highlighted_username_button(
                                    ui,
                                    &mask_str(&inc.display_name, sm),
                                    hl,
                                    TEXT_MAIN,
                                    11.0,
                                )
                                .clicked()
                                {
                                    let key = inc.user_id.clone().unwrap_or_else(|| inc.display_name.to_ascii_lowercase());
                                    *modal = Some(PlayerModalTarget::open_basic(key, inc.user_id.clone(), inc.display_name.clone()));
                                }
                                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                    if !inc.acknowledged {
                                        if ui.small_button("Ack").clicked() {
                                            engine.ack_moderation_incident(&inc.id);
                                        }
                                    }
                                    ui.label(RichText::new(fmt_rel_ago(inc.timestamp)).size(10.0).color(TEXT_DIM));
                                });
                            });
                            ui.label(RichText::new(&inc.snippet).size(11.0).color(TEXT_MUTED));
                        });
                        ui.add_space(2.0);
                    }
                });
            }
        });
    } else if state.mod_subtab == 1 {
        theme::card_frame().show(ui, |ui| {
            let mut s = snap.settings.clone();
            ui.horizontal_wrapped(|ui| {
                if ui
                    .checkbox(
                        &mut s.osc_chatbox_listener_enabled,
                        &format!(
                            "Listen Localhost OSC Chatbox Port ({}) [{}]",
                            s.osc_chatbox_listener_port,
                            if snap.osc_listener_active { "LISTENING" } else { "OFF" }
                        ),
                    )
                    .changed()
                {
                    engine.update_settings(s.clone());
                }
            });
            ui.horizontal_wrapped(|ui| {
                let w = (ui.available_width() - 140.0).clamp(160.0, 380.0);
                ui.add(
                    egui::TextEdit::singleline(&mut state.osc_msg_draft)
                        .desired_width(w)
                        .hint_text("Send message to VRChat Chatbox via OSC (127.0.0.1:9000)..."),
                );
                if ui.small_button("Send OSC").clicked() && !state.osc_msg_draft.trim().is_empty() {
                    engine.send_osc_chatbox(state.osc_msg_draft.trim());
                    state.osc_msg_draft.clear();
                }
            });
        });
        ui.add_space(6.0);
        egui::ScrollArea::vertical().id_salt("osc_chat_scroll").show(ui, |ui| {
            for m in &snap.chat_messages {
                theme::card_frame().show(ui, |ui| {
                    ui.horizontal(|ui| {
                        theme::badge_pill(
                            ui,
                            if m.outgoing { "OUTGOING" } else { &m.source },
                            if m.moderation_flagged { SEV_CRITICAL } else if m.outgoing { ACCENT_CYAN } else { ACCENT_PURPLE },
                        );
                        ui.label(RichText::new(&m.display_name).strong().color(TEXT_MAIN));
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            ui.label(RichText::new(fmt_rel_ago(m.timestamp)).size(10.0).color(TEXT_DIM));
                        });
                    });
                    ui.label(RichText::new(&m.message).size(11.5).color(TEXT_MAIN));
                });
                ui.add_space(2.0);
            }
        });
    } else if state.mod_subtab == 2 {
        // Tab 2: Instance Moderation Actions Log (Vote Kicks, Actual Kicks, Bans, Warnings Sent, Shields)
        let source_list: Vec<crate::models::InstanceActionLog> = if state.mod_log_only_current_inst {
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

        let vtk_cnt = source_list.iter().filter(|a| classify_mod_action_bucket(&a.action_type) == "vtk").count();
        let kick_cnt = source_list.iter().filter(|a| classify_mod_action_bucket(&a.action_type) == "kick_ban").count();
        let warn_cnt = source_list.iter().filter(|a| classify_mod_action_bucket(&a.action_type) == "warn").count();
        let sh_cnt = source_list.iter().filter(|a| classify_mod_action_bucket(&a.action_type) == "shield").count();

        theme::card_frame().show(ui, |ui| {
            ui.horizontal_wrapped(|ui| {
                theme::badge_pill(ui, &format!("Vote Kicks: {}", vtk_cnt), ACCENT_PURPLE);
                theme::badge_pill(ui, &format!("Kicks / Bans: {}", kick_cnt), Color32::from_rgb(244, 114, 182));
                theme::badge_pill(ui, &format!("Warnings Sent: {}", warn_cnt), Color32::from_rgb(250, 204, 21));
                theme::badge_pill(ui, &format!("Shields / Mutes: {}", sh_cnt), Color32::from_rgb(45, 212, 191));
                ui.checkbox(&mut state.mod_log_only_current_inst, "Current Instance Only");
                if ui.small_button("Pop Out Mod Log HUD").clicked() {
                    overlay_state.show_instance_mod_hud = true;
                }
            });
            ui.add_space(4.0);
            ui.horizontal_wrapped(|ui| {
                for (key, lbl, col) in [
                    ("all", "All Actions", ACCENT_CYAN),
                    ("vtk", "Vote Kicks", ACCENT_PURPLE),
                    ("kick_ban", "Kicks & Bans", SEV_CRITICAL),
                    ("warn", "Warnings Sent", Color32::from_rgb(250, 204, 21)),
                    ("shield", "Shields & Mutes", Color32::from_rgb(45, 212, 191)),
                ] {
                    if theme::pill_toggle_button(ui, lbl, state.mod_log_filter == key, col).clicked() {
                        state.mod_log_filter = key.to_string();
                    }
                }
                ui.add(
                    egui::TextEdit::singleline(&mut state.mod_log_search)
                        .desired_width(220.0)
                        .hint_text("Search player, action, world, detail..."),
                );
            });
        });

        ui.add_space(6.0);
        let q = state.mod_log_search.trim().to_ascii_lowercase();
        egui::ScrollArea::vertical().id_salt("inst_mod_actions_tab_scroll").show(ui, |ui| {
            let mut shown = 0usize;
            for act in &source_list {
                let bucket = classify_mod_action_bucket(&act.action_type);
                if state.mod_log_filter != "all" && bucket != state.mod_log_filter {
                    continue;
                }
                if !q.is_empty() {
                    let hay = format!(
                        "{} {} {} {} {}",
                        act.action_type,
                        act.target_display_name.as_deref().unwrap_or(""),
                        act.actor_display_name.as_deref().unwrap_or(""),
                        act.world_name.as_deref().unwrap_or(""),
                        act.detail
                    )
                    .to_ascii_lowercase();
                    if !hay.contains(&q) {
                        continue;
                    }
                }
                shown += 1;
                let col = match bucket {
                    "vtk" => ACCENT_PURPLE,
                    "kick_ban" => Color32::from_rgb(244, 114, 182),
                    "warn" => Color32::from_rgb(250, 204, 21),
                    _ => Color32::from_rgb(45, 212, 191),
                };
                theme::highlighted_card_frame(col, BG_CARD).show(ui, |ui| {
                    ui.horizontal_wrapped(|ui| {
                        ui.label(RichText::new(fmt_ts_short(act.timestamp)).size(10.0).color(TEXT_DIM));
                        theme::badge_pill(ui, &act.action_type.to_uppercase(), col);
                        if let Some(actor) = act.actor_display_name.as_deref().filter(|s| !s.trim().is_empty()) {
                            ui.label(RichText::new(format!("by {}", mask_str(actor, sm))).size(10.5).color(TEXT_MUTED));
                            ui.label(RichText::new("->").size(10.0).color(TEXT_DIM));
                        }
                        if let Some(dn) = act.target_display_name.as_deref().filter(|s| !s.trim().is_empty()) {
                            let hl = mod_hl_tuple(snap, act.target_user_id.as_deref(), None, dn);
                            if theme::highlighted_username_button(ui, &mask_str(dn, sm), hl, TEXT_MAIN, 11.5).clicked() {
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
                        }
                        if let Some(wn) = act.world_name.as_deref() {
                            theme::badge_pill(ui, &mask_str(wn, sm), ACCENT_BLUE);
                        }
                    });
                    ui.label(RichText::new(mask_str(&act.detail, sm)).size(11.0).color(TEXT_MAIN));
                });
                ui.add_space(3.0);
            }
            if shown == 0 {
                theme::card_frame().show(ui, |ui| {
                    ui.label(
                        RichText::new("No matching vote-kicks, kicks, bans, or moderation warnings recorded yet.")
                            .color(TEXT_DIM),
                    );
                });
            }

            if !snap.selected_group_audits.is_empty() {
                ui.add_space(8.0);
                ui.label(
                    RichText::new(format!(
                        "Synced VRChat Group Moderation Audits ({})",
                        snap.selected_group_audits.len()
                    ))
                    .strong()
                    .color(ACCENT_PURPLE),
                );
                for ga in snap.selected_group_audits.iter().take(40) {
                    let gcol = if ga.event_type.contains("ban") {
                        SEV_CRITICAL
                    } else if ga.event_type.contains("kick") {
                        Color32::from_rgb(244, 114, 182)
                    } else {
                        SEV_WARNING
                    };
                    theme::card_frame().show(ui, |ui| {
                        ui.horizontal_wrapped(|ui| {
                            theme::badge_pill(ui, &ga.event_type, gcol);
                            if let Some(dn) = ga.target_display_name.as_deref() {
                                let hl = mod_hl_tuple(snap, ga.target_id.as_deref(), None, dn);
                                if theme::highlighted_username_button(ui, &mask_str(dn, sm), hl, TEXT_MAIN, 11.0).clicked() {
                                    let key = ga.target_id.clone().unwrap_or_else(|| dn.to_ascii_lowercase());
                                    *modal = Some(PlayerModalTarget::open_basic(key, ga.target_id.clone(), dn.to_string()));
                                }
                            }
                            ui.label(RichText::new(ga.description.as_deref().unwrap_or("")).size(10.5).color(TEXT_MUTED));
                        });
                    });
                    ui.add_space(2.0);
                }
            }
        });
    } else if state.mod_subtab == 3 {
        // Tab 3: AI Voice Speaker Trace (Voicemod Alarm -> Instant VRChat Frame -> Gemini/AI Nametag Intersection)
        theme::card_frame().show(ui, |ui| {
            let mut s = snap.settings.clone();
            theme::split_header_row(
                ui,
                |ui| {
                    ui.label(
                        RichText::new("AI Voice Speaker Trace & Progressive Offender Narrowing")
                            .size(12.5)
                            .strong()
                            .color(ACCENT_CYAN),
                    );
                },
                |ui| {
                    if ui
                        .small_button("Capture & ID Nearby Now")
                        .on_hover_text("Captures VRChat window right now and asks configured AI Vision model for visible nametags")
                        .clicked()
                    {
                        let kw = state.trace_test_keyword.trim();
                        let kws = if kw.is_empty() {
                            vec!["manual_trace".to_string()]
                        } else {
                            vec![kw.to_string()]
                        };
                        engine.trigger_speaker_trace_now("Manual capture test".to_string(), kws);
                    }
                    if theme::danger_button(ui, "Clear Trace History").clicked() {
                        engine.clear_speaker_traces();
                    }
                },
            );
            ui.horizontal_wrapped(|ui| {
                if ui
                    .checkbox(
                        &mut s.voice_break_ai_screenshot_enabled,
                        "Auto-Capture VRChat Screenshot & AI Identify Nametags when Voice Rule / Voicemod Alarm fires",
                    )
                    .changed()
                {
                    engine.update_settings(s);
                }
                ui.add(
                    egui::TextEdit::singleline(&mut state.trace_test_keyword)
                        .desired_width(150.0)
                        .hint_text("Test keyword tag..."),
                );
            });
            ui.label(
                RichText::new(
                    "Note (VRChat ToS Compliant): VRChat does not log remote voice-to-speaker metadata in output logs or OSC. \
                     Each time an offensive word triggers the alarm, Angel Vision screenshots the VRChat window, extracts visible nametags + active mic icons via Vision AI, \
                     and intersects repeat sightings across alarms to single out who stays near the mic when slurs occur.",
                )
                .size(10.0)
                .color(TEXT_DIM),
            );
        });

        ui.add_space(5.0);
        ui.columns(2, |cols| {
            {
                let ui = &mut cols[0];
                theme::highlighted_card_frame(ACCENT_GOLD, BG_CARD_ALT).show(ui, |ui| {
                    ui.label(
                        RichText::new(format!(
                            "Progressive Narrowed Suspects Leaderboard ({})",
                            snap.speaker_suspect_tallies.len()
                        ))
                        .size(12.0)
                        .strong()
                        .color(ACCENT_GOLD),
                    );
                    ui.add_space(3.0);
                    egui::ScrollArea::vertical()
                        .id_salt("speaker_suspect_tally_scroll")
                        .max_height(460.0)
                        .show(ui, |ui| {
                            if snap.speaker_suspect_tallies.is_empty() {
                                ui.label(
                                    RichText::new(
                                        "No speaker trace hits yet. When a voice rule fires (or click 'Capture & ID Nearby Now'), repeated suspects appear ranked here.",
                                    )
                                    .size(10.8)
                                    .color(TEXT_DIM),
                                );
                            }
                            for (idx, t) in snap.speaker_suspect_tallies.iter().enumerate() {
                                let col = if idx == 0 && (t.hit_count >= 2 || t.talking_badge_hits >= 1) {
                                    SEV_CRITICAL
                                } else if t.hit_count >= 2 {
                                    SEV_HIGH
                                } else {
                                    ACCENT_CYAN
                                };
                                theme::highlighted_card_frame(col, BG_CARD).show(ui, |ui| {
                                    ui.horizontal_wrapped(|ui| {
                                        theme::badge_pill(ui, &format!("#{}", idx + 1), col);
                                        let hl = mod_hl_tuple(snap, t.user_id.as_deref(), Some(&t.user_key), &t.display_name);
                                        if theme::highlighted_username_button(
                                            ui,
                                            &mask_str(&t.display_name, sm),
                                            hl,
                                            TEXT_MAIN,
                                            11.5,
                                        )
                                        .clicked()
                                        {
                                            *modal = Some(PlayerModalTarget::open_basic(
                                                t.user_key.clone(),
                                                t.user_id.clone(),
                                                t.display_name.clone(),
                                            ));
                                        }
                                        theme::badge_pill(ui, &format!("{}x frame hits", t.hit_count), SEV_WARNING);
                                        if t.talking_badge_hits > 0 {
                                            theme::badge_pill(ui, &format!("{}x MIC ICON", t.talking_badge_hits), SEV_CRITICAL);
                                        }
                                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                            if ui.small_button("Report (F12)").clicked() {
                                                overlay_state.f12_preselect_user =
                                                    Some((t.user_id.clone(), t.display_name.clone()));
                                                overlay_state.show_f12_report_overlay = true;
                                            }
                                        });
                                    });
                                    if !t.matched_keywords.is_empty() {
                                        ui.horizontal_wrapped(|ui| {
                                            ui.label(RichText::new("Keywords:").size(10.0).color(TEXT_DIM));
                                            for kw in &t.matched_keywords {
                                                theme::badge_pill(ui, kw, SEV_HIGH);
                                            }
                                            ui.label(
                                                RichText::new(fmt_rel_ago(t.last_seen_ms))
                                                    .size(10.0)
                                                    .color(TEXT_DIM),
                                            );
                                        });
                                    }
                                });
                                ui.add_space(3.0);
                            }
                        });
                });
            }
            {
                let ui = &mut cols[1];
                theme::card_frame().show(ui, |ui| {
                    ui.label(
                        RichText::new(format!(
                            "Captured Frame Incidents ({})",
                            snap.speaker_trace_incidents.len()
                        ))
                        .size(12.0)
                        .strong()
                        .color(ACCENT_PURPLE),
                    );
                    ui.add_space(3.0);
                    egui::ScrollArea::vertical()
                        .id_salt("speaker_trace_incidents_scroll")
                        .max_height(460.0)
                        .show(ui, |ui| {
                            for inc in &snap.speaker_trace_incidents {
                                let col = if !inc.talking_cue_names.is_empty() {
                                    SEV_CRITICAL
                                } else if inc.error.is_some() {
                                    SEV_WARNING
                                } else {
                                    ACCENT_BLUE
                                };
                                theme::highlighted_card_frame(col, BG_CARD_ALT).show(ui, |ui| {
                                    ui.horizontal_wrapped(|ui| {
                                        theme::badge_pill(ui, &inc.provider, ACCENT_PURPLE);
                                        for kw in &inc.matched_keywords {
                                            theme::badge_pill(ui, kw, SEV_CRITICAL);
                                        }
                                        ui.label(RichText::new(fmt_ts_short(inc.timestamp)).size(10.0).color(TEXT_DIM));
                                        if let Some(ref sp) = inc.screenshot_path {
                                            if ui.small_button("Open Capture").clicked() {
                                                crate::win32::open_external_url(sp);
                                            }
                                        }
                                    });
                                    ui.label(RichText::new(format!("Snippet: \"{}\"", inc.snippet)).size(10.5).color(TEXT_MUTED));
                                    if !inc.identified_names.is_empty() {
                                        ui.horizontal_wrapped(|ui| {
                                            ui.label(RichText::new("Nametags:").size(10.0).color(TEXT_DIM));
                                            for n in &inc.identified_names {
                                                let talking = inc.talking_cue_names.iter().any(|t| t.eq_ignore_ascii_case(n));
                                                theme::badge_pill(
                                                    ui,
                                                    &if talking { format!("🎤 {}", n) } else { n.clone() },
                                                    if talking { SEV_CRITICAL } else { ACCENT_CYAN },
                                                );
                                            }
                                        });
                                    }
                                    ui.label(RichText::new(&inc.ai_summary).size(10.3).color(TEXT_MAIN));
                                    if let Some(ref err) = inc.error {
                                        ui.label(RichText::new(format!("Error: {}", err)).size(10.0).color(SEV_HIGH));
                                    }
                                });
                                ui.add_space(3.0);
                            }
                        });
                });
            }
        });
    } else {
        // Tab 4: F12 Moderation Reports Archive (Sortable & Filterable by Day, Time, Instance, Code 01-40, Tag)
        theme::card_frame().show(ui, |ui| {
            theme::split_header_row(
                ui,
                |ui| {
                    ui.label(
                        RichText::new(format!(
                            "F12 Field Moderation Reports Archive ({})",
                            snap.field_mod_reports.len()
                        ))
                        .size(12.5)
                        .strong()
                        .color(ACCENT_GOLD),
                    );
                },
                |ui| {
                    if ui
                        .small_button("+ Open F12 Radial Report Menu")
                        .clicked()
                    {
                        overlay_state.show_f12_report_overlay = true;
                    }
                },
            );
            ui.add_space(4.0);
            ui.horizontal_wrapped(|ui| {
                ui.add(
                    egui::TextEdit::singleline(&mut state.report_search)
                        .desired_width(180.0)
                        .hint_text("Search username, comment, UID..."),
                );
                ui.add(
                    egui::TextEdit::singleline(&mut state.report_day_filter)
                        .desired_width(105.0)
                        .hint_text("Day YYYY-MM-DD"),
                );
                ui.add(
                    egui::TextEdit::singleline(&mut state.report_instance_filter)
                        .desired_width(150.0)
                        .hint_text("World / Instance..."),
                );
                ui.label(RichText::new("Sort:").size(10.0).color(TEXT_DIM));
                for (sk, lbl) in [
                    ("newest", "Time (Newest)"),
                    ("oldest", "Time (Oldest)"),
                    ("code", "Code"),
                    ("day", "Day"),
                    ("user", "Username"),
                ] {
                    if theme::pill_toggle_button(ui, lbl, state.report_sort_by == sk, ACCENT_CYAN)
                        .clicked()
                    {
                        state.report_sort_by = sk.to_string();
                    }
                }
            });
            ui.add_space(3.0);
            ui.horizontal_wrapped(|ui| {
                ui.label(RichText::new("Filter Code:").size(10.0).color(TEXT_DIM));
                if theme::pill_toggle_button(ui, "All Codes", state.report_code_filter == "all", ACCENT_GOLD).clicked() {
                    state.report_code_filter = "all".to_string();
                }
                for (code, desc) in MODERATION_REASON_CODES.iter() {
                    let used = snap
                        .field_mod_reports
                        .iter()
                        .any(|r| r.codes.iter().any(|c| c == code));
                    if !used && state.report_code_filter != *code {
                        continue;
                    }
                    if theme::pill_toggle_button(ui, code, state.report_code_filter == *code, ACCENT_PURPLE)
                        .on_hover_text(*desc)
                        .clicked()
                    {
                        state.report_code_filter = code.to_string();
                    }
                }
                if !snap.custom_tags.is_empty() {
                    ui.separator();
                    ui.label(RichText::new("Tag:").size(10.0).color(TEXT_DIM));
                    if theme::pill_toggle_button(ui, "All Tags", state.report_tag_filter == "all", ACCENT_CYAN).clicked() {
                        state.report_tag_filter = "all".to_string();
                    }
                    for ct in snap.custom_tags.iter().take(10) {
                        if theme::pill_toggle_button(ui, &ct.name, state.report_tag_filter == ct.name, ACCENT_CYAN).clicked() {
                            state.report_tag_filter = ct.name.clone();
                        }
                    }
                }
            });
        });

        ui.add_space(5.0);
        let rq = state.report_search.trim().to_ascii_lowercase();
        let dq = state.report_day_filter.trim().to_ascii_lowercase();
        let iq = state.report_instance_filter.trim().to_ascii_lowercase();
        let mut filtered: Vec<crate::models::FieldModReport> = snap
            .field_mod_reports
            .iter()
            .filter(|r| {
                if state.report_code_filter != "all"
                    && !r.codes.iter().any(|c| c == &state.report_code_filter)
                {
                    return false;
                }
                if state.report_tag_filter != "all"
                    && !r
                        .tags
                        .iter()
                        .any(|t| t.eq_ignore_ascii_case(&state.report_tag_filter))
                {
                    return false;
                }
                if !dq.is_empty() && !r.day_key.to_ascii_lowercase().contains(&dq) {
                    return false;
                }
                if !iq.is_empty() {
                    let wn = r.world_name.as_deref().unwrap_or("").to_ascii_lowercase();
                    let loc = r.instance_location.as_deref().unwrap_or("").to_ascii_lowercase();
                    if !wn.contains(&iq) && !loc.contains(&iq) {
                        return false;
                    }
                }
                if !rq.is_empty() {
                    let hit = r.target_display_name.to_ascii_lowercase().contains(&rq)
                        || r.target_user_id.as_deref().unwrap_or("").to_ascii_lowercase().contains(&rq)
                        || r.comments.to_ascii_lowercase().contains(&rq)
                        || r.codes.iter().any(|c| c.contains(&rq));
                    if !hit {
                        return false;
                    }
                }
                true
            })
            .cloned()
            .collect();

        match state.report_sort_by.as_str() {
            "oldest" => filtered.sort_by_key(|r| r.timestamp),
            "code" => filtered.sort_by(|a, b| a.format_codes_only().cmp(&b.format_codes_only()).then_with(|| b.timestamp.cmp(&a.timestamp))),
            "day" => filtered.sort_by(|a, b| b.day_key.cmp(&a.day_key).then_with(|| b.timestamp.cmp(&a.timestamp))),
            "user" => filtered.sort_by(|a, b| a.target_display_name.to_ascii_lowercase().cmp(&b.target_display_name.to_ascii_lowercase())),
            _ => filtered.sort_by(|a, b| b.timestamp.cmp(&a.timestamp)),
        }

        egui::ScrollArea::vertical().id_salt("f12_reports_vault_scroll").show(ui, |ui| {
            if filtered.is_empty() {
                theme::card_frame().show(ui, |ui| {
                    ui.label(
                        RichText::new("No saved F12 moderation reports matching filters. Press F12 anytime to file one.")
                            .size(11.0)
                            .color(TEXT_DIM),
                    );
                });
            }
            for r in &filtered {
                theme::highlighted_card_frame(ACCENT_GOLD, BG_CARD_ALT).show(ui, |ui| {
                    ui.horizontal_wrapped(|ui| {
                        theme::badge_pill(ui, &r.day_key, ACCENT_BLUE);
                        theme::badge_pill(ui, &fmt_ts_short(r.timestamp), TEXT_DIM);
                        for code in &r.codes {
                            let desc = MODERATION_REASON_CODES
                                .iter()
                                .find(|(c, _)| c == &code.as_str())
                                .map(|(_, d)| *d)
                                .unwrap_or("Moderation Code");
                            theme::badge_pill(
                                ui,
                                &format!("{} | {}", code, theme::truncate_ellipsis(desc, 26)),
                                SEV_CRITICAL,
                            );
                        }
                        if ui
                            .button(RichText::new(mask_str(&r.target_display_name, sm)).strong().color(TEXT_MAIN))
                            .clicked()
                        {
                            *modal = Some(PlayerModalTarget::open_basic(
                                r.target_user_id
                                    .clone()
                                    .unwrap_or_else(|| r.target_display_name.to_ascii_lowercase()),
                                r.target_user_id.clone(),
                                r.target_display_name.clone(),
                            ));
                        }
                        if let Some(wn) = &r.world_name {
                            theme::badge_pill(ui, &theme::truncate_ellipsis(&mask_str(wn, sm), 24), ACCENT_CYAN);
                        }
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            if theme::danger_button(ui, "Del").clicked() {
                                engine.delete_field_mod_report(&r.id);
                            }
                            if ui.small_button("Copy Full Report").clicked() {
                                ui.ctx().copy_text(r.format_structured_report());
                                state.status_feedback = Some(format!("Copied full report for {}", r.target_display_name));
                            }
                            if ui.small_button("Copy Codes").clicked() {
                                ui.ctx().copy_text(r.format_codes_only());
                                state.status_feedback = Some(format!("Copied code(s): {}", r.format_codes_only()));
                            }
                        });
                    });
                    if !r.tags.is_empty() {
                        ui.horizontal_wrapped(|ui| {
                            for t in &r.tags {
                                theme::badge_pill(ui, t, ACCENT_PURPLE);
                            }
                        });
                    }
                    if !r.video_clip_link.trim().is_empty() {
                        ui.label(RichText::new(format!("Video Clip: {}", r.video_clip_link)).size(10.5).color(ACCENT_CYAN));
                    }
                    if !r.comments.trim().is_empty() {
                        ui.label(RichText::new(format!("Comments: {}", r.comments)).size(10.8).color(TEXT_MAIN));
                    }
                });
                ui.add_space(3.0);
            }
        });
    }
}

pub fn render_tools_view(
    ui: &mut Ui,
    state: &mut ToolsSettingsState,
    snap: &Snapshot,
    engine: &SentinelEngine,
    modal: &mut Option<PlayerModalTarget>,
) {
    let sm = snap.settings.streamer_mode_enabled;

    ui.horizontal_wrapped(|ui| {
        if theme::pill_toggle_button(ui, "VRC+ Persona & Icons", state.tools_subtab == 0, ACCENT_PURPLE).clicked() {
            state.tools_subtab = 0;
        }
        if theme::pill_toggle_button(ui, "Avatar OSC Toggles", state.tools_subtab == 1, ACCENT_CYAN).clicked() {
            state.tools_subtab = 1;
        }
        if theme::pill_toggle_button(ui, "World / User Search & Launcher", state.tools_subtab == 2, ACCENT_BLUE).clicked() {
            state.tools_subtab = 2;
        }
        if theme::pill_toggle_button(ui, "VRChat Config, Cache & Reg", state.tools_subtab == 3, SEV_HIGH).clicked() {
            state.tools_subtab = 3;
            engine.refresh_vrc_config_now();
            state.vrc_cfg_draft = snap.vrc_config.clone();
            state.vrc_cfg_loaded = true;
        }
        if theme::pill_toggle_button(ui, "Auto-Status & CSV Exporters", state.tools_subtab == 4, SEV_TRUSTED).clicked() {
            state.tools_subtab = 4;
        }
    });
    ui.add_space(6.0);

    match state.tools_subtab {
        0 => {
            ui.columns(2, |cols| {
                {
                    let ui = &mut cols[0];
                    theme::card_frame().show(ui, |ui| {
                        ui.label(RichText::new("One-Click Persona Status Presets").strong().color(ACCENT_PURPLE));
                        for p in &snap.settings.persona_presets {
                            theme::highlighted_card_frame(ACCENT_PURPLE, BG_CARD_ALT).show(ui, |ui| {
                                ui.horizontal(|ui| {
                                    ui.label(RichText::new(&p.name).strong().color(TEXT_MAIN));
                                    theme::badge_pill(ui, &p.status, ACCENT_CYAN);
                                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                        if ui.small_button("Apply").clicked() {
                                            engine.update_self_status(
                                                p.status.clone(),
                                                p.status_description.clone(),
                                                if p.bio.is_empty() { None } else { Some(p.bio.clone()) },
                                                p.user_icon_url.clone(),
                                            );
                                        }
                                    });
                                });
                                ui.label(RichText::new(&p.status_description).size(11.0).color(TEXT_MUTED));
                            });
                            ui.add_space(3.0);
                        }
                    });
                }
                {
                    let ui = &mut cols[1];
                    theme::card_frame().show(ui, |ui| {
                        ui.label(RichText::new("Save New Persona Preset").strong().color(ACCENT_CYAN));
                        ui.horizontal(|ui| {
                            ui.add(egui::TextEdit::singleline(&mut state.preset_name).desired_width(180.0).hint_text("Preset title"));
                            for st in ["active", "join me", "ask me", "busy"] {
                                if theme::pill_toggle_button(ui, st, state.preset_status == st, ACCENT_CYAN).clicked() {
                                    state.preset_status = st.to_string();
                                }
                            }
                        });
                        ui.add(egui::TextEdit::singleline(&mut state.preset_desc).desired_width(f32::INFINITY).hint_text("Status description text..."));
                        ui.add(egui::TextEdit::singleline(&mut state.preset_bio).desired_width(f32::INFINITY).hint_text("Optional bio override (leave blank to keep)..."));
                        if ui.button("Save & Apply Preset").clicked() && !state.preset_name.trim().is_empty() {
                            let mut s = snap.settings.clone();
                            let pr = PersonaPreset {
                                id: Uuid::new_v4().to_string(),
                                name: state.preset_name.trim().to_string(),
                                status: state.preset_status.clone(),
                                status_description: state.preset_desc.trim().to_string(),
                                bio: state.preset_bio.trim().to_string(),
                                user_icon_url: None,
                            };
                            s.persona_presets.push(pr.clone());
                            engine.update_settings(s);
                            engine.update_self_status(
                                pr.status,
                                pr.status_description,
                                if pr.bio.is_empty() { None } else { Some(pr.bio) },
                                None,
                            );
                            state.preset_name.clear();
                            state.preset_desc.clear();
                        }
                    });
                    ui.add_space(6.0);
                    theme::card_frame().show(ui, |ui| {
                        ui.horizontal(|ui| {
                            ui.label(RichText::new(format!("VRC+ Uploaded User Icons ({})", snap.user_icons.len())).strong().color(ACCENT_BLUE));
                            if ui.small_button("Load Icons").clicked() {
                                engine.refresh_user_icons();
                            }
                        });
                        for ic in snap.user_icons.iter().take(12) {
                            ui.horizontal(|ui| {
                                ui.label(RichText::new(&ic.name).size(11.0).color(TEXT_MAIN));
                                if !ic.url.is_empty() {
                                    if ui.small_button("Equip Icon").clicked() {
                                        engine.update_self_status(
                                            snap.auth.status_text.clone().unwrap_or_else(|| "active".to_string()),
                                            snap.auth.status_description.clone().unwrap_or_default(),
                                            None,
                                            Some(ic.url.clone()),
                                        );
                                    }
                                }
                            });
                        }
                    });
                }
            });
        }
        1 => {
            theme::card_frame().show(ui, |ui| {
                ui.label(RichText::new("Custom Avatar OSC Parameter Toggles (/avatar/parameters/...)").strong().color(ACCENT_CYAN));
                ui.horizontal_wrapped(|ui| {
                    ui.add(egui::TextEdit::singleline(&mut state.osc_toggle_label).desired_width(140.0).hint_text("Button label"));
                    ui.add(egui::TextEdit::singleline(&mut state.osc_toggle_param).desired_width(140.0).hint_text("Parameter name"));
                    for vt in ["bool", "int", "float"] {
                        if theme::pill_toggle_button(ui, vt, state.osc_toggle_type == vt, ACCENT_BLUE).clicked() {
                            state.osc_toggle_type = vt.to_string();
                        }
                    }
                    ui.add(egui::TextEdit::singleline(&mut state.osc_toggle_val).desired_width(70.0).hint_text("val"));
                    if ui.button("Add Toggle").clicked() && !state.osc_toggle_param.trim().is_empty() {
                        let mut s = snap.settings.clone();
                        let bval = state.osc_toggle_val.trim().eq_ignore_ascii_case("true")
                            || state.osc_toggle_val.trim() == "1";
                        let nval = state.osc_toggle_val.trim().parse::<f32>().unwrap_or(1.0);
                        s.custom_osc_toggles.push(CustomOscToggle {
                            id: Uuid::new_v4().to_string(),
                            label: if state.osc_toggle_label.trim().is_empty() {
                                state.osc_toggle_param.trim().to_string()
                            } else {
                                state.osc_toggle_label.trim().to_string()
                            },
                            parameter: state.osc_toggle_param.trim().to_string(),
                            value_type: state.osc_toggle_type.clone(),
                            value_bool: bval,
                            value_num: nval,
                        });
                        engine.update_settings(s);
                        state.osc_toggle_label.clear();
                        state.osc_toggle_param.clear();
                    }
                });
            });
            ui.add_space(6.0);
            let mut s = snap.settings.clone();
            let mut del_idx = None;
            let mut upd = false;
            for (i, t) in s.custom_osc_toggles.iter_mut().enumerate() {
                theme::card_frame().show(ui, |ui| {
                    ui.horizontal(|ui| {
                        ui.label(RichText::new(&t.label).strong().color(TEXT_MAIN));
                        theme::badge_pill(ui, &format!("/avatar/parameters/{}", t.parameter), ACCENT_CYAN);
                        theme::badge_pill(ui, &t.value_type, ACCENT_BLUE);
                        if t.value_type == "bool" {
                            if ui.button(if t.value_bool { "ON (Click Toggle)" } else { "OFF (Click Toggle)" }).clicked() {
                                t.value_bool = !t.value_bool;
                                engine.send_osc_param(&t.parameter, "bool", t.value_bool, 0.0);
                                upd = true;
                            }
                        } else if ui.button(format!("Send {}", t.value_num)).clicked() {
                            engine.send_osc_param(&t.parameter, &t.value_type, false, t.value_num);
                        }
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            if theme::danger_button(ui, "Del").clicked() {
                                del_idx = Some(i);
                            }
                        });
                    });
                });
                ui.add_space(2.0);
            }
            if let Some(i) = del_idx {
                s.custom_osc_toggles.remove(i);
                upd = true;
            }
            if upd {
                engine.update_settings(s);
            }
        }
        2 => {
            theme::card_frame().show(ui, |ui| {
                ui.label(RichText::new("Direct Instance URI Launcher").strong().color(ACCENT_CYAN));
                ui.horizontal(|ui| {
                    ui.add(egui::TextEdit::singleline(&mut state.manual_launch_world).desired_width(240.0).hint_text("wrld_..."));
                    ui.add(egui::TextEdit::singleline(&mut state.manual_launch_inst).desired_width(180.0).hint_text("Optional instance ID / tags"));
                    if ui.button("Launch VRChat").clicked() && state.manual_launch_world.trim().starts_with("wrld_") {
                        engine.launch_world_with_options(
                            state.manual_launch_world.trim(),
                            if state.manual_launch_inst.trim().is_empty() { None } else { Some(state.manual_launch_inst.trim()) },
                        );
                    }
                    if ui.button("Self-Invite").clicked() && state.manual_launch_world.trim().starts_with("wrld_") && !state.manual_launch_inst.trim().is_empty() {
                        engine.self_invite(state.manual_launch_world.trim().to_string(), state.manual_launch_inst.trim().to_string());
                    }
                });
            });
            ui.add_space(6.0);
            ui.columns(2, |cols| {
                {
                    let ui = &mut cols[0];
                    ui.horizontal(|ui| {
                        ui.add(egui::TextEdit::singleline(&mut state.world_search_q).desired_width(200.0).hint_text("Search VRChat Worlds..."));
                        if ui.button("Search Worlds").clicked() && !state.world_search_q.trim().is_empty() {
                            engine.search_worlds(state.world_search_q.trim().to_string());
                        }
                    });
                    egui::ScrollArea::vertical().id_salt("wsearch_scroll").show(ui, |ui| {
                        for w in &snap.world_search_results {
                            theme::card_frame().show(ui, |ui| {
                                ui.horizontal(|ui| {
                                    ui.label(RichText::new(&w.name).strong().color(TEXT_MAIN));
                                    if let Some(oc) = w.occupants {
                                        theme::badge_pill(ui, &format!("{} online", oc), ACCENT_CYAN);
                                    }
                                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                        if ui.small_button("Launch").clicked() {
                                            engine.launch_world_with_options(&w.id, None);
                                        }
                                        if ui.small_button("Inspect").clicked() {
                                            engine.inspect_world(&w.id);
                                        }
                                    });
                                });
                                if !w.author_name.is_empty() {
                                    ui.label(RichText::new(format!("by {}", w.author_name)).size(10.5).color(TEXT_MUTED));
                                }
                            });
                            ui.add_space(2.0);
                        }
                    });
                }
                {
                    let ui = &mut cols[1];
                    ui.horizontal(|ui| {
                        ui.add(egui::TextEdit::singleline(&mut state.user_search_q).desired_width(200.0).hint_text("Search VRChat Users..."));
                        if ui.button("Search Users").clicked() && !state.user_search_q.trim().is_empty() {
                            engine.search_users(state.user_search_q.trim().to_string());
                        }
                    });
                    egui::ScrollArea::vertical().id_salt("usearch_scroll").show(ui, |ui| {
                        for u in &snap.user_search_results {
                            theme::card_frame().show(ui, |ui| {
                                ui.horizontal(|ui| {
                                    if ui
                                        .add(
                                            egui::Button::new(
                                                RichText::new(mask_str(&u.display_name, sm))
                                                    .strong()
                                                    .color(TEXT_MAIN),
                                            )
                                            .frame(false),
                                        )
                                        .clicked()
                                    {
                                        *modal = Some(PlayerModalTarget::open_basic(
                                            u.id.to_ascii_lowercase(),
                                            Some(u.id.clone()),
                                            u.display_name.clone(),
                                        ));
                                    }
                                    theme::badge_pill(ui, &u.trust_rank, ACCENT_BLUE);
                                });
                            });
                            ui.add_space(2.0);
                        }
                    });
                }
            });
        }
        3 => render_vrc_config_cache_reg_tab(ui, state, snap, engine),
        _ => render_autostatus_and_exports_tab(ui, state, snap, engine),
    }
}

fn render_vrc_config_cache_reg_tab(
    ui: &mut Ui,
    state: &mut ToolsSettingsState,
    snap: &Snapshot,
    engine: &SentinelEngine,
) {
    if !state.vrc_cfg_loaded {
        state.vrc_cfg_draft = snap.vrc_config.clone();
        state.vrc_cfg_loaded = true;
    }
    ui.columns(2, |cols| {
        // Left: VRChat config.json Editor & Cache Sweeper
        theme::card_frame().show(&mut cols[0], |ui| {
            ui.horizontal(|ui| {
                ui.label(RichText::new("VRChat config.json & Cache Control").strong().color(ACCENT_CYAN));
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if ui.small_button("Reload").clicked() {
                        engine.refresh_vrc_config_now();
                        state.vrc_cfg_draft = snap.vrc_config.clone();
                    }
                    if ui.small_button("Open AppData").clicked() {
                        vrc_system::open_folder_in_explorer(&vrc_system::get_vrc_appdata_dir());
                    }
                    if ui.small_button("Open Photos").clicked() {
                        vrc_system::open_folder_in_explorer(&vrc_system::get_vrc_photos_dir());
                    }
                });
            });
            ui.label(
                RichText::new(format!(
                    "Current Cache Size: {:.2} GB (config.json {})",
                    snap.vrc_config.used_cache_bytes as f64 / (1024.0 * 1024.0 * 1024.0),
                    if snap.vrc_config.raw_exists { "found" } else { "not created yet" }
                ))
                .size(11.5)
                .color(SEV_TRUSTED),
            );
            ui.separator();

            let mut max_gb = state.vrc_cfg_draft.cache_size_gb.unwrap_or(20);
            let mut exp_days = state.vrc_cfg_draft.cache_expiry_delay_days.unwrap_or(30);
            ui.horizontal(|ui| {
                ui.label("Max Cache Size (GB):");
                if ui.add(egui::DragValue::new(&mut max_gb).range(5..=500)).changed() {
                    state.vrc_cfg_draft.cache_size_gb = Some(max_gb);
                }
                ui.label("Expiry Delay (days):");
                if ui.add(egui::DragValue::new(&mut exp_days).range(1..=365)).changed() {
                    state.vrc_cfg_draft.cache_expiry_delay_days = Some(exp_days);
                }
            });
            ui.horizontal(|ui| {
                ui.label("Cache Dir:");
                ui.text_edit_singleline(&mut state.vrc_cfg_draft.cache_directory);
            });
            ui.horizontal(|ui| {
                ui.label("Photo Output Dir:");
                ui.text_edit_singleline(&mut state.vrc_cfg_draft.picture_output_folder);
            });
            ui.checkbox(&mut state.vrc_cfg_draft.disable_rich_presence, "Disable Discord/Steam Rich Presence");
            ui.horizontal(|ui| {
                if ui.button("Save config.json").clicked() {
                    engine.save_vrc_config(state.vrc_cfg_draft.clone());
                }
            });
            ui.separator();
            ui.horizontal(|ui| {
                ui.label("Sweep cache older than (days):");
                ui.add(egui::DragValue::new(&mut state.sweep_days).range(1..=365));
                if theme::danger_button(ui, "Sweep Old Cache").clicked() {
                    engine.sweep_old_vrc_cache_now(state.sweep_days);
                }
            });
        });

        // Right: VRChat Registry Backup/Restore & Launch Options Builder
        theme::card_frame().show(&mut cols[1], |ui| {
            ui.label(RichText::new("VRChat Registry Backup & Launch Options").strong().color(SEV_HIGH));
            ui.label(
                RichText::new(
                    "Backs up/restores HKCU\\Software\\VRChat\\VRChat (graphics, mic, comfort & Unity PlayerPrefs).",
                )
                .size(11.0)
                .color(TEXT_MUTED),
            );
            ui.horizontal(|ui| {
                if ui.button("Export VRChat Registry (.reg)").clicked() {
                    if let Some(path) = rfd::FileDialog::new()
                        .set_file_name("vrchat-registry-backup.reg")
                        .add_filter("Registry File", &["reg"])
                        .save_file()
                    {
                        engine.backup_vrchat_registry_to(path);
                    }
                }
                if theme::danger_button(ui, "Restore .reg Backup").clicked() {
                    if let Some(path) = rfd::FileDialog::new()
                        .add_filter("Registry File", &["reg"])
                        .pick_file()
                    {
                        engine.restore_vrchat_registry_from(path);
                    }
                }
            });
            ui.separator();
            ui.label(RichText::new("Launch Options Builder (Used by Relaunch & Launcher)").strong().color(ACCENT_CYAN));
            let mut s = snap.settings.clone();
            let mut chg = false;
            chg |= ui.checkbox(&mut s.launch_sdk_debug_logs, "--enable-sdk-log-levels").changed();
            chg |= ui.checkbox(&mut s.launch_debug_gui, "--enable-debug-gui").changed();
            chg |= ui.checkbox(&mut s.launch_udon_debug, "--enable-udon-debug-logging").changed();
            ui.horizontal(|ui| {
                let mut use_fps = s.launch_fps.is_some();
                if ui.checkbox(&mut use_fps, "Override Desktop FPS Cap:").changed() {
                    s.launch_fps = if use_fps { Some(90) } else { None };
                    chg = true;
                }
                if let Some(mut fps) = s.launch_fps {
                    if ui.add(egui::DragValue::new(&mut fps).range(15..=240)).changed() {
                        s.launch_fps = Some(fps);
                        chg = true;
                    }
                }
            });
            ui.horizontal(|ui| {
                ui.label("Extra Flags:");
                if ui.add(egui::TextEdit::singleline(&mut s.launch_extra_args).desired_width(240.0).hint_text("--no-vr --midi=...")).changed() {
                    chg = true;
                }
            });
            ui.label(RichText::new(format!("Active args: {}", vrc_system::build_launch_args_preview(&s))).size(10.5).color(ACCENT_BLUE));
            if chg {
                engine.update_settings(s);
            }
        });
    });
}

fn render_autostatus_and_exports_tab(
    ui: &mut Ui,
    state: &mut ToolsSettingsState,
    snap: &Snapshot,
    engine: &SentinelEngine,
) {
    ui.columns(2, |cols| {
        // Left: VRCX Auto-Change Status Automation
        theme::card_frame().show(&mut cols[0], |ui| {
            ui.label(RichText::new("Auto-Change Status Automation").strong().color(ACCENT_PURPLE));
            ui.label(
                RichText::new("Automatically switches your VRChat status when alone or when no friends are in your instance.").size(11.0).color(TEXT_MUTED),
            );
            let mut s = snap.settings.clone();
            let mut chg = false;
            chg |= ui.checkbox(&mut s.auto_status.enabled, "Enable Auto-Change Status").changed();
            chg |= ui.checkbox(&mut s.auto_status.no_friends_mode, "Only treat lobby as 'empty' when 0 Friends are present").changed();
            ui.horizontal(|ui| {
                ui.label("Alone Status:");
                for st in ["join me", "active", "ask me", "busy"] {
                    if theme::pill_toggle_button(ui, st, s.auto_status.alone_status == st, SEV_TRUSTED).clicked() {
                        s.auto_status.alone_status = st.to_string();
                        chg = true;
                    }
                }
            });
            chg |= ui.add(egui::TextEdit::singleline(&mut s.auto_status.alone_description).desired_width(300.0).hint_text("Alone status message...")).changed();
            ui.horizontal(|ui| {
                ui.label("Normal Status:");
                for st in ["active", "join me", "ask me", "busy"] {
                    if theme::pill_toggle_button(ui, st, s.auto_status.normal_status == st, ACCENT_CYAN).clicked() {
                        s.auto_status.normal_status = st.to_string();
                        chg = true;
                    }
                }
            });
            chg |= ui.add(egui::TextEdit::singleline(&mut s.auto_status.normal_description).desired_width(300.0).hint_text("Normal status message...")).changed();
            if chg {
                engine.update_settings(s);
            }
        });

        // Right: VRCX CSV Exporters (Discord Names / Friends / Own Avatars / Notes)
        theme::card_frame().show(&mut cols[1], |ui| {
            ui.label(RichText::new("Structured CSV Exporters").strong().color(ACCENT_CYAN));
            ui.label(RichText::new("Exports verified local & API records to UTF-8 CSV files.").size(11.0).color(TEXT_MUTED));
            ui.add_space(6.0);
            if ui.button("Export Discord Handles Mentioned in Friend Bios (CSV)").clicked() {
                let csv = vrc_system::export_discord_names_csv(&snap.friends);
                if let Some(p) = rfd::FileDialog::new().set_file_name("discord-friends.csv").add_filter("CSV", &["csv"]).save_file() {
                    let _ = std::fs::write(&p, &csv);
                    state.status_feedback = Some(format!("Saved {}", p.display()));
                }
            }
            if ui.button(format!("Export Full Friends List CSV ({} friends)", snap.friends.len())).clicked() {
                let csv = vrc_system::export_friends_csv(&snap.friends);
                if let Some(p) = rfd::FileDialog::new().set_file_name("vrchat-friends.csv").add_filter("CSV", &["csv"]).save_file() {
                    let _ = std::fs::write(&p, &csv);
                    state.status_feedback = Some(format!("Saved {}", p.display()));
                }
            }
            if ui.button("Export Persistent Notes & Encounters CSV").clicked() {
                let notes = engine.list_notes("", None);
                let encs = engine.search_encounters("");
                let csv = vrc_system::export_notes_csv(&notes, &encs);
                if let Some(p) = rfd::FileDialog::new().set_file_name("sentinel-notes.csv").add_filter("CSV", &["csv"]).save_file() {
                    let _ = std::fs::write(&p, &csv);
                    state.status_feedback = Some(format!("Saved {}", p.display()));
                }
            }
            if ui.button(format!("Export My Avatars & AvtrDB CSV ({} own)", snap.own_avatars.len())).clicked() {
                let csv = vrc_system::export_own_avatars_csv(&snap.own_avatars, &snap.avtrdb_results);
                if let Some(p) = rfd::FileDialog::new().set_file_name("vrchat-avatars.csv").add_filter("CSV", &["csv"]).save_file() {
                    let _ = std::fs::write(&p, &csv);
                    state.status_feedback = Some(format!("Saved {}", p.display()));
                }
            }
        });
    });
}

pub fn render_settings_view(
    ui: &mut Ui,
    state: &mut ToolsSettingsState,
    snap: &Snapshot,
    engine: &SentinelEngine,
) {
    let mut s = snap.settings.clone();
    let mut changed = false;

    egui::ScrollArea::vertical()
        .id_salt("settings_main_scroll")
        .auto_shrink([false, false])
        .show(ui, |ui| {
            ui.set_max_width(ui.available_width());
            if let Some(fb) = &state.status_feedback {
                ui.label(RichText::new(fb).color(ACCENT_CYAN));
            }

            // VRChat Account Protection & API Rate-Limiter Card
            theme::highlighted_card_frame(
                if s.api_offline_mode { SEV_WARNING } else { SEV_TRUSTED },
                BG_CARD,
            )
            .show(ui, |ui| {
                ui.set_max_width(ui.available_width());
                theme::split_header_row(
                    ui,
                    |ui| {
                        ui.label(
                            RichText::new("VRChat Account Safety & API Rate-Limiter")
                                .size(12.5)
                                .strong()
                                .color(if s.api_offline_mode { SEV_WARNING } else { SEV_TRUSTED }),
                        );
                    },
                    |ui| {
                        theme::badge_pill(
                            ui,
                            &format!("API Usage: {}/{} req/min", snap.api_req_per_min, snap.api_max_req_per_min),
                            if snap.api_cooldown_secs > 0 { SEV_CRITICAL } else { ACCENT_CYAN },
                        );
                    },
                );
                changed |= ui
                    .checkbox(
                        &mut s.api_offline_mode,
                        "Local-Log-Only Mode — completely pause ALL VRChat API & WebSocket traffic (zero requests to your account)",
                    )
                    .changed();
                ui.horizontal_wrapped(|ui| {
                    ui.label("Min gap between VRChat API calls:");
                    let mut gap = s.api_rate_limit_ms as i32;
                    if ui
                        .add(egui::Slider::new(&mut gap, 100..=3000).suffix("ms"))
                        .changed()
                    {
                        s.api_rate_limit_ms = gap as u64;
                        changed = true;
                    }
                    ui.label("Max req/min:");
                    let mut rpm = s.api_max_req_per_min as i32;
                    if ui.add(egui::Slider::new(&mut rpm, 10..=600)).changed() {
                        s.api_max_req_per_min = rpm as u32;
                        changed = true;
                    }
                });
                ui.label(
                    RichText::new("Celeste-speed continuous token bucket (10 req/s, 20 burst) + 5-worker Stage-1 lobby join lookups (cached groups, deferred mutuals).")
                        .size(10.0)
                        .color(TEXT_DIM),
                );
                changed |= ui
                    .checkbox(
                        &mut s.auto_scan_instance_intel,
                        "Auto-scan all lobby players via VRChat API (recommended; respects 429 cooldowns)",
                    )
                    .changed();
                changed |= ui
                    .checkbox(
                        &mut s.online_poll_enabled,
                        "Background poll non-friend Watchlist online status (OFF by default — Pipeline already tracks friends)",
                    )
                    .changed();
                changed |= ui
                    .checkbox(&mut s.vrcx_social_enabled, "Gentle 5-minute Social sync (2 lightweight calls)")
                    .changed();
            });

            ui.add_space(6.0);
            // Voicemod / Soundboard Simulated Hotkey Trigger (On Rule Break or Manual Trigger)
            theme::highlighted_card_frame(
                if s.rule_hotkey_sfx_enabled { ACCENT_PURPLE } else { crate::theme::BORDER_SUBTLE },
                BG_CARD_ALT,
            )
            .show(ui, |ui| {
                ui.horizontal_wrapped(|ui| {
                    ui.label(
                        RichText::new("Voicemod / In-Game Soundboard Hotkey Trigger (Manual or On Rule Break)")
                            .strong()
                            .color(ACCENT_PURPLE),
                    );
                    theme::badge_pill(
                        ui,
                        if s.rule_hotkey_sfx_enabled { "AUTO ON RULE BREAK: ON" } else { "AUTO ON RULE BREAK: OFF" },
                        if s.rule_hotkey_sfx_enabled { SEV_TRUSTED } else { TEXT_DIM },
                    );
                });
                changed |= ui
                    .checkbox(
                        &mut s.rule_hotkey_sfx_enabled,
                        "Simulate keyboard button / hotkey press to play Voicemod SFX automatically when a rule is broken",
                    )
                    .changed();

                if state.capturing_sfx_hotkey {
                    if let Some(captured) = capture_egui_hotkey(ui.ctx()) {
                        s.rule_hotkey_sfx_combo = captured;
                        state.capturing_sfx_hotkey = false;
                        changed = true;
                    }
                }

                ui.horizontal_wrapped(|ui| {
                    ui.label("Hotkey:");
                    if ui
                        .add(
                            egui::TextEdit::singleline(&mut s.rule_hotkey_sfx_combo)
                                .desired_width(135.0)
                                .hint_text("e.g. Ctrl+Alt+F9"),
                        )
                        .changed()
                    {
                        changed = true;
                    }
                    match crate::win32::parse_hotkey_combo(&s.rule_hotkey_sfx_combo) {
                        Ok(p) => theme::badge_pill(ui, &format!("Valid: {}", p.canonical), SEV_TRUSTED),
                        Err(e) => theme::badge_pill(ui, &e, SEV_CRITICAL),
                    }
                    if theme::pill_toggle_button(
                        ui,
                        if state.capturing_sfx_hotkey {
                            "Press Any Key Now..."
                        } else {
                            "Capture Key"
                        },
                        state.capturing_sfx_hotkey,
                        ACCENT_CYAN,
                    )
                    .clicked()
                    {
                        state.capturing_sfx_hotkey = !state.capturing_sfx_hotkey;
                    }
                    if ui
                        .small_button("🔊 Play Voicemod SFX Now")
                        .on_hover_text("Simulates pressing this hotkey right now so Voicemod plays your soundboard SFX")
                        .clicked()
                    {
                        engine.test_voicemod_hotkey_now(Some(&s.rule_hotkey_sfx_combo));
                    }
                });

                ui.horizontal_wrapped(|ui| {
                    ui.label(RichText::new("Quick Keys:").size(10.0).color(TEXT_DIM));
                    for preset in ["F8", "F9", "F10", "F11", "Ctrl+Alt+F9", "Numpad1", "Numpad2", "Pause"] {
                        if ui.small_button(preset).clicked() {
                            s.rule_hotkey_sfx_combo = preset.to_string();
                            changed = true;
                        }
                    }
                    ui.label(RichText::new("(F12 reserved for Radial Report Menu)").size(9.5).color(TEXT_DIM));
                });

                ui.horizontal_wrapped(|ui| {
                    changed |= ui
                        .checkbox(&mut s.rule_hotkey_sfx_on_chat_rules, "Trigger on Chat / OCR / Voice Rules")
                        .changed();
                    changed |= ui
                        .checkbox(&mut s.rule_hotkey_sfx_on_join_rules, "Trigger on Join / Account AutoMod Rules")
                        .changed();
                    changed |= ui
                        .checkbox(
                            &mut s.voice_break_ai_screenshot_enabled,
                            "Auto-Screenshot VRChat & AI Identify Nearby Nametags on Voice Alarm",
                        )
                        .changed();
                    ui.label("Cooldown:");
                    let mut cd = s.rule_hotkey_sfx_cooldown_secs.clamp(2, 120) as i32;
                    if ui.add(egui::Slider::new(&mut cd, 2..=120).suffix("s")).changed() {
                        s.rule_hotkey_sfx_cooldown_secs = cd as u64;
                        changed = true;
                    }
                });
                if let Some((ts, key_str, reason)) = &snap.last_sfx_hotkey_event {
                    ui.label(
                        RichText::new(format!(
                            "Last SFX Key Fired ({}): {} — {}",
                            fmt_rel_ago(*ts),
                            key_str,
                            reason
                        ))
                        .size(10.5)
                        .color(ACCENT_CYAN),
                    );
                }
            });

            ui.add_space(6.0);
            // General, Display & UI Scale
            theme::card_frame().show(ui, |ui| {
                ui.set_max_width(ui.available_width());
                ui.label(RichText::new("General, Performance & Display Scaling").strong().color(ACCENT_CYAN));
                ui.horizontal_wrapped(|ui| {
                    ui.label("UI Zoom Scale:");
                    changed |= ui
                        .add(
                            egui::Slider::new(&mut s.ui_scale, 0.75..=1.15)
                                .step_by(0.05)
                                .custom_formatter(|v, _| format!("{:.0}%", v * 100.0)),
                        )
                        .changed();
                    if ui.small_button("Reset 90%").clicked() {
                        s.ui_scale = 0.90;
                        changed = true;
                    }
                });
                ui.horizontal_wrapped(|ui| {
                    ui.label("VRChat Log Directory:");
                    let w = (ui.available_width() - 160.0).clamp(180.0, 380.0);
                    changed |= ui
                        .add(egui::TextEdit::singleline(&mut s.vrc_log_dir).desired_width(w))
                        .changed();
                });
                changed |= ui
                    .checkbox(&mut s.low_impact_priority, "Run Sentinel at BELOW_NORMAL CPU priority while VRChat.exe is active")
                    .changed();
                changed |= ui.checkbox(&mut s.ui_compact_cards, "Compact Lobby Cards (Dense high-speed layout)").changed();
                changed |= ui.checkbox(&mut s.show_friends_sidebar, "Show Right-Side Friends Panel").changed();
                changed |= ui
                    .checkbox(
                        &mut s.chatbox.allow_mic_capture,
                        "Unlock Optional Microphone Dictation -> Chatbox (Off by Default; keep unchecked to hear game audio only)",
                    )
                    .changed();
                changed |= ui
                    .checkbox(&mut s.streamer_mode_enabled, "Streamer Privacy Mode (Masks usernames, IDs, and world names as xx***)").changed();
                changed |= ui
                    .checkbox(
                        &mut s.global_hotkeys_enabled,
                        "Global Hotkeys: Ctrl+Alt+H (HUDs), Ctrl+Alt+L (Lock Click-Through), Ctrl+Alt+O (OCR Scan), Ctrl+Alt+P (Streamer Panic)",
                    )
                    .changed();
                ui.horizontal_wrapped(|ui| {
                    ui.label("UI Sidebar Contrast Dim %:");
                    changed |= ui.add(egui::Slider::new(&mut s.ui_left_dim_percent, 0..=80)).changed();
                });
            });

        ui.add_space(6.0);
        // New Account Flagging & Gemini Free API / Custom AI Research Configuration
        theme::highlighted_card_frame(ACCENT_PURPLE, BG_CARD).show(ui, |ui| {
            ui.horizontal_wrapped(|ui| {
                ui.label(
                    RichText::new("AI Research (Gemini Free API / Custom Endpoint) & New Account Flagging")
                        .strong()
                        .color(ACCENT_PURPLE),
                );
                theme::badge_pill(
                    ui,
                    if snap.ai_api_key_configured {
                        "API Ready (DPAPI Encrypted)"
                    } else {
                        "API Key Not Set"
                    },
                    if snap.ai_api_key_configured { SEV_TRUSTED } else { SEV_WARNING },
                );
            });
            ui.add_space(3.0);
            ui.horizontal_wrapped(|ui| {
                ui.label("Flag Accounts Younger Than:");
                changed |= ui
                    .add(egui::Slider::new(&mut s.new_account_flag_days, 1..=120).suffix(" days"))
                    .changed();
                changed |= ui
                    .checkbox(&mut s.alert_on_new_account_join, "Alert when new account joins")
                    .changed();
            });
            ui.add_space(3.0);
            changed |= ui
                .checkbox(
                    &mut s.scan_pronouns_and_status,
                    "Scan VRChat Pronouns & Status Descriptions for concerning content (self-harm, slurs, crasher/client links, NSFW)",
                )
                .changed();
            if s.scan_pronouns_and_status {
                ui.horizontal(|ui| {
                    ui.label("Flagged Pronoun Keywords:");
                    let mut p_csv = s.flagged_pronoun_keywords.join(", ");
                    if ui
                        .add(
                            egui::TextEdit::singleline(&mut p_csv)
                                .desired_width(360.0)
                                .hint_text("nick/her, call/me/daddy, crasher, ..."),
                        )
                        .changed()
                    {
                        s.flagged_pronoun_keywords = p_csv
                            .split(',')
                            .map(|x| x.trim().to_string())
                            .filter(|x| !x.is_empty())
                            .collect();
                        changed = true;
                    }
                });
                ui.horizontal(|ui| {
                    ui.label("Flagged Status / Bio Keywords:");
                    let mut st_csv = s.flagged_status_keywords.join(", ");
                    if ui
                        .add(
                            egui::TextEdit::singleline(&mut st_csv)
                                .desired_width(360.0)
                                .hint_text("hexed.cc, crasher, ripper, nuker, ..."),
                        )
                        .changed()
                    {
                        s.flagged_status_keywords = st_csv
                            .split(',')
                            .map(|x| x.trim().to_string())
                            .filter(|x| !x.is_empty())
                            .collect();
                        changed = true;
                    }
                });
            }
            ui.separator();
            ui.horizontal_wrapped(|ui| {
                ui.label("AI Provider:");
                if theme::pill_toggle_button(
                    ui,
                    "Google Gemini (Free API Default)",
                    s.ai_provider != "custom_openai",
                    ACCENT_CYAN,
                )
                .clicked()
                {
                    s.ai_provider = "gemini".to_string();
                    changed = true;
                }
                if theme::pill_toggle_button(
                    ui,
                    "Custom OpenAI-Compatible Endpoint",
                    s.ai_provider == "custom_openai",
                    ACCENT_PURPLE,
                )
                .clicked()
                {
                    s.ai_provider = "custom_openai".to_string();
                    changed = true;
                }
            });

            if s.ai_provider != "custom_openai" {
                ui.horizontal_wrapped(|ui| {
                    ui.label("Gemini Model:");
                    for m in ["gemini-2.5-flash", "gemini-2.5-flash-lite", "gemini-2.0-flash"] {
                        if theme::pill_toggle_button(ui, m, s.ai_gemini_model == m, ACCENT_BLUE).clicked() {
                            s.ai_gemini_model = m.to_string();
                            changed = true;
                        }
                    }
                    changed |= ui
                        .checkbox(&mut s.ai_google_search_grounding, "Enable Live Google Search Grounding")
                        .changed();
                    if ui.small_button("Get Free Gemini Key").clicked() {
                        crate::win32::open_external_url("https://aistudio.google.com/apikey");
                    }
                });
            } else {
                ui.horizontal_wrapped(|ui| {
                    ui.label("Endpoint URL:");
                    changed |= ui
                        .add(
                            egui::TextEdit::singleline(&mut s.ai_custom_endpoint)
                                .desired_width(300.0)
                                .hint_text("https://openrouter.ai/api/v1/chat/completions or http://127.0.0.1:11434/v1/chat/completions"),
                        )
                        .changed();
                    ui.label("Model:");
                    changed |= ui
                        .add(
                            egui::TextEdit::singleline(&mut s.ai_custom_model)
                                .desired_width(140.0)
                                .hint_text("llama3.1 / gpt-4o-mini"),
                        )
                        .changed();
                });
            }

            ui.horizontal_wrapped(|ui| {
                ui.label("API Key (DPAPI Encrypted):");
                ui.add(
                    egui::TextEdit::singleline(&mut state.ai_api_key_draft)
                        .password(true)
                        .desired_width(260.0)
                        .hint_text("Paste Gemini or custom endpoint API key..."),
                );
                if ui.button("Save Key").clicked() && !state.ai_api_key_draft.trim().is_empty() {
                    engine.set_ai_api_key(state.ai_api_key_draft.trim());
                    state.ai_api_key_draft.clear();
                }
                if snap.ai_api_key_configured && theme::danger_button(ui, "Clear Key").clicked() {
                    engine.set_ai_api_key("");
                }
            });

            // Bot & Raid Detection Tuning + Presets + False-Positive Prevention
            ui.add_space(4.0);
            ui.horizontal_wrapped(|ui| {
                ui.label(RichText::new("Bot Detection Sensitivity Preset:").size(11.0).strong().color(ACCENT_CYAN));
                for (id, lbl, inv, act, hex_w, ig_pub, grace, corrob, burst) in [
                    ("low_noise", "Low Noise", 55u8, 85u8, 4u8, true, 55u32, true, 7u32),
                    ("balanced", "Balanced (Recommended)", 45u8, 75u8, 8u8, true, 40u32, true, 5u32),
                    ("strict", "Strict", 38u8, 65u8, 12u8, true, 25u32, true, 4u32),
                    ("paranoid", "Raid Emergency", 30u8, 55u8, 15u8, false, 15u32, false, 3u32),
                ] {
                    if theme::pill_toggle_button(ui, lbl, s.bot_sensitivity_mode == id, ACCENT_CYAN).clicked() {
                        s.bot_sensitivity_mode = id.to_string();
                        s.bot_investigate_threshold = inv;
                        s.bot_raid_action_threshold = act;
                        s.bot_4hex_weight = hex_w;
                        s.bot_ignore_public_avatars = ig_pub;
                        s.bot_suppress_entry_burst_secs = grace;
                        s.bot_require_corroboration = corrob;
                        s.bot_raid_burst_threshold = burst;
                        changed = true;
                    }
                }
            });

            ui.horizontal_wrapped(|ui| {
                changed |= ui
                    .checkbox(
                        &mut s.auto_bot_raid_detection,
                        "Enable Bot / Raid & Investigate Scoring",
                    )
                    .changed();
                changed |= ui
                    .checkbox(
                        &mut s.bot_ignore_public_avatars,
                        "Ignore Common Public/Starter Avatars (e.g. Frog, Banana) from Clone Cohorts",
                    )
                    .changed();
                changed |= ui
                    .checkbox(
                        &mut s.bot_require_corroboration,
                        "Require Hard Bot Corroboration Before Confirmed Bot / Kick Rec (Reduces False Positives)",
                    )
                    .changed();
                changed |= ui
                    .checkbox(
                        &mut s.auto_probe_suspect_new_accounts,
                        "Auto-Check Suspect / New Accounts on VRChat API (groups + creation date, rate-safe)",
                    )
                    .changed();
                changed |= ui
                    .checkbox(
                        &mut s.auto_watchlist_confirmed_bots,
                        "Auto-Add Confirmed Raid Bots (>= Confirmed Threshold) to Watchlist with [BotRaid] tag",
                    )
                    .changed();
                changed |= ui
                    .checkbox(
                        &mut s.telemetry_etw_enabled,
                        "Enable Windows ETW Telemetry (DXGI FPS & Instance UDP Peer Ping)",
                    )
                    .changed();
            });
            ui.horizontal_wrapped(|ui| {
                ui.label(RichText::new("Investigate Cue:").size(11.0).color(SEV_WARNING));
                let mut inv_t = s.bot_investigate_threshold as i32;
                if ui.add(egui::Slider::new(&mut inv_t, 25..=75).suffix(" pts")).changed() {
                    s.bot_investigate_threshold = inv_t as u8;
                    s.bot_sensitivity_mode = "custom".to_string();
                    changed = true;
                }
                ui.label(RichText::new("Confirmed Bot / Kick Rec:").size(11.0).color(SEV_CRITICAL));
                let mut act_t = s.bot_raid_action_threshold as i32;
                if ui.add(egui::Slider::new(&mut act_t, 55..=98).suffix(" pts")).changed() {
                    s.bot_raid_action_threshold = act_t as u8;
                    s.bot_sensitivity_mode = "custom".to_string();
                    changed = true;
                }
                ui.label(RichText::new("<4-hex> Suffix Weight:").size(11.0).color(TEXT_MUTED));
                let mut hw = s.bot_4hex_weight as i32;
                if ui.add(egui::Slider::new(&mut hw, 0..=20).suffix(" pts")).changed() {
                    s.bot_4hex_weight = hw as u8;
                    s.bot_sensitivity_mode = "custom".to_string();
                    changed = true;
                }
            });
            ui.horizontal_wrapped(|ui| {
                ui.label(RichText::new("Raid Burst Threshold (in 25s):").size(11.0).color(TEXT_MUTED));
                if ui
                    .add(egui::Slider::new(&mut s.bot_raid_burst_threshold, 3..=15).suffix(" users"))
                    .changed()
                {
                    s.bot_sensitivity_mode = "custom".to_string();
                    changed = true;
                }
                ui.label(RichText::new("Entry Crowd Grace Window:").size(11.0).color(TEXT_MUTED));
                if ui
                    .add(egui::Slider::new(&mut s.bot_suppress_entry_burst_secs, 0..=90).suffix("s"))
                    .changed()
                {
                    s.bot_sensitivity_mode = "custom".to_string();
                    changed = true;
                }
                if theme::danger_button(ui, "Purge Auto-Flagged [BotRaid] Watchlist Entries")
                    .on_hover_text("Removes previously auto-detected [BotRaid] false positives while keeping all manual flags and notes intact")
                    .clicked()
                {
                    let _ = engine.clear_auto_botraid_watchlist();
                }
            });
            ui.horizontal_wrapped(|ui| {
                ui.separator();
                ui.label(RichText::new("Automated Raid Prevention (Rate-Safe, Exempts Friends/Staff/Trusted):").size(11.0).strong().color(SEV_HIGH));
                changed |= ui
                    .checkbox(
                        &mut s.bot_raid_auto_shield,
                        "Auto-Shield Confirmed Bots (Hide Avatar + Mute via official PlayerModeration API — works in all instances)",
                    )
                    .changed();
                changed |= ui
                    .checkbox(
                        &mut s.bot_raid_auto_block,
                        "Auto-Block Confirmed Bots (PlayerModeration block)",
                    )
                    .changed();
                changed |= ui
                    .checkbox(
                        &mut s.bot_raid_auto_group_ban,
                        "Auto-Group-Ban Confirmed Bots (active group instances where your account has group-bans-manage)",
                    )
                    .changed();
                changed |= ui
                    .checkbox(
                        &mut s.bot_raid_auto_warn_osc,
                        "Auto-Post 1 Warning to VRChat OSC Chatbox when a Raid Wave triggers",
                    )
                    .changed();
                changed |= ui
                    .checkbox(
                        &mut s.ai_auto_check_new_accounts,
                        "Auto-run AI Background Check when a New Account joins",
                    )
                    .changed();
                changed |= ui
                    .checkbox(
                        &mut s.ai_auto_check_avatars,
                        "Auto-run AI Avatar Check on uncached lobby avatars",
                    )
                    .changed();
            });
            ui.label(
                RichText::new(
                    "Tip: Even with auto-checks OFF, you can click 'AI Check Avi' or 'BG Check' on any player card at any time (results are cached in SQLite so each avatar/user is only checked once).",
                )
                .size(10.5)
                .color(TEXT_DIM),
            );
        });

        ui.add_space(6.0);
        // Alert Categories & Notifications
        theme::card_frame().show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.label(RichText::new("Alert Routing & Category Switches").strong().color(SEV_WARNING));
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if ui.small_button("Watchlist + Notes Only").clicked() {
                        s.alert_categories.set_watchlist_only();
                        changed = true;
                    }
                    if ui.small_button("Enable All Categories").clicked() {
                        s.alert_categories.set_all(true);
                        changed = true;
                    }
                });
            });
            changed |= ui.checkbox(&mut s.alerts_master_enabled, "MASTER ALERTS ENABLED").changed();
            ui.horizontal_wrapped(|ui| {
                changed |= ui.checkbox(&mut s.alert_categories.watchlist, "Watchlist Join").changed();
                changed |= ui.checkbox(&mut s.alert_categories.watchlist_online, "Watchlist Online").changed();
                changed |= ui.checkbox(&mut s.alert_categories.concerning_profile, "Concerning Pronouns & Status").changed();
                changed |= ui.checkbox(&mut s.alert_categories.tag_join, "Tagged Category Join").changed();
                changed |= ui.checkbox(&mut s.alert_categories.keyword_alert, "Keyword Filter (OCR & Audio)").changed();
                changed |= ui.checkbox(&mut s.alert_categories.bot_raid, "Bot / Raid Wave Detection").changed();
                changed |= ui.checkbox(&mut s.alert_categories.new_account, "New Accounts").changed();
                changed |= ui.checkbox(&mut s.alert_categories.multi_account, "Multi-Account / Alt Patterns").changed();
                changed |= ui.checkbox(&mut s.alert_categories.ai_avatar_risk, "AI Avatar Heavy FX / Risk").changed();
                changed |= ui.checkbox(&mut s.alert_categories.notes_join, "Persistent Notes Join").changed();
                changed |= ui.checkbox(&mut s.alert_categories.flagged_group, "Flagged Group").changed();
                changed |= ui.checkbox(&mut s.alert_categories.associate_link, "Associate Links").changed();
                changed |= ui.checkbox(&mut s.alert_categories.stalker, "Cross-World Stalker").changed();
                changed |= ui.checkbox(&mut s.alert_categories.profile_change, "Profile Changes").changed();
                changed |= ui.checkbox(&mut s.alert_categories.moderation, "Mod Kicks/Bans").changed();
                changed |= ui.checkbox(&mut s.alert_categories.automod, "AutoMod").changed();
                changed |= ui.checkbox(&mut s.alert_categories.vtk, "Vote-Kicks").changed();
                changed |= ui.checkbox(&mut s.alert_categories.instance_guard, "18+/World Guards").changed();
                changed |= ui.checkbox(&mut s.alert_categories.crash_forensic, "Crash Forensic").changed();
            });

            ui.separator();
            ui.label(RichText::new("Floating HUD Popup, Sound, SAPI TTS, XSOverlay & Discord").strong().color(ACCENT_BLUE));
            ui.horizontal_wrapped(|ui| {
                changed |= ui.checkbox(&mut s.popup_enabled, "Floating HUD Popup").changed();
                for pos in ["top-right", "top-left", "bottom-right", "bottom-left"] {
                    if theme::pill_toggle_button(ui, pos, s.popup_position == pos, ACCENT_BLUE).clicked() {
                        s.popup_position = pos.to_string();
                        changed = true;
                    }
                }
            });
            ui.horizontal_wrapped(|ui| {
                changed |= ui.checkbox(&mut s.sound_enabled, "Windows Sound Beep").changed();
                changed |= ui.checkbox(&mut s.tts_enabled, "Windows SAPI Voice TTS").changed();
                ui.label("TTS Vol:");
                changed |= ui.add(egui::Slider::new(&mut s.tts_volume_percent, 10..=100)).changed();
                if ui.small_button("Test Popup / Beep / TTS").clicked() {
                    engine.test_alert_popup();
                }
            });
            if !snap.tts_voices.is_empty() {
                ui.horizontal_wrapped(|ui| {
                    ui.label("Voice:");
                    for v in snap.tts_voices.iter().take(4) {
                        if theme::pill_toggle_button(ui, v, s.tts_voice_name == *v, ACCENT_CYAN).clicked() {
                            s.tts_voice_name = v.clone();
                            changed = true;
                        }
                    }
                });
            }
            ui.horizontal(|ui| {
                changed |= ui.checkbox(&mut s.xsoverlay_enabled, "XSOverlay VR Notification (UDP)").changed();
                ui.add(egui::DragValue::new(&mut s.xsoverlay_port).speed(1.0));
            });
            ui.horizontal(|ui| {
                changed |= ui.checkbox(&mut s.discord_webhook_enabled, "Discord Webhook").changed();
                changed |= ui.checkbox(&mut s.discord_forward_audit_logs, "Forward Group Audits").changed();
            });
            changed |= ui
                .add(
                    egui::TextEdit::singleline(&mut s.discord_webhook_url)
                        .desired_width(f32::INFINITY)
                        .hint_text("https://discord.com/api/webhooks/..."),
                )
                .changed();
        });

        ui.add_space(6.0);
        // Crash Recovery & Trusted Users
        theme::card_frame().show(ui, |ui| {
            ui.label(RichText::new("Crash Recovery / Auto-Reconnect & Trusted Mute Exemptions").strong().color(SEV_TRUSTED));
            ui.horizontal_wrapped(|ui| {
                changed |= ui.checkbox(&mut s.auto_reconnect_enabled, "Auto-Reconnect on crash/hang").changed();
                changed |= ui.checkbox(&mut s.auto_reconnect_on_hang, "Detect Not Responding freeze").changed();
                changed |= ui.checkbox(&mut s.auto_reconnect_kill_hung, "Terminate frozen VRChat.exe").changed();
                changed |= ui.checkbox(&mut s.launch_sdk_debug_logs, "--enable-sdk-log-levels").changed();
            });
            ui.label(RichText::new(format!("Trusted Users (Muted from Alerts): {}", s.trusted_display_names.len())).color(TEXT_MUTED));
            ui.horizontal_wrapped(|ui| {
                let mut rem_name = None;
                for n in &s.trusted_display_names {
                    if theme::clickable_badge(ui, &format!("{} ×", n), SEV_TRUSTED, true).clicked() {
                        rem_name = Some(n.clone());
                    }
                }
                if let Some(n) = rem_name {
                    engine.untrust_user(None, &n);
                }
            });
        });

        ui.add_space(6.0);
        // Built-In Remote Monitoring & Alerts Web Server
        theme::highlighted_card_frame(ACCENT_CYAN, BG_CARD).show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.label(
                    RichText::new("Remote Monitoring & Alerts Web Server (Phone / LAN / Tunnel)")
                        .strong()
                        .color(ACCENT_CYAN),
                );
                let live_addr = engine.remote_web_listening_addr();
                if let Some(ref addr) = live_addr {
                    theme::badge_pill(ui, &format!("LIVE http://{}", addr), SEV_TRUSTED);
                } else {
                    theme::badge_pill(ui, "STOPPED", TEXT_DIM);
                }
            });
            ui.horizontal_wrapped(|ui| {
                changed |= ui.checkbox(&mut s.remote_web_enabled, "Enable Remote Web Dashboard").changed();
                ui.label("Port:");
                changed |= ui.add(egui::DragValue::new(&mut s.remote_web_port).range(1024..=65535)).changed();
                changed |= ui
                    .checkbox(&mut s.remote_web_bind_all, "Allow LAN Access (0.0.0.0)")
                    .on_hover_text("Off = 127.0.0.1 (local + Tailscale/Cloudflare tunnel). On = phone/tablet on same Wi-Fi.")
                    .changed();
                changed |= ui
                    .checkbox(&mut s.remote_web_allow_actions, "Allow Remote Actions")
                    .on_hover_text("Off = read-only monitor. On = authorized remote browser can ack alerts, ban waves, lock group, or close instances.")
                    .changed();
            });
            let port = s.remote_web_port.max(1024);
            let tok = s.remote_web_token.clone();
            let local_url = if tok.is_empty() {
                format!("http://127.0.0.1:{}/", port)
            } else {
                format!("http://127.0.0.1:{}/?token={}", port, tok)
            };
            ui.horizontal_wrapped(|ui| {
                if s.remote_web_enabled {
                    if ui.small_button("Open Dashboard in Browser").clicked() {
                        crate::win32::open_external_url(&local_url);
                    }
                    if ui.small_button("Copy Local URL + Token").clicked() {
                        ui.ctx().copy_text(local_url.clone());
                        state.status_feedback = Some("Copied authenticated dashboard URL to clipboard".to_string());
                    }
                }
                if ui.small_button("Regenerate Access Token").clicked() {
                    let nt = engine.regenerate_remote_web_token();
                    s.remote_web_token = nt;
                }
            });
            if !tok.is_empty() {
                let display_tok = if snap.settings.streamer_mode_enabled {
                    "**************** (hidden in Streamer Mode)".to_string()
                } else {
                    tok
                };
                ui.label(
                    RichText::new(format!("Bearer / Query Token: {}", display_tok))
                        .size(10.5)
                        .color(TEXT_MUTED),
                );
            }
        });

        ui.add_space(6.0);
        // Importers & Full Database Wipe
        theme::highlighted_card_frame(SEV_CRITICAL, BG_CARD).show(ui, |ui| {
            ui.label(RichText::new("Legacy Importers (Read-Only) & Database Management").strong().color(TEXT_MAIN));
            ui.horizontal_wrapped(|ui| {
                if ui.button("Import Legacy Electron DB (Read-Only)").clicked() {
                    match engine.import_electron_db_now() {
                        Ok(sum) => state.status_feedback = Some(format!("Imported {} notes, {} encounters, {} watchlists.", sum.notes_imported, sum.encounters_imported, sum.watchlist_imported)),
                        Err(e) => state.status_feedback = Some(format!("Legacy DB import: {}", e)),
                    }
                }
                if ui.button("Import VRCX SQLite (Read-Only)").clicked() {
                    match engine.import_vrcx_db_now() {
                        Ok(sum) => state.status_feedback = Some(format!("Imported {} encounters, {} notes/memos, {} favorites from VRCX.", sum.encounters_imported, sum.notes_imported, sum.favorites_imported)),
                        Err(e) => state.status_feedback = Some(format!("VRCX DB import: {}", e)),
                    }
                }
            });
            ui.separator();
            ui.horizontal_wrapped(|ui| {
                if !state.confirm_clear_db {
                    if theme::danger_button(ui, "Clear Entire Local Database...").clicked() {
                        state.confirm_clear_db = true;
                    }
                } else {
                    ui.checkbox(&mut state.clear_keep_settings, "Keep Settings");
                    ui.checkbox(&mut state.clear_keep_auth, "Keep API Login");
                    if theme::danger_button(ui, "CONFIRM WIPE ALL NOTES / WATCHLIST / HISTORY").clicked() {
                        engine.clear_database(state.clear_keep_auth, state.clear_keep_settings);
                        state.confirm_clear_db = false;
                    }
                    if ui.small_button("Cancel").clicked() {
                        state.confirm_clear_db = false;
                    }
                }
            });
        });
    });

    if changed {
        engine.update_settings(s);
    }
}

fn capture_egui_hotkey(ctx: &egui::Context) -> Option<String> {
    ctx.input(|i| {
        for ev in &i.events {
            if let egui::Event::Key {
                key,
                pressed: true,
                repeat: false,
                modifiers,
                ..
            } = ev
            {
                let key_name = match key {
                    egui::Key::F1 => Some("F1"),
                    egui::Key::F2 => Some("F2"),
                    egui::Key::F3 => Some("F3"),
                    egui::Key::F4 => Some("F4"),
                    egui::Key::F5 => Some("F5"),
                    egui::Key::F6 => Some("F6"),
                    egui::Key::F7 => Some("F7"),
                    egui::Key::F8 => Some("F8"),
                    egui::Key::F9 => Some("F9"),
                    egui::Key::F10 => Some("F10"),
                    egui::Key::F11 => Some("F11"),
                    egui::Key::F12 => Some("F12"),
                    egui::Key::Insert => Some("Insert"),
                    egui::Key::Delete => Some("Delete"),
                    egui::Key::Home => Some("Home"),
                    egui::Key::End => Some("End"),
                    egui::Key::PageUp => Some("PageUp"),
                    egui::Key::PageDown => Some("PageDown"),
                    egui::Key::Space => Some("Space"),
                    egui::Key::Tab => Some("Tab"),
                    egui::Key::Minus => Some("-"),
                    egui::Key::Equals => Some("="),
                    egui::Key::A => Some("A"),
                    egui::Key::B => Some("B"),
                    egui::Key::C => Some("C"),
                    egui::Key::D => Some("D"),
                    egui::Key::E => Some("E"),
                    egui::Key::F => Some("F"),
                    egui::Key::G => Some("G"),
                    egui::Key::H => Some("H"),
                    egui::Key::I => Some("I"),
                    egui::Key::J => Some("J"),
                    egui::Key::K => Some("K"),
                    egui::Key::L => Some("L"),
                    egui::Key::M => Some("M"),
                    egui::Key::N => Some("N"),
                    egui::Key::O => Some("O"),
                    egui::Key::P => Some("P"),
                    egui::Key::Q => Some("Q"),
                    egui::Key::R => Some("R"),
                    egui::Key::S => Some("S"),
                    egui::Key::T => Some("T"),
                    egui::Key::U => Some("U"),
                    egui::Key::V => Some("V"),
                    egui::Key::W => Some("W"),
                    egui::Key::X => Some("X"),
                    egui::Key::Y => Some("Y"),
                    egui::Key::Z => Some("Z"),
                    egui::Key::Num0 => Some("0"),
                    egui::Key::Num1 => Some("1"),
                    egui::Key::Num2 => Some("2"),
                    egui::Key::Num3 => Some("3"),
                    egui::Key::Num4 => Some("4"),
                    egui::Key::Num5 => Some("5"),
                    egui::Key::Num6 => Some("6"),
                    egui::Key::Num7 => Some("7"),
                    egui::Key::Num8 => Some("8"),
                    egui::Key::Num9 => Some("9"),
                    _ => None,
                };
                if let Some(kn) = key_name {
                    let mut parts = Vec::new();
                    if modifiers.ctrl || modifiers.command {
                        parts.push("Ctrl");
                    }
                    if modifiers.alt {
                        parts.push("Alt");
                    }
                    if modifiers.shift {
                        parts.push("Shift");
                    }
                    parts.push(kn);
                    return Some(parts.join("+"));
                }
            }
        }
        None
    })
}
