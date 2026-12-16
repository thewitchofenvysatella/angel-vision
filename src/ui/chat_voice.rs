use crate::engine::{SentinelEngine, Snapshot};
use crate::theme::{
    self, ACCENT_BLUE, ACCENT_CYAN, ACCENT_PURPLE, BG_CARD, BG_CARD_ALT, BG_INPUT, SEV_CRITICAL,
    SEV_HIGH, SEV_TRUSTED, SEV_WARNING, TEXT_DIM, TEXT_MAIN, TEXT_MUTED,
};
use crate::ui::helpers::fmt_ts_short;
use crate::ui::overlays::{self, OverlayState};
use eframe::egui::{self, Color32, RichText, Ui};

pub struct ChatVoiceViewState {
    pub subtab: u8, // 0=OCR & Audio Hearing, 1=Voice Models (Whisper), 2=Quick Chatpad (OSC)
    pub compose_text: String,
    pub transcript_filter: String,
    pub source_filter: String, // "all" | "ocr_bubble" | "ocr_short" | "ocr_long" | "speaker_audio" | "mic_voice" | "osc_chatbox_in" | "osc_chatbox_out"
    pub keyword_alert_input: String,
    pub blacklist_kw_input: String,
    pub blacklist_user_input: String,
    pub blacklist_uid_input: String,
}

impl Default for ChatVoiceViewState {
    fn default() -> Self {
        Self {
            subtab: 0,
            compose_text: String::new(),
            transcript_filter: String::new(),
            source_filter: "all".to_string(),
            keyword_alert_input: String::new(),
            blacklist_kw_input: String::new(),
            blacklist_user_input: String::new(),
            blacklist_uid_input: String::new(),
        }
    }
}

