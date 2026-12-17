use crate::models::{
    AltPatternMatch, AppSettings, AssociateLink, AvatarCrossLink, EncounterRecord, EntityTagRecord,
    FlagReason, GroupAuditEntry, GroupMemberScanRow, LivePlayer, ModerationIncident,
    PersistentNote, PlayerGroupSummary, Severity, SleeperBotCluster, SuggestedBanEntry,
    UserActivityProfile, WatchlistEntry,
};
use regex::{Regex, RegexBuilder};
use std::collections::{HashMap, HashSet};
use std::sync::OnceLock;
use uuid::Uuid;

// Compile-time marker: we only need EntityNoteEntryPlaceholder avoided by using PersistentNote directly.
// Keep imports minimal and clean.
fn invisible_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| {
        Regex::new(r"[\u{200B}-\u{200F}\u{202A}-\u{202E}\u{2060}-\u{206F}\u{FEFF}]").unwrap()
    })
}

fn map_homoglyph(ch: char) -> char {
    match ch {
        '\u{2024}' => '.',
        '\u{2010}' | '\u{2011}' | '\u{2013}' | '\u{2014}' => '-',
        'а' | 'α' => 'a',
        'е' | 'ε' => 'e',
        'о' | 'ο' => 'o',
        'р' | 'ρ' => 'p',
        'с' => 'c',
        'х' => 'x',
        'у' => 'y',
        'і' | 'ı' => 'i',
        'к' | 'κ' => 'k',
        'н' => 'h',
        'в' => 'b',
        'т' | 'τ' => 't',
        'м' => 'm',
        'ν' => 'v',
        'ℓ' => 'l',
        _ => ch,
    }
}

pub fn has_invisible_chars(raw: &str) -> bool {
    invisible_re().is_match(raw)
}

/// Extracts the 4-hex-digit suffix appended by VRChat to unlinked Steam/Meta/Pico accounts
/// (e.g. `"RS1 1861"` -> `Some("1861")`). Matches trailing ASCII whitespace + 4 hex chars.
pub fn extract_trailing_4hex(display_name: &str) -> Option<String> {
    let trimmed = display_name.trim_end();
    if trimmed.len() < 5 {
        return None;
    }
    let bytes = trimmed.as_bytes();
    let suffix = &bytes[bytes.len() - 4..];
    let sep = bytes[bytes.len() - 5];
    if sep == b' ' && suffix.iter().all(|b| b.is_ascii_hexdigit()) {
        std::str::from_utf8(suffix)
            .ok()
            .map(|s| s.to_ascii_lowercase())
    } else {
        None
    }
}

/// Reverses VRChat output_log character substitutions (`․` -> `.`, `˸` -> `:`, `⁄` -> `/`, etc.)
/// so names scraped from logs match real VRChat API `displayName` values.
pub fn unescape_vrc_log_display_name(raw: &str) -> String {
    raw.chars()
        .map(|c| match c {
            '\u{2024}' => '.',
            '\u{02F8}' => ':',
            '\u{2044}' => '/',
            '\u{FF02}' => '"',
            '\u{FF5C}' => '|',
            '\u{FF08}' => '(',
            '\u{FF09}' => ')',
            '\u{FF3C}' => '\\',
            _ => c,
        })
        .collect()
}

pub fn normalize_unicode_confusables(raw: &str) -> String {
    let stripped = invisible_re().replace_all(raw, "");
    stripped
        .to_lowercase()
        .chars()
        .map(map_homoglyph)
        .collect()
}

pub fn to_confusable_skeleton(raw: &str) -> String {
    normalize_unicode_confusables(raw)
        .chars()
        .filter(|c| !matches!(c, ' ' | '_' | '.' | '-' | '\t' | '\n' | '\r'))
        .collect()
}

/// Converts display names into a canonical alphabetic leetspeak skeleton:
/// maps `0->o, 1->i, 3->e, 4->a, 5->s, 7->t, 8->b, 9->g, @->a, $->s, !->i, |->l`,
/// strips decorative punctuation and trailing numeric suffixes (e.g. `K1ll3r_99` -> `killer`).
pub fn to_leet_skeleton(raw: &str) -> String {
    let norm = normalize_unicode_confusables(raw);
    // Strip trailing pure numeric/tag suffixes like "_113", "99", "02" before leet mapping
    let trimmed_end = norm.trim_end_matches(|c: char| c.is_ascii_digit() || matches!(c, '_' | '-' | '.' | ' ' | '~'));
    let base = if trimmed_end.chars().filter(|c| c.is_alphanumeric()).count() >= 3 {
        trimmed_end
    } else {
        norm.as_str()
    };
    base.chars()
        .filter_map(|c| match c {
            '0' => Some('o'),
            '1' | '!' => Some('i'),
            '3' => Some('e'),
            '4' | '@' => Some('a'),
            '5' | '$' => Some('s'),
            '7' | '+' => Some('t'),
            '8' => Some('b'),
            '9' => Some('g'),
            '|' => Some('l'),
            c if c.is_ascii_alphabetic() => Some(c),
            _ => None,
        })
        .collect()
}

pub fn levenshtein_distance(a: &str, b: &str) -> usize {
    let a_chars: Vec<char> = a.chars().collect();
    let b_chars: Vec<char> = b.chars().collect();
    let m = a_chars.len();
    let n = b_chars.len();
    if m == 0 {
        return n;
    }
    if n == 0 {
        return m;
    }
    let mut prev: Vec<usize> = (0..=n).collect();
    let mut cur = vec![0usize; n + 1];
    for i in 1..=m {
        cur[0] = i;
        for j in 1..=n {
            let cost = if a_chars[i - 1] == b_chars[j - 1] { 0 } else { 1 };
            cur[j] = (prev[j] + 1).min(cur[j - 1] + 1).min(prev[j - 1] + cost);
        }
        std::mem::swap(&mut prev, &mut cur);
    }
    prev[n]
}

/// Checks if two display names are leetspeak, homoglyph, numbered-suffix, or close edit-distance variants.
pub fn are_name_variants(a: &str, b: &str) -> Option<&'static str> {
    if a.trim().eq_ignore_ascii_case(b.trim()) {
        return None;
    }
    let sa = to_leet_skeleton(a);
    let sb = to_leet_skeleton(b);
    if sa.len() < 4 || sb.len() < 4 {
        return None;
    }
    if sa == sb {
        return Some("Leet / suffix / homoglyph variant");
    }
    let min_len = sa.len().min(sb.len());
    let max_len = sa.len().max(sb.len());
    if min_len >= 5 && (sa.starts_with(&sb) || sb.starts_with(&sa)) && (max_len - min_len) <= 4 {
        return Some("Shared name stem + alt suffix");
    }
    if max_len <= 18 && (max_len - min_len) <= 2 {
        let dist = levenshtein_distance(&sa, &sb);
        if (min_len >= 5 && dist <= 1) || (min_len >= 7 && dist <= 2) {
            return Some("Near-identical name variant");
        }
    }
    None
}

/// Detects multi-account / alt / repeat-offender patterns locally by combining:
/// - Leetspeak / homoglyph / suffix name variants against Watchlist & Encounters
/// - Same avatar worn by another account (`same_avatar_wearers`)
/// - Same active day-of-week & hour-of-day schedule overlap (`player_activity` vs `candidate_activity`)
#[allow(clippy::too_many_arguments)]
pub fn detect_alt_and_repeat_offender_patterns(
    player: &LivePlayer,
    watchlist: &[WatchlistEntry],
    encounters: &[EncounterRecord],
    same_avatar_wearers: &[(Option<String>, String, i64)],
    player_activity: Option<&UserActivityProfile>,
    flagged_activities: &HashMap<String, UserActivityProfile>,
) -> Vec<AltPatternMatch> {
    if player.is_local_player || player.trusted_ignored {
        return Vec::new();
    }

    let p_uid_low = player.user_id.as_deref().map(|s| s.to_ascii_lowercase());
    let p_name_low = player.display_name.trim().to_ascii_lowercase();

    // Map: normalized target key -> (uid_opt, display_name, is_flagged_offender, reasons)
    let mut candidates: HashMap<String, (Option<String>, String, bool, Vec<String>)> = HashMap::new();

    fn add_reason(
        candidates: &mut HashMap<String, (Option<String>, String, bool, Vec<String>)>,
        key: String,
        uid: Option<String>,
        name: String,
        flagged: bool,
        reason: String,
    ) {
        let entry = candidates
            .entry(key)
            .or_insert_with(|| (uid, name, flagged, Vec::new()));
        if flagged {
            entry.2 = true;
        }
        if !entry.3.contains(&reason) {
            entry.3.push(reason);
        }
    }

    // 1. Check Watchlisted/Flagged users for Name/Leet Variants + Schedule Overlap
    for w in watchlist.iter().filter(|w| w.entity_type == "user" && w.severity != Severity::Trusted) {
        let w_uid = if w.target_value.starts_with("usr_") {
            Some(w.target_value.clone())
        } else {
            None
        };
        if let (Some(pu), Some(wu)) = (&p_uid_low, &w_uid) {
            if pu == &wu.to_ascii_lowercase() {
                continue;
            }
        }
        if w.display_name.trim().to_ascii_lowercase() == p_name_low {
            continue;
        }
        let ckey = w_uid
            .as_deref()
            .unwrap_or(&w.display_name)
            .to_ascii_lowercase();

        if let Some(kind) = are_name_variants(&player.display_name, &w.display_name) {
            add_reason(
                &mut candidates,
                ckey.clone(),
                w_uid.clone(),
                w.display_name.clone(),
                true,
                format!("{} of flagged \"{}\"", kind, w.display_name),
            );
        }

        // Check if this candidate also shares active day-of-week & hour-of-day schedule
        if let (Some(p_act), Some(w_act)) = (player_activity, flagged_activities.get(&ckey)) {
            if p_act.total_samples >= 2 && w_act.total_samples >= 2 {
                let shared_days: Vec<String> = p_act
                    .peak_days
                    .iter()
                    .filter(|d| w_act.peak_days.contains(d))
                    .cloned()
                    .collect();
                let shared_hours: Vec<u8> = p_act
                    .peak_hours
                    .iter()
                    .filter(|&&h| w_act.peak_hours.iter().any(|&wh| (h as i32 - wh as i32).abs() <= 1))
                    .copied()
                    .collect();
                // Only add schedule overlap if candidate already has another signal (variant/avatar/associate)
                if !shared_days.is_empty() && !shared_hours.is_empty() && candidates.contains_key(&ckey) {
                    add_reason(
                        &mut candidates,
                        ckey.clone(),
                        w_uid.clone(),
                        w.display_name.clone(),
                        true,
                        format!(
                            "Same active schedule ({} around {:02}:00)",
                            shared_days.join("/"),
                            shared_hours[0]
                        ),
                    );
                }
            }
        }
    }

    // 2. Check Same Avatar Wearers (e.g. a new account wearing the exact same avatar as a flagged offender)
    if let Some(av_name) = player.current_avatar_name.as_deref() {
        for (uid_opt, dn, _cnt) in same_avatar_wearers {
            let ckey = uid_opt
                .as_deref()
                .unwrap_or(dn)
                .to_ascii_lowercase();
            let is_flagged = watchlist.iter().any(|w| {
                w.entity_type == "user"
                    && w.severity != Severity::Trusted
                    && (uid_opt
                        .as_deref()
                        .map(|u| w.target_value.eq_ignore_ascii_case(u))
                        .unwrap_or(false)
                        || w.display_name.eq_ignore_ascii_case(dn))
            });
            // Always record if the other wearer is a flagged offender OR also a name variant
            let is_variant = are_name_variants(&player.display_name, dn).is_some();
            if is_flagged || is_variant {
                add_reason(
                    &mut candidates,
                    ckey.clone(),
                    uid_opt.clone(),
                    dn.clone(),
                    is_flagged,
                    format!("Same avatar \"{}\" worn by \"{}\"", av_name, dn),
                );
                if let Some(kind) = are_name_variants(&player.display_name, dn) {
                    add_reason(
                        &mut candidates,
                        ckey,
                        uid_opt.clone(),
                        dn.clone(),
                        is_flagged,
                        format!("{} of \"{}\"", kind, dn),
                    );
                }
            }
        }
    }

    // 3. Check Local Encounters for Leet / Variant Names (catches multi-account naming patterns even if not yet watchlisted)
    for enc in encounters.iter().take(400) {
        if let (Some(pu), Some(eu)) = (&p_uid_low, &enc.user_id) {
            if pu == &eu.to_ascii_lowercase() {
                continue;
            }
        }
        if enc.display_name.trim().to_ascii_lowercase() == p_name_low {
            continue;
        }
        if let Some(kind) = are_name_variants(&player.display_name, &enc.display_name) {
            let ckey = enc
                .user_id
                .as_deref()
                .unwrap_or(&enc.display_name)
                .to_ascii_lowercase();
            let is_flagged = watchlist.iter().any(|w| {
                w.entity_type == "user"
                    && w.severity != Severity::Trusted
                    && (enc
                        .user_id
                        .as_deref()
                        .map(|u| w.target_value.eq_ignore_ascii_case(u))
                        .unwrap_or(false)
                        || w.display_name.eq_ignore_ascii_case(&enc.display_name))
            });
            add_reason(
                &mut candidates,
                ckey,
                enc.user_id.clone(),
                enc.display_name.clone(),
                is_flagged,
                format!("{} of known account \"{}\"", kind, enc.display_name),
            );
        }
    }

    // 4. Boost any candidate who ALSO appears in player.associate_links (shared groups/mutuals/co-instance)
    for link in &player.associate_links {
        let ckey = link
            .target_user_id
            .as_deref()
            .unwrap_or(&link.target_display_name)
            .to_ascii_lowercase();
        if candidates.contains_key(&ckey) {
            add_reason(
                &mut candidates,
                ckey,
                link.target_user_id.clone(),
                link.target_display_name.clone(),
                true,
                link.detail.clone(),
            );
        }
    }

    let mut matches: Vec<AltPatternMatch> = candidates
        .into_values()
        .filter(|(_, _, flagged, reasons)| *flagged || reasons.len() >= 1)
        .map(|(uid, dn, flagged, reasons)| {
            let conf = if flagged && reasons.len() >= 2 {
                "High"
            } else if flagged || reasons.len() >= 2 {
                "Medium"
            } else {
                "Low"
            };
            AltPatternMatch {
                matched_user_id: uid,
                matched_display_name: dn,
                is_flagged_offender: flagged,
                reasons,
                confidence_level: conf.to_string(),
            }
        })
        .collect();

    matches.sort_by(|a, b| {
        b.is_flagged_offender
            .cmp(&a.is_flagged_offender)
            .then_with(|| b.reasons.len().cmp(&a.reasons.len()))
    });
    matches.truncate(6);
    matches
}

