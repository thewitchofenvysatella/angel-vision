use crate::models::{AiIntelReport, AppSettings};
use serde_json::{json, Value};
use std::time::Duration;
use ureq::tls::{TlsConfig, TlsProvider};
use uuid::Uuid;

fn build_ai_http_agent() -> ureq::Agent {
    let tls = TlsConfig::builder()
        .provider(TlsProvider::NativeTls)
        .build();
    ureq::Agent::config_builder()
        .tls_config(tls)
        .timeout_global(Some(Duration::from_secs(35)))
        .http_status_as_error(false)
        .user_agent("AngelVision/0.2")
        .build()
        .into()
}

/// Checks a VRChat avatar using Gemini Free API (with Google Search grounding by default)
/// or a user-configured OpenAI-compatible AI endpoint.
#[allow(clippy::too_many_arguments)]
pub fn check_avatar_with_ai(
    settings: &AppSettings,
    api_key: &str,
    avatar_name: &str,
    avatar_author: Option<&str>,
    avatar_id: Option<&str>,
    size_mb: Option<f64>,
    perf_rank: Option<&str>,
) -> Result<AiIntelReport, String> {
    let av_clean = avatar_name.trim();
    if av_clean.is_empty() {
        return Err("Avatar name is empty".to_string());
    }

    let prompt = format!(
        "You are a VRChat safety and avatar intelligence researcher.\n\
         Investigate this VRChat avatar using web search if available:\n\
         - Avatar Name: \"{name}\"\n\
         - Creator / Author: \"{author}\"\n\
         - Avatar ID: \"{avid}\"\n\
         - Known Local Metadata: size={size}, performance={perf}\n\n\
         Answer these exact questions factually (do NOT fabricate facts if nothing is found):\n\
         1. What is this avatar (base model, Booth/Gumroad/Jinxxy/Payhip/public avatar, creator)?\n\
         2. What public info can be found about it or its creator?\n\
         3. Does it meet the criteria for a crasher avatar or a heavy FX / particle / shader / audio lag avatar?\n\n\
         Respond ONLY with valid JSON in this exact schema:\n\
         {{\"verdict\":\"SAFE|HEAVY_FX|CRASHER_RISK|SUSPICIOUS|UNKNOWN\",\"summary\":\"2-3 sentence factual summary\",\"findings\":[\"bullet 1\",\"bullet 2\"],\"sources\":[\"url or site name\"]}}",
        name = av_clean,
        author = avatar_author.unwrap_or("Unknown"),
        avid = avatar_id.unwrap_or("Unknown"),
        size = size_mb.map(|s| format!("{:.1} MB", s)).unwrap_or_else(|| "Unknown".to_string()),
        perf = perf_rank.unwrap_or("Unknown"),
    );

    let (raw_text, mut grounding_sources, provider, model) =
        call_ai_endpoint(settings, api_key, &prompt)?;
    let (verdict, summary, findings, _variants, parsed_sources) =
        parse_structured_ai_json(&raw_text, "UNKNOWN");

    for s in parsed_sources {
        if !grounding_sources.iter().any(|x| x.eq_ignore_ascii_case(&s)) {
            grounding_sources.push(s);
        }
    }

    let target_key = avatar_id
        .filter(|s| !s.trim().is_empty())
        .unwrap_or(av_clean)
        .to_ascii_lowercase();
    let target_label = match avatar_author.filter(|a| !a.trim().is_empty()) {
        Some(auth) => format!("{} by {}", av_clean, auth),
        None => av_clean.to_string(),
    };

    Ok(AiIntelReport {
        id: Uuid::new_v4().to_string(),
        report_type: "avatar_check".to_string(),
        target_key,
        target_label,
        provider,
        model,
        verdict,
        summary,
        findings,
        matched_variants: Vec::new(),
        sources: grounding_sources,
        timestamp: chrono::Utc::now().timestamp_millis(),
    })
}