pub fn render(
    ui: &mut Ui,
    state: &mut ChatVoiceViewState,
    overlay_state: &mut OverlayState,
    snap: &Snapshot,
    engine: &SentinelEngine,
) {
    let installed_models = snap.whisper_models.iter().filter(|m| m.installed).count();
    let cur_subtab = state.subtab;
    let mut next_subtab: Option<u8> = None;
    let mut jump_to_models = false;
    theme::split_header_row(
        ui,
        |ui| {
            if theme::pill_toggle_button(ui, "OCR, Audio & Filters", cur_subtab == 0, ACCENT_CYAN).clicked() {
                next_subtab = Some(0);
            }
            let vm_lbl = if snap.whisper_download.active {
                format!("Voice Models ({:.0}%)", snap.whisper_download.percent)
            } else {
                format!("Voice Models ({})", installed_models)
            };
            if theme::pill_toggle_button(ui, &vm_lbl, cur_subtab == 1, ACCENT_BLUE).clicked() {
                next_subtab = Some(1);
            }
            if theme::pill_toggle_button(
                ui,
                &format!("Chatpad ({})", snap.settings.quick_presets.len()),
                cur_subtab == 2,
                ACCENT_PURPLE,
            )
            .clicked()
            {
                next_subtab = Some(2);
            }
        },
        |ui| {
            let eng_lbl = if snap.settings.chatbox.stt_engine == "whisper" {
                format!("Whisper: {}", snap.settings.chatbox.whisper_model_id)
            } else {
                "Windows Speech".to_string()
            };
            if theme::clickable_badge(
                ui,
                &eng_lbl,
                if snap.settings.chatbox.stt_engine == "whisper" && installed_models > 0 {
                    SEV_TRUSTED
                } else {
                    SEV_WARNING
                },
                false,
            )
            .on_hover_text("Click to download or switch Whisper voice recognition models")
            .clicked()
            {
                jump_to_models = true;
            }
            theme::badge_pill(
                ui,
                if snap.ocr_active { "OCR: ON" } else { "OCR: Off" },
                if snap.ocr_active { ACCENT_CYAN } else { TEXT_DIM },
            );
            theme::badge_pill(
                ui,
                if snap.speech_speaker_active { "Audio: ON" } else { "Audio: Off" },
                if snap.speech_speaker_active { ACCENT_PURPLE } else { TEXT_DIM },
            );
        },
    );
    if let Some(t) = next_subtab {
        state.subtab = t;
    } else if jump_to_models {
        state.subtab = 1;
    }

    ui.add_space(5.0);
    if state.subtab == 1 {
        render_whisper_models_tab(ui, snap, engine);
        return;
    }
    if state.subtab == 2 {
        overlays::render_chatpad_body(ui, overlay_state, snap, engine, false);
        return;
    }

    egui::ScrollArea::vertical()
        .id_salt("chat_voice_outer_scroll")
        .auto_shrink([false, false])
        .show(ui, |ui| {
            ui.set_max_width(ui.available_width());
    // TOP FULL-WIDTH CARD: Windows WinRT Chat OCR (VRCT Bubble Pickup + Short-Range + Long-Range Telephoto Scope)
    theme::glass_card_frame(if snap.ocr_active { ACCENT_CYAN } else { ACCENT_BLUE }).show(
        ui,
        |ui| {
            ui.set_max_width(ui.available_width());
            theme::split_header_row(
                ui,
                |ui| {
                    theme::status_dot(
                        ui,
                        if snap.ocr_active { ACCENT_CYAN } else { TEXT_DIM },
                        8.0,
                    );
                    ui.label(
                        RichText::new("VRChat Chatbox OCR (VRCT Bubbles, Short & Long Range)")
                            .size(12.5)
                            .strong()
                            .color(TEXT_MAIN),
                    );
                },
                |ui| {
                    let btn_txt = if snap.ocr_active { "Stop Chat OCR" } else { "Start Chat OCR" };
                    if theme::pill_toggle_button(ui, btn_txt, snap.ocr_active, ACCENT_CYAN).clicked()
                    {
                        engine.set_ocr_active(!snap.ocr_active);
                    }
                    if ui.small_button("Scan Once").clicked() {
                        engine.trigger_ocr_scan_now();
                    }
                },
            );

            ui.label(
                RichText::new(
                    "Native Windows WinRT OCR (BelowNormal CPU) with Privacy Guard (skips whenever another window covers VRChat) and 64-point luma frame-change skip. Captures dark VRCT text bubbles, nearby chatboxes, and distant telephoto horizon bubbles, then attributes them to players and checks Keyword Alert Filters.",
                )
                .size(10.5)
                .color(TEXT_MUTED),
            );
            ui.add_space(4.0);

            let mut s = snap.settings.clone();
            let mut changed = false;

            ui.horizontal_wrapped(|ui| {
                ui.label(RichText::new("OCR Mode:").size(11.5).strong().color(TEXT_MAIN));
                for (val, lbl) in [
                    ("vrct_bubble", "VRCT Text Bubble Pickup"),
                    ("short_range", "Short-Range (1x Viewport)"),
                    ("long_range", "Long-Range (1x + 2x + Telephoto Scope)"),
                ] {
                    if theme::pill_toggle_button(ui, lbl, s.chatbox.ocr_mode == val, ACCENT_CYAN)
                        .clicked()
                    {
                        s.chatbox.ocr_mode = val.to_string();
                        changed = true;
                    }
                }
                ui.separator();
                ui.label(RichText::new("Interval:").size(11.0).color(TEXT_MUTED));
                for (ms, lbl) in [(1500u64, "1.5s"), (2500, "2.5s"), (4000, "4s"), (6000, "6s")] {
                    if theme::pill_toggle_button(
                        ui,
                        lbl,
                        s.chatbox.ocr_interval_ms == ms,
                        ACCENT_BLUE,
                    )
                    .clicked()
                    {
                        s.chatbox.ocr_interval_ms = ms;
                        changed = true;
                    }
                }
            });

            if s.chatbox.ocr_mode == "long_range" {
                ui.add_space(3.0);
                ui.horizontal_wrapped(|ui| {
                    ui.label(RichText::new("Long-Range Scope Region:").size(11.0).color(ACCENT_CYAN));
                    for (val, lbl) in [
                        ("center", "Center"),
                        ("upper_horizon", "Upper Horizon"),
                        ("wide_horizon", "Wide Horizon"),
                        ("left_horizon", "Left"),
                        ("right_horizon", "Right"),
                    ] {
                        if theme::pill_toggle_button(
                            ui,
                            lbl,
                            s.chatbox.ocr_scope_region == val,
                            ACCENT_PURPLE,
                        )
                        .clicked()
                        {
                            s.chatbox.ocr_scope_region = val.to_string();
                            changed = true;
                        }
                    }
                    ui.label(RichText::new("Zoom:").size(11.0).color(TEXT_MUTED));
                    changed |= ui
                        .add(
                            egui::Slider::new(&mut s.chatbox.ocr_zoom_factor, 1.5..=4.5)
                                .suffix("x"),
                        )
                        .changed();
                });
            }

            if changed {
                engine.update_settings(s);
            }
        },
    );

    ui.add_space(6.0);

    // Side-by-side English Voice Recognition & Audio Hearing Engines
    ui.columns(2, |cols| {
        // Column 0: Lobby Speaker English Audio Hearing (WASAPI Loopback)
        theme::glass_card_frame(if snap.speech_speaker_active {
            ACCENT_PURPLE
        } else {
            ACCENT_BLUE
        })
        .show(&mut cols[0], |ui| {
            ui.horizontal(|ui| {
                theme::status_dot(
                    ui,
                    if snap.speech_speaker_active {
                        ACCENT_PURPLE
                    } else {
                        TEXT_DIM
                    },
                    9.0,
                );
                ui.label(
                    RichText::new("In-Game Audio Hearing (Other Players Only — WASAPI Loopback)")
                        .size(13.5)
                        .strong()
                        .color(TEXT_MAIN),
                );
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if (snap.speech_speaker_active || snap.speech_mic_active)
                        && theme::danger_button(ui, "Stop All Audio")
                            .on_hover_text("Immediately stop all audio capture workers (Playback & Mic)")
                            .clicked()
                    {
                        engine.stop_all_audio_capture();
                    }
                    let btn_txt = if snap.speech_speaker_active {
                        "Stop Listening"
                    } else {
                        "Start Listening"
                    };
                    if theme::pill_toggle_button(
                        ui,
                        btn_txt,
                        snap.speech_speaker_active,
                        ACCENT_PURPLE,
                    )
                    .clicked()
                    {
                        engine.set_speech_speaker_active(!snap.speech_speaker_active);
                    }
                });
            });
            ui.add_space(4.0);
            ui.horizontal(|ui| {
                ui.label(RichText::new("Audio VU:").size(11.0).color(TEXT_MUTED));
                theme::vu_meter_bar(
                    ui,
                    snap.speech_speaker_level,
                    snap.speech_speaker_active,
                    ACCENT_PURPLE,
                );
                ui.label(
                    RichText::new(format!("{}%", snap.speech_speaker_level))
                        .size(11.0)
                        .color(TEXT_DIM),
                );
            });
            if !snap.speech_speaker_hypothesis.is_empty() {
                ui.label(
                    RichText::new(format!("Hearing (en-US): {}", snap.speech_speaker_hypothesis))
                        .size(12.0)
                        .italics()
                        .color(ACCENT_PURPLE),
                );
            } else {
                ui.label(
                    RichText::new(if snap.speech_speaker_active {
                        "Listening ONLY to other people / game playback audio (never captures your mic or types to chat)..."
                    } else {
                        "Click Start Listening to transcribe people talking in VRChat & trigger Keyword Alerts (does NOT use your mic)."
                    })
                    .size(11.0)
                    .color(TEXT_DIM),
                );
            }

            let mut s = snap.settings.clone();
            let mut changed = false;
            ui.horizontal_wrapped(|ui| {
                changed |= ui
                    .checkbox(&mut s.chatbox.stt_moderation_scan, "Scan heard audio for AutoMod & Keywords")
                    .changed();
                ui.label(RichText::new("Model:").size(11.0).color(TEXT_MUTED));
                egui::ComboBox::from_id_salt("speech_locale_combo")
                    .selected_text(if s.chatbox.stt_locale.is_empty() {
                        "English (en-US)"
                    } else {
                        s.chatbox.stt_locale.as_str()
                    })
                    .show_ui(ui, |ui| {
                        for (val, lbl) in [
                            ("en-US", "English US (en-US)"),
                            ("en-GB", "English UK (en-GB)"),
                            ("", "System Default"),
                            ("ja-JP", "Japanese (ja-JP)"),
                            ("de-DE", "German (de-DE)"),
                            ("es-ES", "Spanish (es-ES)"),
                        ] {
                            if ui
                                .selectable_value(&mut s.chatbox.stt_locale, val.to_string(), lbl)
                                .changed()
                            {
                                changed = true;
                            }
                        }
                    });
            });
            if changed {
                engine.update_settings(s);
            }
        });

        // Column 1: Microphone Capture Lock Status (or Optional Dictation when unlocked in Settings)
        theme::glass_card_frame(if !snap.settings.chatbox.allow_mic_capture {
            ACCENT_BLUE
        } else if snap.speech_mic_active {
            SEV_TRUSTED
        } else {
            ACCENT_CYAN
        })
        .show(&mut cols[1], |ui| {
            if !snap.settings.chatbox.allow_mic_capture {
                ui.horizontal(|ui| {
                    theme::status_dot(ui, TEXT_DIM, 9.0);
                    ui.label(
                        RichText::new("Microphone Capture: LOCKED OFF (Game Audio Only)")
                            .size(13.5)
                            .strong()
                            .color(TEXT_MAIN),
                    );
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if theme::danger_button(ui, "Stop All Audio").clicked() {
                            engine.stop_all_audio_capture();
                        }
                    });
                });
                ui.add_space(4.0);
                let out_dev = snap
                    .audio_output_devices
                    .iter()
                    .find(|d| d.id == snap.settings.chatbox.stt_speaker_device_id)
                    .map(|d| d.name.as_str())
                    .unwrap_or("Windows Default Playback (WASAPI Loopback)");
                ui.label(
                    RichText::new(format!(
                        "Audio Source: {} — Angel Vision NEVER opens your microphone or types your speech into VRChat chat.",
                        out_dev
                    ))
                    .size(11.0)
                    .color(TEXT_MUTED),
                );
                ui.add_space(2.0);
                ui.label(
                    RichText::new(
                        "Note: If your own voice still appears in Audio Hearing, check that Voicemod 'Hear Myself' or Windows 'Listen to this device' / headset sidetone isn't playing your mic back into your headset earphones.",
                    )
                    .size(10.5)
                    .color(SEV_WARNING),
                );
                return;
            }
            ui.horizontal(|ui| {
                theme::status_dot(
                    ui,
                    if snap.speech_mic_active { SEV_TRUSTED } else { TEXT_DIM },
                    9.0,
                );
                ui.label(
                    RichText::new("Optional: My Mic Dictation -> Chatbox (Off by Default)")
                        .size(13.5)
                        .strong()
                        .color(TEXT_MAIN),
                );
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    let btn_txt = if snap.speech_mic_active { "Stop Mic" } else { "Start Mic" };
                    if theme::pill_toggle_button(ui, btn_txt, snap.speech_mic_active, SEV_TRUSTED)
                        .clicked()
                    {
                        engine.set_speech_mic_active(!snap.speech_mic_active);
                    }
                });
            });
            ui.add_space(4.0);
            ui.horizontal(|ui| {
                ui.label(RichText::new("Input VU:").size(11.0).color(TEXT_MUTED));
                theme::vu_meter_bar(ui, snap.speech_mic_level, snap.speech_mic_active, SEV_TRUSTED);
                ui.label(
                    RichText::new(format!("{}%", snap.speech_mic_level))
                        .size(11.0)
                        .color(TEXT_DIM),
                );
            });
            if !snap.speech_mic_hypothesis.is_empty() {
                ui.label(
                    RichText::new(format!("Dictating: {}", snap.speech_mic_hypothesis))
                        .size(12.0)
                        .italics()
                        .color(ACCENT_CYAN),
                );
            } else {
                ui.label(
                    RichText::new(if snap.speech_mic_active {
                        if snap.settings.chatbox.stt_auto_send_mic_osc {
                            "Mic active & sending to VRChat /chatbox/input..."
                        } else {
                            "Mic preview only (check 'Send my mic to VRChat Chatbox' below to type to chat)."
                        }
                    } else {
                        "Off by default — your microphone is NOT captured or sent to chat. Leave off if you only want to hear people in-game."
                    })
                    .size(11.0)
                    .color(TEXT_DIM),
                );
            }

            let mut s = snap.settings.clone();
            let mut changed = false;
            ui.horizontal_wrapped(|ui| {
                changed |= ui
                    .checkbox(&mut s.chatbox.stt_auto_send_mic_osc, "Send my mic to VRChat Chatbox")
                    .on_hover_text("Off by default. Check only if you want spoken microphone text typed into VRChat chatbox via OSC.")
                    .changed();
                changed |= ui
                    .checkbox(&mut s.chatbox.osc_chatbox_send_sfx, "Chat SFX")
                    .changed();
                changed |= ui
                    .checkbox(&mut s.chatbox.osc_chatbox_immediate, "Immediate")
                    .changed();
                ui.label(RichText::new("Prefix:").size(11.0).color(TEXT_MUTED));
                if ui
                    .add(
                        egui::TextEdit::singleline(&mut s.chatbox.stt_mic_prefix)
                            .desired_width(90.0)
                            .hint_text("[Voice]"),
                    )
                    .changed()
                {
                    changed = true;
                }
            });
            if changed {
                engine.update_settings(s);
            }
        });
    });

    ui.add_space(6.0);

    // Live Two-Way Translation Bar (VRCT-Style — Free Instant GTX or Gemini AI)
    theme::glass_card_frame(
        if snap.settings.chatbox.translate_inbound_enabled
            || snap.settings.chatbox.translate_outbound_enabled
        {
            SEV_TRUSTED
        } else {
            crate::theme::BORDER_SUBTLE
        },
    )
    .show(ui, |ui| {
        ui.set_max_width(ui.available_width());
        let mut s = snap.settings.clone();
        let mut chg = false;
        ui.horizontal_wrapped(|ui| {
            ui.label(
                RichText::new("Live Two-Way Translation")
                    .size(11.8)
                    .strong()
                    .color(ACCENT_CYAN),
            );
            chg |= ui
                .checkbox(&mut s.chatbox.translate_inbound_enabled, "Auto-Translate OCR & Heard Audio ->")
                .changed();
            egui::ComboBox::from_id_salt("tr_in_lang")
                .width(105.0)
                .selected_text(s.chatbox.translate_inbound_target.to_uppercase())
                .show_ui(ui, |ui| {
                    for (code, lbl) in crate::ai_intel::TRANSLATE_LANGUAGES {
                        if ui
                            .selectable_value(
                                &mut s.chatbox.translate_inbound_target,
                                (*code).to_string(),
                                *lbl,
                            )
                            .changed()
                        {
                            chg = true;
                        }
                    }
                });

            ui.separator();
            chg |= ui
                .checkbox(&mut s.chatbox.translate_outbound_enabled, "Translate My OSC/Mic ->")
                .changed();
            egui::ComboBox::from_id_salt("tr_out_lang")
                .width(105.0)
                .selected_text(s.chatbox.translate_outbound_target.to_uppercase())
                .show_ui(ui, |ui| {
                    for (code, lbl) in crate::ai_intel::TRANSLATE_LANGUAGES {
                        if ui
                            .selectable_value(
                                &mut s.chatbox.translate_outbound_target,
                                (*code).to_string(),
                                *lbl,
                            )
                            .changed()
                        {
                            chg = true;
                        }
                    }
                });

            if theme::pill_toggle_button(
                ui,
                if s.chatbox.translate_outbound_format == "only" {
                    "Translated Only"
                } else {
                    "Original (Translated)"
                },
                s.chatbox.translate_outbound_format == "both",
                ACCENT_PURPLE,
            )
            .clicked()
            {
                s.chatbox.translate_outbound_format = if s.chatbox.translate_outbound_format == "only" {
                    "both".to_string()
                } else {
                    "only".to_string()
                };
                chg = true;
            }

            if theme::pill_toggle_button(
                ui,
                if s.chatbox.translate_engine == "gemini" {
                    "Engine: Gemini AI"
                } else {
                    "Engine: Free Instant"
                },
                s.chatbox.translate_engine == "gemini",
                ACCENT_BLUE,
            )
            .on_hover_text("Free Instant needs zero API key; Gemini AI uses your configured Gemini key for VRChat slang nuance")
            .clicked()
            {
                s.chatbox.translate_engine = if s.chatbox.translate_engine == "gemini" {
                    "free_gtx".to_string()
                } else {
                    "gemini".to_string()
                };
                chg = true;
            }
        });
        if chg {
            engine.update_settings(s);
        }
    });

    ui.add_space(5.0);

    // Quick Chatbox Composer
    theme::card_frame().show(ui, |ui| {
        ui.set_max_width(ui.available_width());
        ui.horizontal_wrapped(|ui| {
            let lbl = if snap.settings.chatbox.translate_outbound_enabled {
                format!(
                    "OSC Chatbox (Auto -> {}):",
                    snap.settings.chatbox.translate_outbound_target.to_uppercase()
                )
            } else {
                "Send OSC Chatbox:".to_string()
            };
            ui.label(RichText::new(lbl).size(11.5).strong().color(ACCENT_CYAN));
            let input_w = (ui.available_width() - 200.0).clamp(160.0, 420.0);
            let resp = ui.add(
                egui::TextEdit::singleline(&mut state.compose_text)
                    .desired_width(input_w)
                    .hint_text("Type a message to display on your VRChat chatbox..."),
            );
            let enter = resp.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
            if (ui.small_button("Send").clicked() || enter)
                && !state.compose_text.trim().is_empty()
            {
                let msg = state.compose_text.trim().to_string();
                engine.send_osc_chatbox(&msg);
                state.compose_text.clear();
            }
            if ui.small_button("Clear").clicked() {
                engine.send_osc_chatbox("");
            }
        });

        // MagicChatbox-Style Overhead OSC Status Bubble (`>  >  >`)
        ui.add_space(6.0);
        let mut s_osc = snap.settings.clone();
        let mut osc_chg = false;
        let phase_now = (ui.input(|i| i.time) as usize) % 3;

        let ear_on_preview = snap.speech_speaker_active || s_osc.chatbox.stt_speaker_enabled;
        let mic_on_preview = snap.speech_mic_active || s_osc.chatbox.stt_mic_enabled;
        let chatbox_on_preview =
            snap.ocr_active || s_osc.chatbox.ocr_enabled || snap.osc_listener_active || s_osc.osc_chatbox_listener_enabled;
        let kw_on_preview = s_osc.chatbox.keyword_alerts_enabled
            && (!s_osc.chatbox.keyword_alert_filters.is_empty() || s_osc.chatbox.stt_moderation_scan);

        let custom_un = s_osc.chatbox.osc_ticker_custom_username.trim().to_string();
        let auto_un = snap
            .instance
            .local_display_name
            .clone()
            .or_else(|| snap.auth.display_name.clone())
            .unwrap_or_else(|| "Username".to_string());
        let uname_eff = if custom_un.is_empty() {
            auto_un
        } else {
            custom_un
        };

        let mut ext_parts: Vec<String> = Vec::new();
        if s_osc.chatbox.osc_ticker_include_time {
            ext_parts.push(chrono::Local::now().format("%H:%M").to_string());
        }
        if s_osc.chatbox.osc_ticker_include_world {
            if let Some(wn) = snap.instance.world_name.as_deref() {
                ext_parts.push(crate::theme::truncate_ellipsis(wn, 20));
            }
        }
        if s_osc.chatbox.osc_running_ticker_include_telemetry {
            let mut tbits = Vec::new();
            if let Some(ms) = snap.perf.ping_ms {
                tbits.push(format!("{}ms", ms));
            }
            tbits.push(format!("{} online", snap.players.len()));
            ext_parts.push(tbits.join(" · "));
        }
        let ext_str = ext_parts.join(" · ");

        let preview_txt = crate::osc::format_osc_overhead_bubble(&crate::osc::OscOverheadStatusInput {
            phase: phase_now,
            animate_chevrons: s_osc.chatbox.osc_ticker_animate_chevrons,
            title_text: &s_osc.chatbox.osc_running_ticker_text,
            show_username: s_osc.chatbox.osc_ticker_show_username,
            username: Some(uname_eff.as_str()),
            ear_active: ear_on_preview,
            mic_active: mic_on_preview,
            show_ear_icon: true,
            chatbox_active: chatbox_on_preview,
            show_chatbox_icon: true,
            keyword_active: kw_on_preview,
            show_keyword_icon: s_osc.chatbox.osc_ticker_show_keyword_icon,
            osc_active: s_osc.chatbox.osc_running_ticker_enabled,
            show_osc_icon: s_osc.chatbox.osc_ticker_show_osc_icon,
            compact_icons: s_osc.chatbox.osc_ticker_compact_icons,
            custom_status: &s_osc.chatbox.osc_ticker_custom_status,
            extras_suffix: (!ext_str.is_empty()).then_some(ext_str.as_str()),
        });

        theme::highlighted_card_frame(
            if s_osc.chatbox.osc_running_ticker_enabled {
                ACCENT_PURPLE
            } else {
                crate::theme::BORDER_SUBTLE
            },
            BG_CARD_ALT,
        )
        .show(ui, |ui| {
            ui.set_max_width(ui.available_width());
            ui.horizontal_wrapped(|ui| {
                if theme::pill_toggle_button(
                    ui,
                    if s_osc.chatbox.osc_running_ticker_enabled {
                        ">  >  > Overhead OSC: ON"
                    } else {
                        ">  >  > Overhead OSC: OFF"
                    },
                    s_osc.chatbox.osc_running_ticker_enabled,
                    SEV_TRUSTED,
                )
                .on_hover_text("MagicChatbox-style overhead VRChat chatbox status showing `>  >  >`, your username, custom status, and mandatory hardcoded Ear (`👂`) / Chatbox-Ear (`👂💬`) icons when monitoring is active")
                .clicked()
                {
                    s_osc.chatbox.osc_running_ticker_enabled = !s_osc.chatbox.osc_running_ticker_enabled;
                    osc_chg = true;
                }
                osc_chg |= ui
                    .checkbox(&mut s_osc.chatbox.osc_ticker_animate_chevrons, "Animate > > >")
                    .changed();
                osc_chg |= ui
                    .checkbox(&mut s_osc.chatbox.osc_ticker_show_username, "Show Username")
                    .changed();
                osc_chg |= ui
                    .checkbox(
                        &mut s_osc.chatbox.osc_ticker_only_when_listening,
                        "Only When Ear/Chatbox/KW On",
                    )
                    .on_hover_text("Hide overhead status automatically if Audio Hearing, Chatbox OCR/OSC, and Keyword alerts are all off")
                    .changed();
                osc_chg |= ui
                    .checkbox(&mut s_osc.chatbox.osc_ticker_compact_icons, "Compact Icons")
                    .changed();
                ui.label(RichText::new("Cycle:").size(10.5).color(TEXT_MUTED));
                osc_chg |= ui
                    .add(
                        egui::Slider::new(&mut s_osc.chatbox.osc_running_ticker_interval_secs, 2..=15)
                            .suffix("s"),
                    )
                    .changed();
            });

            ui.add_space(4.0);
            ui.horizontal_wrapped(|ui| {
                ui.label(RichText::new("Overhead Icons:").size(10.5).color(TEXT_MUTED));
                theme::badge_pill(
                    ui,
                    if ear_on_preview || mic_on_preview {
                        "🔒 👂 Audio Ear: ACTIVE (Hardcoded)"
                    } else {
                        "🔒 👂 Audio Ear (Auto-On w/ Audio)"
                    },
                    if ear_on_preview || mic_on_preview {
                        SEV_TRUSTED
                    } else {
                        TEXT_DIM
                    },
                );
                theme::badge_pill(
                    ui,
                    if chatbox_on_preview {
                        "🔒 👂💬 Chatbox Ear: ACTIVE (Hardcoded)"
                    } else {
                        "🔒 👂💬 Chatbox Ear (Auto-On w/ OCR/OSC)"
                    },
                    if chatbox_on_preview {
                        ACCENT_CYAN
                    } else {
                        TEXT_DIM
                    },
                );
                osc_chg |= ui
                    .checkbox(&mut s_osc.chatbox.osc_ticker_show_keyword_icon, "🔍 Keywords")
                    .changed();
                osc_chg |= ui
                    .checkbox(&mut s_osc.chatbox.osc_ticker_show_osc_icon, "📡 OSC Running")
                    .changed();
            });

            ui.horizontal_wrapped(|ui| {
                ui.label(RichText::new("Header:").size(10.5).color(TEXT_MUTED));
                if ui
                    .add(
                        egui::TextEdit::singleline(&mut s_osc.chatbox.osc_running_ticker_text)
                            .desired_width(155.0)
                            .hint_text("Angel Vision Running"),
                    )
                    .changed()
                {
                    osc_chg = true;
                }
                ui.label(RichText::new("Username (opt):").size(10.5).color(TEXT_MUTED));
                if ui
                    .add(
                        egui::TextEdit::singleline(&mut s_osc.chatbox.osc_ticker_custom_username)
                            .desired_width(120.0)
                            .hint_text("Auto from VRC"),
                    )
                    .changed()
                {
                    osc_chg = true;
                }
                ui.label(RichText::new("Custom Status:").size(10.5).color(TEXT_MUTED));
                if ui
                    .add(
                        egui::TextEdit::singleline(&mut s_osc.chatbox.osc_ticker_custom_status)
                            .desired_width(180.0)
                            .hint_text("e.g. 🎧 Listening / 🍔 Eating / AFK..."),
                    )
                    .changed()
                {
                    osc_chg = true;
                }
            });

            ui.horizontal_wrapped(|ui| {
                ui.label(RichText::new("Quick Status:").size(10.0).color(TEXT_DIM));
                for (lbl, val) in [
                    ("Clear", ""),
                    ("🍔 Eating", "🍔 Eating"),
                    ("💤 AFK", "💤 AFK"),
                    ("🎵 Vibing", "🎵 Vibing"),
                    ("🎧 Hearing Chat", "🎧 Hearing Chat"),
                    ("🛡 Moderating", "🛡 Moderating"),
                    ("🎥 Streaming", "🎥 Streaming"),
                ] {
                    if ui.small_button(lbl).clicked() {
                        s_osc.chatbox.osc_ticker_custom_status = val.to_string();
                        osc_chg = true;
                    }
                }
                ui.separator();
                osc_chg |= ui
                    .checkbox(&mut s_osc.chatbox.osc_running_ticker_include_telemetry, "+ Ping/Online")
                    .changed();
                osc_chg |= ui
                    .checkbox(&mut s_osc.chatbox.osc_ticker_include_time, "+ Time")
                    .changed();
                osc_chg |= ui
                    .checkbox(&mut s_osc.chatbox.osc_ticker_include_world, "+ World")
                    .changed();
            });

            ui.add_space(3.0);
            // Live MagicChatbox Overhead Bubble Preview
            theme::highlighted_card_frame(ACCENT_CYAN, BG_CARD).show(ui, |ui| {
                ui.horizontal(|ui| {
                    theme::badge_pill(ui, "VRCHAT OVERHEAD BUBBLE PREVIEW", ACCENT_CYAN);
                    ui.label(
                        RichText::new(format!("{}/144 chars", preview_txt.chars().count()))
                            .size(10.0)
                            .color(TEXT_DIM),
                    );
                });
                ui.label(RichText::new(&preview_txt).size(11.5).color(TEXT_MAIN));
            });
        });
        if osc_chg {
            engine.update_settings(s_osc);
        }
    });

    ui.add_space(6.0);

    // Lower Split: Left = Live OCR + Audio + Chatbox Feed, Right = Keyword Alert Filters & Ignore Blacklist
    ui.columns(2, |cols| {
        theme::card_frame().show(&mut cols[0], |ui| {
            ui.set_max_width(ui.available_width());
            theme::split_header_row(
                ui,
                |ui| {
                    ui.label(
                        RichText::new("Live OCR, Audio & Chatbox Feed")
                            .size(12.2)
                            .strong()
                            .color(TEXT_MAIN),
                    );
                },
                |ui| {
                    if ui.small_button("Clear").clicked() {
                        engine.clear_chat_messages_history();
                    }
                },
            );
            ui.horizontal_wrapped(|ui| {
                for (key, lbl) in [
                    ("all", "All"),
                    ("ocr_bubble", "Bubble OCR"),
                    ("ocr_short", "Short OCR"),
                    ("ocr_long", "Long OCR"),
                    ("speaker_audio", "EN Audio"),
                    ("translated", "Translated"),
                    ("mic_voice", "Mic"),
                    ("osc_chatbox_in", "OSC In"),
                    ("osc_chatbox_out", "OSC Out"),
                ] {
                    if theme::pill_toggle_button(ui, lbl, state.source_filter == key, ACCENT_CYAN)
                        .clicked()
                    {
                        state.source_filter = key.to_string();
                    }
                }
            });
            ui.horizontal(|ui| {
                ui.label("Search:");
                ui.text_edit_singleline(&mut state.transcript_filter);
            });
            ui.separator();

            let q = state.transcript_filter.trim().to_ascii_lowercase();
            let msgs: Vec<_> = snap
                .chat_messages
                .iter()
                .filter(|m| {
                    state.source_filter == "all"
                        || (state.source_filter == "translated" && m.source.ends_with("_tr"))
                        || m.source == state.source_filter
                })
                .filter(|m| {
                    q.is_empty()
                        || m.message.to_ascii_lowercase().contains(&q)
                        || m.display_name.to_ascii_lowercase().contains(&q)
                })
                .take(150)
                .collect();

            egui::ScrollArea::vertical()
                .id_salt("voice_chatbox_feed_scroll")
                .max_height(330.0)
                .show(ui, |ui| {
                    if msgs.is_empty() {
                        ui.label(
                            RichText::new("No OCR chat bubbles, audio transcripts, or chatbox messages captured yet.")
                                .color(TEXT_DIM),
                        );
                    }
                    for m in msgs {
                        let (src_lbl, col) = match m.source.as_str() {
                            "ocr_bubble" => ("BUBBLE OCR", ACCENT_CYAN),
                            "ocr_short" => ("SHORT OCR", ACCENT_BLUE),
                            "ocr_long" => ("LONG OCR", SEV_WARNING),
                            "speaker_audio" => ("AUDIO", ACCENT_PURPLE),
                            "mic_voice" => ("MIC", SEV_TRUSTED),
                            "osc_chatbox_out" => ("OSC OUT", ACCENT_CYAN),
                            "osc_chatbox_in" => ("OSC IN", ACCENT_BLUE),
                            s if s.ends_with("_tr") => ("TRANSLATED", SEV_TRUSTED),
                            _ => (m.source.as_str(), TEXT_MUTED),
                        };
                        let bg = if m.moderation_flagged {
                            egui::Color32::from_rgb(38, 10, 18)
                        } else {
                            BG_INPUT
                        };
                        egui::Frame::none()
                            .fill(bg)
                            .stroke(egui::Stroke::new(
                                1.0_f32,
                                if m.moderation_flagged {
                                    SEV_CRITICAL
                                } else {
                                    crate::theme::BORDER_SUBTLE
                                },
                            ))
                            .rounding(6.0)
                            .inner_margin(egui::Margin::symmetric(8.0, 5.0))
                            .show(ui, |ui| {
                                ui.horizontal_wrapped(|ui| {
                                    ui.label(
                                        RichText::new(fmt_ts_short(m.timestamp))
                                            .size(10.5)
                                            .color(TEXT_DIM),
                                    );
                                    theme::badge_pill(ui, src_lbl, col);
                                    ui.label(
                                        RichText::new(&m.display_name)
                                            .size(11.5)
                                            .strong()
                                            .color(TEXT_MAIN),
                                    );
                                    if m.moderation_flagged {
                                        theme::badge_pill(ui, "KEYWORD / ALERT FLAGGED", SEV_CRITICAL);
                                    }
                                });
                                ui.label(RichText::new(&m.message).size(12.0).color(TEXT_MAIN));
                            });
                        ui.add_space(3.0);
                    }
                });
        });

        // Right Column: Keyword Alert Filter Engine (TOP) + Noise Blacklist / OSC Relay (BOTTOM)
        egui::ScrollArea::vertical()
            .id_salt("kw_filter_right_scroll")
            .max_height(430.0)
            .show(&mut cols[1], |ui| {
                let mut s = snap.settings.clone();
                let mut changed = false;

                // 1. KEYWORD ALERT FILTERS (OCR + Audio Hearing + Chatbox)
                theme::highlighted_card_frame(SEV_CRITICAL, crate::theme::BG_CARD).show(ui, |ui| {
                    ui.horizontal(|ui| {
                        ui.label(
                            RichText::new(format!(
                                "Keyword Alert Filters ({})",
                                s.chatbox.keyword_alert_filters.len()
                            ))
                            .size(13.5)
                            .strong()
                            .color(SEV_CRITICAL),
                        );
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            changed |= ui
                                .checkbox(&mut s.chatbox.keyword_alerts_enabled, "Alerts Enabled")
                                .changed();
                        });
                    });
                    ui.label(
                        RichText::new(
                            "Any word, phrase, or /regex/ listed below that is READ by Chat OCR (short/long/VRCT bubble) OR HEARD in English Audio automatically gets flagged, tagged with the matched keyword, logged, and fires an Alert!",
                        )
                        .size(10.5)
                        .color(TEXT_MUTED),
                    );
                    ui.add_space(4.0);
                    ui.horizontal(|ui| {
                        let resp = ui.add(
                            egui::TextEdit::singleline(&mut state.keyword_alert_input)
                                .desired_width(210.0)
                                .hint_text("word, phrase, or /regex/ to alert on..."),
                        );
                        let enter = resp.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
                        if (ui.button("+ Add Filter Keyword").clicked() || enter)
                            && !state.keyword_alert_input.trim().is_empty()
                        {
                            let raw_input = state.keyword_alert_input.trim().to_string();
                            let is_regex = raw_input.starts_with('/')
                                && raw_input.len() > 2
                                && raw_input[1..].rfind('/').is_some();
                            let terms: Vec<String> = if is_regex {
                                vec![raw_input]
                            } else {
                                raw_input
                                    .split(|c| c == ',' || c == ';')
                                    .map(|t| t.trim().to_string())
                                    .filter(|t| !t.is_empty())
                                    .collect()
                            };
                            for kw in terms {
                                if !s
                                    .chatbox
                                    .keyword_alert_filters
                                    .iter()
                                    .any(|x| x.eq_ignore_ascii_case(&kw))
                                {
                                    s.chatbox.keyword_alert_filters.push(kw);
                                    s.chatbox.keyword_alerts_enabled = true;
                                    changed = true;
                                }
                            }
                            state.keyword_alert_input.clear();
                        }
                    });
                    ui.add_space(4.0);
                    if s.chatbox.keyword_alert_filters.is_empty() {
                        ui.label(
                            RichText::new("No alert filter words added yet — type any keyword above to watch for it in OCR & spoken English.")
                                .size(10.5)
                                .italics()
                                .color(TEXT_DIM),
                        );
                    } else {
                        ui.horizontal_wrapped(|ui| {
                            let mut rm_idx = None;
                            for (idx, kw) in s.chatbox.keyword_alert_filters.iter().enumerate() {
                                if theme::clickable_badge(ui, &format!("{} ×", kw), SEV_CRITICAL, true)
                                    .on_hover_text("Click to remove keyword filter")
                                    .clicked()
                                {
                                    rm_idx = Some(idx);
                                }
                            }
                            if let Some(i) = rm_idx {
                                s.chatbox.keyword_alert_filters.remove(i);
                                changed = true;
                            }
                        });
                    }
                    ui.add_space(6.0);
                    ui.separator();
                    let cb_kw_cnt = snap.keyword_mod_hits.iter().filter(|h| h.channel == "chatbox").count();
                    let au_kw_cnt = snap.keyword_mod_hits.iter().filter(|h| h.channel == "audio").count();
                    ui.horizontal_wrapped(|ui| {
                        if theme::pill_toggle_button(
                            ui,
                            &format!("Chatbox Keywords HUD ({})", cb_kw_cnt),
                            overlay_state.show_chatbox_keywords_hud,
                            ACCENT_CYAN,
                        )
                        .clicked()
                        {
                            overlay_state.show_chatbox_keywords_hud = !overlay_state.show_chatbox_keywords_hud;
                        }
                        if theme::pill_toggle_button(
                            ui,
                            &format!("Audio Keywords HUD ({})", au_kw_cnt),
                            overlay_state.show_audio_keywords_hud,
                            ACCENT_PURPLE,
                        )
                        .clicked()
                        {
                            overlay_state.show_audio_keywords_hud = !overlay_state.show_audio_keywords_hud;
                        }
                    });
                    ui.add_space(4.0);
                    ui.horizontal_wrapped(|ui| {
                        ui.label(RichText::new("Strike Threshold:").size(10.5).color(TEXT_MAIN));
                        for t in [2u32, 3, 5] {
                            if theme::pill_toggle_button(
                                ui,
                                &format!("{}x", t),
                                s.chatbox.mod_strike_threshold == t,
                                SEV_HIGH,
                            )
                            .clicked()
                            {
                                s.chatbox.mod_strike_threshold = t;
                                changed = true;
                            }
                        }
                        ui.label(RichText::new("Window:").size(10.5).color(TEXT_MUTED));
                        for (sec, lbl) in [(300u64, "5m"), (900, "15m"), (1800, "30m")] {
                            if theme::pill_toggle_button(
                                ui,
                                lbl,
                                s.chatbox.mod_strike_window_secs == sec,
                                ACCENT_BLUE,
                            )
                            .clicked()
                            {
                                s.chatbox.mod_strike_window_secs = sec;
                                changed = true;
                            }
                        }
                    });
                    ui.horizontal_wrapped(|ui| {
                        changed |= ui
                            .checkbox(
                                &mut s.chatbox.mod_strike_auto_osc_warn,
                                "Auto OSC Warn at threshold",
                            )
                            .changed();
                        changed |= ui
                            .checkbox(
                                &mut s.chatbox.mod_strike_auto_mute,
                                "Auto-Mute offender at threshold",
                            )
                            .changed();
                    });
                });

                ui.add_space(6.0);

                // 2. NOISE IGNORE BLACKLIST & OSC RELAY
                theme::card_frame().show(ui, |ui| {
                    ui.label(
                        RichText::new("Ignore / Noise Blacklist & OSC Relay")
                            .size(13.0)
                            .strong()
                            .color(SEV_HIGH),
                    );
                    ui.horizontal(|ui| {
                        changed |= ui
                            .checkbox(
                                &mut s.osc_chatbox_listener_enabled,
                                "Enable UDP OSC Chatbox Listener",
                            )
                            .changed();
                        let mut port_str = s.osc_chatbox_listener_port.to_string();
                        ui.label("Port:");
                        if ui
                            .add(egui::TextEdit::singleline(&mut port_str).desired_width(60.0))
                            .changed()
                        {
                            if let Ok(p) = port_str.trim().parse::<u16>() {
                                s.osc_chatbox_listener_port = p;
                                changed = true;
                            }
                        }
                    });

                    ui.separator();
                    ui.label(RichText::new("Ignored Spam Words").size(11.5).strong().color(TEXT_MAIN));
                    ui.horizontal(|ui| {
                        ui.add(
                            egui::TextEdit::singleline(&mut state.blacklist_kw_input)
                                .desired_width(170.0)
                                .hint_text("spam phrase to ignore"),
                        );
                        if ui.button("+ Ignore").clicked()
                            && !state.blacklist_kw_input.trim().is_empty()
                        {
                            let kw = state.blacklist_kw_input.trim().to_string();
                            if !s
                                .chatbox
                                .chatbox_blacklist_keywords
                                .iter()
                                .any(|x| x.eq_ignore_ascii_case(&kw))
                            {
                                s.chatbox.chatbox_blacklist_keywords.push(kw);
                                changed = true;
                            }
                            state.blacklist_kw_input.clear();
                        }
                    });
                    ui.horizontal_wrapped(|ui| {
                        let mut remove_idx = None;
                        for (idx, kw) in s.chatbox.chatbox_blacklist_keywords.iter().enumerate() {
                            if ui.small_button(format!("{} ×", kw)).clicked() {
                                remove_idx = Some(idx);
                            }
                        }
                        if let Some(i) = remove_idx {
                            s.chatbox.chatbox_blacklist_keywords.remove(i);
                            changed = true;
                        }
                    });

                    ui.separator();
                    ui.label(RichText::new("Ignored Senders / Names").size(11.5).strong().color(TEXT_MAIN));
                    ui.horizontal(|ui| {
                        ui.add(
                            egui::TextEdit::singleline(&mut state.blacklist_user_input)
                                .desired_width(120.0)
                                .hint_text("Display Name"),
                        );
                        ui.add(
                            egui::TextEdit::singleline(&mut state.blacklist_uid_input)
                                .desired_width(115.0)
                                .hint_text("usr_..."),
                        );
                        if ui.button("+ Ignore").clicked()
                            && (!state.blacklist_user_input.trim().is_empty()
                                || !state.blacklist_uid_input.trim().is_empty())
                        {
                            let dn = state.blacklist_user_input.trim().to_string();
                            let uid = state.blacklist_uid_input.trim().to_string();
                            s.chatbox.chatbox_blacklist_users.push((uid, dn));
                            state.blacklist_user_input.clear();
                            state.blacklist_uid_input.clear();
                            changed = true;
                        }
                    });
                    ui.horizontal_wrapped(|ui| {
                        let mut rm_u = None;
                        for (idx, (uid, dn)) in s.chatbox.chatbox_blacklist_users.iter().enumerate() {
                            let lbl = if !dn.is_empty() { dn } else { uid };
                            if ui.small_button(format!("{} ×", lbl)).clicked() {
                                rm_u = Some(idx);
                            }
                        }
                        if let Some(i) = rm_u {
                            s.chatbox.chatbox_blacklist_users.remove(i);
                            changed = true;
                        }
                    });

                    ui.separator();
                    ui.label(
                        RichText::new(format!(
                            "Unacknowledged Keyword / OCR / Audio Incidents: {}",
                            snap.moderation_incidents.iter().filter(|m| !m.acknowledged).count()
                        ))
                        .size(11.5)
                        .color(SEV_WARNING),
                    );
                });

                if changed {
                    engine.update_settings(s);
                }
            });
    });
    }); // end chat_voice_outer_scroll
}