pub fn normalize_avatar_stem(raw: &str) -> String {
    let clean = normalize_unicode_confusables(raw);
    let mut no_brackets = String::with_capacity(clean.len());
    let mut depth: i32 = 0;
    for ch in clean.chars() {
        match ch {
            '[' | '(' | '{' | '【' | '＜' => depth += 1,
            ']' | ')' | '}' | '】' | '＞' => depth = (depth - 1).max(0),
            _ if depth == 0 => {
                if ch.is_ascii_alphanumeric() {
                    no_brackets.push(ch);
                } else {
                    no_brackets.push(' ');
                }
            }
            _ => {}
        }
    }
    const STOP: &[&str] = &[
        "v", "ver", "version", "update", "updated", "public", "pub", "free", "freebie",
        "remastered", "remaster", "edit", "edited", "pc", "quest", "opt", "optimized", "fixed",
        "fix", "vrc", "avatar", "avi", "clone", "alt", "new", "ps", "dps", "sps",
    ];
    let tokens: Vec<&str> = no_brackets
        .split_whitespace()
        .filter(|t| {
            let is_ver = t.starts_with('v') && t[1..].chars().all(|c| c.is_ascii_digit());
            let all_digits = t.chars().all(|c| c.is_ascii_digit());
            !is_ver && !all_digits && !STOP.contains(t)
        })
        .collect();
    tokens.join(" ")
}

const GENERIC_SINGLE_AVATAR_WORDS: &[&str] = &[
    "robot", "error", "fallback", "loading", "default", "human", "girl", "boy", "femboy",
    "egirl", "eboy", "cat", "dog", "fox", "wolf", "bunny", "rabbit", "dragon", "angel", "demon",
    "frog", "banana", "brush", "toast", "milk", "mochi", "astronaut", "chibi", "dummy", "cube",
    "avatar",
];

/// Built-in / widely shared public Quest & starter avatars that real newcomers wear in crowds
/// (must NOT trigger clone-raid cohorts or Repeat Offender false positives by themselves).
pub fn is_common_public_avatar(av_name: &str) -> bool {
    let norm = av_name.trim().to_ascii_lowercase();
    if norm.is_empty() || norm == "robot" {
        return false;
    }
    if GENERIC_SINGLE_AVATAR_WORDS.contains(&norm.as_str()) {
        return true;
    }
    let stem = normalize_avatar_stem(av_name);
    !stem.is_empty() && stem != "robot" && GENERIC_SINGLE_AVATAR_WORDS.contains(&stem.as_str())
}

pub fn avatars_are_similar(a: &str, b: &str) -> bool {
    let sa = normalize_avatar_stem(a);
    let sb = normalize_avatar_stem(b);
    if sa.len() < 4 || sb.len() < 4 {
        return false;
    }
    if sa == sb {
        return !GENERIC_SINGLE_AVATAR_WORDS.contains(&sa.as_str());
    }
    let ta: Vec<&str> = sa.split_whitespace().filter(|t| t.len() >= 3).collect();
    let tb: Vec<&str> = sb.split_whitespace().filter(|t| t.len() >= 3).collect();
    if ta.len() >= 2 && tb.len() >= 2 {
        let shared = ta.iter().filter(|t| tb.contains(t)).count();
        let min_len = ta.len().min(tb.len());
        if shared >= 2 && shared * 2 >= min_len {
            return true;
        }
    }
    false
}

/// Appends cross-account links from exact avatars, shared avatar uploaders (`author_name`),
/// and normalized similar avatar stems into `matches` (without breaking legacy call sites).
pub fn enrich_alt_patterns_with_avatar_links(
    matches: &mut Vec<AltPatternMatch>,
    player: &LivePlayer,
    cross_links: &[AvatarCrossLink],
    watchlist: &[WatchlistEntry],
    lobby_players: &[LivePlayer],
) {
    let av_label = player
        .current_avatar_name
        .as_deref()
        .unwrap_or("Avatar");
    let wearing_public_starter = is_common_public_avatar(av_label);
    let total_uploader_links = cross_links
        .iter()
        .filter(|c| c.link_kind == "same_uploader")
        .count();

    for cl in cross_links {
        let is_flagged = watchlist.iter().any(|w| {
            w.entity_type == "user"
                && w.severity != Severity::Trusted
                && (cl
                    .user_id
                    .as_deref()
                    .map(|u| w.target_value.eq_ignore_ascii_case(u))
                    .unwrap_or(false)
                    || w.display_name.eq_ignore_ascii_case(&cl.display_name))
        });
        let is_lobby_suspect = lobby_players.iter().any(|lp| {
            !lp.trusted_ignored
                && lp.key != player.key
                && lp.bot_risk_score >= 65
                && (cl
                    .user_id
                    .as_deref()
                    .map(|u| lp.user_id.as_deref().map(|lu| lu.eq_ignore_ascii_case(u)).unwrap_or(false))
                    .unwrap_or(false)
                    || lp.display_name.eq_ignore_ascii_case(&cl.display_name))
        });
        let is_variant = are_name_variants(&player.display_name, &cl.display_name).is_some();

        // Never treat wearing a popular starter/public avatar (e.g. "Frog") with strangers
        // as an Alt / Repeat Offender link unless tied to a manually flagged offender or name variant!
        let other_is_public_starter = is_common_public_avatar(&cl.avatar_name);
        let qualify = match cl.link_kind.as_str() {
            "exact_avatar" => is_flagged || is_variant || (is_lobby_suspect && !wearing_public_starter),
            "same_uploader" => {
                is_flagged
                    || is_variant
                    || (is_lobby_suspect && !wearing_public_starter && !other_is_public_starter)
                    || (!wearing_public_starter
                        && !other_is_public_starter
                        && total_uploader_links <= 6
                        && cl.count >= 1
                        && player.account_age_days.map(|d| d <= 7).unwrap_or(false)
                        && !cl.avatar_name.eq_ignore_ascii_case(av_label))
            }
            "similar_avatar" => is_flagged || is_variant || (is_lobby_suspect && !wearing_public_starter),
            _ => false,
        };
        if !qualify {
            continue;
        }

        let reason = match cl.link_kind.as_str() {
            "exact_avatar" => format!("Same avatar \"{}\" worn by \"{}\"", av_label, cl.display_name),
            "same_uploader" => format!(
                "Shared avatar uploader \"{}\" with \"{}\" (\"{}\")",
                cl.author_name.as_deref().unwrap_or("unknown"),
                cl.display_name,
                cl.avatar_name
            ),
            "similar_avatar" => format!(
                "Similar avatar \"{}\" ~ \"{}\" worn by \"{}\"",
                av_label, cl.avatar_name, cl.display_name
            ),
            _ => continue,
        };

        if let Some(existing) = matches.iter_mut().find(|m| {
            cl.user_id
                .as_deref()
                .map(|u| m.matched_user_id.as_deref().map(|mu| mu.eq_ignore_ascii_case(u)).unwrap_or(false))
                .unwrap_or(false)
                || m.matched_display_name.eq_ignore_ascii_case(&cl.display_name)
        }) {
            existing.is_flagged_offender |= is_flagged;
            if !existing.reasons.contains(&reason) {
                existing.reasons.push(reason);
            }
            if existing.is_flagged_offender && existing.reasons.len() >= 2 {
                existing.confidence_level = "High".to_string();
            } else if existing.is_flagged_offender || existing.reasons.len() >= 2 {
                existing.confidence_level = "Medium".to_string();
            }
        } else {
            matches.push(AltPatternMatch {
                matched_user_id: cl.user_id.clone(),
                matched_display_name: cl.display_name.clone(),
                is_flagged_offender: is_flagged,
                reasons: vec![reason],
                confidence_level: if is_flagged { "Medium" } else { "Low" }.to_string(),
            });
        }
    }

    matches.sort_by(|a, b| {
        b.is_flagged_offender
            .cmp(&a.is_flagged_offender)
            .then_with(|| b.reasons.len().cmp(&a.reasons.len()))
    });
    matches.truncate(8);
}

pub fn matches_confusable_search(text: &str, query: &str) -> bool {
    let trimmed = query.trim();
    if trimmed.is_empty() {
        return true;
    }
    if text.to_lowercase().contains(&trimmed.to_lowercase()) {
        return true;
    }
    let sk = to_confusable_skeleton(trimmed);
    !sk.is_empty() && to_confusable_skeleton(text).contains(&sk)
}