/// Runs a multi-account, leetspeak/variant, and repeat-offender pattern background check
/// on a new or inspected VRChat user using local historical patterns + VRChat search hits + Gemini.
#[allow(clippy::too_many_arguments)]
pub fn check_account_background_with_ai(
    settings: &AppSettings,
    api_key: &str,
    display_name: &str,
    user_id: Option<&str>,
    account_age_days: Option<i64>,
    trust_rank: Option<&str>,
    current_avatar: Option<&str>,
    vrc_search_variants: &[String],
    local_pattern_evidence: &[String],
) -> Result<AiIntelReport, String> {
    let dn_clean = display_name.trim();
    if dn_clean.is_empty() {
        return Err("Display name is empty".to_string());
    }

    let prompt = format!(
        "You are a VRChat moderation and alt-account pattern investigator.\n\
         Run a factual background check on this VRChat account:\n\
         - Display Name: \"{name}\"\n\
         - User ID: \"{uid}\"\n\
         - Account Age: {age}\n\
         - Trust Rank: {rank}\n\
         - Current Avatar: \"{avi}\"\n\
         - Similar VRChat Search Accounts Found: {vrc_hits}\n\
         - Local Historical DB Pattern Matches (same avatar, same days/times, leet variants, flagged accounts): {local_ev}\n\n\
         Analyze:\n\
         1. Are there likely name variants, leetspeak substitutions (0/o, 1/i/l, 3/e, 4/a, 5/s, 7/t), or derivative accounts with the same name?\n\
         2. Do the account age, same-avatar overlap, same active days/times, or shared associates match a repeat-offender or multi-account alt pattern?\n\
         3. What public info (if any) appears via Google Search for this username on VRChat? Do NOT invent facts.\n\n\
         Respond ONLY with valid JSON in this exact schema:\n\
         {{\"verdict\":\"SAFE|SUSPICIOUS|POSSIBLE_ALT|REPEAT_OFFENDER_PATTERN|UNKNOWN\",\"summary\":\"2-3 sentence factual assessment\",\"findings\":[\"bullet 1\",\"bullet 2\"],\"matched_variants\":[\"variant1\",\"variant2\"],\"sources\":[\"url or source\"]}}",
        name = dn_clean,
        uid = user_id.unwrap_or("Unknown"),
        age = account_age_days
            .map(|d| format!("{} days old", d))
            .unwrap_or_else(|| "Unknown".to_string()),
        rank = trust_rank.unwrap_or("Unknown"),
        avi = current_avatar.unwrap_or("Unknown"),
        vrc_hits = if vrc_search_variants.is_empty() {
            "None returned".to_string()
        } else {
            vrc_search_variants.join(", ")
        },
        local_ev = if local_pattern_evidence.is_empty() {
            "None recorded locally".to_string()
        } else {
            local_pattern_evidence.join(" | ")
        },
    );

    let (raw_text, mut grounding_sources, provider, model) =
        call_ai_endpoint(settings, api_key, &prompt)?;
    let (verdict, summary, findings, matched_variants, parsed_sources) =
        parse_structured_ai_json(&raw_text, "UNKNOWN");

    for s in parsed_sources {
        if !grounding_sources.iter().any(|x| x.eq_ignore_ascii_case(&s)) {
            grounding_sources.push(s);
        }
    }

    let target_key = user_id
        .filter(|s| !s.trim().is_empty())
        .unwrap_or(dn_clean)
        .to_ascii_lowercase();

    Ok(AiIntelReport {
        id: Uuid::new_v4().to_string(),
        report_type: "account_bg_check".to_string(),
        target_key,
        target_label: dn_clean.to_string(),
        provider,
        model,
        verdict,
        summary,
        findings,
        matched_variants,
        sources: grounding_sources,
        timestamp: chrono::Utc::now().timestamp_millis(),
    })
}