fn render_whisper_models_tab(ui: &mut Ui, snap: &Snapshot, engine: &SentinelEngine) {
    let mut s = snap.settings.clone();
    let mut changed = false;

    // Top Engine & VAD Tuning Card
    theme::glass_card_frame(if s.chatbox.stt_engine == "whisper" {
        ACCENT_CYAN
    } else {
        ACCENT_BLUE
    })
    .show(ui, |ui| {
        ui.set_max_width(ui.available_width());
        theme::split_header_row(
            ui,
            |ui| {
                ui.label(
                    RichText::new("Offline Voice Recognition & Downloadable Whisper Models")
                        .size(12.5)
                        .strong()
                        .color(TEXT_MAIN),
                );
            },
            |ui| {
                theme::badge_pill(
                    ui,
                    if snap.whisper_runtime_installed {
                        "whisper.cpp: Ready"
                    } else {
                        "Runtime: Auto (9 MB)"
                    },
                    if snap.whisper_runtime_installed {
                        SEV_TRUSTED
                    } else {
                        ACCENT_BLUE
                    },
                );
            },
        );

        ui.label(
            RichText::new(
                "Download official OpenAI Whisper GGML models (the same Tiny / Base / Small / Medium / Large-v3-Turbo models used in VRCT, quantized for fast CPU execution without Python). Runs at BelowNormal priority on both Lobby Audio Hearing (WASAPI Loopback) and Microphone -> OSC Chatbox.",
            )
            .size(10.5)
            .color(TEXT_MUTED),
        );

        ui.add_space(5.0);
        ui.horizontal_wrapped(|ui| {
            ui.label(RichText::new("Active Engine:").size(11.0).strong().color(TEXT_MAIN));
            if theme::pill_toggle_button(
                ui,
                "Local Whisper (Offline AI)",
                s.chatbox.stt_engine == "whisper",
                ACCENT_CYAN,
            )
            .clicked()
            {
                s.chatbox.stt_engine = "whisper".to_string();
                changed = true;
            }
            if theme::pill_toggle_button(
                ui,
                "Windows Built-in Speech",
                s.chatbox.stt_engine != "whisper",
                ACCENT_BLUE,
            )
            .clicked()
            {
                s.chatbox.stt_engine = "windows".to_string();
                changed = true;
            }

            ui.separator();
            changed |= ui
                .checkbox(
                    &mut s.chatbox.whisper_translate_to_en,
                    "Translate Foreign Speech -> English (Multilingual models)",
                )
                .changed();
        });

        ui.add_space(4.0);
        ui.horizontal_wrapped(|ui| {
            ui.label(RichText::new("VAD Sensitivity:").size(10.5).color(TEXT_MUTED));
            let mut vad = s.chatbox.whisper_vad_threshold as i32;
            if ui
                .add(egui::Slider::new(&mut vad, 2..=35).suffix("%"))
                .on_hover_text("Audio level threshold required to start capturing speech (lower = more sensitive)")
                .changed()
            {
                s.chatbox.whisper_vad_threshold = vad as u8;
                changed = true;
            }

            ui.label(RichText::new("Pause Split:").size(10.5).color(TEXT_MUTED));
            let mut sil = s.chatbox.whisper_silence_ms as i32;
            if ui
                .add(egui::Slider::new(&mut sil, 400..=2000).suffix("ms"))
                .on_hover_text("Silence duration before finalizing and transcribing a spoken phrase")
                .changed()
            {
                s.chatbox.whisper_silence_ms = sil as u32;
                changed = true;
            }

            ui.label(RichText::new("CPU Threads:").size(10.5).color(TEXT_MUTED));
            let mut thr = s.chatbox.whisper_threads as i32;
            if ui
                .add(egui::Slider::new(&mut thr, 1..=8))
                .on_hover_text("Number of BelowNormal CPU threads used by whisper.cpp")
                .changed()
            {
                s.chatbox.whisper_threads = thr as u8;
                changed = true;
            }
        });

        ui.add_space(4.0);
        ui.horizontal_wrapped(|ui| {
            ui.label(RichText::new("Speaker (Loopback):").size(10.5).color(TEXT_MUTED));
            let cur_spk_name = snap
                .audio_output_devices
                .iter()
                .find(|d| d.id == s.chatbox.stt_speaker_device_id)
                .map(|d| theme::truncate_ellipsis(&d.name, 26))
                .unwrap_or_else(|| "Windows Default Speaker".to_string());
            egui::ComboBox::from_id_salt("wasapi_spk_combo")
                .width(180.0)
                .selected_text(cur_spk_name)
                .show_ui(ui, |ui| {
                    if ui
                        .selectable_value(
                            &mut s.chatbox.stt_speaker_device_id,
                            String::new(),
                            "Windows Default Speaker",
                        )
                        .changed()
                    {
                        changed = true;
                    }
                    for d in &snap.audio_output_devices {
                        let lbl = if d.is_default {
                            format!("{} (Default)", d.name)
                        } else {
                            d.name.clone()
                        };
                        if ui
                            .selectable_value(
                                &mut s.chatbox.stt_speaker_device_id,
                                d.id.clone(),
                                lbl,
                            )
                            .changed()
                        {
                            changed = true;
                        }
                    }
                });

            if s.chatbox.allow_mic_capture {
                ui.label(RichText::new("Microphone:").size(10.5).color(TEXT_MUTED));
                let cur_mic_name = snap
                    .audio_input_devices
                    .iter()
                    .find(|d| d.id == s.chatbox.stt_mic_device_id)
                    .map(|d| theme::truncate_ellipsis(&d.name, 26))
                    .unwrap_or_else(|| "Windows Default Mic".to_string());
                egui::ComboBox::from_id_salt("wasapi_mic_combo")
                    .width(180.0)
                    .selected_text(cur_mic_name)
                    .show_ui(ui, |ui| {
                        if ui
                            .selectable_value(
                                &mut s.chatbox.stt_mic_device_id,
                                String::new(),
                                "Windows Default Mic",
                            )
                            .changed()
                        {
                            changed = true;
                        }
                        for d in &snap.audio_input_devices {
                            let lbl = if d.is_default {
                                format!("{} (Default)", d.name)
                            } else {
                                d.name.clone()
                            };
                            if ui
                                .selectable_value(
                                    &mut s.chatbox.stt_mic_device_id,
                                    d.id.clone(),
                                    lbl,
                                )
                                .changed()
                            {
                                changed = true;
                            }
                        }
                    });
            }

            if ui.small_button("Rescan Audio Devices").clicked() {
                engine.refresh_audio_devices();
            }
        });

        if !snap.speech_status.is_empty() && snap.speech_status != "Idle" {
            ui.add_space(3.0);
            ui.label(
                RichText::new(format!("Status: {}", snap.speech_status))
                    .size(10.5)
                    .color(ACCENT_CYAN),
            );
        }
    });

    if changed {
        engine.update_settings(s);
    }

    // Active Download Progress Bar (if downloading or finished/errored)
    let dl = &snap.whisper_download;
    if dl.active || dl.error.is_some() || (!dl.stage.is_empty() && dl.percent >= 100.0) {
        ui.add_space(5.0);
        let accent = if dl.error.is_some() {
            SEV_CRITICAL
        } else if dl.active {
            ACCENT_CYAN
        } else {
            SEV_TRUSTED
        };
        theme::highlighted_card_frame(accent, crate::theme::BG_CARD).show(ui, |ui| {
            ui.set_max_width(ui.available_width());
            theme::split_header_row(
                ui,
                |ui| {
                    ui.label(RichText::new(&dl.stage).size(11.5).strong().color(TEXT_MAIN));
                    if dl.active && dl.bytes_total > 0 {
                        let done_mb = dl.bytes_done as f64 / (1024.0 * 1024.0);
                        let tot_mb = dl.bytes_total as f64 / (1024.0 * 1024.0);
                        ui.label(
                            RichText::new(format!("{:.1} / {:.1} MB ({:.0}%)", done_mb, tot_mb, dl.percent))
                                .size(10.5)
                                .color(ACCENT_CYAN),
                        );
                    }
                },
                |ui| {
                    if dl.active && theme::danger_button(ui, "Cancel").clicked() {
                        engine.cancel_whisper_download();
                    }
                },
            );
            if dl.active {
                ui.add(
                    egui::ProgressBar::new((dl.percent / 100.0).clamp(0.0, 1.0))
                        .desired_height(8.0)
                        .animate(true),
                );
            }
            if let Some(err) = &dl.error {
                ui.label(RichText::new(err).size(10.5).color(SEV_CRITICAL));
            }
        });
    }

    ui.add_space(6.0);

    // Downloadable Model Catalog
    egui::ScrollArea::vertical()
        .id_salt("whisper_models_scroll")
        .auto_shrink([false, false])
        .show(ui, |ui| {
            ui.set_max_width(ui.available_width());
            for m in &snap.whisper_models {
                let is_active = snap.settings.chatbox.stt_engine == "whisper"
                    && snap.settings.chatbox.whisper_model_id == m.id;
                let border = if is_active && m.installed {
                    SEV_TRUSTED
                } else if m.installed {
                    ACCENT_CYAN
                } else if m.recommended {
                    ACCENT_PURPLE
                } else {
                    crate::theme::BORDER_SUBTLE
                };

                theme::highlighted_card_frame(border, crate::theme::BG_CARD).show(ui, |ui| {
                    ui.set_max_width(ui.available_width());
                    theme::split_header_row(
                        ui,
                        |ui| {
                            ui.label(RichText::new(&m.label).size(12.2).strong().color(TEXT_MAIN));
                            theme::badge_pill(
                                ui,
                                &format!("{} MB", m.size_mb),
                                Color32::from_rgb(148, 163, 184),
                            );
                            theme::badge_pill(
                                ui,
                                &m.language_scope,
                                if m.language_scope.starts_with("Multi") {
                                    ACCENT_PURPLE
                                } else {
                                    ACCENT_BLUE
                                },
                            );
                            if m.recommended {
                                theme::badge_pill(ui, "RECOMMENDED", SEV_TRUSTED);
                            }
                            if is_active && m.installed {
                                theme::badge_pill(ui, "ACTIVE", SEV_TRUSTED);
                            } else if m.installed {
                                theme::badge_pill(ui, "INSTALLED", ACCENT_CYAN);
                            }
                        },
                        |ui| {
                            if m.installed {
                                if theme::danger_button(ui, "Delete").clicked() {
                                    engine.delete_whisper_model(m.id.clone());
                                }
                                if !is_active {
                                    if theme::pill_toggle_button(ui, "Use Model", false, SEV_TRUSTED)
                                        .clicked()
                                    {
                                        engine.select_whisper_model(m.id.clone());
                                    }
                                }
                            } else {
                                let downloading_this = dl.active
                                    && dl.target_id.as_deref() == Some(m.id.as_str());
                                let btn_lbl = if downloading_this {
                                    format!("Downloading {:.0}%", dl.percent)
                                } else {
                                    "Download".to_string()
                                };
                                let resp = ui.add_enabled(
                                    !dl.active,
                                    egui::Button::new(
                                        RichText::new(btn_lbl)
                                            .size(10.8)
                                            .strong()
                                            .color(if dl.active { TEXT_DIM } else { ACCENT_CYAN }),
                                    ),
                                );
                                if resp.clicked() {
                                    engine.download_whisper_model(m.id.clone());
                                }
                            }
                        },
                    );
                    ui.label(RichText::new(&m.description).size(10.5).color(TEXT_MUTED));
                });
                ui.add_space(3.0);
            }
        });
}