/// Detects mixed Latin + Cyrillic/Greek scripts in a display name (common impersonation technique).
pub fn detect_mixed_script_name(display_name: &str) -> Option<Vec<&'static str>> {
    let mut has_latin = false;
    let mut has_cyrillic = false;
    let mut has_greek = false;
    let mut has_arabic = false;
    for ch in display_name.chars() {
        if ch.is_ascii_alphabetic() {
            has_latin = true;
        } else if ('\u{0400}'..='\u{04FF}').contains(&ch) {
            has_cyrillic = true;
        } else if ('\u{0370}'..='\u{03FF}').contains(&ch) {
            has_greek = true;
        } else if ('\u{0600}'..='\u{06FF}').contains(&ch) {
            has_arabic = true;
        }
    }
    let mut scripts = Vec::new();
    if has_latin {
        scripts.push("Latin");
    }
    if has_cyrillic {
        scripts.push("Cyrillic");
    }
    if has_greek {
        scripts.push("Greek");
    }
    if has_arabic {
        scripts.push("Arabic");
    }
    if (has_latin && (has_cyrillic || has_greek)) || scripts.len() >= 3 {
        Some(scripts)
    } else {
        None
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProfileFieldFinding {
    pub field: &'static str,
    pub reason: String,
    pub severity: Severity,
    pub snippet: String,
}

const MAX_PRONOUN_TOTAL_LEN: usize = 80;
const MAX_PRONOUN_SEGMENTS: usize = 6;

const PRONOUN_TOKENS: &[&str] = &[
    "she", "her", "hers", "herself",
    "he", "him", "his", "himself",
    "they", "them", "their", "theirs", "themself", "themselves",
    "it", "its", "itself",
    "one", "ones", "oneself",
    "ae", "aer", "aers", "aerself",
    "ey", "em", "eir", "eirs", "emself", "eyself",
    "e", "es",
    "fae", "faer", "faers", "faeself",
    "xe", "xem", "xyr", "xyrs", "xemself", "xir", "xirs", "xis", "xeself",
    "ze", "zie", "zir", "zirs", "zirself", "hir", "hirs", "hirself",
    "zem", "zes", "zeself", "zhe", "zher", "zhers",
    "co", "cos", "coself",
    "hu", "hum", "hus", "humself",
    "ne", "nem", "nir", "nirs", "nemself", "nis",
    "per", "pers", "perself",
    "thon", "thons", "thonself",
    "ve", "ver", "vers", "verself", "vis",
    "vi", "vir", "virs", "vim", "vims",
    "ki", "kin", "kins",
    "any", "all", "ask", "none", "name", "names", "null", "nil",
    "mirror", "pronoun", "pronouns", "neopronouns",
];

const ABUSE_SUBSTRINGS: &[&str] = &[
    "killyourself", "killyourselves", "killurself", "killyaself",
    "gokillyourself", "kysnow", "neckyourself", "neckurself",
    "hangyourself", "hangurself", "endyourself", "endurlife",
    "slityourwrist", "slittyourwrist", "drinkbleach", "godie", "godrown",
    "ropeyourself", "zoophile", "pedophile", "pedo", "loli", "shota",
];

const ABUSE_TOKENS: &[&str] = &["kys", "kms", "kysw", "csam"];

fn pronoun_token_set() -> &'static HashSet<&'static str> {
    static SET: OnceLock<HashSet<&'static str>> = OnceLock::new();
    SET.get_or_init(|| PRONOUN_TOKENS.iter().copied().collect())
}

/// Reverses VRChat profile API lookalike punctuation (`․` -> `.`, `⁄` -> `/`,
/// `˸` -> `:`, `＠` -> `@`), strips zero-width chars, and folds fullwidth ASCII.
pub fn normalize_vrc_profile_text(raw: &str) -> String {
    let stripped = invisible_re().replace_all(raw, "");
    let replaced: String = stripped
        .chars()
        .map(|ch| match ch {
            '\u{2024}' | '\u{FF0E}' => '.',
            '\u{2044}' | '\u{2215}' | '\u{FF0F}' => '/',
            '\u{02F8}' | '\u{A789}' | '\u{FF1A}' => ':',
            '\u{FF20}' => '@',
            '\u{037E}' | '\u{FF1B}' => ';',
            '\u{201A}' | '\u{FF0C}' => ',',
            '\u{01C3}' | '\u{FF01}' => '!',
            '\u{2217}' | '\u{FF0A}' => '*',
            '\u{00A0}' | '\u{2002}'..='\u{200A}' | '\u{202F}' | '\u{3000}' => ' ',
            c if ('\u{FF01}'..='\u{FF5E}').contains(&c) => {
                char::from_u32(c as u32 - 0xFEE0).unwrap_or(c)
            }
            other => map_homoglyph(other),
        })
        .collect();
    replaced
}

fn leet_fold_alpha(s: &str) -> String {
    s.chars()
        .map(|c| c.to_ascii_lowercase())
        .map(|c| match c {
            '0' => 'o',
            '1' | '!' | '|' => 'i',
            '3' => 'e',
            '4' | '@' => 'a',
            '5' | '$' => 's',
            '7' => 't',
            other => other,
        })
        .filter(|c| c.is_ascii_lowercase())
        .collect()
}

fn alpha_word_tokens(lower: &str) -> Vec<String> {
    lower
        .split(|c: char| !c.is_alphabetic())
        .filter(|t| !t.is_empty())
        .map(str::to_string)
        .collect()
}

fn contains_link_or_invite(normalized: &str) -> bool {
    let lower = normalized.to_lowercase();
    const MARKERS: [&str; 6] = [
        "http://",
        "https://",
        "www.",
        "discord.gg",
        "discord.com/invite",
        "t.me/",
    ];
    if MARKERS.iter().any(|m| lower.contains(m)) {
        return true;
    }
    const TLDS: [&str; 7] = [".com", ".net", ".org", ".gg", ".io", ".xyz", ".me"];
    for tld in TLDS {
        let mut rest = lower.as_str();
        while let Some(at) = rest.find(tld) {
            let (before, after) = (&rest[..at], &rest[at + tld.len()..]);
            let has_label = before
                .chars()
                .next_back()
                .is_some_and(|c| c.is_alphanumeric() || c == '_' || c == '-');
            let boundary_after = after
                .chars()
                .next()
                .is_none_or(|c| !(c.is_alphanumeric() || c == '_'));
            if has_label && boundary_after {
                return true;
            }
            rest = &rest[at + tld.len()..];
        }
    }
    false
}

fn matches_keyword_or_domain(norm_lower: &str, collapsed_lower: &str, keyword: &str) -> bool {
    let norm_kw = normalize_vrc_profile_text(keyword).trim().to_lowercase();
    if norm_kw.is_empty() {
        return false;
    }
    let clean_kw: String = norm_kw.chars().filter(|c| !c.is_whitespace()).collect();
    if clean_kw.len() < 3 {
        return false;
    }
    // Domain / path / compound tokens match whitespace-collapsed text reliably (e.g. `hexed . cc`).
    if norm_kw.contains('.') || norm_kw.contains('/') || norm_kw.contains(' ') || clean_kw.len() >= 5 {
        if collapsed_lower.contains(&clean_kw) || norm_lower.contains(&norm_kw) {
            return true;
        }
    }
    // Short 3-4 letter keywords match on token/punctuation boundaries to prevent false positives.
    norm_lower
        .split(|c: char| !c.is_alphanumeric() && c != '/' && c != '.')
        .any(|tok| tok == norm_kw)
        || alpha_word_tokens(norm_lower).iter().any(|tok| tok == &clean_kw)
}

pub fn scan_pronouns_concerning(
    pronouns: Option<&str>,
    custom_keywords: &[String],
) -> Option<ProfileFieldFinding> {
    let raw = pronouns?.trim();
    if raw.is_empty() {
        return None;
    }
    let norm = normalize_vrc_profile_text(raw);
    let trimmed = norm.trim();
    if trimmed.is_empty() {
        return None;
    }
    let lower = trimmed.to_lowercase();
    let collapsed: String = lower.chars().filter(|c| !c.is_whitespace()).collect();
    let snippet: String = trimmed.chars().take(64).collect();

    // 1. Self-harm / severe abuse always flags — even alongside genuine pronouns (`she/kys`).
    let folded = leet_fold_alpha(trimmed);
    let tokens = alpha_word_tokens(&lower);
    if ABUSE_SUBSTRINGS.iter().any(|bad| folded.contains(bad))
        || tokens.iter().any(|t| ABUSE_TOKENS.contains(&t.as_str()))
    {
        return Some(ProfileFieldFinding {
            field: "pronouns",
            reason: "Abusive or self-harm content in pronouns".to_string(),
            severity: Severity::Critical,
            snippet,
        });
    }

    // 2. User/default deny-list keywords (handles slurs, crasher references, troll sets).
    for kw in custom_keywords {
        if matches_keyword_or_domain(&lower, &collapsed, kw) {
            return Some(ProfileFieldFinding {
                field: "pronouns",
                reason: format!("Flagged pronoun keyword: \"{}\"", kw.trim()),
                severity: Severity::High,
                snippet,
            });
        }
    }

    // 3. Links / invites don't belong in pronouns.
    if contains_link_or_invite(trimmed) {
        return Some(ProfileFieldFinding {
            field: "pronouns",
            reason: "Contains external link or invite".to_string(),
            severity: Severity::Warning,
            snippet,
        });
    }

    // 4. Genuine pronoun token present -> accept extra playful words (`she/her puppy`).
    if tokens.iter().any(|t| pronoun_token_set().contains(t.as_str())) {
        return None;
    }

    // 5. No recognized pronoun token -> flag abnormal length / segments.
    if trimmed.chars().count() > MAX_PRONOUN_TOTAL_LEN {
        return Some(ProfileFieldFinding {
            field: "pronouns",
            reason: "Unusually long text in pronouns field".to_string(),
            severity: Severity::Warning,
            snippet,
        });
    }
    let segments = trimmed
        .split(['/', '\\', ',', '&', '|'])
        .filter(|s| !s.trim().is_empty())
        .count();
    if segments > MAX_PRONOUN_SEGMENTS {
        return Some(ProfileFieldFinding {
            field: "pronouns",
            reason: format!("Abnormal pronoun segment count ({})", segments),
            severity: Severity::Warning,
            snippet,
        });
    }
    None
}

pub fn scan_status_concerning(
    _status: Option<&str>,
    status_description: Option<&str>,
    custom_keywords: &[String],
) -> Option<ProfileFieldFinding> {
    let raw = status_description?.trim();
    if raw.is_empty() {
        return None;
    }
    let norm = normalize_vrc_profile_text(raw);
    let trimmed = norm.trim();
    if trimmed.is_empty() {
        return None;
    }
    let lower = trimmed.to_lowercase();
    let collapsed: String = lower.chars().filter(|c| !c.is_whitespace()).collect();
    let snippet: String = trimmed.chars().take(72).collect();

    let folded = leet_fold_alpha(trimmed);
    let tokens = alpha_word_tokens(&lower);
    if ABUSE_SUBSTRINGS.iter().any(|bad| folded.contains(bad))
        || tokens.iter().any(|t| ABUSE_TOKENS.contains(&t.as_str()))
    {
        return Some(ProfileFieldFinding {
            field: "status",
            reason: "Abusive or self-harm content in status".to_string(),
            severity: Severity::Critical,
            snippet,
        });
    }

    for kw in custom_keywords {
        if matches_keyword_or_domain(&lower, &collapsed, kw) {
            let sev = if kw.trim().eq_ignore_ascii_case("crasher")
                || kw.contains("nigger")
                || kw.contains("faggot")
                || kw.contains("hexed")
            {
                Severity::High
            } else {
                Severity::Warning
            };
            return Some(ProfileFieldFinding {
                field: "status",
                reason: format!("Flagged status keyword: \"{}\"", kw.trim()),
                severity: sev,
                snippet,
            });
        }
    }
    None
}

pub fn detect_bio_keyword(bio: Option<&str>, markers: &[String]) -> Option<String> {
    let b = bio?.trim();
    if b.is_empty() || markers.is_empty() {
        return None;
    }
    let norm = normalize_vrc_profile_text(b).to_lowercase();
    let collapsed: String = norm.chars().filter(|c| !c.is_whitespace()).collect();
    for m in markers {
        if matches_keyword_or_domain(&norm, &collapsed, m) {
            return Some(m.trim().to_string());
        }
    }
    None
}

pub fn compute_trust_rank(tags: &[String]) -> String {
    if tags.iter().any(|t| t == "system_troll") {
        "Nuisance".to_string()
    } else if tags.iter().any(|t| t == "system_probable_troll") {
        "Probable Nuisance".to_string()
    } else if tags.iter().any(|t| t == "system_trust_veteran") {
        "Trusted User".to_string()
    } else if tags.iter().any(|t| t == "system_trust_trusted") {
        "Known User".to_string()
    } else if tags.iter().any(|t| t == "system_trust_known") {
        "User".to_string()
    } else if tags.iter().any(|t| t == "system_trust_basic") {
        "New User".to_string()
    } else {
        "Visitor".to_string()
    }
}

pub fn compute_account_age_days(date_joined: Option<&str>) -> Option<i64> {
    let raw = date_joined?.trim();
    if raw.is_empty() {
        return None;
    }
    if let Ok(dt) = chrono::DateTime::parse_from_rfc3339(raw) {
        let diff = (chrono::Utc::now().timestamp() - dt.timestamp()).max(0);
        return Some(diff / 86_400);
    }
    if raw.len() >= 10 {
        if let Ok(d) = chrono::NaiveDate::parse_from_str(&raw[..10], "%Y-%m-%d") {
            let today = chrono::Utc::now().date_naive();
            return Some((today - d).num_days().max(0));
        }
    }
    None
}

pub fn does_group_match_target(group: &PlayerGroupSummary, target_raw: &str) -> bool {
    let target = target_raw.trim().to_ascii_lowercase();
    if target.is_empty() {
        return false;
    }
    if group.id.to_ascii_lowercase() == target {
        return true;
    }
    if let Some(sc) = &group.short_code {
        let sc_low = sc.to_ascii_lowercase();
        if sc_low == target {
            return true;
        }
        if let Some(disc) = &group.discriminator {
            if format!("{}.{}", sc_low, disc.to_ascii_lowercase()) == target {
                return true;
            }
        }
    }
    let name_low = group.name.trim().to_ascii_lowercase();
    name_low == target || (target.len() >= 3 && name_low.contains(&target))
}

pub fn match_watchlist_for_player(
    player: &LivePlayer,
    watchlist: &[WatchlistEntry],
    world_id: Option<&str>,
) -> Vec<WatchlistEntry> {
    let name_low = player.display_name.to_ascii_lowercase();
    let av_name_low = player
        .current_avatar_name
        .as_deref()
        .unwrap_or("")
        .to_ascii_lowercase();
    let av_author_low = player
        .current_avatar_author
        .as_deref()
        .unwrap_or("")
        .to_ascii_lowercase();
    let av_id_low = player
        .current_avatar_id
        .as_deref()
        .unwrap_or("")
        .to_ascii_lowercase();
    let _bio_low = player.bio.as_deref().unwrap_or("").to_ascii_lowercase();
    let _status_low = player
        .status_description
        .as_deref()
        .unwrap_or("")
        .to_ascii_lowercase();

    let mut matched: Vec<WatchlistEntry> = watchlist
        .iter()
        .filter(|w| {
            let target = w.target_value.trim();
            let tlow = target.to_ascii_lowercase();
            if tlow.is_empty() {
                return false;
            }
            match w.entity_type.as_str() {
                "user" => {
                    let uid_hit = player
                        .user_id
                        .as_deref()
                        .map(|u| u.eq_ignore_ascii_case(target))
                        .unwrap_or(false);
                    let dlow = w.display_name.trim().to_ascii_lowercase();
                    let exact_or_sub = name_low == tlow
                        || (!dlow.is_empty() && name_low == dlow)
                        || (tlow.len() >= 4 && !tlow.starts_with("usr_") && name_low.contains(&tlow));
                    let alias_hit = w.branch_aliases().iter().any(|al| {
                        let al_clean = al.trim();
                        let al_low = al_clean.to_ascii_lowercase();
                        !al_low.is_empty()
                            && (name_low == al_low
                                || player
                                    .user_id
                                    .as_deref()
                                    .map(|u| u.eq_ignore_ascii_case(al_clean))
                                    .unwrap_or(false)
                                || (al_low.len() >= 4 && name_low.contains(&al_low))
                                || are_name_variants(&player.display_name, al_clean).is_some())
                    });
                    let branch_hit = if w.is_ban_evader_branched() {
                        let base_name = if !w.display_name.trim().is_empty() {
                            w.display_name.trim()
                        } else if !tlow.starts_with("usr_") {
                            target
                        } else {
                            ""
                        };
                        if base_name.len() >= 3 {
                            let sk_p = to_confusable_skeleton(&player.display_name);
                            let sk_w = to_confusable_skeleton(base_name);
                            (!sk_w.is_empty() && sk_w.len() >= 3 && sk_p == sk_w)
                                || are_name_variants(&player.display_name, base_name).is_some()
                        } else {
                            false
                        }
                    } else {
                        false
                    };
                    uid_hit || exact_or_sub || alias_hit || branch_hit
                }
                "group" => player.groups.iter().any(|g| does_group_match_target(g, target)),
                "avatar" => {
                    let dlow = w.display_name.trim().to_ascii_lowercase();
                    let name_matches = |pat: &str| -> bool {
                        !av_name_low.is_empty()
                            && !pat.is_empty()
                            && (av_name_low == pat || (pat.len() >= 3 && av_name_low.contains(pat)))
                    };
                    (!av_id_low.is_empty() && av_id_low == tlow)
                        || name_matches(&tlow)
                        || name_matches(&dlow)
                        || (!av_author_low.is_empty() && tlow.len() >= 3 && av_author_low.contains(&tlow))
                }
                "world" => world_id
                    .map(|wid| wid.eq_ignore_ascii_case(target))
                    .unwrap_or(false),
                "keyword" => {
                    let haystack = format!(
                        "{}\n{}\n{}\n{}",
                        player.display_name,
                        player.bio.as_deref().unwrap_or(""),
                        player.status_description.as_deref().unwrap_or(""),
                        player.current_avatar_name.as_deref().unwrap_or("")
                    );
                    if target.starts_with('/') && target.len() > 2 {
                        if let Some(end_slash) = target[1..].rfind('/') {
                            let pat = &target[1..1 + end_slash];
                            return RegexBuilder::new(pat)
                                .case_insensitive(true)
                                .build()
                                .map(|re| re.is_match(&haystack))
                                .unwrap_or(false);
                        }
                    }
                    haystack.to_ascii_lowercase().contains(&tlow)
                }
                _ => false,
            }
        })
        .cloned()
        .collect();

    matched.sort_by_key(|w| w.priority);
    matched
}

#[derive(Debug, Clone)]
pub struct WatchlistAssociateTarget {
    pub entry: WatchlistEntry,
    pub target_user_id: Option<String>,
    pub groups: Vec<PlayerGroupSummary>,
    pub mutual_friend_ids: HashSet<String>,
    pub mutual_group_ids: HashSet<String>,
    pub co_instance_counts: HashMap<String, i64>,
}

pub fn detect_associate_links(
    player: &LivePlayer,
    targets: &[WatchlistAssociateTarget],
) -> Vec<AssociateLink> {
    if player.is_local_player || player.trusted_ignored {
        return Vec::new();
    }
    detect_associate_links_from_intel(
        player.user_id.as_deref(),
        &player.display_name,
        &player.groups,
        &player.mutual_friends,
        &player.mutual_groups,
        targets,
    )
}

pub fn detect_associate_links_from_intel(
    user_id: Option<&str>,
    display_name: &str,
    groups: &[PlayerGroupSummary],
    mutual_friends: &[crate::models::MutualEntityRef],
    mutual_groups: &[crate::models::MutualEntityRef],
    targets: &[WatchlistAssociateTarget],
) -> Vec<AssociateLink> {
    let mut links = Vec::new();
    let p_uid_low = user_id.map(|s| s.to_ascii_lowercase());
    let p_name_low = display_name.trim().to_ascii_lowercase();

    for t in targets {
        if t.entry.entity_type != "user" {
            continue;
        }
        let tval_low = t.entry.target_value.trim().to_ascii_lowercase();
        let tname_low = t.entry.display_name.trim().to_ascii_lowercase();
        if let Some(pu) = &p_uid_low {
            if pu == &tval_low
                || t.target_user_id
                    .as_deref()
                    .map(|id| id.eq_ignore_ascii_case(pu))
                    .unwrap_or(false)
            {
                continue;
            }
        }
        if p_name_low == tval_low || (!tname_low.is_empty() && p_name_low == tname_low) {
            continue;
        }

        // 1. Direct Friend Check (via mutual_friends intersection with target_user_id)
        if let Some(tuid) = &t.target_user_id {
            if let Some(mf) = mutual_friends
                .iter()
                .find(|m| m.id.eq_ignore_ascii_case(tuid))
            {
                links.push(AssociateLink {
                    watchlist_entry_id: t.entry.id.clone(),
                    target_user_id: Some(tuid.clone()),
                    target_display_name: t.entry.display_name.clone(),
                    priority: t.entry.priority,
                    severity: t.entry.severity,
                    relation_type: "direct_friend".to_string(),
                    detail: format!("VRChat Friends with Flagged User \"{}\"", t.entry.display_name),
                    shared_items: vec![mf.name.clone()],
                });
            }
        }

        // 2. Shared Public Groups
        if !t.groups.is_empty() && !groups.is_empty() {
            let t_gids: HashSet<String> = t.groups.iter().map(|g| g.id.to_ascii_lowercase()).collect();
            let shared: Vec<String> = groups
                .iter()
                .filter(|g| t_gids.contains(&g.id.to_ascii_lowercase()))
                .take(25)
                .map(|g| {
                    g.short_code
                        .as_deref()
                        .map(|sc| format!("{} [{}]", g.name, sc))
                        .unwrap_or_else(|| g.name.clone())
                })
                .collect();
            if !shared.is_empty() {
                links.push(AssociateLink {
                    watchlist_entry_id: t.entry.id.clone(),
                    target_user_id: t.target_user_id.clone(),
                    target_display_name: t.entry.display_name.clone(),
                    priority: t.entry.priority,
                    severity: t.entry.severity,
                    relation_type: "shared_group".to_string(),
                    detail: format!(
                        "In {} shared group(s) with \"{}\"",
                        shared.len(),
                        t.entry.display_name
                    ),
                    shared_items: shared,
                });
            }
        }

        // 3. Shared Mutual Friends
        if !t.mutual_friend_ids.is_empty() && !mutual_friends.is_empty() {
            let shared_mf: Vec<String> = mutual_friends
                .iter()
                .filter(|m| t.mutual_friend_ids.contains(&m.id.to_ascii_lowercase()))
                .take(6)
                .map(|m| m.name.clone())
                .collect();
            if !shared_mf.is_empty() {
                links.push(AssociateLink {
                    watchlist_entry_id: t.entry.id.clone(),
                    target_user_id: t.target_user_id.clone(),
                    target_display_name: t.entry.display_name.clone(),
                    priority: t.entry.priority,
                    severity: t.entry.severity,
                    relation_type: "shared_mutual_friend".to_string(),
                    detail: format!(
                        "Shares {} mutual friend(s) with \"{}\"",
                        shared_mf.len(),
                        t.entry.display_name
                    ),
                    shared_items: shared_mf,
                });
            }
        }

        // 4. Shared Mutual Groups
        if !t.mutual_group_ids.is_empty() && !mutual_groups.is_empty() {
            let shared_mg: Vec<String> = mutual_groups
                .iter()
                .filter(|m| t.mutual_group_ids.contains(&m.id.to_ascii_lowercase()))
                .take(6)
                .map(|m| m.name.clone())
                .collect();
            if !shared_mg.is_empty() {
                links.push(AssociateLink {
                    watchlist_entry_id: t.entry.id.clone(),
                    target_user_id: t.target_user_id.clone(),
                    target_display_name: t.entry.display_name.clone(),
                    priority: t.entry.priority,
                    severity: t.entry.severity,
                    relation_type: "shared_mutual_group".to_string(),
                    detail: format!(
                        "Shares {} mutual group(s) with \"{}\"",
                        shared_mg.len(),
                        t.entry.display_name
                    ),
                    shared_items: shared_mg,
                });
            }
        }

        // 5. Co-Instance History (>=2 prior instances)
        let co_cnt = t
            .target_user_id
            .as_deref()
            .and_then(|tuid| t.co_instance_counts.get(&tuid.to_ascii_lowercase()).copied())
            .or_else(|| p_uid_low.as_ref().and_then(|pu| t.co_instance_counts.get(pu).copied()))
            .unwrap_or(0);
        if co_cnt >= 2 {
            links.push(AssociateLink {
                watchlist_entry_id: t.entry.id.clone(),
                target_user_id: t.target_user_id.clone(),
                target_display_name: t.entry.display_name.clone(),
                priority: t.entry.priority,
                severity: t.entry.severity,
                relation_type: "co_instance".to_string(),
                detail: format!(
                    "Co-seen in {} prior instances with \"{}\"",
                    co_cnt, t.entry.display_name
                ),
                shared_items: vec![format!("{} shared instances", co_cnt)],
            });
        }
    }

    links.sort_by_key(|l| {
        let type_ord = match l.relation_type.as_str() {
            "direct_friend" => 0,
            "shared_group" => 1,
            "shared_mutual_friend" => 2,
            "shared_mutual_group" => 3,
            "co_instance" => 4,
            _ => 5,
        };
        (type_ord, l.priority)
    });
    links
}

/// Matches a user's custom keyword/phrase alert filter list against OCR text, English audio
/// transcripts, or chatbox messages. Supports plain case-insensitive phrases and `/regex/`.
pub fn match_keyword_filters(text: &str, filters: &[String]) -> Vec<String> {
    let clean = text.trim();
    if clean.is_empty() || filters.is_empty() {
        return Vec::new();
    }
    let lower = clean.to_ascii_lowercase();
    let norm = normalize_unicode_confusables(clean);
    let mut matched = Vec::new();

    for raw in filters {
        let trimmed_raw = raw.trim();
        if trimmed_raw.is_empty() {
            continue;
        }
        // Preserve /regex/ entries intact; expand comma/semicolon-separated entries cleanly
        let is_regex = trimmed_raw.starts_with('/') && trimmed_raw.len() > 2 && trimmed_raw[1..].rfind('/').is_some();
        let parts: Vec<&str> = if is_regex {
            vec![trimmed_raw]
        } else {
            trimmed_raw
                .split(|c| c == ',' || c == ';')
                .map(|s| s.trim())
                .filter(|s| !s.is_empty())
                .collect()
        };

        for term in parts {
            let hit = if term.starts_with('/') && term.len() > 2 {
                if let Some(end_slash) = term[1..].rfind('/') {
                    let pat = &term[1..1 + end_slash];
                    RegexBuilder::new(pat)
                        .case_insensitive(true)
                        .build()
                        .map(|re| re.is_match(clean))
                        .unwrap_or(false)
                } else {
                    false
                }
            } else {
                let tlow = term.to_ascii_lowercase();
                if tlow.len() <= 3 && tlow.chars().all(|c| c.is_ascii_alphanumeric()) {
                    // Use word boundary for very short filter words so e.g. "ban" doesn't match "banana"
                    let pat = format!(r"\b{}\b", regex::escape(&tlow));
                    RegexBuilder::new(&pat)
                        .case_insensitive(true)
                        .build()
                        .map(|re| re.is_match(&lower) || re.is_match(&norm))
                        .unwrap_or(false)
                } else {
                    lower.contains(&tlow) || norm.contains(&normalize_unicode_confusables(term))
                }
            };

            if hit && !matched.iter().any(|m: &String| m.eq_ignore_ascii_case(term)) {
                matched.push(term.to_string());
            }
        }
    }
    matched
}

/// Evaluates purely factual, verifiable flags from Watchlist, VRChat API profile, and VRChat Logs.
pub fn evaluate_factual_flags(
    player: &LivePlayer,
    all_players: &[LivePlayer],
    settings: &AppSettings,
) -> Vec<FlagReason> {
    if player.is_local_player || player.is_staff || player.trusted_ignored {
        return Vec::new();
    }
    let mut flags = Vec::new();

    for w in &player.watchlist_matches {
        if w.severity == Severity::Trusted {
            continue;
        }
        flags.push(FlagReason {
            code: format!("wl_{}", w.entity_type),
            label: format!("[P{}] Watchlist ({}): {}", w.priority, w.entity_type, w.display_name),
            severity: w.severity,
            source_basis: "Watchlist".to_string(),
        });
    }

    for l in &player.associate_links {
        if l.severity == Severity::Trusted {
            continue;
        }
        flags.push(FlagReason {
            code: format!("assoc_{}", l.relation_type),
            label: l.detail.clone(),
            severity: l.severity.min(Severity::High),
            source_basis: "VRChat API / History".to_string(),
        });
    }

    if has_invisible_chars(&player.display_name) {
        flags.push(FlagReason {
            code: "invisible_chars".to_string(),
            label: "Zero-Width / Invisible Name Characters".to_string(),
            severity: Severity::Warning,
            source_basis: "Display Name".to_string(),
        });
    }

    if let Some(scripts) = detect_mixed_script_name(&player.display_name) {
        flags.push(FlagReason {
            code: "mixed_script".to_string(),
            label: format!("Mixed Script Name ({})", scripts.join("+")),
            severity: Severity::Warning,
            source_basis: "Display Name".to_string(),
        });
    }

    let my_sk = to_confusable_skeleton(&player.display_name);
    if my_sk.len() >= 3 {
        if let Some(other) = all_players.iter().find(|o| {
            o.key != player.key
                && to_confusable_skeleton(&o.display_name) == my_sk
                && o.display_name != player.display_name
        }) {
            flags.push(FlagReason {
                code: "homoglyph_clone".to_string(),
                label: format!("Lookalike Name Clone of \"{}\"", other.display_name),
                severity: Severity::High,
                source_basis: "Display Name".to_string(),
            });
        }
    }

    let new_thresh = settings.new_account_flag_days.max(1);
    if let Some(age) = player.account_age_days {
        if age <= new_thresh {
            flags.push(FlagReason {
                code: "new_account".to_string(),
                label: if age <= 7 {
                    format!("Brand New Account ({}d old)", age)
                } else {
                    format!("New Account ({}d old, <= {}d threshold)", age, new_thresh)
                },
                severity: if age <= 7 { Severity::High } else { Severity::Warning },
                source_basis: "Account Age".to_string(),
            });
        }
    }

    for alt in &player.alt_pattern_matches {
        if alt.is_flagged_offender {
            flags.push(FlagReason {
                code: "multi_account_pattern".to_string(),
                label: format!(
                    "Flagged Alt / Repeat Offender Link -> {} ({})",
                    alt.matched_display_name,
                    alt.reasons.join("; ")
                ),
                severity: Severity::High,
                source_basis: "Alt Pattern".to_string(),
            });
        }
    }

    if let Some(rep) = &player.avatar_ai_report {
        if rep.verdict == "CRASHER_RISK" || rep.verdict == "HEAVY_FX" {
            flags.push(FlagReason {
                code: "ai_avatar_risk".to_string(),
                label: format!("AI Avatar Check [{}]: {}", rep.verdict, rep.target_label),
                severity: if rep.verdict == "CRASHER_RISK" {
                    Severity::High
                } else {
                    Severity::Warning
                },
                source_basis: format!("AI ({})", rep.provider),
            });
        }
    }

    if let Some(rep) = &player.account_ai_report {
        if rep.verdict == "REPEAT_OFFENDER_PATTERN" || rep.verdict == "POSSIBLE_ALT" {
            flags.push(FlagReason {
                code: "ai_account_bg".to_string(),
                label: format!("AI Background Check [{}]: {}", rep.verdict, rep.summary.chars().take(90).collect::<String>()),
                severity: if rep.verdict == "REPEAT_OFFENDER_PATTERN" {
                    Severity::High
                } else {
                    Severity::Warning
                },
                source_basis: format!("AI ({})", rep.provider),
            });
        }
    }

    if let Some(tr) = &player.trust_rank {
        if tr.contains("Nuisance") {
            flags.push(FlagReason {
                code: "nuisance_rank".to_string(),
                label: format!("VRChat Trust Tag: {}", tr),
                severity: Severity::High,
                source_basis: "VRChat API".to_string(),
            });
        }
    }

    if let Some(kw) = detect_bio_keyword(player.bio.as_deref(), &settings.flagged_bio_keywords) {
        flags.push(FlagReason {
            code: "bio_keyword".to_string(),
            label: format!("Bio Keyword Match: \"{}\"", kw),
            severity: Severity::Warning,
            source_basis: "VRChat API".to_string(),
        });
    }

    if settings.scan_pronouns_and_status {
        if let Some(finding) = scan_pronouns_concerning(
            player.pronouns.as_deref(),
            &settings.flagged_pronoun_keywords,
        ) {
            flags.push(FlagReason {
                code: "pronoun_flagged".to_string(),
                label: format!("Concerning Pronouns ({}): \"{}\"", finding.reason, finding.snippet),
                severity: finding.severity,
                source_basis: "VRChat Profile (Pronouns)".to_string(),
            });
        }
        if let Some(finding) = scan_status_concerning(
            player.status.as_deref(),
            player.status_description.as_deref(),
            &settings.flagged_status_keywords,
        ) {
            flags.push(FlagReason {
                code: "status_flagged".to_string(),
                label: format!("Concerning Status ({}): \"{}\"", finding.reason, finding.snippet),
                severity: finding.severity,
                source_basis: "VRChat Profile (Status)".to_string(),
            });
        }
    }

    if player.followed_worlds_recent >= 3 {
        flags.push(FlagReason {
            code: "cross_world_follow".to_string(),
            label: format!("Seen Across {} Separate Worlds (Last 6h)", player.followed_worlds_recent),
            severity: Severity::Warning,
            source_basis: "Local History".to_string(),
        });
    }

    if player.join_count_this_instance >= 3 {
        flags.push(FlagReason {
            code: "rejoin_cycling".to_string(),
            label: format!("Joined/Rejoined {}x This Instance", player.join_count_this_instance),
            severity: Severity::Info,
            source_basis: "VRChat Log".to_string(),
        });
    }

    flags
}

/// Cross-player lobby & recent-leaver summary used for factual Bot/Raid Wave & Lead Actor scoring.
#[derive(Debug, Clone, Default)]
pub struct RaidLobbyContext {
    pub active_wave_keys: HashSet<String>,
    pub pre_wave_keys: HashSet<String>,
    pub portal_anchor_keys: HashSet<String>,
    pub prior_raid_exposures: HashMap<String, usize>,
    pub date_joined_counts: HashMap<String, usize>,
    pub avatar_cohort_counts: HashMap<String, usize>,
    pub avatar_stem_cohort_counts: HashMap<String, usize>,
    pub avatar_author_cohort_counts: HashMap<String, usize>,
    pub distinct_avatars_by_author: HashMap<String, HashSet<String>>,
    pub burst_avatar_authors: HashMap<String, usize>,
    pub raid_shared_group_ids: HashMap<String, (String, usize)>,
}

fn is_raid_exempt(player: &LivePlayer) -> bool {
    player.is_local_player
        || player.is_friend
        || player.trusted_ignored
        || player.is_staff
        || player.is_utility_bot
}

pub fn build_raid_lobby_context(
    all_players: &[LivePlayer],
    active_wave_keys: &HashSet<String>,
    recent_left: &[LivePlayer],
) -> RaidLobbyContext {
    let empty_set = HashSet::new();
    let empty_map = HashMap::new();
    build_raid_lobby_context_ex(
        all_players,
        active_wave_keys,
        recent_left,
        &empty_set,
        &empty_set,
        &empty_map,
    )
}

pub fn build_raid_lobby_context_ex(
    all_players: &[LivePlayer],
    active_wave_keys: &HashSet<String>,
    recent_left: &[LivePlayer],
    pre_wave_keys: &HashSet<String>,
    portal_anchor_keys: &HashSet<String>,
    prior_raid_exposures: &HashMap<String, usize>,
) -> RaidLobbyContext {
    let mut ctx = RaidLobbyContext {
        active_wave_keys: active_wave_keys.clone(),
        pre_wave_keys: pre_wave_keys.clone(),
        portal_anchor_keys: portal_anchor_keys.clone(),
        prior_raid_exposures: prior_raid_exposures.clone(),
        ..Default::default()
    };

    let mut seen_keys = HashSet::new();
    let mut combined: Vec<&LivePlayer> = Vec::with_capacity(all_players.len() + recent_left.len());
    for p in all_players.iter().chain(recent_left.iter()) {
        if seen_keys.insert(p.key.as_str()) {
            combined.push(p);
        }
    }

    let mut group_suspect_members: HashMap<String, (String, HashSet<String>)> = HashMap::new();
    for p in &combined {
        if is_raid_exempt(p) {
            continue;
        }
        let is_new = p.account_age_days.map(|d| d <= 3).unwrap_or(false);
        if is_new {
            if let Some(created) = p.account_created_at.as_deref() {
                let day = created.trim();
                if day.len() >= 10 {
                    *ctx.date_joined_counts.entry(day[..10].to_string()).or_insert(0) += 1;
                }
            }
        }
        let av_norm_opt = p.current_avatar_name.as_deref().map(|av| av.trim().to_ascii_lowercase());
        if let Some(av) = p.current_avatar_name.as_deref() {
            let norm = av.trim().to_ascii_lowercase();
            if !norm.is_empty() && norm != "loading..." && norm != "error" && norm != "unknown avatar" {
                *ctx.avatar_cohort_counts.entry(norm).or_insert(0) += 1;
                let stem = normalize_avatar_stem(av);
                if stem.len() >= 4 && !GENERIC_SINGLE_AVATAR_WORDS.contains(&stem.as_str()) {
                    *ctx.avatar_stem_cohort_counts.entry(stem).or_insert(0) += 1;
                }
            }
        }
        let in_wave = ctx.active_wave_keys.contains(&p.key);
        if let Some(auth) = p.current_avatar_author.as_deref() {
            let auth_low = auth.trim().to_ascii_lowercase();
            if !auth_low.is_empty() && auth_low != "unknown" && auth_low != "vrchat" {
                *ctx.avatar_author_cohort_counts.entry(auth_low.clone()).or_insert(0) += 1;
                if let Some(ref avn) = av_norm_opt {
                    if !avn.is_empty() && !is_common_public_avatar(avn) {
                        ctx.distinct_avatars_by_author
                            .entry(auth_low.clone())
                            .or_default()
                            .insert(avn.clone());
                    }
                }
                if in_wave || is_new {
                    *ctx.burst_avatar_authors.entry(auth_low).or_insert(0) += 1;
                }
            }
        }
        let has_4hex = extract_trailing_4hex(&p.display_name).is_some();
        let suspect_for_group = is_new
            || in_wave
            || (has_4hex
                && p.trust_rank
                    .as_deref()
                    .map(|r| r.eq_ignore_ascii_case("Visitor"))
                    .unwrap_or(false))
            || !p.watchlist_matches.is_empty();
        if suspect_for_group {
            for g in &p.groups {
                if g.id.is_empty() {
                    continue;
                }
                let entry = group_suspect_members
                    .entry(g.id.clone())
                    .or_insert_with(|| (g.name.clone(), HashSet::new()));
                entry.1.insert(p.key.clone());
            }
        }
    }

    for (gid, (gname, members)) in group_suspect_members {
        if members.len() >= 2 {
            ctx.raid_shared_group_ids.insert(gid, (gname, members.len()));
        }
    }
    ctx
}

pub fn is_suspect_for_bot_probe(player: &LivePlayer, ctx: &RaidLobbyContext) -> bool {
    if is_raid_exempt(player) {
        return false;
    }
    if ctx.active_wave_keys.contains(&player.key) {
        return true;
    }
    if player.account_age_days.map(|d| d <= 3).unwrap_or(false) {
        return true;
    }
    let is_visitor_or_unknown = player
        .trust_rank
        .as_deref()
        .map(|r| r.eq_ignore_ascii_case("Visitor"))
        .unwrap_or(true);
    if is_visitor_or_unknown && extract_trailing_4hex(&player.display_name).is_some() {
        return true;
    }
    if let Some(av) = player.current_avatar_name.as_deref() {
        let norm = av.trim().to_ascii_lowercase();
        if norm == "robot" || (!is_common_public_avatar(&norm) && ctx.avatar_cohort_counts.get(&norm).copied().unwrap_or(0) >= 3) {
            return true;
        }
    }
    false
}

/// Evaluates multi-signal factual Bot/Raid likelihood from synchronized burst arrivals,
/// VRChat API age/platform/rank, uniform non-public avatar cohorts (or `Robot`), same-day batch creation,
/// and shared raid group memberships. Applies anti-false-positive corroboration caps so normal new
/// Steam/Quest players wearing common starter avatars only trigger Investigate at most.
pub fn compute_bot_account_assessment(
    player: &LivePlayer,
    ctx: &RaidLobbyContext,
    settings: &AppSettings,
) -> (u8, Vec<String>, Option<String>) {
    if !settings.auto_bot_raid_detection || is_raid_exempt(player) {
        return (0, Vec::new(), None);
    }

    let mut score: u16 = 0;
    let mut signals = Vec::new();
    let mut cohort_key: Option<String> = None;
    let mut hard_corroborators: u8 = 0;

    let in_burst = ctx.active_wave_keys.contains(&player.key);
    let has_4hex = extract_trailing_4hex(&player.display_name).is_some();
    let is_visitor = player
        .trust_rank
        .as_deref()
        .map(|r| r.eq_ignore_ascii_case("Visitor"))
        .unwrap_or(false);
    let is_brand_new = player.account_age_days.map(|d| d <= 1).unwrap_or(false);
    let is_recent_week = player.account_age_days.map(|d| d <= 7).unwrap_or(false);

    if in_burst {
        score += 25;
        signals.push("Arrived in synchronized join/Photon burst".to_string());
    }

    let hex_w = settings.bot_4hex_weight.min(25) as u16;
    if hex_w > 0 && has_4hex && (is_visitor || is_brand_new || is_recent_week) {
        score += hex_w;
        signals.push("Unlinked <name> <4-hex> suffix account".to_string());
    }

    if is_brand_new {
        score += 18;
        hard_corroborators += 1;
        let age = player.account_age_days.unwrap_or(0);
        signals.push(format!("0-1d fresh account ({}d old)", age));
    } else if is_recent_week {
        score += 6;
        let age = player.account_age_days.unwrap_or(0);
        signals.push(format!("New account ({}d old)", age));
    }

    let is_android = player
        .last_platform
        .as_deref()
        .map(|p| p.eq_ignore_ascii_case("android"))
        .unwrap_or(false);
    let empty_bio = player
        .bio
        .as_deref()
        .map(|b| b.trim().is_empty())
        .unwrap_or(true);
    if is_android && is_visitor && empty_bio && player.groups.is_empty() && player.account_created_at.is_some() {
        score += 10;
        if in_burst || is_brand_new {
            hard_corroborators += 1;
        }
        signals.push("Android Visitor with empty bio and 0 groups".to_string());
    }

    let mut awarded_same_avi = false;
    if let Some(av) = player.current_avatar_name.as_deref() {
        let norm = av.trim().to_ascii_lowercase();
        let ignore_public = settings.bot_ignore_public_avatars && is_common_public_avatar(&norm);
        let cohort_cnt = ctx.avatar_cohort_counts.get(&norm).copied().unwrap_or(0);
        let stem = normalize_avatar_stem(av);
        let stem_cnt = ctx.avatar_stem_cohort_counts.get(&stem).copied().unwrap_or(0);
        if norm == "robot" && (in_burst || has_4hex || is_brand_new || cohort_cnt >= 2) {
            score += 24;
            hard_corroborators += 1;
            awarded_same_avi = true;
            signals.push(format!("Classic raid avatar \"Robot\" (lobby matches: {})", cohort_cnt.max(1)));
        } else if !ignore_public && cohort_cnt >= 4 && (in_burst || is_brand_new) {
            score += 20;
            hard_corroborators += 1;
            awarded_same_avi = true;
            signals.push(format!("Clone raid avatar \"{}\" worn by {} suspects", av.trim(), cohort_cnt));
        } else if !ignore_public && cohort_cnt >= 3 && (in_burst || is_recent_week || has_4hex) {
            score += 14;
            awarded_same_avi = true;
            signals.push(format!("Shared lobby avatar \"{}\" worn by {} users", av.trim(), cohort_cnt));
        } else if !ignore_public && stem_cnt >= 3 && (in_burst || is_recent_week) {
            score += 12;
            awarded_same_avi = true;
            signals.push(format!("Similar clone avatar stem \"{}\" ({} users)", stem, stem_cnt));
        }
    }

    if let Some(auth) = player.current_avatar_author.as_deref() {
        let auth_low = auth.trim().to_ascii_lowercase();
        let auth_cnt = ctx.avatar_author_cohort_counts.get(&auth_low).copied().unwrap_or(0);
        let distinct_cnt = ctx
            .distinct_avatars_by_author
            .get(&auth_low)
            .map(|s| s.len())
            .unwrap_or(0);
        let wearing_pub = player
            .current_avatar_name
            .as_deref()
            .map(|av| settings.bot_ignore_public_avatars && is_common_public_avatar(av))
            .unwrap_or(false);
        // Never double-count the exact same popular/single avatar as both Clone Avatar (+20) AND Shared Uploader (+20)!
        let uploader_qualifies = !wearing_pub
            && auth_cnt >= 2
            && (distinct_cnt >= 2 || !awarded_same_avi)
            && (in_burst || is_recent_week || has_4hex || is_visitor);
        if uploader_qualifies {
            score += 16;
            if distinct_cnt >= 2 {
                hard_corroborators += 1;
            }
            signals.push(format!(
                "Shared avatar uploader \"{}\" across {} lobby users",
                auth.trim(),
                auth_cnt
            ));
        }
    }

    if player.account_age_days.map(|d| d <= 3).unwrap_or(false) {
        if let Some(created) = player.account_created_at.as_deref() {
            let day = created.trim();
            if day.len() >= 10 {
                let day_key = &day[..10];
                let cnt = ctx.date_joined_counts.get(day_key).copied().unwrap_or(0);
                if cnt >= 3 {
                    score += 32;
                    hard_corroborators += 1;
                    signals.push(format!("Same-day creation batch: {} new accounts from {}", cnt, day_key));
                    cohort_key = Some(format!("batch:{}", day_key));
                }
            }
        }
    }

    let mut best_group: Option<(String, String, usize)> = None;
    for g in &player.groups {
        if let Some((gname, cnt)) = ctx.raid_shared_group_ids.get(&g.id) {
            let replace = best_group
                .as_ref()
                .map(|(_, _, prev)| *cnt > *prev)
                .unwrap_or(true);
            if replace {
                best_group = Some((g.id.clone(), gname.clone(), *cnt));
            }
        }
    }
    if let Some((gid, gname, cnt)) = best_group {
        score += 47;
        hard_corroborators += 1;
        signals.push(format!("Shared suspect group \"{}\" ({}, {} accounts)", gname, gid, cnt));
        cohort_key = Some(format!("grp:{}", gid));
    }

    // Human Anti-False-Positive Guards: protect verified 18+ humans & established organic profiles
    if score > 0 && player.age_verified && player.watchlist_matches.is_empty() {
        score = score.saturating_sub(40);
        signals.push("Human Guard: Persona 18+ age-verified account (-40)".to_string());
    }
    if score > 0 && player.groups.len() >= 4 && !empty_bio && cohort_key.is_none() {
        score = score.saturating_sub(20);
        signals.push("Human Guard: Established bio & diverse groups (-20)".to_string());
    }
    if settings.bot_require_corroboration && hard_corroborators == 0 {
        let confirm_t = settings.bot_raid_action_threshold.clamp(55, 98) as u16;
        let inv_cap = (confirm_t.saturating_sub(10)).max(settings.bot_investigate_threshold as u16 + 4);
        let cap = inv_cap.min(confirm_t.saturating_sub(1));
        if score > cap {
            score = cap;
            signals.push("Unconfirmed: Needs Investigate review before Bot confirmation".to_string());
        }
    }

    (score.min(100) as u8, signals, cohort_key)
}

/// Evaluates whether an account is acting as the Lead / Puppet Master / Scout orchestrating a raid wave
/// (distinguished strictly from unrelated human bystanders via relational bridges or cross-raid recurrence).
pub fn compute_raid_lead_assessment(
    player: &LivePlayer,
    ctx: &RaidLobbyContext,
    settings: &AppSettings,
) -> (u8, Vec<String>) {
    if !settings.auto_bot_raid_detection || is_raid_exempt(player) {
        return (0, Vec::new());
    }

    let prior_hits = ctx
        .prior_raid_exposures
        .get(&player.key)
        .copied()
        .or_else(|| {
            player
                .user_id
                .as_deref()
                .and_then(|u| ctx.prior_raid_exposures.get(&u.to_ascii_lowercase()).copied())
        })
        .unwrap_or(0);

    let wave_active = !ctx.active_wave_keys.is_empty();
    if !wave_active && prior_hits < 2 {
        return (0, Vec::new());
    }

    let mut score: u16 = 0;
    let mut bridges: usize = 0;
    let mut reasons = Vec::new();

    if ctx.pre_wave_keys.contains(&player.key) {
        score += 25;
        reasons.push("Pre-wave temporal anchor (entered 5s-180s ahead of bot burst)".to_string());
    }
    if ctx.portal_anchor_keys.contains(&player.key) {
        score += 25;
        reasons.push("Arrived near pre-wave Portal spawn".to_string());
    }

    // Relational bridge 1: Shares a cohort group with >= 2 burst/new suspects
    let mut shared_grp: Option<(&str, usize)> = None;
    for g in &player.groups {
        if let Some((gname, cnt)) = ctx.raid_shared_group_ids.get(&g.id) {
            if *cnt >= 2 && shared_grp.map(|(_, p)| *cnt > p).unwrap_or(true) {
                shared_grp = Some((gname.as_str(), *cnt));
            }
        }
    }
    if let Some((gname, cnt)) = shared_grp {
        score += 35;
        bridges += 1;
        reasons.push(format!("Shares raid group \"{}\" with {} wave suspects", gname, cnt));
    }

    // Relational bridge 2: Authored/uploaded avatar worn by wave bots (or shares wave creator's avatar)
    let dn_low = player.display_name.trim().to_ascii_lowercase();
    if let Some(&cnt) = ctx.burst_avatar_authors.get(&dn_low) {
        if cnt >= 2 {
            score += 40;
            bridges += 1;
            reasons.push(format!("Avatar uploader anchor: {} wave accounts wearing avatars by \"{}\"", cnt, player.display_name));
        }
    } else if let Some(auth) = player.current_avatar_author.as_deref() {
        let alow = auth.trim().to_ascii_lowercase();
        if let Some(&cnt) = ctx.burst_avatar_authors.get(&alow) {
            if cnt >= 2 && !ctx.active_wave_keys.contains(&player.key) {
                score += 30;
                bridges += 1;
                reasons.push(format!("Shares wave avatar creator \"{}\" ({}x in wave)", auth, cnt));
            }
        }
    }

    // Relational bridge 3: Cross-raid Scout Persistence (seen in >=2 separate raid/crash events)
    if prior_hits >= 2 {
        score += 45;
        bridges += 1;
        reasons.push(format!("Cross-raid scout: present during {} separate raid/crash lobbies", prior_hits));
    }

    // Never blame an unlinked innocent bystander who merely arrived before a public raid
    if bridges == 0 {
        return (0, Vec::new());
    }

    // Higher-rank or established anchor accompanying fresh Visitor wave boosts orchestrator confidence
    let is_established = !matches!(player.trust_rank.as_deref(), Some("Visitor") | None);
    if is_established && !ctx.active_wave_keys.contains(&player.key) {
        score += 10;
        reasons.push(format!("Established anchor ({}) accompanying fresh Visitor wave", player.trust_rank.as_deref().unwrap_or("User")));
    }

    (score.min(100) as u8, reasons)
}

pub fn apply_bot_raid_flags(
    player: &mut LivePlayer,
    ctx: &RaidLobbyContext,
    settings: &AppSettings,
) {
    player.flag_reasons.retain(|f| f.code != "bot_raid" && f.code != "raid_lead");
    let (score, signals, cohort_key) = compute_bot_account_assessment(player, ctx, settings);
    player.bot_risk_score = score;
    player.bot_signals = signals.clone();
    player.bot_cohort_key = cohort_key;

    let (lead_score, lead_reasons) = compute_raid_lead_assessment(player, ctx, settings);
    player.bot_lead_score = lead_score;
    player.bot_lead_reasons = lead_reasons.clone();

    if lead_score >= 55 {
        player.flag_reasons.push(FlagReason {
            code: "raid_lead".to_string(),
            severity: Severity::Critical,
            label: format!("Suspected Raid Lead / Anchor (score {}): {}", lead_score, lead_reasons.join(" • ")),
            source_basis: "Pre-Wave Anchor / Relational Bridge".to_string(),
        });
    }

    let confirm_t = settings.bot_raid_action_threshold.clamp(55, 98);
    let inv_t = settings
        .bot_investigate_threshold
        .min(confirm_t.saturating_sub(5))
        .clamp(25, 80);

    if score >= confirm_t {
        player.flag_reasons.push(FlagReason {
            code: "bot_raid".to_string(),
            severity: Severity::Critical,
            label: format!("Confirmed Raid Bot Pattern (score {}): {}", score, signals.join(" • ")),
            source_basis: "Synchronized Burst / VRC API Profile / Cohort".to_string(),
        });
    } else if score >= inv_t {
        player.flag_reasons.push(FlagReason {
            code: "bot_raid".to_string(),
            severity: Severity::Warning,
            label: format!("Needs Investigation (score {}): {}", score, signals.join(" • ")),
            source_basis: "Investigate Cue".to_string(),
        });
    }
}

/// Actionable moderation / kick triage recommendation with explicit factual evidence.
/// Never flags friends, trusted/ignored users, staff, or solo ordinary new visitors.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ModerationRecommendation {
    pub action: String,
    pub priority: u8,
    pub severity: Severity,
    pub reasons: Vec<String>,
}