fn call_ai_endpoint(
    settings: &AppSettings,
    api_key: &str,
    prompt: &str,
) -> Result<(String, Vec<String>, String, String), String> {
    let provider = if settings.ai_provider.trim().eq_ignore_ascii_case("custom_openai") {
        "custom_openai".to_string()
    } else {
        "gemini".to_string()
    };

    if provider == "gemini" {
        let key = api_key.trim();
        if key.is_empty() {
            return Err("No Gemini API key configured. Add your free Google AI Studio key in Settings -> AI Research.".to_string());
        }
        let model = if settings.ai_gemini_model.trim().is_empty() {
            "gemini-2.5-flash".to_string()
        } else {
            settings.ai_gemini_model.trim().to_string()
        };
        let (txt, srcs) = call_gemini_generate(key, &model, prompt, settings.ai_google_search_grounding)?;
        Ok((txt, srcs, provider, model))
    } else {
        let endpoint = settings.ai_custom_endpoint.trim();
        if endpoint.is_empty() {
            return Err("Custom AI endpoint URL is empty. Configure it in Settings -> AI Research.".to_string());
        }
        let model = if settings.ai_custom_model.trim().is_empty() {
            "gpt-4o-mini".to_string()
        } else {
            settings.ai_custom_model.trim().to_string()
        };
        let txt = call_openai_compatible(endpoint, api_key.trim(), &model, prompt)?;
        Ok((txt, Vec::new(), provider, model))
    }
}

/// Sends a captured VRChat PNG screenshot to Gemini Vision or a configured OpenAI-compatible Vision endpoint
/// to identify all visible player nametags in the vicinity and detect any nameplate talking/mic icons.
pub fn analyze_vrchat_screenshot_nametags(
    settings: &AppSettings,
    api_key: &str,
    png_bytes: &[u8],
    lobby_player_names: &[String],
    matched_keywords: &[String],
    snippet: &str,
) -> Result<(Vec<String>, Vec<String>, String, String), String> {
    use base64::{engine::general_purpose::STANDARD as B64, Engine as _};
    if png_bytes.is_empty() {
        return Err("Empty screenshot image".to_string());
    }
    let b64 = B64.encode(png_bytes);
    let lobby_hint = if lobby_player_names.is_empty() {
        "Unknown".to_string()
    } else {
        lobby_player_names.iter().take(60).cloned().collect::<Vec<_>>().join(", ")
    };
    let prompt = format!(
        "You are assisting a VRChat instance moderator identifying who is physically nearby in a VRChat screenshot right after an offensive phrase ({kws}) was detected (transcript: \"{snip}\").\n\
         Known lobby display names (for spelling reference): {lobby}\n\n\
         Examine ONLY the attached screenshot carefully:\n\
         1. Extract EVERY visible VRChat floating nameplate / overhead username in the image (`visible_names`). Match exact spelling to the lobby list where clear, or transcribe what is readable.\n\
         2. Identify any nameplate that visibly shows an active speaking / microphone / voice icon, glowing talk outline, or active chatbox bubble (`talking_cues`).\n\
         3. Write a brief 1-sentence scene observation (`summary`). Do NOT guess names not visible in the screenshot.\n\n\
         Respond ONLY with valid JSON:\n\
         {{\"visible_names\":[\"Name1\",\"Name2\"],\"talking_cues\":[\"Name1\"],\"summary\":\"...\"}}",
        kws = matched_keywords.join(", "),
        snip = snippet.chars().take(120).collect::<String>(),
        lobby = lobby_hint,
    );

    let is_custom = settings
        .ai_provider
        .trim()
        .eq_ignore_ascii_case("custom_openai");
    let (raw_text, model_used) = if is_custom {
        let endpoint = settings.ai_custom_endpoint.trim();
        if endpoint.is_empty() {
            return Err("Custom AI endpoint URL is empty. Configure it in Settings -> AI Research.".to_string());
        }
        let model = if settings.ai_custom_model.trim().is_empty() {
            "gpt-4o-mini".to_string()
        } else {
            settings.ai_custom_model.trim().to_string()
        };
        let agent = build_ai_http_agent();
        let body = json!({
            "model": model,
            "temperature": 0.1,
            "messages": [
                { "role": "system", "content": "Extract VRChat nameplate usernames accurately. Reply with valid JSON only." },
                {
                    "role": "user",
                    "content": [
                        { "type": "text", "text": prompt },
                        { "type": "image_url", "image_url": { "url": format!("data:image/png;base64,{}", b64) } }
                    ]
                }
            ]
        });
        let mut req = agent.post(endpoint).header("Content-Type", "application/json");
        if !api_key.trim().is_empty() {
            req = req.header("Authorization", &format!("Bearer {}", api_key.trim()));
        }
        let mut resp = req
            .send_json(&body)
            .map_err(|e| format!("Vision AI network error: {}", e))?;
        let status = resp.status().as_u16();
        let raw = resp
            .body_mut()
            .read_to_string()
            .map_err(|e| format!("Vision AI read error: {}", e))?;
        if status >= 400 {
            return Err(format!("Vision AI HTTP {}: {}", status, raw.chars().take(200).collect::<String>()));
        }
        let val: Value = serde_json::from_str(&raw).map_err(|e| format!("Vision JSON parse: {}", e))?;
        let text = val
            .get("choices")
            .and_then(|c| c.as_array())
            .and_then(|a| a.first())
            .and_then(|c| c.get("message"))
            .and_then(|m| m.get("content"))
            .and_then(|t| t.as_str())
            .unwrap_or("")
            .to_string();
        (text, format!("custom:{}", model))
    } else {
        let key = api_key.trim();
        if key.is_empty() {
            return Err("No Gemini API key configured. Add your free Google AI Studio key in Settings -> AI Research.".to_string());
        }
        let model = if settings.ai_gemini_model.trim().is_empty() {
            "gemini-2.5-flash".to_string()
        } else {
            settings.ai_gemini_model.trim().to_string()
        };
        let agent = build_ai_http_agent();
        let url = format!(
            "https://generativelanguage.googleapis.com/v1beta/models/{}:generateContent?key={}",
            model, key
        );
        let body = json!({
            "contents": [{
                "parts": [
                    { "text": prompt },
                    { "inlineData": { "mimeType": "image/png", "data": b64 } }
                ]
            }],
            "generationConfig": {
                "temperature": 0.1,
                "maxOutputTokens": 700
            }
        });
        let mut resp = agent
            .post(&url)
            .header("Content-Type", "application/json")
            .send_json(&body)
            .map_err(|e| format!("Gemini Vision network error: {}", e))?;
        let status = resp.status().as_u16();
        let raw = resp
            .body_mut()
            .read_to_string()
            .map_err(|e| format!("Gemini Vision read error: {}", e))?;
        if status >= 400 {
            let err_msg = serde_json::from_str::<Value>(&raw)
                .ok()
                .and_then(|v| v.get("error")?.get("message")?.as_str().map(|s| s.to_string()))
                .unwrap_or_else(|| raw.chars().take(220).collect());
            return Err(format!("Gemini Vision HTTP {}: {}", status, err_msg));
        }
        let val: Value = serde_json::from_str(&raw).map_err(|e| format!("Gemini Vision JSON: {}", e))?;
        let mut combined = String::new();
        if let Some(parts) = val
            .get("candidates")
            .and_then(|c| c.as_array())
            .and_then(|a| a.first())
            .and_then(|c| c.get("content"))
            .and_then(|c| c.get("parts"))
            .and_then(|p| p.as_array())
        {
            for p in parts {
                if let Some(t) = p.get("text").and_then(|x| x.as_str()) {
                    if !combined.is_empty() {
                        combined.push('\n');
                    }
                    combined.push_str(t);
                }
            }
        }
        (combined, format!("gemini:{}", model))
    };

    let trimmed = raw_text.trim();
    let json_slice = if let (Some(s), Some(e)) = (trimmed.find('{'), trimmed.rfind('}')) {
        if e > s { &trimmed[s..=e] } else { trimmed }
    } else {
        trimmed
    };
    let mut visible_names = Vec::new();
    let mut talking_cues = Vec::new();
    let mut summary = String::new();
    if let Ok(v) = serde_json::from_str::<Value>(json_slice) {
        if let Some(arr) = v.get("visible_names").and_then(|x| x.as_array()) {
            for item in arr {
                if let Some(n) = item.as_str().map(|s| s.trim()).filter(|s| !s.is_empty()) {
                    if !visible_names.iter().any(|x: &String| x.eq_ignore_ascii_case(n)) {
                        visible_names.push(n.to_string());
                    }
                }
            }
        }
        if let Some(arr) = v.get("talking_cues").and_then(|x| x.as_array()) {
            for item in arr {
                if let Some(n) = item.as_str().map(|s| s.trim()).filter(|s| !s.is_empty()) {
                    if !talking_cues.iter().any(|x: &String| x.eq_ignore_ascii_case(n)) {
                        talking_cues.push(n.to_string());
                    }
                }
            }
        }
        summary = v
            .get("summary")
            .and_then(|x| x.as_str())
            .unwrap_or("")
            .trim()
            .to_string();
    } else {
        summary = trimmed.chars().take(240).collect();
    }
    Ok((visible_names, talking_cues, summary, model_used))
}