pub fn recommend_moderation_target(
    player: &LivePlayer,
    settings: &AppSettings,
) -> Option<ModerationRecommendation> {
    if is_raid_exempt(player) {
        return None;
    }

    let action_thresh = settings.bot_raid_action_threshold.clamp(55, 98);
    let inv_thresh = settings
        .bot_investigate_threshold
        .min(action_thresh.saturating_sub(5))
        .clamp(25, 80);
    let mut reasons = Vec::new();
    let mut best_priority: u8 = 9;
    let mut best_sev = Severity::Info;
    let mut action = String::new();

    if player.bot_lead_score >= 60 {
        best_priority = 1;
        best_sev = Severity::Critical;
        action = "KICK / BAN LEAD".to_string();
        reasons.push(format!("Suspected Raid Lead score {}", player.bot_lead_score));
        reasons.extend(player.bot_lead_reasons.iter().take(3).cloned());
    }

    if player.bot_risk_score >= action_thresh {
        best_priority = 1;
        best_sev = Severity::Critical;
        if action.is_empty() {
            action = "KICK / GROUP BAN".to_string();
        }
        reasons.push(format!("Bot/Raid score {} (>= {} threshold)", player.bot_risk_score, action_thresh));
        reasons.extend(player.bot_signals.iter().take(4).cloned());
    }

    for w in &player.watchlist_matches {
        let urgent_tag = w.tags.iter().any(|t| {
            let low = t.to_ascii_lowercase();
            low.contains("botraid")
                || low.contains("crasher")
                || low.contains("exploit")
                || low.contains("nuker")
                || low.contains("harass")
                || low.contains("dox")
        });
        if w.priority <= 1 || w.severity >= Severity::Critical || urgent_tag {
            best_priority = best_priority.min(1);
            best_sev = best_sev.max(w.severity.max(Severity::High));
            if action.is_empty() {
                action = "KICK / GROUP BAN".to_string();
            }
            let tags_txt = if w.tags.is_empty() {
                String::new()
            } else {
                format!(" [{}]", w.tags.join(", "))
            };
            reasons.push(format!("Watchlist P{}{}: {}", w.priority, tags_txt, w.notes));
        }
    }

    if let Some(ref rep) = player.avatar_ai_report {
        if rep.verdict == "CRASHER_RISK" {
            best_priority = best_priority.min(1);
            best_sev = best_sev.max(Severity::Critical);
            if action.is_empty() {
                action = "KICK / HIDE AVI".to_string();
            }
            reasons.push(format!("AI Avatar CRASHER_RISK: {}", rep.summary));
        }
    }
    if let Some(ref rep) = player.account_ai_report {
        if rep.verdict == "REPEAT_OFFENDER_PATTERN" {
            best_priority = best_priority.min(1);
            best_sev = best_sev.max(Severity::High);
            if action.is_empty() {
                action = "KICK / REVIEW".to_string();
            }
            reasons.push(format!("AI Repeat Offender Pattern: {}", rep.summary));
        }
    }

    if best_priority > 2 && player.bot_risk_score >= inv_thresh {
        best_priority = 2;
        best_sev = best_sev.max(Severity::Warning);
        action = "INVESTIGATE".to_string();
        reasons.push(format!("Investigate score {} (>= {} cue)", player.bot_risk_score, inv_thresh));
        reasons.extend(player.bot_signals.iter().take(3).cloned());
    }

    if best_priority > 2 && (player.rapid_leave_count >= 2 || player.join_count_this_instance >= 4) {
        best_priority = 2;
        best_sev = best_sev.max(Severity::Warning);
        action = "REVIEW / MUTE".to_string();
        reasons.push(format!(
            "Rapid rejoin/door-spam pattern ({}x joins, {} rapid leaves)",
            player.join_count_this_instance, player.rapid_leave_count
        ));
    }

    if reasons.is_empty() {
        None
    } else {
        Some(ModerationRecommendation {
            action,
            priority: best_priority,
            severity: best_sev,
            reasons,
        })
    }
}