/// Smart Watchlist investigation: searches web + VRChat name occurrences + likely ban-evader leetspeak/variant branches.
pub fn investigate_watchlist_name_web(
    settings: &AppSettings,
    api_key: &str,
    username: &str,
    vrc_search_hits: &[String],
    local_variants: &[String],
) -> Result<AiIntelReport, String> {
    let dn = username.trim();
    if dn.is_empty() {
        return Err("Username cannot be empty".to_string());
    }
    let prompt = format!(
        "You are a VRChat trust & safety researcher helping check if \"{name}\" has multiple VRChat accounts, ban-evader name variations, or public web occurrences.\n\
         VRChat API User Search Hits: {vrc}\n\
         Local Encounter / DB Similar Names: {loc}\n\n\
         Tasks (use Google Search if enabled; do NOT invent facts):\n\
         1. Summarize any public web occurrences (VRChat lists, X/Twitter, Discord mentions, Booth, Reddit, Twitch/YouTube) tied to \"{name}\".\n\
         2. List likely ban-evader / leetspeak / numeric suffix branch patterns or matched VRChat variants seen in the data.\n\
         3. Give a verdict.\n\n\
         Respond ONLY with valid JSON:\n\
         {{\"verdict\":\"SAFE|SUSPICIOUS|POSSIBLE_ALT|REPEAT_OFFENDER_PATTERN|UNKNOWN\",\"summary\":\"2-3 sentence factual summary\",\"findings\":[\"finding 1\"],\"matched_variants\":[\"alt1\",\"alt2\"],\"sources\":[\"url or source\"]}}",
        name = dn,
        vrc = if vrc_search_hits.is_empty() {
            "None".to_string()
        } else {
            vrc_search_hits.join(", ")
        },
        loc = if local_variants.is_empty() {
            "None".to_string()
        } else {
            local_variants.join(", ")
        },
    );
    let (raw_text, mut grounding_sources, provider, model) =
        call_ai_endpoint(settings, api_key, &prompt)?;
    let (verdict, summary, findings, matched_variants, parsed_sources) =
        parse_structured_ai_json(&raw_text, "UNKNOWN");
    for s in parsed_sources {
        if !grounding_sources.iter().any(|x| x.eq_ignore_ascii_case(&s)) {
            grounding_sources.push(s);
        }
    }
    Ok(AiIntelReport {
        id: Uuid::new_v4().to_string(),
        report_type: "watchlist_web_lookup".to_string(),
        target_key: dn.to_ascii_lowercase(),
        target_label: dn.to_string(),
        provider,
        model,
        verdict,
        summary,
        findings,
        matched_variants,
        sources: grounding_sources,
        timestamp: chrono::Utc::now().timestamp_millis(),
    })
}

fn call_gemini_generate(
    api_key: &str,
    model: &str,
    prompt: &str,
    use_google_search: bool,
) -> Result<(String, Vec<String>), String> {
    let agent = build_ai_http_agent();
    let url = format!(
        "https://generativelanguage.googleapis.com/v1beta/models/{}:generateContent?key={}",
        model, api_key
    );

    let send_once = |with_search: bool| -> Result<(u16, String), String> {
        let body = if with_search {
            json!({
                "contents": [{
                    "parts": [{ "text": prompt }]
                }],
                "tools": [{ "google_search": {} }],
                "generationConfig": {
                    "temperature": 0.2,
                    "maxOutputTokens": 900
                }
            })
        } else {
            json!({
                "contents": [{
                    "parts": [{ "text": prompt }]
                }],
                "generationConfig": {
                    "temperature": 0.2,
                    "maxOutputTokens": 900
                }
            })
        };
        let mut resp = agent
            .post(&url)
            .header("Content-Type", "application/json")
            .send_json(&body)
            .map_err(|e| format!("Gemini network error: {}", e))?;
        let status = resp.status().as_u16();
        let text = resp
            .body_mut()
            .read_to_string()
            .map_err(|e| format!("Gemini read error: {}", e))?;
        Ok((status, text))
    };

    let (mut status, mut raw) = send_once(use_google_search)?;
    if status == 400 && use_google_search {
        // Fallback cleanly if model does not support google_search tool
        let (st2, raw2) = send_once(false)?;
        status = st2;
        raw = raw2;
    }

    if status >= 400 {
        let err_msg = serde_json::from_str::<Value>(&raw)
            .ok()
            .and_then(|v| v.get("error")?.get("message")?.as_str().map(|s| s.to_string()))
            .unwrap_or_else(|| raw.chars().take(220).collect());
        return Err(format!("Gemini HTTP {}: {}", status, err_msg));
    }

    let val: Value =
        serde_json::from_str(&raw).map_err(|e| format!("Gemini JSON parse error: {}", e))?;

    let mut combined_text = String::new();
    let mut sources: Vec<String> = Vec::new();
    if let Some(cand) = val.get("candidates").and_then(|c| c.as_array()).and_then(|a| a.first()) {
        if let Some(parts) = cand
            .get("content")
            .and_then(|c| c.get("parts"))
            .and_then(|p| p.as_array())
        {
            for p in parts {
                if let Some(t) = p.get("text").and_then(|x| x.as_str()) {
                    if !combined_text.is_empty() {
                        combined_text.push('\n');
                    }
                    combined_text.push_str(t);
                }
            }
        }
        // Extract Google Search Grounding web sources when present
        if let Some(chunks) = cand
            .get("groundingMetadata")
            .and_then(|g| g.get("groundingChunks"))
            .and_then(|c| c.as_array())
        {
            for ch in chunks {
                if let Some(web) = ch.get("web") {
                    let title = web.get("title").and_then(|x| x.as_str()).unwrap_or("");
                    let uri = web.get("uri").and_then(|x| x.as_str()).unwrap_or("");
                    if !uri.is_empty() {
                        let item = if title.is_empty() {
                            uri.to_string()
                        } else {
                            format!("{} ({})", title, uri)
                        };
                        if !sources.contains(&item) && sources.len() < 8 {
                            sources.push(item);
                        }
                    }
                }
            }
        }
    }

    if combined_text.trim().is_empty() {
        return Err("Gemini returned an empty response.".to_string());
    }
    Ok((combined_text, sources))
}