/// Clusters scanned group members who joined the group within the same 10-minute window
/// (`>= 3` simultaneous joiners) to catch sleeper bot armies before opening a Group Public lobby.
pub fn cluster_sleeper_group_members(rows: &[GroupMemberScanRow]) -> Vec<SleeperBotCluster> {
    let mut parsed: Vec<(i64, &GroupMemberScanRow)> = rows
        .iter()
        .filter_map(|r| {
            let ts = r
                .joined_at
                .as_deref()
                .and_then(|s| chrono::DateTime::parse_from_rfc3339(s).ok())
                .map(|dt| dt.timestamp())?;
            Some((ts, r))
        })
        .collect();
    parsed.sort_by_key(|(ts, _)| *ts);

    let mut clusters = Vec::new();
    let mut i = 0;
    while i < parsed.len() {
        let start_ts = parsed[i].0;
        let mut j = i + 1;
        while j < parsed.len() && (parsed[j].0 - parsed[j - 1].0) <= 600 {
            j += 1;
        }
        if j - i >= 3 {
            let uids: Vec<String> = parsed[i..j].iter().map(|(_, r)| r.user_id.clone()).collect();
            let dns: Vec<String> = parsed[i..j].iter().map(|(_, r)| r.display_name.clone()).collect();
            let dt_lbl = chrono::DateTime::<chrono::Utc>::from_timestamp(start_ts, 0)
                .map(|d| d.format("%Y-%m-%d %H:%M UTC").to_string())
                .unwrap_or_else(|| "Batch Window".to_string());
            clusters.push(SleeperBotCluster {
                window_label: dt_lbl,
                count: j - i,
                user_ids: uids,
                display_names: dns,
            });
        }
        i = j;
    }
    clusters.sort_by(|a, b| b.count.cmp(&a.count));
    clusters
}