fn call_openai_compatible(
    endpoint: &str,
    api_key: &str,
    model: &str,
    prompt: &str,
) -> Result<String, String> {
    let agent = build_ai_http_agent();
    let body = json!({
        "model": model,
        "temperature": 0.2,
        "messages": [
            { "role": "system", "content": "You are a concise, factual VRChat safety researcher. Always reply with valid JSON." },
            { "role": "user", "content": prompt }
        ]
    });
    let mut req = agent
        .post(endpoint)
        .header("Content-Type", "application/json");
    if !api_key.is_empty() {
        req = req.header("Authorization", &format!("Bearer {}", api_key));
    }
    let mut resp = req
        .send_json(&body)
        .map_err(|e| format!("AI endpoint network error: {}", e))?;
    let status = resp.status().as_u16();
    let raw = resp
        .body_mut()
        .read_to_string()
        .map_err(|e| format!("AI endpoint read error: {}", e))?;
    if status >= 400 {
        return Err(format!(
            "AI endpoint HTTP {}: {}",
            status,
            raw.chars().take(200).collect::<String>()
        ));
    }
    let val: Value =
        serde_json::from_str(&raw).map_err(|e| format!("AI JSON parse error: {}", e))?;
    let text = val
        .get("choices")
        .and_then(|c| c.as_array())
        .and_then(|a| a.first())
        .and_then(|c| c.get("message"))
        .and_then(|m| m.get("content"))
        .and_then(|t| t.as_str())
        .unwrap_or("")
        .to_string();
    if text.trim().is_empty() {
        return Err("Custom AI endpoint returned an empty message.".to_string());
    }
    Ok(text)
}

/// Resiliently extracts structured JSON from an LLM response (handles ```json fences or raw prose).
pub fn parse_structured_ai_json(
    raw: &str,
    default_verdict: &str,
) -> (String, String, Vec<String>, Vec<String>, Vec<String>) {
    let trimmed = raw.trim();
    let json_slice = if let (Some(start), Some(end)) = (trimmed.find('{'), trimmed.rfind('}')) {
        if end > start {
            &trimmed[start..=end]
        } else {
            trimmed
        }
    } else {
        trimmed
    };

    if let Ok(v) = serde_json::from_str::<Value>(json_slice) {
        let verdict = v
            .get("verdict")
            .and_then(|x| x.as_str())
            .unwrap_or(default_verdict)
            .trim()
            .to_ascii_uppercase();
        let summary = v
            .get("summary")
            .and_then(|x| x.as_str())
            .unwrap_or("")
            .trim()
            .to_string();
        let findings = v
            .get("findings")
            .and_then(|x| x.as_array())
            .map(|arr| {
                arr.iter()
                    .filter_map(|e| e.as_str().map(|s| s.trim().to_string()))
                    .filter(|s| !s.is_empty())
                    .collect()
            })
            .unwrap_or_default();
        let variants = v
            .get("matched_variants")
            .and_then(|x| x.as_array())
            .map(|arr| {
                arr.iter()
                    .filter_map(|e| e.as_str().map(|s| s.trim().to_string()))
                    .filter(|s| !s.is_empty())
                    .collect()
            })
            .unwrap_or_default();
        let sources = v
            .get("sources")
            .and_then(|x| x.as_array())
            .map(|arr| {
                arr.iter()
                    .filter_map(|e| e.as_str().map(|s| s.trim().to_string()))
                    .filter(|s| !s.is_empty())
                    .collect()
            })
            .unwrap_or_default();
        return (
            if verdict.is_empty() {
                default_verdict.to_string()
            } else {
                verdict
            },
            if summary.is_empty() {
                trimmed.chars().take(320).collect()
            } else {
                summary
            },
            findings,
            variants,
            sources,
        );
    }

    // Fallback: plain-text response
    (
        default_verdict.to_string(),
        trimmed.chars().take(420).collect(),
        Vec::new(),
        Vec::new(),
        Vec::new(),
    )
}

pub const TRANSLATE_LANGUAGES: &[(&str, &str)] = &[
    ("en", "English (EN)"),
    ("ja", "Japanese (JA)"),
    ("es", "Spanish (ES)"),
    ("ko", "Korean (KO)"),
    ("de", "German (DE)"),
    ("fr", "French (FR)"),
    ("zh-CN", "Chinese Simplified (ZH)"),
    ("pt", "Portuguese (PT)"),
    ("ru", "Russian (RU)"),
    ("it", "Italian (IT)"),
];