// ---------- CONTENT MODERATION SCANNER ----------

struct ModRuleSpec {
    category: &'static str,
    category_label: &'static str,
    severity: Severity,
    pattern: &'static str,
}

const MOD_RULES: &[ModRuleSpec] = &[
    ModRuleSpec {
        category: "racial_slurs",
        category_label: "Racial / Ethnic Slurs",
        severity: Severity::Critical,
        pattern: r"(?i)\b(?:n+[i1!|l*]+g{2,}(?:[e3*]+r+s?|z+|[a4@*]+h*s?|l+[e3]+t+s?)|k+[i1!|l*]+k+[e3]+s?|c+h+[i1!|l*]+n+k+s?|g+o{2,}k+s?|w+e+t+\s*b+a+c+k+s?|s+p+[i1!|l]+c+s?|h+e+i+l+\s*h+i+t+l+e+r+)\b",
    },
    ModRuleSpec {
        category: "lgbtq_slurs",
        category_label: "Homophobic / Transphobic Slurs",
        severity: Severity::Critical,
        pattern: r"(?i)\b(?:f+[a4@*]+g+(?:[o0*]+t+s?|z+|s+|y+)?|t+r+[a4@*]+n{2,}[yi1!]+e*s?|d+y+k+e+s?)\b",
    },
    ModRuleSpec {
        category: "sexist_slurs",
        category_label: "Sexist / Misogynistic Slurs",
        severity: Severity::High,
        pattern: r"(?i)\b(?:c+[uv*]+n+t+s?|k+[uv]+n+t+s?)\b",
    },
    ModRuleSpec {
        category: "ableist_religious_hate",
        category_label: "Ableist Slurs",
        severity: Severity::High,
        pattern: r"(?i)\b(?:r+[e3*]+t+[a4@]+r+d+(?:s|e+d+)?|f+u+c+k+t+a+r+d+s?)\b",
    },
    ModRuleSpec {
        category: "harassment_threats",
        category_label: "Violence / Self-Harm / Doxx Threat",
        severity: Severity::Critical,
        pattern: r"(?i)\b(?:k+i+l+l+\s+y+o+u+r+\s*s+e+l+f+|k+\s*y+\s*s+|g+e+t+\s+(?:s+w+a+t+t+e+d+|d+o+x{1,2}e+d+)|l+e+a+k+i+n+g+\s+y+o+u+r+\s+(?:i+p+|a+d+d+r+e+s+s+))\b",
    },
    ModRuleSpec {
        category: "predatory_child_safety",
        category_label: "Predatory / Child Safety Risk",
        severity: Severity::Critical,
        pattern: r"(?i)\b(?:p+[ae3]+d+[o0]+p+h+[i1!|l]+l+(?:[e3]+s?|[i1]+a+)|l+[o0]+l+[i1!|]+c+[o0]+n+|s+h+[o0]+t+a+c+[o0]+n+|c+s+a+m+|c+h+i+l+d+\s*p+o+r+n+|g+r+o{2,}m+i+n+g+\s*(?:m+i+n+o+r+s+|k+i+d+s+|c+h+i+l+d+r+e+n+))\b",
    },
];

fn compiled_mod_rules() -> &'static Vec<(&'static ModRuleSpec, Regex)> {
    static COMPILED: OnceLock<Vec<(&'static ModRuleSpec, Regex)>> = OnceLock::new();
    COMPILED.get_or_init(|| {
        MOD_RULES
            .iter()
            .filter_map(|r| Regex::new(r.pattern).ok().map(|re| (r, re)))
            .collect()
    })
}

fn safe_allowlist_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| {
        Regex::new(r"(?i)\b(?:scunthorpe|flame\s+retardant|fire\s+retardant|spic(?:y|ier|iest)|country|county|account|discount|encounter|document|cocoons?|tycoons?|raccoons?)\b").unwrap()
    })
}

/// Matches a single keyword or comma/semicolon/newline-separated batch of keywords (or `/regex/` patterns)
/// against spoken/typed text using Unicode confusable & basic leetspeak normalization.
pub fn match_rule_keyword_batch(text: &str, batch_param: &str) -> Vec<String> {
    let cleaned = text.trim();
    if cleaned.len() < 2 || batch_param.trim().is_empty() {
        return Vec::new();
    }
    let scrubbed = safe_allowlist_re().replace_all(cleaned, " ");
    let normalized = normalize_unicode_confusables(&scrubbed);
    let leet_norm = to_leet_skeleton(&normalized);
    let mut matched = Vec::new();

    for raw_tok in batch_param.split([',', ';', '\n', '|']) {
        let tok = raw_tok.trim();
        if tok.len() < 2 {
            continue;
        }
        let is_hit = if tok.starts_with('/') && tok.len() > 2 {
            if let Some(end) = tok[1..].rfind('/') {
                RegexBuilder::new(&tok[1..1 + end])
                    .case_insensitive(true)
                    .build()
                    .ok()
                    .map(|re| re.is_match(&normalized))
                    .unwrap_or(false)
            } else {
                false
            }
        } else {
            let tok_norm = normalize_unicode_confusables(tok);
            let tok_leet = to_leet_skeleton(&tok_norm);
            if tok_norm.chars().count() <= 3 {
                // Short token: require word boundaries to avoid false substrings inside ordinary words
                RegexBuilder::new(&format!(r"\b{}\b", regex::escape(&tok_norm)))
                    .case_insensitive(true)
                    .build()
                    .ok()
                    .map(|re| re.is_match(&normalized))
                    .unwrap_or(false)
            } else {
                normalized.contains(&tok_norm)
                    || (!tok_leet.is_empty()
                        && tok_leet.len() >= 4
                        && leet_norm.contains(&tok_leet))
            }
        };
        if is_hit && !matched.iter().any(|x: &String| x.eq_ignore_ascii_case(tok)) {
            matched.push(tok.to_string());
        }
    }
    matched
}