/// Formats an original + translated message cleanly within VRChat's 144-char OSC chatbox limit.
pub fn format_dual_chatbox(original: &str, translated: &str, mode: &str) -> String {
    let orig = original.trim();
    let tr = translated.trim();
    if tr.is_empty() || tr.eq_ignore_ascii_case(orig) {
        return orig.chars().take(144).collect();
    }
    let combined = if mode == "only" {
        tr.to_string()
    } else {
        format!("{} ({})", orig, tr)
    };
    if combined.chars().count() <= 144 {
        combined
    } else if tr.chars().count() <= 144 {
        tr.to_string()
    } else {
        tr.chars().take(144).collect()
    }
}

/// Fast live translator (VRCT-style) supporting free Google Translate GTX (no API key needed)
/// or Gemini API when selected & configured. Returns `(translated_text, detected_source_lang)`.
pub fn translate_text(
    settings: &AppSettings,
    gemini_api_key: Option<&str>,
    text: &str,
    target_lang: &str,
) -> Result<(String, String), String> {
    let clean = text.trim();
    if clean.is_empty() {
        return Err("Empty text".to_string());
    }
    let tl = if target_lang.trim().is_empty() {
        "en"
    } else {
        target_lang.trim()
    };

    if settings.chatbox.translate_engine == "gemini" {
        if let Some(key) = gemini_api_key.filter(|k| !k.trim().is_empty()) {
            let model = if settings.ai_gemini_model.trim().is_empty() {
                "gemini-2.5-flash"
            } else {
                settings.ai_gemini_model.trim()
            };
            let prompt = format!(
                "Translate the following VRChat chat/voice message naturally into language code '{}'. \
                 If it is already in '{}', return the exact original text. Reply ONLY with the translation, no quotes or commentary:\n{}",
                tl, tl, clean
            );
            if let Ok((out, _)) = call_gemini_generate(key.trim(), model, &prompt, false) {
                let tr = out.trim().trim_matches('"').to_string();
                if !tr.is_empty() {
                    return Ok((tr, "auto".to_string()));
                }
            }
        }
    }

    // Default: ultra-fast free GTX translate endpoint (works out of the box with zero keys)
    let encoded = crate::vrc_api::encode_uri_component(clean);
    let url = format!(
        "https://translate.googleapis.com/translate_a/single?client=gtx&sl=auto&tl={}&dt=t&q={}",
        crate::vrc_api::encode_uri_component(tl),
        encoded
    );
    let agent = build_ai_http_agent();
    let mut resp = agent
        .get(&url)
        .call()
        .map_err(|e| format!("Translate network error: {}", e))?;
    if resp.status().as_u16() >= 300 {
        return Err(format!("Translate HTTP {}", resp.status().as_u16()));
    }
    let body = resp
        .body_mut()
        .read_to_string()
        .map_err(|e| format!("Translate read error: {}", e))?;
    parse_gtx_translate_json(&body)
}

pub fn parse_gtx_translate_json(raw: &str) -> Result<(String, String), String> {
    let val: Value =
        serde_json::from_str(raw).map_err(|e| format!("Translate JSON parse error: {}", e))?;
    let mut out = String::new();
    if let Some(arr) = val.get(0).and_then(|v| v.as_array()) {
        for seg in arr {
            if let Some(part) = seg.get(0).and_then(|s| s.as_str()) {
                out.push_str(part);
            }
        }
    }
    let src_lang = val
        .get(2)
        .and_then(|v| v.as_str())
        .unwrap_or("auto")
        .to_string();
    let trimmed = out.trim().to_string();
    if trimmed.is_empty() {
        return Err("Empty translation result".to_string());
    }
    Ok((trimmed, src_lang))
}