/// Formats an OSC chatbox warning template with `{user}`, `{keyword}`, `{rule}`, and `{strikes}`
/// placeholders and clamps to VRChat's 144-character chatbox limit.
pub fn format_rule_osc_reply(
    template: &str,
    user: &str,
    matched_keywords: &[String],
    rule_name: &str,
    strikes: u32,
) -> String {
    let kws = if matched_keywords.is_empty() {
        "flagged language".to_string()
    } else {
        matched_keywords.join(", ")
    };
    let raw = template.trim();
    let msg = if raw.is_empty() {
        format!(
            "[Mod Notice] {} — please refrain from using {} here. Keep the instance respectful.",
            user, kws
        )
    } else {
        raw.replace("{user}", user)
            .replace("{keyword}", &kws)
            .replace("{rule}", rule_name)
            .replace("{strikes}", &strikes.to_string())
    };
    msg.chars().take(144).collect()
}

pub fn scan_text_for_moderation(
    text: &str,
    source: &str,
    user_id: Option<&str>,
    display_name: &str,
    world_name: Option<&str>,
    custom_terms: &[String],
) -> Vec<ModerationIncident> {
    let cleaned = text.trim();
    if cleaned.len() < 2 {
        return Vec::new();
    }
    let scrubbed = safe_allowlist_re().replace_all(cleaned, " ");
    let normalized = normalize_unicode_confusables(&scrubbed);
    let now = chrono::Utc::now().timestamp_millis();
    let mut hits = Vec::new();
    let mut seen_cats = HashSet::new();

    for (spec, re) in compiled_mod_rules() {
        if seen_cats.contains(spec.category) {
            continue;
        }
        if let Some(m) = re.find(&normalized) {
            seen_cats.insert(spec.category.to_string());
            hits.push(ModerationIncident {
                id: Uuid::new_v4().to_string(),
                timestamp: now,
                category: spec.category.to_string(),
                category_label: spec.category_label.to_string(),
                severity: spec.severity,
                user_id: user_id.map(|s| s.to_string()),
                display_name: display_name.to_string(),
                world_name: world_name.map(|s| s.to_string()),
                source: source.to_string(),
                matched_term: m.as_str().to_string(),
                snippet: cleaned.chars().take(180).collect(),
                acknowledged: false,
            });
        }
    }

    for term in custom_terms {
        let t = term.trim();
        if t.len() < 2 {
            continue;
        }
        let matched = if t.starts_with('/') && t.len() > 2 {
            if let Some(end) = t[1..].rfind('/') {
                RegexBuilder::new(&t[1..1 + end])
                    .case_insensitive(true)
                    .build()
                    .ok()
                    .and_then(|re| re.find(&normalized).map(|m| m.as_str().to_string()))
            } else {
                None
            }
        } else if normalized.contains(&t.to_ascii_lowercase()) {
            Some(t.to_string())
        } else {
            None
        };
        if let Some(mt) = matched {
            hits.push(ModerationIncident {
                id: Uuid::new_v4().to_string(),
                timestamp: now,
                category: "custom_blocked".to_string(),
                category_label: "Custom Blocked Term".to_string(),
                severity: Severity::Warning,
                user_id: user_id.map(|s| s.to_string()),
                display_name: display_name.to_string(),
                world_name: world_name.map(|s| s.to_string()),
                source: source.to_string(),
                matched_term: mt,
                snippet: cleaned.chars().take(180).collect(),
                acknowledged: false,
            });
            break;
        }
    }

    hits
}

/// Computes repeat-offender ban suggestions from group audit logs (e.g., >= N kicks/warns within N days).
pub fn compute_suggested_bans(
    audit_logs: &[GroupAuditEntry],
    kick_threshold: usize,
    period_days: i64,
) -> Vec<SuggestedBanEntry> {
    let cutoff = chrono::Utc::now().timestamp_millis() - period_days * 86_400_000;
    let mut map: HashMap<String, SuggestedBanEntry> = HashMap::new();
    for log in audit_logs {
        let ts = chrono::DateTime::parse_from_rfc3339(&log.created_at)
            .map(|d| d.timestamp_millis())
            .unwrap_or(0);
        if ts < cutoff {
            continue;
        }
        let ev = log.event_type.to_ascii_lowercase();
        if !ev.contains("kick") && !ev.contains("warn") {
            continue;
        }
        let Some(key) = log
            .target_id
            .as_deref()
            .filter(|s| !s.is_empty())
            .map(|s| s.to_ascii_lowercase())
            .or_else(|| {
                log.target_display_name
                    .as_deref()
                    .filter(|s| !s.is_empty())
                    .map(|s| s.to_ascii_lowercase())
            })
        else {
            continue;
        };
        let entry = map.entry(key).or_insert_with(|| SuggestedBanEntry {
            user_id: log.target_id.clone(),
            display_name: log
                .target_display_name
                .clone()
                .or_else(|| log.target_id.clone())
                .unwrap_or_else(|| "Unknown".to_string()),
            kick_count: 0,
            event_types: Vec::new(),
            latest_at: log.created_at.clone(),
        });
        entry.kick_count += 1;
        if !entry.event_types.contains(&log.event_type) {
            entry.event_types.push(log.event_type.clone());
        }
        if log.created_at > entry.latest_at {
            entry.latest_at = log.created_at.clone();
        }
    }
    let mut out: Vec<SuggestedBanEntry> = map
        .into_values()
        .filter(|s| s.kick_count >= kick_threshold.max(1))
        .collect();
    out.sort_by(|a, b| b.kick_count.cmp(&a.kick_count));
    out
}

/// Finds group moderation audit entries in recent days lacking description AND lacking a local persistent note.
pub fn compute_outstanding_moderations(
    audit_logs: &[GroupAuditEntry],
    notes: &[PersistentNote],
    period_days: i64,
) -> Vec<GroupAuditEntry> {
    let cutoff = chrono::Utc::now().timestamp_millis() - period_days * 86_400_000;
    let noted_ids: HashSet<String> = notes
        .iter()
        .map(|n| n.entity_id.trim().to_ascii_lowercase())
        .collect();
    audit_logs
        .iter()
        .filter(|log| {
            let ts = chrono::DateTime::parse_from_rfc3339(&log.created_at)
                .map(|d| d.timestamp_millis())
                .unwrap_or(0);
            if ts < cutoff {
                return false;
            }
            let ev = log.event_type.to_ascii_lowercase();
            let is_mod = ev.contains("ban") || ev.contains("kick") || ev.contains("warn") || ev.contains("remove");
            if !is_mod {
                return false;
            }
            let has_desc = log
                .description
                .as_deref()
                .map(|d| d.trim().len() > 10)
                .unwrap_or(false);
            let has_note = log
                .target_id
                .as_deref()
                .map(|tid| noted_ids.contains(&tid.to_ascii_lowercase()))
                .unwrap_or(false);
            !has_desc && !has_note
        })
        .cloned()
        .collect()
}

/// Groups entity tags cleanly onto live player / roster tags list.
pub fn format_entity_tags_summary(tags: &[EntityTagRecord]) -> String {
    tags.iter()
        .map(|t| t.tag_name.as_str())
        .collect::<Vec<_>>()
        .join(", ")
}
