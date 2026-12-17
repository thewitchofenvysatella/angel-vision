use crate::engine::{SentinelEngine, Snapshot};
use crate::models::{
    decode_behavior_code, encode_behavior_code, AssociateLink, AutoShieldFlags,
    CachedUserProfileDetail, CoInstanceCluster, CoInstanceLink, CustomTag, EntityTagRecord,
    InstanceHistoryRecord, InstanceParticipantRecord, LastInstanceMemory, LivePlayer,
    MultiPlaceLink, MutualEntityRef, NoteEntityType, PersistentNote, PlayerGroupSummary,
    ProfileChangeRecord, Severity, SharedInstanceRecord, UserActivityProfile,
    UserBehaviorReportCode, UserCommonAvatar, UserLastSeenDetail, WatchlistEntry,
    BEHAVIOR_CATALOG,
};
use crate::theme::{
    self, ACCENT_BLUE, ACCENT_CYAN, ACCENT_PURPLE, BG_CARD, BG_CARD_ALT, SEV_HIGH, SEV_INFO,
    SEV_TRUSTED, SEV_WARNING, TEXT_DIM, TEXT_MAIN, TEXT_MUTED,
};
use chrono::TimeZone;
use egui::{Color32, ColorImage, RichText, TextureHandle, TextureOptions, Ui};
use std::collections::{HashMap, HashSet};
use uuid::Uuid;

pub fn is_avatar_watched(
    snap: &Snapshot,
    avatar_id: Option<&str>,
    avatar_name: &str,
) -> bool {
    let aid_low = avatar_id.unwrap_or("").trim().to_ascii_lowercase();
    let name_low = avatar_name.trim().to_ascii_lowercase();
    snap.watchlist.iter().any(|w| {
        if w.entity_type != "avatar" {
            return false;
        }
        let t = w.target_value.trim().to_ascii_lowercase();
        (!aid_low.is_empty() && t == aid_low)
            || (!name_low.is_empty() && (t == name_low || w.display_name.trim().eq_ignore_ascii_case(&name_low)))
    })
}

pub fn toggle_watch_avatar(
    engine: &SentinelEngine,
    snap: &Snapshot,
    avatar_id: Option<&str>,
    avatar_name: &str,
    author: Option<&str>,
) {
    let aid = avatar_id.map(str::trim).filter(|s| !s.is_empty());
    let aid_low = aid.unwrap_or("").to_ascii_lowercase();
    let name_low = avatar_name.trim().to_ascii_lowercase();
    let existing: Vec<String> = snap
        .watchlist
        .iter()
        .filter(|w| {
            if w.entity_type != "avatar" {
                return false;
            }
            let t = w.target_value.trim().to_ascii_lowercase();
            (!aid_low.is_empty() && t == aid_low)
                || (!name_low.is_empty() && (t == name_low || w.display_name.trim().eq_ignore_ascii_case(&name_low)))
        })
        .map(|w| w.id.clone())
        .collect();
    if !existing.is_empty() {
        for id in existing {
            engine.delete_watchlist(&id);
        }
        return;
    }
    let target = aid.unwrap_or(avatar_name.trim()).to_string();
    if target.is_empty() {
        return;
    }
    let display = if avatar_name.trim().is_empty() {
        target.clone()
    } else {
        avatar_name.trim().to_string()
    };
    let notes = match author.filter(|a| !a.trim().is_empty()) {
        Some(a) => format!("Watched avatar by {}", a.trim()),
        None => "Watched avatar target".to_string(),
    };
    engine.upsert_watchlist(WatchlistEntry {
        id: format!("wl-avatar-{}", target.to_ascii_lowercase()),
        entity_type: "avatar".to_string(),
        target_value: target,
        display_name: display,
        severity: Severity::High,
        priority: 2,
        tags: vec!["AvatarWatch".to_string()],
        notes,
        alert_on_join: true,
        alert_on_online: false,
        alert_on_offline: false,
        sound_enabled: true,
        tts_enabled: true,
        silent: false,
        auto_shield: AutoShieldFlags::default(),
        last_known_state: "unknown".to_string(),
        last_known_location: None,
        last_status_change: None,
        created_at: 0,
        updated_at: 0,
    });
}

pub fn fmt_ts(ms: i64) -> String {
    chrono::Local
        .timestamp_millis_opt(ms)
        .single()
        .map(|dt| dt.format("%m/%d %H:%M:%S").to_string())
        .unwrap_or_else(|| "—".to_string())
}

pub fn fmt_ts_short(ms: i64) -> String {
    chrono::Local
        .timestamp_millis_opt(ms)
        .single()
        .map(|dt| dt.format("%H:%M:%S").to_string())
        .unwrap_or_else(|| "—".to_string())
}

pub fn fmt_duration(secs: i64) -> String {
    let s = secs.max(0);
    if s < 60 {
        format!("{}s", s)
    } else if s < 3600 {
        format!("{}m {}s", s / 60, s % 60)
    } else {
        format!("{}h {}m", s / 3600, (s % 3600) / 60)
    }
}

pub fn fmt_rel_ago(ms: i64) -> String {
    let now = chrono::Utc::now().timestamp_millis();
    let diff = ((now - ms) / 1000).max(0);
    if diff < 60 {
        format!("{}s ago", diff)
    } else if diff < 3600 {
        format!("{}m ago", diff / 60)
    } else if diff < 86400 {
        format!("{}h ago", diff / 3600)
    } else {
        format!("{}d ago", diff / 86400)
    }
}

pub fn mask_str<'a>(raw: &'a str, streamer_mode: bool) -> String {
    if !streamer_mode {
        return raw.to_string();
    }
    let chs: Vec<char> = raw.chars().collect();
    if chs.len() <= 2 {
        "**".to_string()
    } else {
        format!("{}{}***", chs[0], chs[1])
    }
}

pub fn trust_rank_color(rank: Option<&str>) -> Color32 {
    match rank.unwrap_or("").to_ascii_lowercase().as_str() {
        "vrchat team" => Color32::from_rgb(248, 113, 113),
        "trusted user" => Color32::from_rgb(192, 132, 252),
        "known user" => Color32::from_rgb(251, 146, 60),
        "user" => Color32::from_rgb(52, 211, 153),
        "new user" => Color32::from_rgb(96, 165, 250),
        "visitor" => Color32::from_rgb(156, 163, 175),
        _ => TEXT_DIM,
    }
}

/// Caches decoded egui textures (logo + local PNG screenshots + remote VRChat profile thumbnails).
pub struct TextureCache {
    textures: HashMap<String, Option<TextureHandle>>,
    pending_http: HashMap<String, std::sync::mpsc::Receiver<Option<Vec<u8>>>>,
}

impl Default for TextureCache {
    fn default() -> Self {
        Self {
            textures: HashMap::new(),
            pending_http: HashMap::new(),
        }
    }
}

impl TextureCache {
    pub fn get_embedded_logo(&mut self, ctx: &egui::Context) -> Option<&TextureHandle> {
        if !self.textures.contains_key("__logo__") {
            let bytes = include_bytes!("../../assets/logo.jpg");
            let tex = decode_bytes_to_texture(ctx, "sentinel_logo", bytes, 160);
            self.textures.insert("__logo__".to_string(), tex);
        }
        self.textures.get("__logo__").and_then(|o| o.as_ref())
    }

    pub fn get_url_thumbnail(
        &mut self,
        ctx: &egui::Context,
        url: &str,
        max_dim: usize,
    ) -> Option<&TextureHandle> {
        let u = url.trim();
        if !u.starts_with("https://") && !u.starts_with("http://") {
            return None;
        }
        let cache_key = format!("url:{}", u);
        if self.textures.contains_key(&cache_key) {
            return self.textures.get(&cache_key).and_then(|o| o.as_ref());
        }
        let mut finished: Option<Option<Vec<u8>>> = None;
        if let Some(rx) = self.pending_http.get(&cache_key) {
            match rx.try_recv() {
                Ok(bytes_opt) => finished = Some(bytes_opt),
                Err(std::sync::mpsc::TryRecvError::Disconnected) => finished = Some(None),
                Err(std::sync::mpsc::TryRecvError::Empty) => {}
            }
        }
        if let Some(bytes_opt) = finished {
            self.pending_http.remove(&cache_key);
            let tex = bytes_opt
                .as_deref()
                .and_then(|b| decode_bytes_to_texture(ctx, &cache_key, b, max_dim as u32));
            self.textures.insert(cache_key.clone(), tex);
            return self.textures.get(&cache_key).and_then(|o| o.as_ref());
        }
        if !self.pending_http.contains_key(&cache_key) {
            let (tx, rx) = std::sync::mpsc::channel();
            let req_url = u.to_string();
            let ctx_bg = ctx.clone();
            std::thread::spawn(move || {
                use std::io::Read as _;
                let tls = ureq::tls::TlsConfig::builder()
                    .provider(ureq::tls::TlsProvider::NativeTls)
                    .build();
                let agent: ureq::Agent = ureq::Agent::config_builder()
                    .tls_config(tls)
                    .timeout_global(Some(std::time::Duration::from_secs(12)))
                    .http_status_as_error(false)
                    .user_agent("AngelVision/0.2")
                    .build()
                    .into();
                let fetched = agent.get(&req_url).call().ok().and_then(|resp| {
                    if !resp.status().is_success() {
                        return None;
                    }
                    let mut buf = Vec::new();
                    let mut reader = resp.into_body().into_reader().take(6 * 1024 * 1024);
                    if reader.read_to_end(&mut buf).is_ok() && !buf.is_empty() {
                        Some(buf)
                    } else {
                        None
                    }
                });
                let _ = tx.send(fetched);
                ctx_bg.request_repaint();
            });
            self.pending_http.insert(cache_key, rx);
        }
        None
    }

    pub fn get_file_thumbnail(
        &mut self,
        ctx: &egui::Context,
        path: &str,
        max_dim: u32,
    ) -> Option<&TextureHandle> {
        let key = format!("file:{}:{}", max_dim, path);
        if !self.textures.contains_key(&key) {
            let tex = if self.textures.len() > 80 {
                // Keep texture memory bounded
                None
            } else if let Ok(bytes) = std::fs::read(path) {
                decode_bytes_to_texture(ctx, &key, &bytes, max_dim)
            } else {
                None
            };
            self.textures.insert(key.clone(), tex);
        }
        self.textures.get(&key).and_then(|o| o.as_ref())
    }
}

fn decode_bytes_to_texture(
    ctx: &egui::Context,
    name: &str,
    bytes: &[u8],
    max_dim: u32,
) -> Option<TextureHandle> {
    let img = image::load_from_memory(bytes).ok()?;
    let resized = if img.width() > max_dim || img.height() > max_dim {
        img.thumbnail(max_dim, max_dim)
    } else {
        img
    };
    let rgba = resized.to_rgba8();
    let size = [rgba.width() as usize, rgba.height() as usize];
    let color_img = ColorImage::from_rgba_unmultiplied(size, rgba.as_raw());
    Some(ctx.load_texture(name, color_img, TextureOptions::LINEAR))
}

#[derive(Debug, Clone)]
pub struct PlayerModalDossierCache {
    pub loaded_for_key: String,
    pub loaded_at: std::time::Instant,
    pub notes: Vec<PersistentNote>,
    pub tags: Vec<EntityTagRecord>,
    pub co_links: Vec<CoInstanceLink>,
    pub cached_groups: Vec<PlayerGroupSummary>,
    pub cached_mf: Vec<MutualEntityRef>,
    pub cached_mg: Vec<MutualEntityRef>,
    pub profile_changes: Vec<ProfileChangeRecord>,
    pub act_prof: UserActivityProfile,
    pub multi_place: Vec<MultiPlaceLink>,
    pub co_clusters: Vec<CoInstanceCluster>,
    pub shared_insts: Vec<SharedInstanceRecord>,
    pub common_avatars: Vec<UserCommonAvatar>,
    pub last_seen_detail: Option<UserLastSeenDetail>,
    pub cached_profile: Option<CachedUserProfileDetail>,
}

pub fn mod_hl_tuple<'a>(
    snap: &'a Snapshot,
    user_id: Option<&str>,
    user_key: Option<&str>,
    display_name: &str,
) -> Option<(&'a str, Color32, &'a str)> {
    snap.mod_highlight_for(user_id, user_key, display_name).map(|hl| {
        (
            hl.badge_label.as_str(),
            theme::parse_hex_color(&hl.color_hex, ACCENT_CYAN),
            hl.detail.as_str(),
        )
    })
}

#[derive(Debug, Clone)]
pub struct PlayerModalTarget {
    pub user_key: String,
    pub user_id: Option<String>,
    pub display_name: String,
    pub modal_tab: u8, // 0=Overview/Notes, 1=Groups/Mutuals, 2=ProfileChanges/Assoc
    pub new_note_cat: String,
    pub new_note_sev: Severity,
    pub new_note_text: String,
    pub new_note_pinned: bool,
    pub new_note_show_join: bool,
    pub wl_priority: u8,
    pub wl_severity: Severity,
    pub wl_notes: String,
    pub enc_draft: String,
    pub enc_loaded_for: String,
    pub selected_behaviors: Vec<String>,
    pub behavior_severity: Severity,
    pub behavior_note: String,
    pub generated_behavior_code: String,
    pub behavior_code_status: Option<String>,
    pub import_behavior_code: String,
    pub dossier_cache: Option<PlayerModalDossierCache>,
    pub auto_enriched_uid: Option<String>,
}

impl PlayerModalTarget {
    pub fn open_for(p: &LivePlayer) -> Self {
        Self {
            user_key: p.key.clone(),
            user_id: p.user_id.clone(),
            display_name: p.display_name.clone(),
            modal_tab: 0,
            new_note_cat: "General".to_string(),
            new_note_sev: Severity::Info,
            new_note_text: String::new(),
            new_note_pinned: true,
            new_note_show_join: true,
            wl_priority: 2,
            wl_severity: Severity::High,
            wl_notes: String::new(),
            enc_draft: p.encounter_note.clone(),
            enc_loaded_for: p.key.clone(),
            selected_behaviors: Vec::new(),
            behavior_severity: Severity::High,
            behavior_note: String::new(),
            generated_behavior_code: String::new(),
            behavior_code_status: None,
            import_behavior_code: String::new(),
            dossier_cache: None,
            auto_enriched_uid: None,
        }
    }

    pub fn open_basic(user_key: String, user_id: Option<String>, display_name: String) -> Self {
        Self {
            user_key,
            user_id,
            display_name,
            modal_tab: 0,
            new_note_cat: "General".to_string(),
            new_note_sev: Severity::Info,
            new_note_text: String::new(),
            new_note_pinned: true,
            new_note_show_join: true,
            wl_priority: 2,
            wl_severity: Severity::High,
            wl_notes: String::new(),
            enc_draft: String::new(),
            enc_loaded_for: String::new(),
            selected_behaviors: Vec::new(),
            behavior_severity: Severity::High,
            behavior_note: String::new(),
            generated_behavior_code: String::new(),
            behavior_code_status: None,
            import_behavior_code: String::new(),
            dossier_cache: None,
            auto_enriched_uid: None,
        }
    }
}

/// Renders vivid screenshot-style relationship pills:
/// - Magenta pill for Direct VRChat Friend with a flagged user
/// - Warm amber/copper pills for shared groups, mutual friends, mutual groups, and co-instance counts
/// - Violet/gold pills for multi-person co-instance clusters (3+ people repeatedly in the same instances)
pub fn render_associate_and_cluster_pills(
    ui: &mut Ui,
    associate_links: &[AssociateLink],
    co_clusters: &[CoInstanceCluster],
    streamer_mode: bool,
) {
    if associate_links.is_empty() && co_clusters.is_empty() {
        return;
    }
    let magenta = Color32::from_rgb(236, 72, 153);
    let copper = Color32::from_rgb(217, 119, 6);
    let cluster_col = Color32::from_rgb(168, 85, 247);

    ui.horizontal_wrapped(|ui| {
        let max_inline = 8usize;
        for link in associate_links.iter().take(max_inline) {
            let col = if link.relation_type == "direct_friend" {
                magenta
            } else {
                copper
            };
            let label = if streamer_mode {
                format!("↔ {}", link.relation_type.replace('_', " "))
            } else if (link.relation_type == "shared_group" || link.relation_type == "shared_mutual_group")
                && !link.shared_items.is_empty()
            {
                let preview: Vec<&str> = link.shared_items.iter().take(2).map(|s| s.as_str()).collect();
                let more = if link.shared_items.len() > 2 {
                    format!(" +{}", link.shared_items.len() - 2)
                } else {
                    String::new()
                };
                format!("↔ {}: {}{}", link.detail, preview.join(", "), more)
            } else {
                format!("↔ {}", link.detail)
            };
            let shown_label = theme::truncate_ellipsis(&label, 58);
            let hover = if link.shared_items.is_empty() {
                link.detail.clone()
            } else {
                format!("{}\nShared: {}", link.detail, link.shared_items.join(", "))
            };
            let fill = Color32::from_rgba_unmultiplied(col.r(), col.g(), col.b(), 30);
            let frame = egui::Frame::none()
                .fill(fill)
                .stroke(egui::Stroke::new(1.0_f32, Color32::from_rgba_unmultiplied(col.r(), col.g(), col.b(), 125)))
                .rounding(8.0)
                .inner_margin(egui::Margin::symmetric(5.5, 1.0));
            let resp = frame
                .show(ui, |ui| {
                    ui.style_mut().wrap_mode = Some(egui::TextWrapMode::Truncate);
                    ui.label(
                        RichText::new(&shown_label)
                            .size(9.8)
                            .strong()
                            .color(if link.relation_type == "direct_friend" {
                                Color32::from_rgb(251, 207, 232)
                            } else {
                                Color32::from_rgb(254, 215, 170)
                            }),
                    );
                })
                .response;
            resp.on_hover_text(hover);
        }
        if associate_links.len() > max_inline {
            theme::badge_pill(
                ui,
                &format!("+{} links (click More)", associate_links.len() - max_inline),
                copper,
            );
        }

        for cl in co_clusters.iter().take(4) {
            let names: Vec<String> = cl
                .members
                .iter()
                .take(4)
                .map(|(_, n)| mask_str(n, streamer_mode))
                .collect();
            let extra = if cl.members.len() > 4 {
                format!(" +{}", cl.members.len() - 4)
            } else {
                String::new()
            };
            let lbl = theme::truncate_ellipsis(
                &format!(
                    "↔ Multi-Instance Group ({}x together): {}{}",
                    cl.shared_instances,
                    names.join(", "),
                    extra
                ),
                58,
            );
            let hover = if cl.sample_worlds.is_empty() {
                format!(
                    "All {} users appeared together in {} same instances.",
                    cl.members.len() + 1,
                    cl.shared_instances
                )
            } else {
                format!(
                    "All {} users appeared together in {} same instances.\nSample worlds: {}",
                    cl.members.len() + 1,
                    cl.shared_instances,
                    cl.sample_worlds.join(", ")
                )
            };
            let fill = Color32::from_rgba_unmultiplied(cluster_col.r(), cluster_col.g(), cluster_col.b(), 40);
            let frame = egui::Frame::none()
                .fill(fill)
                .stroke(egui::Stroke::new(1.0_f32, Color32::from_rgba_unmultiplied(cluster_col.r(), cluster_col.g(), cluster_col.b(), 165)))
                .rounding(10.0)
                .inner_margin(egui::Margin::symmetric(7.0, 2.0));
            frame
                .show(ui, |ui| {
                    ui.style_mut().wrap_mode = Some(egui::TextWrapMode::Truncate);
                    ui.label(
                        RichText::new(&lbl)
                            .size(10.0)
                            .strong()
                            .color(Color32::from_rgb(233, 213, 255)),
                    );
                })
                .response
                .on_hover_text(hover);
        }
    });
}

/// Renders a single Group pill with a click menu to Watch Group, Tag Group,
/// Tag All Members of the Group, or Watchlist All Members of the Group.
pub fn render_group_pill_with_menu(
    ui: &mut Ui,
    g: &PlayerGroupSummary,
    custom_tags: &[CustomTag],
    owner_label: &str,
    engine: &SentinelEngine,
) {
    let text = match &g.short_code {
        Some(sc) if !sc.trim().is_empty() => format!("{} [{}]", g.name, sc.trim()),
        _ => g.name.clone(),
    };
    let shown_text = theme::truncate_ellipsis(&text, 34);
    let pill_col = if g.is_representing {
        ACCENT_CYAN
    } else {
        Color32::from_rgb(96, 165, 250)
    };
    let bg = Color32::from_rgba_unmultiplied(30, 58, 138, 110);
    let stroke = Color32::from_rgba_unmultiplied(pill_col.r(), pill_col.g(), pill_col.b(), 120);
    egui::Frame::none()
        .fill(bg)
        .stroke(egui::Stroke::new(1.0_f32, stroke))
        .rounding(5.0)
        .inner_margin(egui::Margin::symmetric(5.0, 1.5))
        .show(ui, |ui| {
            ui.style_mut().wrap_mode = Some(egui::TextWrapMode::Truncate);
            ui.menu_button(
                RichText::new(&shown_text)
                    .size(10.5)
                    .color(Color32::from_rgb(191, 219, 254)),
                |ui| {
                    ui.set_min_width(210.0);
                    ui.label(RichText::new(&g.name).strong().color(TEXT_MAIN));
                    ui.label(RichText::new(&g.id).size(10.0).color(TEXT_DIM));
                    if let Some(mc) = g.member_count {
                        ui.label(RichText::new(format!("{} members", mc)).size(10.5).color(TEXT_MUTED));
                    }
                    ui.separator();
                    if ui.button("+ Watchlist This Group").clicked() {
                        engine.upsert_watchlist(WatchlistEntry {
                            id: format!("wl-group-{}", g.id),
                            entity_type: "group".to_string(),
                            target_value: g.id.clone(),
                            display_name: g.name.clone(),
                            severity: Severity::High,
                            priority: 2,
                            tags: vec!["GroupWatch".to_string()],
                            notes: format!("Added from {}'s groups", owner_label),
                            alert_on_join: true,
                            alert_on_online: false,
                            alert_on_offline: false,
                            sound_enabled: true,
                            tts_enabled: true,
                            silent: false,
                            auto_shield: AutoShieldFlags::default(),
                            last_known_state: "unknown".to_string(),
                            last_known_location: None,
                            last_status_change: None,
                            created_at: 0,
                            updated_at: 0,
                        });
                        ui.close_menu();
                    }
                    if ui.button("Watchlist ALL Members of Group (P2)").clicked() {
                        engine.bulk_watchlist_group_members(
                            &g.id,
                            &g.name,
                            2,
                            Severity::High,
                            "GroupWatch",
                        );
                        ui.close_menu();
                    }
                    ui.menu_button("Tag ALL Members of Group ->", |ui| {
                        for ct in custom_tags {
                            let c = theme::parse_hex_color(&ct.color, ACCENT_CYAN);
                            if ui
                                .button(RichText::new(&ct.name).color(c))
                                .clicked()
                            {
                                engine.bulk_tag_group_members(&g.id, &g.name, &ct.name, &ct.color);
                                ui.close_menu();
                            }
                        }
                    });
                    if ui.button("Open on VRChat.com").clicked() {
                        crate::win32::open_external_url(&format!(
                            "https://vrchat.com/home/group/{}",
                            g.id
                        ));
                        ui.close_menu();
                    }
                },
            );
        });
}

/// Renders the screenshot-style bottom Groups strip (`Groups (69): [pill] ... +63 more...`)
/// AND when expanded inline shows ALL Groups, Mutual Friends, Known Relations,
/// Multi-Person Co-Instance Clusters, and Shared Instances!
#[allow(clippy::too_many_arguments)]
pub fn render_expandable_card_intel(
    ui: &mut Ui,
    expand_key: &str,
    expanded_set: &mut HashSet<String>,
    owner_name: &str,
    user_key: &str,
    user_id: Option<&str>,
    is_friend: bool,
    groups: &[PlayerGroupSummary],
    mutual_friends: &[MutualEntityRef],
    mutual_groups: &[MutualEntityRef],
    associate_links: &[AssociateLink],
    co_links: &[CoInstanceLink],
    co_clusters: &[CoInstanceCluster],
    shared_instances_opt: Option<&[SharedInstanceRecord]>,
    custom_tags: &[CustomTag],
    streamer_mode: bool,
    engine: &SentinelEngine,
) {
    let is_expanded = expanded_set.contains(expand_key);
    let preview_count = 6usize;

    // Surface common groups with You & other users directly so users never have to hunt for them
    let shared_grp_links: Vec<&AssociateLink> = associate_links
        .iter()
        .filter(|l| {
            (l.relation_type == "shared_group" || l.relation_type == "shared_mutual_group")
                && !l.shared_items.is_empty()
        })
        .collect();
    if !mutual_groups.is_empty() || !shared_grp_links.is_empty() {
        ui.horizontal_wrapped(|ui| {
            if !mutual_groups.is_empty() {
                ui.label(
                    RichText::new(format!("Common Groups w/ You ({}):", mutual_groups.len()))
                        .size(10.5)
                        .strong()
                        .color(ACCENT_BLUE),
                );
                let show_mg = if is_expanded { mutual_groups.len() } else { 8usize.min(mutual_groups.len()) };
                for m in mutual_groups.iter().take(show_mg) {
                    theme::badge_pill(ui, &m.name, ACCENT_BLUE);
                }
                if !is_expanded && mutual_groups.len() > show_mg {
                    theme::badge_pill(
                        ui,
                        &format!("+{} more common", mutual_groups.len() - show_mg),
                        ACCENT_BLUE,
                    );
                }
            }
            for link in shared_grp_links.iter().take(if is_expanded { 10 } else { 3 }) {
                ui.label(
                    RichText::new(format!(
                        "w/ {}: {}",
                        mask_str(&link.target_display_name, streamer_mode),
                        link.shared_items.join(", ")
                    ))
                    .size(10.2)
                    .color(Color32::from_rgb(254, 215, 170)),
                );
            }
        });
    }

    ui.horizontal_wrapped(|ui| {
        ui.label(
            RichText::new(format!("Groups ({}):", groups.len()))
                .size(10.5)
                .color(TEXT_DIM),
        );
        if groups.is_empty() {
            ui.label(
                RichText::new("none cached yet")
                    .size(10.5)
                    .italics()
                    .color(TEXT_DIM),
            );
        } else {
            let show_n = if is_expanded { groups.len() } else { preview_count.min(groups.len()) };
            for g in groups.iter().take(show_n) {
                render_group_pill_with_menu(ui, g, custom_tags, owner_name, engine);
            }
        }

        let remaining = groups.len().saturating_sub(preview_count);
        let toggle_lbl = if is_expanded {
            "▲ Show less".to_string()
        } else if remaining > 0 {
            format!("+{} more... (groups, friends & instances)", remaining)
        } else {
            "More details (friends, relations & instances)".to_string()
        };
        if ui
            .add(
                egui::Button::new(
                    RichText::new(toggle_lbl)
                        .size(10.5)
                        .strong()
                        .color(ACCENT_CYAN),
                )
                .frame(false),
            )
            .clicked()
        {
            if is_expanded {
                expanded_set.remove(expand_key);
            } else {
                expanded_set.insert(expand_key.to_string());
            }
        }
    });

    if !is_expanded {
        return;
    }

    // Inline Expanded Intelligence Drawer
    ui.add_space(4.0);
    theme::highlighted_card_frame(Color32::from_rgb(45, 58, 86), BG_CARD_ALT).show(ui, |ui| {
        // 1. Friends & Mutual Friends
        ui.horizontal_wrapped(|ui| {
            ui.label(
                RichText::new(format!(
                    "Friends / Mutual Friends ({}):",
                    mutual_friends.len()
                ))
                .size(11.0)
                .strong()
                .color(ACCENT_PURPLE),
            );
            if is_friend {
                theme::badge_pill(ui, "Direct VRChat Friend", SEV_TRUSTED);
            }
            if mutual_friends.is_empty() {
                ui.label(RichText::new("None cached").size(10.5).color(TEXT_DIM));
            } else {
                for m in mutual_friends {
                    theme::badge_pill(ui, &mask_str(&m.name, streamer_mode), ACCENT_PURPLE);
                }
            }
        });

        // 2. Mutual Groups
        if !mutual_groups.is_empty() {
            ui.add_space(3.0);
            ui.horizontal_wrapped(|ui| {
                ui.label(
                    RichText::new(format!("Mutual Groups ({}):", mutual_groups.len()))
                        .size(11.0)
                        .strong()
                        .color(ACCENT_BLUE),
                );
                for m in mutual_groups {
                    theme::badge_pill(ui, &m.name, ACCENT_BLUE);
                }
            });
        }

        // 3. Known Relations / Associate Links detail
        if !associate_links.is_empty() {
            ui.add_space(4.0);
            ui.label(
                RichText::new(format!(
                    "Known Relations & Associate Links ({}):",
                    associate_links.len()
                ))
                .size(11.0)
                .strong()
                .color(SEV_HIGH),
            );
            for link in associate_links {
                let items = if link.shared_items.is_empty() {
                    String::new()
                } else {
                    format!(" — [{}]", link.shared_items.join(", "))
                };
                ui.label(
                    RichText::new(format!(
                        "• {}{}",
                        if streamer_mode {
                            link.relation_type.clone()
                        } else {
                            link.detail.clone()
                        },
                        items
                    ))
                    .size(10.5)
                    .color(TEXT_MUTED),
                );
            }
        }

        // 4. Multi-Person Co-Instance Clusters (3+ people together multiple times)
        if !co_clusters.is_empty() {
            ui.add_space(4.0);
            ui.label(
                RichText::new(format!(
                    "Multi-Person Co-Instance Groups ({}):",
                    co_clusters.len()
                ))
                .size(11.0)
                .strong()
                .color(Color32::from_rgb(192, 132, 252)),
            );
            for cl in co_clusters {
                let names: Vec<String> = cl
                    .members
                    .iter()
                    .map(|(_, n)| mask_str(n, streamer_mode))
                    .collect();
                let worlds = if cl.sample_worlds.is_empty() {
                    String::new()
                } else {
                    format!(" (Worlds: {})", cl.sample_worlds.join(", "))
                };
                ui.label(
                    RichText::new(format!(
                        "• Seen together {}x with {}{}",
                        cl.shared_instances,
                        names.join(", "),
                        worlds
                    ))
                    .size(10.5)
                    .color(TEXT_MAIN),
                );
            }
        }

        // 5. Frequent Co-Seen Individuals + Shared Instance History
        ui.add_space(4.0);
        ui.horizontal_wrapped(|ui| {
            ui.label(
                RichText::new(format!(
                    "Frequently Co-Seen With ({}):",
                    co_links.len()
                ))
                .size(11.0)
                .strong()
                .color(ACCENT_CYAN),
            );
            if co_links.is_empty() {
                ui.label(RichText::new("No prior shared instances recorded yet").size(10.5).color(TEXT_DIM));
            } else {
                for cl in co_links.iter().take(12) {
                    theme::badge_pill(
                        ui,
                        &format!(
                            "{} ({}x)",
                            mask_str(&cl.other_display_name, streamer_mode),
                            cl.shared_instances
                        ),
                        if cl.shared_instances >= 3 {
                            SEV_WARNING
                        } else {
                            ACCENT_CYAN
                        },
                    );
                }
            }
        });

        let owned_instances;
        let instances_slice: &[SharedInstanceRecord] = match shared_instances_opt {
            Some(s) => s,
            None => {
                owned_instances = engine.list_user_shared_instances(user_key, user_id);
                &owned_instances
            }
        };
        if !instances_slice.is_empty() {
            ui.add_space(4.0);
            ui.label(
                RichText::new(format!(
                    "Instances Shared With Others (Last {}):",
                    instances_slice.len().min(8)
                ))
                .size(11.0)
                .strong()
                .color(TEXT_MAIN),
            );
            for inst in instances_slice.iter().take(8) {
                let peers: Vec<String> = inst
                    .others
                    .iter()
                    .take(8)
                    .map(|n| mask_str(n, streamer_mode))
                    .collect();
                let more = if inst.others.len() > 8 {
                    format!(" +{} others", inst.others.len() - 8)
                } else {
                    String::new()
                };
                ui.label(
                    RichText::new(format!(
                        "• [{}] {} — with: {}{}",
                        fmt_ts(inst.joined_at),
                        mask_str(&inst.world_name, streamer_mode),
                        if peers.is_empty() {
                            "solo / none logged".to_string()
                        } else {
                            peers.join(", ")
                        },
                        more
                    ))
                    .size(10.5)
                    .color(TEXT_MUTED),
                );
            }
        }
    });
}

pub fn render_entity_tag_chips(
    ui: &mut Ui,
    tags: &[EntityTagRecord],
    custom_tags: &[CustomTag],
    entity_type: NoteEntityType,
    entity_id: &str,
    entity_name: &str,
    engine: &SentinelEngine,
) {
    ui.horizontal_wrapped(|ui| {
        for et in tags {
            let col = theme::parse_hex_color(&et.color, ACCENT_CYAN);
            let resp = theme::clickable_badge(ui, &format!("{} ×", et.tag_name), col, true);
            if resp.on_hover_text("Click to remove tag").clicked() {
                engine.detach_entity_tag(entity_type, entity_id, &et.tag_name);
            }
        }
        ui.menu_button(
            RichText::new("+ Tag").size(10.5).color(ACCENT_CYAN),
            |ui| {
                ui.set_min_width(180.0);
                for ct in custom_tags {
                    let already = tags.iter().any(|t| t.tag_name.eq_ignore_ascii_case(&ct.name));
                    let col = theme::parse_hex_color(&ct.color, ACCENT_CYAN);
                    if ui
                        .selectable_label(
                            already,
                            RichText::new(&ct.name).size(11.5).color(col),
                        )
                        .clicked()
                    {
                        if already {
                            engine.detach_entity_tag(entity_type, entity_id, &ct.name);
                        } else {
                            engine.attach_entity_tag(
                                entity_type,
                                entity_id,
                                entity_name,
                                &ct.name,
                                &ct.color,
                            );
                        }
                        ui.close_menu();
                    }
                }
            },
        );
    });
}

pub fn quick_watchlist_upsert(
    engine: &SentinelEngine,
    user_id: Option<&str>,
    display_name: &str,
    location: Option<&str>,
    p1_critical: bool,
    tag: &str,
    note: &str,
) {
    let target_val = user_id
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or(display_name)
        .to_string();
    engine.upsert_watchlist(WatchlistEntry {
        id: format!("wl-user-{}", target_val.to_ascii_lowercase()),
        entity_type: "user".to_string(),
        target_value: target_val,
        display_name: display_name.to_string(),
        severity: if p1_critical {
            Severity::Critical
        } else {
            Severity::High
        },
        priority: if p1_critical { 1 } else { 2 },
        tags: vec![tag.to_string()],
        notes: note.to_string(),
        alert_on_join: true,
        alert_on_online: true,
        alert_on_offline: false,
        sound_enabled: true,
        tts_enabled: true,
        silent: false,
        auto_shield: AutoShieldFlags::default(),
        last_known_state: if location.is_some() {
            "in_instance".to_string()
        } else {
            "offline".to_string()
        },
        last_known_location: location.map(|s| s.to_string()),
        last_status_change: None,
        created_at: 0,
        updated_at: 0,
    });
}

pub fn render_player_modal(
    ctx: &egui::Context,
    modal_opt: &mut Option<PlayerModalTarget>,
    live_players: &[LivePlayer],
    recent_left: &[LivePlayer],
    last_disconnected: Option<&LastInstanceMemory>,
    custom_tags: &[CustomTag],
    instance_location: Option<&str>,
    active_group_id: Option<&str>,
    streamer_mode: bool,
    snap: &Snapshot,
    engine: &SentinelEngine,
    textures: &mut TextureCache,
    overlay_state: &mut crate::ui::overlays::OverlayState,
) {
    let Some(mut modal) = modal_opt.take() else {
        return;
    };

    let matches_modal = |p: &&LivePlayer| {
        p.key == modal.user_key
            || (modal.user_id.is_some() && p.user_id == modal.user_id)
            || p.display_name.eq_ignore_ascii_case(&modal.display_name)
    };
    let live_match = live_players
        .iter()
        .find(matches_modal)
        .or_else(|| recent_left.iter().find(matches_modal))
        .or_else(|| {
            last_disconnected
                .iter()
                .flat_map(|m| m.players.iter())
                .find(matches_modal)
        });

    if modal.enc_loaded_for != modal.user_key {
        modal.enc_loaded_for = modal.user_key.clone();
        modal.enc_draft = live_match
            .map(|p| p.encounter_note.clone())
            .unwrap_or_default();
    }

    let mut keep_open = true;
    let uid_eff = modal
        .user_id
        .clone()
        .or_else(|| live_match.and_then(|p| p.user_id.clone()));
    let entity_id = uid_eff.clone().unwrap_or_else(|| modal.user_key.clone());

    let need_dossier_reload = modal
        .dossier_cache
        .as_ref()
        .map(|c| c.loaded_for_key != modal.user_key || c.loaded_at.elapsed().as_secs_f32() >= 2.5)
        .unwrap_or(true);
    if need_dossier_reload {
        let (cached_groups, cached_mf, cached_mg) = if let Some(u) = &uid_eff {
            engine.get_cached_user_intel(u)
        } else {
            (Vec::new(), Vec::new(), Vec::new())
        };
        modal.dossier_cache = Some(PlayerModalDossierCache {
            loaded_for_key: modal.user_key.clone(),
            loaded_at: std::time::Instant::now(),
            notes: engine.notes_for_user(
                uid_eff.as_deref(),
                Some(&modal.user_key),
                Some(&modal.display_name),
            ),
            tags: engine.list_tags_for_entity(
                Some(NoteEntityType::User),
                Some(&entity_id),
                Some(&modal.display_name),
            ),
            co_links: engine.co_instance_links(&modal.user_key, uid_eff.as_deref()),
            cached_groups,
            cached_mf,
            cached_mg,
            profile_changes: uid_eff
                .as_deref()
                .map(|u| engine.list_profile_changes_for(Some(u)))
                .unwrap_or_default(),
            act_prof: engine.get_user_activity_profile(
                &modal.user_key,
                uid_eff.as_deref(),
                &modal.display_name,
            ),
            multi_place: engine.get_multi_place_links(&modal.user_key, uid_eff.as_deref()),
            co_clusters: engine.get_co_instance_clusters(&modal.user_key, uid_eff.as_deref()),
            shared_insts: engine.list_user_shared_instances(&modal.user_key, uid_eff.as_deref()),
            common_avatars: engine.get_user_common_avatars(
                &modal.user_key,
                uid_eff.as_deref(),
                &modal.display_name,
            ),
            last_seen_detail: engine.get_user_last_seen_detail(
                &modal.user_key,
                uid_eff.as_deref(),
                &modal.display_name,
            ),
            cached_profile: uid_eff
                .as_deref()
                .and_then(|u| engine.get_cached_profile_detail(u)),
        });
    }
    if let Some(ref u) = uid_eff {
        let needs_api = live_match.map(|p| !p.api_enriched).unwrap_or(true);
        if needs_api
            && snap.auth.status == crate::models::AuthStatus::Authenticated
            && !snap.api_offline_mode
            && modal.auto_enriched_uid.as_deref() != Some(u.as_str())
        {
            modal.auto_enriched_uid = Some(u.clone());
            engine.enrich_player_now(u.clone(), modal.display_name.clone());
        }
    }
    let dc = modal.dossier_cache.as_ref().unwrap().clone();
    let mut jump_to_player: Option<PlayerModalTarget> = None;
    let notes = &dc.notes;
    let tags = &dc.tags;
    let co_links = &dc.co_links;
    let groups = live_match
        .filter(|p| !p.groups.is_empty())
        .map(|p| p.groups.clone())
        .unwrap_or_else(|| dc.cached_groups.clone());
    let mf = live_match
        .filter(|p| !p.mutual_friends.is_empty())
        .map(|p| p.mutual_friends.clone())
        .unwrap_or_else(|| dc.cached_mf.clone());
    let mg = live_match
        .filter(|p| !p.mutual_groups.is_empty())
        .map(|p| p.mutual_groups.clone())
        .unwrap_or_else(|| dc.cached_mg.clone());
    let profile_changes = &dc.profile_changes;

    let screen = ctx.screen_rect();
    let max_w = (screen.width() - 48.0).clamp(400.0, 720.0);
    let max_h = (screen.height() - 64.0).clamp(360.0, 640.0);
    let def_w = (screen.width() * 0.56).clamp(400.0, 620.0).min(max_w);
    let def_h = (screen.height() * 0.70).clamp(360.0, 540.0).min(max_h);

    egui::Window::new(format!("Player Dossier — {}", theme::truncate_ellipsis(&mask_str(&modal.display_name, streamer_mode), 28)))
        .id(egui::Id::new("player_dossier_modal"))
        .open(&mut keep_open)
        .constrain(true)
        .default_pos(screen.center())
        .pivot(egui::Align2::CENTER_CENTER)
        .default_width(def_w)
        .default_height(def_h)
        .max_width(max_w)
        .max_height(max_h)
        .resizable(true)
        .frame(
            egui::Frame::window(&ctx.style())
                .fill(Color32::from_rgb(8, 8, 12))
                .stroke(egui::Stroke::new(1.0_f32, Color32::from_rgb(44, 48, 66))),
        )
        .show(ctx, |ui| {
            ui.set_max_width(ui.available_width());
            // Identity Header (with Profile Photo, Pronouns, Trust Rank, Status & Bio)
            let prof_thumb = live_match
                .and_then(|p| p.thumbnail_url.as_deref())
                .or_else(|| dc.cached_profile.as_ref().and_then(|c| c.thumbnail_url.as_deref()));
            let prof_pronouns = live_match
                .and_then(|p| p.pronouns.as_deref())
                .or_else(|| {
                    dc.cached_profile
                        .as_ref()
                        .map(|c| c.pronouns.as_str())
                        .filter(|s| !s.trim().is_empty())
                });
            let prof_trust = live_match
                .and_then(|p| p.trust_rank.as_deref())
                .or_else(|| dc.cached_profile.as_ref().and_then(|c| c.trust_rank.as_deref()));
            let prof_status = live_match
                .and_then(|p| p.status_description.as_deref())
                .or_else(|| {
                    dc.cached_profile
                        .as_ref()
                        .map(|c| c.status_description.as_str())
                        .filter(|s| !s.trim().is_empty())
                });
            let prof_bio = live_match
                .and_then(|p| p.bio.as_deref())
                .or_else(|| {
                    dc.cached_profile
                        .as_ref()
                        .map(|c| c.bio.as_str())
                        .filter(|s| !s.trim().is_empty())
                });
            let prof_platform = live_match
                .and_then(|p| p.last_platform.as_deref())
                .or_else(|| dc.cached_profile.as_ref().and_then(|c| c.last_platform.as_deref()));
            let prof_vrc_plus = live_match.map(|p| p.is_vrc_plus).unwrap_or(false)
                || dc.cached_profile.as_ref().map(|c| c.is_vrc_plus).unwrap_or(false);
            let prof_age_verified = live_match.map(|p| p.age_verified).unwrap_or(false)
                || dc.cached_profile.as_ref().map(|c| c.age_verified).unwrap_or(false);

            theme::card_frame().show(ui, |ui| {
                let header_hl = mod_hl_tuple(snap, uid_eff.as_deref(), Some(&modal.user_key), &modal.display_name);
                ui.horizontal(|ui| {
                    // Left 68x68 Rounded VRChat Profile Picture (or obsidian monogram fallback)
                    let tex_handle = prof_thumb.and_then(|u| textures.get_url_thumbnail(ctx, u, 160).cloned());
                    if let Some(tex) = tex_handle {
                        ui.add(
                            egui::Image::new((tex.id(), egui::vec2(68.0, 68.0)))
                                .rounding(10.0),
                        );
                    } else {
                        let initial: String = modal
                            .display_name
                            .chars()
                            .find(|c| c.is_alphanumeric())
                            .map(|c| c.to_uppercase().to_string())
                            .unwrap_or_else(|| "?".to_string());
                        let (r, _) = ui.allocate_exact_size(egui::vec2(68.0, 68.0), egui::Sense::hover());
                        let p = ui.painter_at(r);
                        p.rect_filled(r, 10.0, Color32::from_rgb(16, 22, 34));
                        p.rect_stroke(r, 10.0, egui::Stroke::new(1.0_f32, ACCENT_CYAN));
                        p.text(
                            r.center(),
                            egui::Align2::CENTER_CENTER,
                            initial,
                            egui::FontId::proportional(24.0),
                            ACCENT_CYAN,
                        );
                    }
                    ui.add_space(6.0);
                    ui.vertical(|ui| {
                        ui.horizontal_wrapped(|ui| {
                            if let Some((badge, hl_col, detail)) = header_hl {
                                theme::highlighted_card_frame(
                                    hl_col,
                                    Color32::from_rgba_unmultiplied(hl_col.r(), hl_col.g(), hl_col.b(), 34),
                                )
                                .show(ui, |ui| {
                                    ui.horizontal(|ui| {
                                        ui.label(
                                            RichText::new(mask_str(&modal.display_name, streamer_mode))
                                                .size(14.5)
                                                .strong()
                                                .color(hl_col),
                                        );
                                        theme::badge_pill(ui, badge, hl_col);
                                    });
                                })
                                .response
                                .on_hover_text(detail);
                            } else {
                                ui.label(
                                    RichText::new(mask_str(&modal.display_name, streamer_mode))
                                        .size(14.5)
                                        .strong()
                                        .color(TEXT_MAIN),
                                );
                            }
                            if let Some(tr) = prof_trust {
                                theme::badge_pill(ui, tr, trust_rank_color(Some(tr)));
                            }
                            if let Some(pn) = prof_pronouns.filter(|s| !s.trim().is_empty()) {
                                let pn_finding = crate::detection::scan_pronouns_concerning(
                                    Some(pn),
                                    &snap.settings.flagged_pronoun_keywords,
                                );
                                let (pn_txt, pn_col) = if let Some(f) = pn_finding {
                                    (format!("⚠ Pronouns: {} ({})", pn.trim(), f.reason), theme::sev_color(f.severity))
                                } else {
                                    (format!("Pronouns: {}", pn.trim()), ACCENT_CYAN)
                                };
                                theme::badge_pill(ui, &pn_txt, pn_col);
                            }
                            if let Some(p) = live_match {
                                if let Some(age) = p.account_age_days {
                                    theme::badge_pill(ui, &format!("{}d old", age), TEXT_MUTED);
                                }
                                if p.is_friend {
                                    theme::badge_pill(ui, "Friend", SEV_TRUSTED);
                                }
                            }
                            if let Some(plat) = prof_platform.filter(|s| !s.trim().is_empty()) {
                                theme::badge_pill(ui, plat, ACCENT_BLUE);
                            }
                            if prof_vrc_plus {
                                theme::badge_pill(ui, "VRC+", ACCENT_PURPLE);
                            }
                            if prof_age_verified {
                                theme::badge_pill(ui, "18+ Verified", ACCENT_CYAN);
                            }
                            if let Some(p) = live_match {
                                if p.trusted_ignored {
                                    theme::badge_pill(ui, "Trusted/Muted", SEV_TRUSTED);
                                }
                                if !p.trusted_ignored && p.bot_risk_score >= 45 {
                                    let bcol = if p.bot_risk_score >= 75 {
                                        crate::theme::SEV_CRITICAL
                                    } else {
                                        SEV_HIGH
                                    };
                                    theme::badge_pill(ui, &format!("BOT SCORE {}", p.bot_risk_score), bcol);
                                }
                            }
                        });
                        if let Some(uid) = &uid_eff {
                            ui.horizontal(|ui| {
                                ui.label(RichText::new(mask_str(uid, streamer_mode)).size(11.0).color(TEXT_DIM));
                                if ui.small_button("Copy ID").clicked() {
                                    ui.ctx().copy_text(uid.clone());
                                }
                                if ui.small_button("Open VRC Web Profile").clicked() {
                                    crate::win32::open_external_url(&format!("https://vrchat.com/home/user/{}", uid));
                                }
                            });
                        }
                        if let Some(sd) = prof_status.filter(|s| !s.trim().is_empty()) {
                            let st_finding = crate::detection::scan_status_concerning(
                                prof_status,
                                Some(sd),
                                &snap.settings.flagged_status_keywords,
                            );
                            if let Some(f) = st_finding {
                                ui.label(
                                    RichText::new(format!("⚠ Status ({}): {}", f.reason, sd))
                                        .size(11.2)
                                        .strong()
                                        .color(theme::sev_color(f.severity)),
                                );
                            } else {
                                ui.label(RichText::new(format!("Status: {}", sd)).size(11.2).color(ACCENT_CYAN));
                            }
                        }
                        if let Some(b) = prof_bio.filter(|s| !s.trim().is_empty()) {
                            ui.label(RichText::new(b).size(10.8).color(TEXT_MUTED));
                        }
                    });
                });
                ui.add_space(4.0);
                render_entity_tag_chips(
                    ui,
                    &tags,
                    custom_tags,
                    NoteEntityType::User,
                    &entity_id,
                    &modal.display_name,
                    engine,
                );
            });

            ui.add_space(6.0);
            // Quick actions toolbar
            ui.horizontal_wrapped(|ui| {
                if ui
                    .small_button("Copy Incident Report")
                    .on_hover_text("Copy structured Markdown evidence report (ID, avatar, groups, notes, tags, quotes) to clipboard")
                    .clicked()
                {
                    let md = engine.build_player_incident_markdown(
                        &modal.user_key,
                        uid_eff.as_deref(),
                        &modal.display_name,
                    );
                    ui.ctx().copy_text(md);
                }
                if ui
                    .small_button("Send Report -> Discord")
                    .on_hover_text("Send this player's Markdown incident dossier to your configured Discord Webhook")
                    .clicked()
                {
                    let md = engine.build_player_incident_markdown(
                        &modal.user_key,
                        uid_eff.as_deref(),
                        &modal.display_name,
                    );
                    engine.send_report_to_discord(
                        format!("Incident Report: {}", modal.display_name),
                        md,
                    );
                }
                if let Some(u) = &uid_eff {
                    if ui.button("Refresh API Profile").clicked() {
                        engine.enrich_player_now(u.clone(), modal.display_name.clone());
                    }
                    if ui.button("AI Background Check").clicked() {
                        engine.run_account_bg_check(
                            modal.user_key.clone(),
                            Some(u.clone()),
                            modal.display_name.clone(),
                        );
                    }
                }
                if ui.button("📋 F12 Report").clicked() {
                    overlay_state.f12_preselect_user =
                        Some((uid_eff.clone(), modal.display_name.clone()));
                    overlay_state.show_f12_report_overlay = true;
                }
                if let Some(u) = &uid_eff {
                    if let Some(p) = live_match {
                        if let Some(av) = &p.current_avatar_name {
                            let av_watched = is_avatar_watched(snap, p.current_avatar_id.as_deref(), av);
                            if theme::pill_toggle_button(
                                ui,
                                if av_watched { "👁 Watching Avi" } else { "+ Watch Avi" },
                                av_watched,
                                ACCENT_PURPLE,
                            )
                            .on_hover_text("Toggle Avatar Watchlist alert whenever anyone joins or swaps into this avatar")
                            .clicked()
                            {
                                toggle_watch_avatar(
                                    engine,
                                    snap,
                                    p.current_avatar_id.as_deref(),
                                    av,
                                    p.current_avatar_author.as_deref(),
                                );
                            }
                            if ui.button("AI Check Avatar").clicked() {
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
                        }
                    }
                    if ui.button("Friend Req").clicked() {
                        engine.send_friend_req(u.clone());
                    }
                    if let Some(loc) = instance_location {
                        if ui.button("Invite Here").clicked() {
                            engine.send_invite(u.clone(), loc.to_string());
                        }
                    }
                    let sh_avi = live_match.map(|p| p.shield_hide_avatar).unwrap_or(false);
                    let sh_mute = live_match.map(|p| p.shield_muted).unwrap_or(false);
                    let sh_chat = live_match.map(|p| p.shield_mute_chat).unwrap_or(false);
                    let sh_int = live_match.map(|p| p.shield_interact_off).unwrap_or(false);
                    let sh_blk = live_match.map(|p| p.shield_blocked).unwrap_or(false);
                    if theme::shield_toggle_pill(ui, if sh_avi { "Avi: HIDDEN" } else { "Hide Avi" }, sh_avi, SEV_WARNING).clicked() {
                        engine.toggle_player_shield(u, "hideAvatar", sh_avi);
                    }
                    if theme::shield_toggle_pill(ui, if sh_mute { "Voice: MUTED" } else { "Mute Voice" }, sh_mute, SEV_WARNING).clicked() {
                        engine.toggle_player_shield(u, "mute", sh_mute);
                    }
                    if theme::shield_toggle_pill(ui, if sh_chat { "Chat: MUTED" } else { "Mute Chat" }, sh_chat, SEV_WARNING).clicked() {
                        engine.toggle_player_shield(u, "muteChat", sh_chat);
                    }
                    if theme::shield_toggle_pill(ui, if sh_int { "Interact: OFF" } else { "No Interact" }, sh_int, ACCENT_BLUE).clicked() {
                        engine.toggle_player_shield(u, "interactOff", sh_int);
                    }
                    if theme::shield_toggle_pill(ui, if sh_blk { "BLOCKED" } else { "Block" }, sh_blk, crate::theme::SEV_CRITICAL).clicked() {
                        engine.toggle_player_shield(u, "block", sh_blk);
                    }
                    if let Some(gid) = active_group_id {
                        if theme::danger_button(ui, "Remove from Group")
                            .on_hover_text("Removes member from this VRChat Group. Note: live lobby kicks are performed in VRChat's in-game QuickMenu.")
                            .clicked()
                        {
                            engine.kick_group_member(gid.to_string(), u.clone(), modal.display_name.clone());
                        }
                        if theme::danger_button(ui, "Group Ban")
                            .on_hover_text("Bans user from active Group (blocks joining/rejoining any instance hosted by this Group)")
                            .clicked()
                        {
                            engine.ban_group_member(gid.to_string(), u.clone(), modal.display_name.clone());
                        }
                    }
                }
                if theme::pill_toggle_button(ui, "Log Warn", false, Color32::from_rgb(250, 204, 21))
                    .on_hover_text("Record an instance warning for this user and keep their username highlighted across sessions")
                    .clicked()
                {
                    engine.record_user_moderation_action(
                        uid_eff.clone(),
                        Some(modal.user_key.clone()),
                        modal.display_name.clone(),
                        "warn",
                        format!("Moderator warning logged on {}", modal.display_name),
                    );
                }
                if theme::pill_toggle_button(ui, "Log Kick", false, Color32::from_rgb(244, 114, 182))
                    .on_hover_text("Record a kick action (instance/group kick) and keep their username highlighted persistently")
                    .clicked()
                {
                    engine.record_user_moderation_action(
                        uid_eff.clone(),
                        Some(modal.user_key.clone()),
                        modal.display_name.clone(),
                        "kick",
                        format!("Moderator kick logged on {}", modal.display_name),
                    );
                }
                let is_trusted = live_match.map(|p| p.trusted_ignored).unwrap_or(false);
                if is_trusted {
                    if ui.button("Remove Trust").clicked() {
                        engine.untrust_user(uid_eff.as_deref(), &modal.display_name);
                    }
                } else if ui.button("Trust / Ignore Alerts").clicked() {
                    engine.trust_ignore_user(uid_eff.as_deref(), &modal.display_name);
                }
            });

            ui.add_space(6.0);
            // Modal Subtabs
            ui.horizontal(|ui| {
                for (idx, lbl) in [
                    (0u8, format!("Overview & Notes ({})", notes.len())),
                    (1u8, format!("Groups ({}) & Mutuals", groups.len())),
                    (2u8, format!("History ({} changes, {} co-seen)", profile_changes.len(), co_links.len())),
                ] {
                    if theme::pill_toggle_button(ui, &lbl, modal.modal_tab == idx, ACCENT_CYAN).clicked() {
                        modal.modal_tab = idx;
                    }
                }
            });
            ui.separator();

            egui::ScrollArea::vertical().show(ui, |ui| match modal.modal_tab {
                0 => {
                    // Upfront Immediate Dossier Snapshot: Where Last Seen + Who With, Groups, & Commonly Used Avatars
                    theme::highlighted_card_frame(ACCENT_CYAN, BG_CARD_ALT).show(ui, |ui| {
                        ui.label(
                            RichText::new("Immediate Dossier Snapshot (Last Seen, Groups & Common Avatars)")
                                .size(11.5)
                                .strong()
                                .color(ACCENT_CYAN),
                        );
                        ui.add_space(3.0);

                        // 1. Where Last Seen & Who With
                        if let Some(ref ls) = dc.last_seen_detail {
                            ui.horizontal_wrapped(|ui| {
                                theme::badge_pill(ui, "LAST SEEN", ACCENT_BLUE);
                                let world_disp = ls
                                    .world_name
                                    .as_deref()
                                    .filter(|s| !s.trim().is_empty())
                                    .unwrap_or("Unknown World");
                                ui.label(
                                    RichText::new(mask_str(world_disp, streamer_mode))
                                        .size(11.0)
                                        .strong()
                                        .color(TEXT_MAIN),
                                );
                                if ls.last_seen_ms > 0 {
                                    theme::badge_pill(ui, &fmt_rel_ago(ls.last_seen_ms), ACCENT_CYAN);
                                    ui.label(RichText::new(fmt_ts(ls.last_seen_ms)).size(10.0).color(TEXT_DIM));
                                }
                                theme::badge_pill(
                                    ui,
                                    &format!("{} encounters · {}m", ls.encounter_count, (ls.total_seconds / 60).max(1)),
                                    TEXT_MUTED,
                                );
                            });
                            if !ls.co_players.is_empty() {
                                ui.horizontal_wrapped(|ui| {
                                    ui.label(
                                        RichText::new(format!("Seen with ({}):", ls.co_players.len()))
                                            .size(10.2)
                                            .color(TEXT_DIM),
                                    );
                                    for (co_uid, co_name, co_avi) in ls.co_players.iter().take(12) {
                                        let mut btn = ui.small_button(mask_str(co_name, streamer_mode));
                                        if let Some(av) = co_avi {
                                            btn = btn.on_hover_text(format!("Wearing avatar: {}", av));
                                        }
                                        if btn.clicked() {
                                            let key = co_uid
                                                .clone()
                                                .unwrap_or_else(|| co_name.to_ascii_lowercase());
                                            jump_to_player = Some(PlayerModalTarget::open_basic(
                                                key,
                                                co_uid.clone(),
                                                co_name.clone(),
                                            ));
                                        }
                                    }
                                });
                            }
                        } else if let Some(p) = live_match {
                            ui.horizontal_wrapped(|ui| {
                                theme::badge_pill(ui, "IN CURRENT LOBBY", SEV_TRUSTED);
                                let wn = snap.instance.world_name.as_deref().unwrap_or("Active Instance");
                                ui.label(RichText::new(mask_str(wn, streamer_mode)).strong().color(TEXT_MAIN));
                                let _ = p;
                            });
                        } else {
                            ui.label(
                                RichText::new("Last seen location: No local instance encounter recorded yet.")
                                    .size(10.2)
                                    .color(TEXT_DIM),
                            );
                        }

                        ui.separator();

                        // 2. Groups They Are In (compact upfront badges)
                        ui.horizontal_wrapped(|ui| {
                            theme::badge_pill(ui, &format!("GROUPS ({})", groups.len()), ACCENT_PURPLE);
                            if groups.is_empty() {
                                ui.label(
                                    RichText::new(if uid_eff.is_some() {
                                        "No cached groups yet (auto-fetching if signed in, or click Refresh API Profile)."
                                    } else {
                                        "User ID unavailable for group lookup."
                                    })
                                    .size(10.0)
                                    .color(TEXT_DIM),
                                );
                            } else {
                                for g in groups.iter().take(14) {
                                    let lbl = match g.short_code.as_deref().filter(|s| !s.trim().is_empty()) {
                                        Some(sc) => format!("{} [{}]", g.name, sc.trim()),
                                        None => g.name.clone(),
                                    };
                                    theme::badge_pill(ui, &theme::truncate_ellipsis(&lbl, 26), ACCENT_BLUE);
                                }
                                if groups.len() > 14 {
                                    ui.label(
                                        RichText::new(format!("+{} more in Groups tab", groups.len() - 14))
                                            .size(10.0)
                                            .color(TEXT_DIM),
                                    );
                                }
                            }
                        });

                        ui.separator();

                        // 3. Commonly Used Avatars + Current Worn Avatar
                        ui.horizontal_wrapped(|ui| {
                            theme::badge_pill(
                                ui,
                                &format!("COMMON AVATARS ({})", dc.common_avatars.len()),
                                ACCENT_PURPLE,
                            );
                            if let Some(p) = live_match {
                                if let Some(cur_av) = &p.current_avatar_name {
                                    theme::badge_pill(ui, &format!("Wearing now: {}", cur_av), ACCENT_CYAN);
                                }
                            }
                        });
                        if dc.common_avatars.is_empty() {
                            ui.label(
                                RichText::new("No prior avatar history logged for this user yet.")
                                    .size(10.0)
                                    .color(TEXT_DIM),
                            );
                        } else {
                            for av in dc.common_avatars.iter().take(6) {
                                ui.horizontal_wrapped(|ui| {
                                    theme::badge_pill(ui, &format!("{}x", av.wear_count), ACCENT_PURPLE);
                                    ui.label(RichText::new(&av.avatar_name).size(10.8).strong().color(TEXT_MAIN));
                                    if let Some(auth) = &av.author_name {
                                        ui.label(RichText::new(format!("by {}", auth)).size(10.0).color(TEXT_DIM));
                                    }
                                    ui.label(RichText::new(fmt_rel_ago(av.last_seen_ms)).size(9.8).color(TEXT_DIM));
                                    let watched = is_avatar_watched(snap, av.avatar_id.as_deref(), &av.avatar_name);
                                    if theme::pill_toggle_button(
                                        ui,
                                        if watched { "Watching" } else { "+ Watch" },
                                        watched,
                                        ACCENT_PURPLE,
                                    )
                                    .clicked()
                                    {
                                        toggle_watch_avatar(
                                            engine,
                                            snap,
                                            av.avatar_id.as_deref(),
                                            &av.avatar_name,
                                            av.author_name.as_deref(),
                                        );
                                    }
                                });
                            }
                        }
                    });
                    ui.add_space(5.0);

                    // Factual Flags, AI Reports & Multi-Account Pattern Analysis
                    if let Some(p) = live_match {
                        if let Some(ref rep) = p.avatar_ai_report {
                            let col = match rep.verdict.as_str() {
                                "CRASHER_RISK" => crate::theme::SEV_CRITICAL,
                                "HEAVY_FX" | "SUSPICIOUS" => SEV_WARNING,
                                "SAFE" => SEV_TRUSTED,
                                _ => ACCENT_BLUE,
                            };
                            theme::highlighted_card_frame(col, BG_CARD_ALT).show(ui, |ui| {
                                ui.horizontal_wrapped(|ui| {
                                    theme::badge_pill(ui, &format!("AI AVATAR: {}", rep.verdict), col);
                                    ui.label(RichText::new(&rep.target_label).strong().color(TEXT_MAIN));
                                    ui.label(RichText::new(format!("({} / {})", rep.provider, rep.model)).size(10.0).color(TEXT_DIM));
                                });
                                ui.label(RichText::new(&rep.summary).size(11.5).color(TEXT_MAIN));
                                for f in &rep.findings {
                                    ui.label(RichText::new(format!("• {}", f)).size(10.5).color(TEXT_MUTED));
                                }
                                if !rep.sources.is_empty() {
                                    ui.label(RichText::new(format!("Sources: {}", rep.sources.join(" | "))).size(10.0).color(ACCENT_CYAN));
                                }
                            });
                            ui.add_space(5.0);
                        }
                        if let Some(ref rep) = p.account_ai_report {
                            let col = match rep.verdict.as_str() {
                                "REPEAT_OFFENDER_PATTERN" => crate::theme::SEV_CRITICAL,
                                "POSSIBLE_ALT" | "SUSPICIOUS" => SEV_WARNING,
                                "SAFE" => SEV_TRUSTED,
                                _ => ACCENT_PURPLE,
                            };
                            theme::highlighted_card_frame(col, BG_CARD_ALT).show(ui, |ui| {
                                ui.horizontal_wrapped(|ui| {
                                    theme::badge_pill(ui, &format!("AI BG CHECK: {}", rep.verdict), col);
                                    ui.label(RichText::new(format!("({} / {})", rep.provider, rep.model)).size(10.0).color(TEXT_DIM));
                                });
                                ui.label(RichText::new(&rep.summary).size(11.5).color(TEXT_MAIN));
                                if !rep.matched_variants.is_empty() {
                                    ui.label(RichText::new(format!("Matched Name/Leet Variants: {}", rep.matched_variants.join(", "))).size(10.5).color(SEV_WARNING));
                                }
                                for f in &rep.findings {
                                    ui.label(RichText::new(format!("• {}", f)).size(10.5).color(TEXT_MUTED));
                                }
                                if !rep.sources.is_empty() {
                                    ui.label(RichText::new(format!("Sources: {}", rep.sources.join(" | "))).size(10.0).color(ACCENT_CYAN));
                                }
                            });
                            ui.add_space(5.0);
                        }
                        if !p.bot_signals.is_empty() && !p.trusted_ignored {
                            let bcol = if p.bot_risk_score >= 75 {
                                crate::theme::SEV_CRITICAL
                            } else {
                                SEV_HIGH
                            };
                            theme::highlighted_card_frame(bcol, BG_CARD_ALT).show(ui, |ui| {
                                ui.horizontal_wrapped(|ui| {
                                    theme::badge_pill(
                                        ui,
                                        &format!("BOT / RAID RISK: {}", p.bot_risk_score),
                                        bcol,
                                    );
                                    if let Some(ref ckey) = p.bot_cohort_key {
                                        theme::badge_pill(ui, ckey, ACCENT_PURPLE);
                                    }
                                });
                                for sig in &p.bot_signals {
                                    ui.label(RichText::new(format!("• {}", sig)).size(10.8).color(TEXT_MAIN));
                                }
                            });
                            ui.add_space(5.0);
                        }
                        if !p.alt_pattern_matches.is_empty() {
                            theme::highlighted_card_frame(SEV_HIGH, BG_CARD_ALT).show(ui, |ui| {
                                ui.label(RichText::new("Multi-Account / Repeat Offender Patterns (Local History)").strong().color(SEV_HIGH));
                                for alt in &p.alt_pattern_matches {
                                    ui.horizontal_wrapped(|ui| {
                                        theme::badge_pill(
                                            ui,
                                            if alt.is_flagged_offender { "FLAGGED OFFENDER LINK" } else { &alt.confidence_level },
                                            if alt.is_flagged_offender { crate::theme::SEV_CRITICAL } else { SEV_WARNING },
                                        );
                                        ui.label(RichText::new(mask_str(&alt.matched_display_name, streamer_mode)).strong().color(TEXT_MAIN));
                                        ui.label(RichText::new(alt.reasons.join(" • ")).size(10.5).color(TEXT_MUTED));
                                    });
                                }
                            });
                            ui.add_space(5.0);
                        }
                    }

                    // Factual Flags & Watchlist Matches
                    if let Some(p) = live_match {
                        if !p.flag_reasons.is_empty() || !p.associate_links.is_empty() {
                            theme::highlighted_card_frame(SEV_WARNING, BG_CARD_ALT).show(ui, |ui| {
                                ui.label(RichText::new("Factual Flags & Watchlist Links").strong().color(SEV_WARNING));
                                for f in &p.flag_reasons {
                                    ui.horizontal_wrapped(|ui| {
                                        theme::badge_pill(ui, &f.source_basis, theme::sev_color(f.severity));
                                        ui.label(RichText::new(&f.label).size(11.5).color(TEXT_MAIN));
                                    });
                                }
                                for a in &p.associate_links {
                                    ui.label(
                                        RichText::new(format!("Associate [{}]: {} ({})", a.relation_type, a.target_display_name, a.detail))
                                            .size(11.0)
                                            .color(ACCENT_PURPLE),
                                    );
                                }
                            });
                            ui.add_space(6.0);
                        }
                    }

                    // User Behavior Selector & Shareable Behavior Code Generator
                    theme::highlighted_card_frame(ACCENT_PURPLE, BG_CARD_ALT).show(ui, |ui| {
                        ui.horizontal_wrapped(|ui| {
                            ui.label(
                                RichText::new("User Behavior Selector & Share Code")
                                    .strong()
                                    .color(ACCENT_PURPLE),
                            );
                            if !modal.selected_behaviors.is_empty() {
                                theme::badge_pill(
                                    ui,
                                    &format!("{} selected", modal.selected_behaviors.len()),
                                    ACCENT_CYAN,
                                );
                            }
                        });
                        ui.horizontal_wrapped(|ui| {
                            for &(code_tag, label, hex_col, def_sev) in BEHAVIOR_CATALOG {
                                let active = modal.selected_behaviors.iter().any(|b| b == code_tag);
                                let col = theme::parse_hex_color(hex_col, ACCENT_CYAN);
                                if theme::pill_toggle_button(ui, label, active, col).clicked() {
                                    if active {
                                        modal.selected_behaviors.retain(|b| b != code_tag);
                                    } else {
                                        modal.selected_behaviors.push(code_tag.to_string());
                                        // Raise default severity if this behavior is higher priority
                                        if matches!(def_sev, Severity::Critical)
                                            || (matches!(def_sev, Severity::High) && !matches!(modal.behavior_severity, Severity::Critical))
                                        {
                                            modal.behavior_severity = def_sev;
                                        }
                                    }
                                    modal.generated_behavior_code.clear();
                                    modal.behavior_code_status = None;
                                }
                            }
                        });
                        ui.add_space(4.0);
                        ui.horizontal_wrapped(|ui| {
                            ui.label(RichText::new("Severity:").size(10.5).color(TEXT_MUTED));
                            for sv in [Severity::Critical, Severity::High, Severity::Warning, Severity::Info, Severity::Trusted] {
                                if theme::pill_toggle_button(ui, sv.label(), modal.behavior_severity == sv, theme::sev_color(sv)).clicked() {
                                    modal.behavior_severity = sv;
                                    modal.generated_behavior_code.clear();
                                }
                            }
                            let nw = (ui.available_width() - 10.0).clamp(160.0, 320.0);
                            if ui
                                .add(
                                    egui::TextEdit::singleline(&mut modal.behavior_note)
                                        .desired_width(nw)
                                        .hint_text("Optional behavior context / detail..."),
                                )
                                .changed()
                            {
                                modal.generated_behavior_code.clear();
                            }
                        });
                        ui.add_space(4.0);
                        ui.horizontal_wrapped(|ui| {
                            if ui
                                .add(
                                    egui::Button::new(RichText::new("2. Generate Code").strong().color(TEXT_MAIN))
                                        .fill(Color32::from_rgba_unmultiplied(ACCENT_CYAN.r(), ACCENT_CYAN.g(), ACCENT_CYAN.b(), 36))
                                        .stroke(egui::Stroke::new(1.0_f32, ACCENT_CYAN))
                                        .rounding(6.0),
                                )
                                .clicked()
                            {
                                let rep = UserBehaviorReportCode {
                                    v: 1,
                                    user_id: uid_eff.clone(),
                                    display_name: modal.display_name.clone(),
                                    behaviors: modal.selected_behaviors.clone(),
                                    severity: modal.behavior_severity,
                                    note: modal.behavior_note.trim().to_string(),
                                    created_at: chrono::Utc::now().timestamp_millis(),
                                };
                                match encode_behavior_code(&rep) {
                                    Ok(code) => {
                                        modal.generated_behavior_code = code;
                                        modal.behavior_code_status = Some("Generated AV1 share code.".to_string());
                                    }
                                    Err(err) => {
                                        modal.behavior_code_status = Some(err);
                                    }
                                }
                            }
                            if ui
                                .add(
                                    egui::Button::new(RichText::new("Copy Code to Clipboard").strong().color(TEXT_MAIN))
                                        .fill(Color32::from_rgba_unmultiplied(SEV_TRUSTED.r(), SEV_TRUSTED.g(), SEV_TRUSTED.b(), 36))
                                        .stroke(egui::Stroke::new(1.0_f32, SEV_TRUSTED))
                                        .rounding(6.0),
                                )
                                .clicked()
                            {
                                if modal.generated_behavior_code.is_empty() {
                                    let rep = UserBehaviorReportCode {
                                        v: 1,
                                        user_id: uid_eff.clone(),
                                        display_name: modal.display_name.clone(),
                                        behaviors: modal.selected_behaviors.clone(),
                                        severity: modal.behavior_severity,
                                        note: modal.behavior_note.trim().to_string(),
                                        created_at: chrono::Utc::now().timestamp_millis(),
                                    };
                                    if let Ok(code) = encode_behavior_code(&rep) {
                                        modal.generated_behavior_code = code;
                                    }
                                }
                                if !modal.generated_behavior_code.trim().is_empty() {
                                    ui.ctx().copy_text(modal.generated_behavior_code.clone());
                                    modal.behavior_code_status = Some("Copied behavior code to clipboard!".to_string());
                                } else {
                                    modal.behavior_code_status = Some("Select at least one behavior (or write a note) first.".to_string());
                                }
                            }
                            if ui
                                .small_button("Save Selection to Watchlist/Note")
                                .on_hover_text("Also tag this user locally & save selected behaviors to their note/watchlist")
                                .clicked()
                                && !modal.selected_behaviors.is_empty()
                            {
                                let labels: Vec<String> = modal
                                    .selected_behaviors
                                    .iter()
                                    .map(|b| {
                                        BEHAVIOR_CATALOG
                                            .iter()
                                            .find(|(c, _, _, _)| *c == b.as_str())
                                            .map(|(_, l, _, _)| (*l).to_string())
                                            .unwrap_or_else(|| b.clone())
                                    })
                                    .collect();
                                for tag_code in &modal.selected_behaviors {
                                    let hex = BEHAVIOR_CATALOG
                                        .iter()
                                        .find(|(c, _, _, _)| *c == tag_code.as_str())
                                        .map(|(_, _, h, _)| *h)
                                        .unwrap_or("#22d3ee");
                                    engine.attach_entity_tag(
                                        NoteEntityType::User,
                                        &entity_id,
                                        &modal.display_name,
                                        tag_code,
                                        hex,
                                    );
                                }
                                let summary = if modal.behavior_note.trim().is_empty() {
                                    format!("Behaviors: {}", labels.join(", "))
                                } else {
                                    format!("Behaviors: {} — {}", labels.join(", "), modal.behavior_note.trim())
                                };
                                engine.upsert_watchlist(WatchlistEntry {
                                    id: format!("wl-user-{}", entity_id),
                                    entity_type: "user".to_string(),
                                    target_value: entity_id.clone(),
                                    display_name: modal.display_name.clone(),
                                    severity: modal.behavior_severity,
                                    priority: if matches!(modal.behavior_severity, Severity::Critical) { 1 } else { 2 },
                                    tags: modal.selected_behaviors.clone(),
                                    notes: summary.clone(),
                                    alert_on_join: !matches!(modal.behavior_severity, Severity::Trusted),
                                    alert_on_online: !matches!(modal.behavior_severity, Severity::Trusted),
                                    alert_on_offline: false,
                                    sound_enabled: !matches!(modal.behavior_severity, Severity::Trusted),
                                    tts_enabled: matches!(modal.behavior_severity, Severity::Critical),
                                    silent: matches!(modal.behavior_severity, Severity::Trusted),
                                    auto_shield: AutoShieldFlags::default(),
                                    last_known_state: "unknown".to_string(),
                                    last_known_location: instance_location.map(|s| s.to_string()),
                                    last_status_change: None,
                                    created_at: 0,
                                    updated_at: 0,
                                });
                                engine.save_note(
                                    Some(&Uuid::new_v4().to_string()),
                                    NoteEntityType::User,
                                    &entity_id,
                                    &modal.display_name,
                                    "BehaviorReport",
                                    modal.behavior_severity,
                                    &summary,
                                    true,
                                    !matches!(modal.behavior_severity, Severity::Trusted),
                                );
                                modal.dossier_cache = None;
                                modal.behavior_code_status = Some("Saved behavior tags, note, and watchlist entry!".to_string());
                            }
                        });
                        if !modal.generated_behavior_code.is_empty() {
                            ui.add(
                                egui::TextEdit::singleline(&mut modal.generated_behavior_code)
                                    .desired_width(f32::INFINITY)
                                    .font(egui::TextStyle::Monospace),
                            );
                        }
                        if let Some(st) = &modal.behavior_code_status {
                            ui.label(RichText::new(st).size(10.5).color(ACCENT_CYAN));
                        }
                        ui.horizontal(|ui| {
                            let dw = (ui.available_width() - 95.0).max(140.0);
                            ui.add(
                                egui::TextEdit::singleline(&mut modal.import_behavior_code)
                                    .desired_width(dw)
                                    .hint_text("Paste AV1:... code to decode & load selections..."),
                            );
                            if ui.small_button("Decode Code").clicked() && !modal.import_behavior_code.trim().is_empty() {
                                match decode_behavior_code(&modal.import_behavior_code) {
                                    Ok(dec) => {
                                        modal.selected_behaviors = dec.behaviors;
                                        modal.behavior_severity = dec.severity;
                                        modal.behavior_note = dec.note;
                                        modal.generated_behavior_code = modal.import_behavior_code.trim().to_string();
                                        modal.behavior_code_status = Some(format!(
                                            "Decoded AV1 code for {} ({} behavior(s), severity {}).",
                                            dec.display_name,
                                            modal.selected_behaviors.len(),
                                            modal.behavior_severity.label()
                                        ));
                                    }
                                    Err(err) => {
                                        modal.behavior_code_status = Some(err);
                                    }
                                }
                            }
                        });
                    });

                    ui.add_space(6.0);
                    // Quick Watchlist Add
                    theme::card_frame().show(ui, |ui| {
                        ui.label(RichText::new("Quick Add to Priority Watchlist").strong().color(TEXT_MAIN));
                        ui.horizontal(|ui| {
                            ui.label("Priority:");
                            for pr in 1..=5u8 {
                                if theme::pill_toggle_button(ui, &format!("P{}", pr), modal.wl_priority == pr, ACCENT_BLUE).clicked() {
                                    modal.wl_priority = pr;
                                }
                            }
                            ui.label("Severity:");
                            for sv in [Severity::Critical, Severity::High, Severity::Warning, Severity::Info, Severity::Trusted] {
                                if theme::pill_toggle_button(ui, sv.label(), modal.wl_severity == sv, theme::sev_color(sv)).clicked() {
                                    modal.wl_severity = sv;
                                }
                            }
                        });
                        ui.horizontal_wrapped(|ui| {
                            let w = (ui.available_width() - 130.0).clamp(150.0, 340.0);
                            ui.add(egui::TextEdit::singleline(&mut modal.wl_notes).desired_width(w).hint_text("Watchlist reason / note..."));
                            if ui.small_button("Add Watchlist").clicked() {
                                engine.upsert_watchlist(WatchlistEntry {
                                    id: format!("wl-user-{}", entity_id),
                                    entity_type: "user".to_string(),
                                    target_value: entity_id.clone(),
                                    display_name: modal.display_name.clone(),
                                    severity: modal.wl_severity,
                                    priority: modal.wl_priority,
                                    tags: tags.iter().map(|t| t.tag_name.clone()).collect(),
                                    notes: modal.wl_notes.trim().to_string(),
                                    alert_on_join: true,
                                    alert_on_online: true,
                                    alert_on_offline: false,
                                    sound_enabled: true,
                                    tts_enabled: true,
                                    silent: false,
                                    auto_shield: AutoShieldFlags::default(),
                                    last_known_state: "unknown".to_string(),
                                    last_known_location: None,
                                    last_status_change: None,
                                    created_at: 0,
                                    updated_at: 0,
                                });
                            }
                        });
                    });

                    ui.add_space(6.0);
                    // Encounter Quick Note
                    theme::card_frame().show(ui, |ui| {
                        ui.label(RichText::new("Quick Encounter Note (Syncs Everywhere)").strong().color(ACCENT_CYAN));
                        ui.horizontal_wrapped(|ui| {
                            let w = (ui.available_width() - 220.0).clamp(150.0, 340.0);
                            ui.add(egui::TextEdit::singleline(&mut modal.enc_draft).desired_width(w).hint_text("Quick memo shown on join & encounters..."));
                            if ui.small_button("Save Memo").clicked() {
                                engine.set_encounter_note(&modal.user_key, uid_eff.as_deref(), &modal.display_name, &modal.enc_draft);
                            }
                            if let Some(u) = &uid_eff {
                                if ui.small_button("Sync to VRChat Cloud").on_hover_text("Push note to VRChat's built-in userNotes API").clicked() {
                                    engine.sync_vrc_user_note(u, &modal.enc_draft);
                                }
                            }
                        });
                    });

                    ui.add_space(6.0);
                    // Add New Persistent Note
                    theme::card_frame().show(ui, |ui| {
                        ui.label(RichText::new("Add Persistent Note").strong().color(TEXT_MAIN));
                        ui.horizontal(|ui| {
                            ui.label("Tag:");
                            ui.add(egui::TextEdit::singleline(&mut modal.new_note_cat).desired_width(110.0));
                            for sv in [Severity::Info, Severity::Warning, Severity::High, Severity::Critical, Severity::Trusted] {
                                if theme::pill_toggle_button(ui, sv.label(), modal.new_note_sev == sv, theme::sev_color(sv)).clicked() {
                                    modal.new_note_sev = sv;
                                }
                            }
                        });
                        ui.add(egui::TextEdit::multiline(&mut modal.new_note_text).desired_rows(2).desired_width(f32::INFINITY).hint_text("Write persistent note..."));
                        ui.horizontal(|ui| {
                            ui.checkbox(&mut modal.new_note_pinned, "Pin note");
                            ui.checkbox(&mut modal.new_note_show_join, "Show join banner");
                            if ui.button("Save Persistent Note").clicked() && !modal.new_note_text.trim().is_empty() {
                                engine.save_note(
                                    Some(&Uuid::new_v4().to_string()),
                                    NoteEntityType::User,
                                    &entity_id,
                                    &modal.display_name,
                                    &modal.new_note_cat,
                                    modal.new_note_sev,
                                    modal.new_note_text.trim(),
                                    modal.new_note_pinned,
                                    modal.new_note_show_join,
                                );
                                modal.new_note_text.clear();
                                modal.dossier_cache = None;
                            }
                        });
                    });

                    ui.add_space(6.0);
                    for n in notes {
                        theme::highlighted_card_frame(theme::sev_color(n.severity), BG_CARD).show(ui, |ui| {
                            ui.horizontal(|ui| {
                                theme::badge_pill(ui, &n.category_tag, theme::sev_color(n.severity));
                                if n.pinned {
                                    theme::badge_pill(ui, "Pinned", ACCENT_CYAN);
                                }
                                if n.show_on_join {
                                    theme::badge_pill(ui, "Join Alert", SEV_WARNING);
                                }
                                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                    if theme::danger_button(ui, "Delete").clicked() {
                                        engine.delete_note(&n.id);
                                        modal.dossier_cache = None;
                                    }
                                    ui.label(RichText::new(fmt_ts(n.updated_at)).size(10.0).color(TEXT_DIM));
                                });
                            });
                            ui.label(RichText::new(&n.content).size(12.0).color(TEXT_MAIN));
                        });
                        ui.add_space(4.0);
                    }
                }
                1 => {
                    // 1. Groups in Common With You
                    let mg_ids: HashSet<String> = mg.iter().map(|m| m.id.to_ascii_lowercase()).collect();
                    ui.label(
                        RichText::new(format!("Groups in Common With You ({})", mg.len()))
                            .strong()
                            .color(ACCENT_BLUE),
                    );
                    if mg.is_empty() {
                        ui.label(RichText::new("No mutual groups with you cached yet.").size(10.5).color(TEXT_DIM));
                    } else {
                        ui.horizontal_wrapped(|ui| {
                            for m in &mg {
                                theme::badge_pill(ui, &m.name, ACCENT_BLUE);
                            }
                        });
                    }

                    // 2. Groups in Common With Other Users (Lobby Peers + Watchlist Associates)
                    let my_gids: HashSet<String> = groups.iter().map(|g| g.id.to_ascii_lowercase()).collect();
                    let mut peer_common: Vec<(String, Vec<String>, bool)> = Vec::new();
                    if !my_gids.is_empty() {
                        for other in live_players {
                            if other.key == modal.user_key
                                || (uid_eff.is_some() && other.user_id == uid_eff)
                                || other.display_name.eq_ignore_ascii_case(&modal.display_name)
                            {
                                continue;
                            }
                            let shared_names: Vec<String> = other
                                .groups
                                .iter()
                                .filter(|og| my_gids.contains(&og.id.to_ascii_lowercase()))
                                .map(|og| {
                                    og.short_code
                                        .as_deref()
                                        .filter(|sc| !sc.trim().is_empty())
                                        .map(|sc| format!("{} [{}]", og.name, sc.trim()))
                                        .unwrap_or_else(|| og.name.clone())
                                })
                                .collect();
                            if !shared_names.is_empty() {
                                let is_flagged = !other.watchlist_matches.is_empty()
                                    || other.highest_severity().map(|s| s >= Severity::Warning).unwrap_or(false);
                                peer_common.push((other.display_name.clone(), shared_names, is_flagged));
                            }
                        }
                    }
                    if let Some(p) = live_match {
                        for link in &p.associate_links {
                            if (link.relation_type == "shared_group" || link.relation_type == "shared_mutual_group")
                                && !link.shared_items.is_empty()
                                && !peer_common
                                    .iter()
                                    .any(|(dn, _, _)| dn.eq_ignore_ascii_case(&link.target_display_name))
                            {
                                peer_common.push((
                                    link.target_display_name.clone(),
                                    link.shared_items.clone(),
                                    true,
                                ));
                            }
                        }
                    }
                    peer_common.sort_by(|a, b| b.2.cmp(&a.2).then_with(|| b.1.len().cmp(&a.1.len())));
                    ui.add_space(6.0);
                    ui.label(
                        RichText::new(format!(
                            "Groups in Common With Other Users ({})",
                            peer_common.len()
                        ))
                        .strong()
                        .color(SEV_HIGH),
                    );
                    if peer_common.is_empty() {
                        ui.label(
                            RichText::new("No shared groups found with other lobby/watchlisted users.")
                                .size(10.5)
                                .color(TEXT_DIM),
                        );
                    } else {
                        for (other_name, shared_list, is_flagged) in &peer_common {
                            theme::highlighted_card_frame(
                                if *is_flagged { SEV_HIGH } else { ACCENT_CYAN },
                                BG_CARD_ALT,
                            )
                            .show(ui, |ui| {
                                ui.horizontal_wrapped(|ui| {
                                    theme::badge_pill(
                                        ui,
                                        &format!("{} common", shared_list.len()),
                                        if *is_flagged { SEV_HIGH } else { ACCENT_CYAN },
                                    );
                                    ui.label(
                                        RichText::new(format!(
                                            "w/ {}:",
                                            mask_str(other_name, streamer_mode)
                                        ))
                                        .strong()
                                        .color(TEXT_MAIN),
                                    );
                                    for gname in shared_list {
                                        theme::badge_pill(ui, gname, ACCENT_BLUE);
                                    }
                                });
                            });
                            ui.add_space(2.0);
                        }
                    }

                    ui.add_space(8.0);
                    ui.label(RichText::new(format!("All VRChat Groups ({})", groups.len())).strong().color(ACCENT_CYAN));
                    if groups.is_empty() {
                        ui.label(RichText::new("No cached groups yet — click 'Refresh API Profile' above while signed in.").color(TEXT_DIM));
                    } else {
                        for g in &groups {
                            let is_common_you = mg_ids.contains(&g.id.to_ascii_lowercase());
                            theme::card_frame().show(ui, |ui| {
                                ui.horizontal_wrapped(|ui| {
                                    ui.label(RichText::new(&g.name).strong().color(TEXT_MAIN));
                                    if is_common_you {
                                        theme::badge_pill(ui, "Common w/ You", ACCENT_BLUE);
                                    }
                                    if g.is_representing {
                                        theme::badge_pill(ui, "Representing", ACCENT_CYAN);
                                    }
                                    if let Some(mc) = g.member_count {
                                        ui.label(RichText::new(format!("{} members", mc)).size(11.0).color(TEXT_DIM));
                                    }
                                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                        ui.menu_button("Tag All Members", |ui| {
                                            for ct in custom_tags {
                                                let col = theme::parse_hex_color(&ct.color, ACCENT_CYAN);
                                                if ui.button(RichText::new(&ct.name).color(col)).clicked() {
                                                    engine.bulk_tag_group_members(&g.id, &g.name, &ct.name, &ct.color);
                                                    ui.close_menu();
                                                }
                                            }
                                        });
                                        if ui.small_button("+ Watch Group").clicked() {
                                            engine.upsert_watchlist(WatchlistEntry {
                                                id: format!("wl-group-{}", g.id),
                                                entity_type: "group".to_string(),
                                                target_value: g.id.clone(),
                                                display_name: g.name.clone(),
                                                severity: Severity::High,
                                                priority: 2,
                                                tags: vec!["GroupWatch".to_string()],
                                                notes: format!("Added from {}'s groups", modal.display_name),
                                                alert_on_join: true,
                                                alert_on_online: false,
                                                alert_on_offline: false,
                                                sound_enabled: true,
                                                tts_enabled: true,
                                                silent: false,
                                                auto_shield: AutoShieldFlags::default(),
                                                last_known_state: "unknown".to_string(),
                                                last_known_location: None,
                                                last_status_change: None,
                                                created_at: 0,
                                                updated_at: 0,
                                            });
                                        }
                                    });
                                });
                                ui.label(RichText::new(&g.id).size(10.0).color(TEXT_DIM));
                            });
                            ui.add_space(3.0);
                        }
                    }
                    ui.add_space(8.0);
                    ui.label(RichText::new(format!("Mutual Friends ({})", mf.len())).strong().color(ACCENT_PURPLE));
                    ui.horizontal_wrapped(|ui| {
                        for m in &mf {
                            theme::badge_pill(ui, &m.name, ACCENT_PURPLE);
                        }
                    });
                }
                _ => {
                    ui.label(RichText::new("Profile & Bio Change Log").strong().color(ACCENT_CYAN));
                    if profile_changes.is_empty() {
                        ui.label(RichText::new("No tracked profile changes yet.").color(TEXT_DIM));
                    } else {
                        for c in profile_changes {
                            theme::card_frame().show(ui, |ui| {
                                ui.horizontal(|ui| {
                                    theme::badge_pill(ui, &c.field, ACCENT_BLUE);
                                    ui.label(RichText::new(fmt_ts(c.timestamp)).size(10.5).color(TEXT_DIM));
                                });
                                ui.label(RichText::new(format!("From: {}", c.old_value)).size(11.0).color(TEXT_MUTED));
                                ui.label(RichText::new(format!("To:   {}", c.new_value)).size(11.0).color(TEXT_MAIN));
                            });
                            ui.add_space(3.0);
                        }
                    }
                    ui.add_space(8.0);
                    let act_prof = &dc.act_prof;
                    let multi_place = &dc.multi_place;
                    theme::card_frame().show(ui, |ui| {
                        ui.label(RichText::new("Online Activity Schedule & Tracker").strong().color(ACCENT_CYAN));
                        ui.horizontal_wrapped(|ui| {
                            theme::badge_pill(ui, &format!("{} presence logs", act_prof.total_samples), ACCENT_BLUE);
                            theme::badge_pill(ui, &format!("{} distinct worlds", act_prof.distinct_worlds), ACCENT_CYAN);
                            theme::badge_pill(ui, &format!("{} active days", act_prof.distinct_days), ACCENT_PURPLE);
                            if !act_prof.peak_days.is_empty() {
                                theme::badge_pill(ui, &format!("Peak Days: {}", act_prof.peak_days.join(", ")), SEV_TRUSTED);
                            }
                            if !act_prof.peak_hours.is_empty() {
                                let hrs: Vec<String> = act_prof.peak_hours.iter().map(|h| format!("{:02}:00", h)).collect();
                                theme::badge_pill(ui, &format!("Peak Hours: {}", hrs.join(", ")), SEV_WARNING);
                            }
                        });
                        // 7-Day x 24-Hour Activity Heatmap (Mon..Sun x 00h..23h)
                        ui.add_space(4.0);
                        ui.label(
                            RichText::new("7-Day × 24-Hour Presence Heatmap (hover cells for counts)")
                                .size(10.0)
                                .color(TEXT_DIM),
                        );
                        let grid_max = act_prof
                            .weekday_hour_grid
                            .iter()
                            .flat_map(|row| row.iter())
                            .copied()
                            .max()
                            .unwrap_or(1)
                            .max(1);
                        let label_w = 26.0;
                        let avail_w = (ui.available_width().min(500.0) - label_w).max(168.0);
                        let cell_w = (avail_w / 24.0).clamp(6.0, 18.0);
                        let cell_h = 11.0;
                        let grid_h = 7.0 * (cell_h + 2.0) + 14.0;
                        let (hm_rect, hm_resp) = ui.allocate_exact_size(
                            egui::vec2(label_w + cell_w * 24.0, grid_h),
                            egui::Sense::hover(),
                        );
                        let painter = ui.painter();
                        const DOWS: [&str; 7] = ["Mon", "Tue", "Wed", "Thu", "Fri", "Sat", "Sun"];
                        let hover_pos = hm_resp.hover_pos();
                        let mut hovered_tip: Option<String> = None;

                        for (d, dow_lbl) in DOWS.iter().enumerate() {
                            let y = hm_rect.min.y + d as f32 * (cell_h + 2.0);
                            painter.text(
                                egui::pos2(hm_rect.min.x, y + cell_h * 0.5),
                                egui::Align2::LEFT_CENTER,
                                *dow_lbl,
                                egui::FontId::proportional(8.8),
                                TEXT_DIM,
                            );
                            for h in 0..24 {
                                let cnt = act_prof.weekday_hour_grid[d][h];
                                let x = hm_rect.min.x + label_w + h as f32 * cell_w;
                                let cell_r = egui::Rect::from_min_size(
                                    egui::pos2(x + 1.0, y),
                                    egui::vec2((cell_w - 2.0).max(4.0), cell_h),
                                );
                                let fill = if cnt == 0 {
                                    Color32::from_rgb(20, 24, 34)
                                } else {
                                    let ratio = cnt as f32 / grid_max as f32;
                                    if ratio >= 0.75 {
                                        ACCENT_PURPLE
                                    } else if ratio >= 0.45 {
                                        ACCENT_CYAN
                                    } else if ratio >= 0.20 {
                                        Color32::from_rgb(18, 128, 158)
                                    } else {
                                        Color32::from_rgb(16, 68, 92)
                                    }
                                };
                                painter.rect_filled(cell_r, 2.0, fill);
                                if let Some(hp) = hover_pos {
                                    if cell_r.contains(hp) {
                                        hovered_tip = Some(format!(
                                            "{} {:02}:00–{:02}:59 — {} sighting(s)",
                                            dow_lbl, h, h, cnt
                                        ));
                                    }
                                }
                            }
                        }
                        for h in (0..24).step_by(4) {
                            let x = hm_rect.min.x + label_w + h as f32 * cell_w;
                            painter.text(
                                egui::pos2(x, hm_rect.max.y),
                                egui::Align2::LEFT_BOTTOM,
                                format!("{:02}h", h),
                                egui::FontId::proportional(8.2),
                                TEXT_DIM,
                            );
                        }
                        if let Some(tip) = hovered_tip {
                            hm_resp.on_hover_text(tip);
                        }
                        if !act_prof.co_online_peers.is_empty() {
                            ui.add_space(4.0);
                            ui.horizontal_wrapped(|ui| {
                                ui.label(RichText::new("Repeatedly Online Together With:").size(10.5).strong().color(ACCENT_PURPLE));
                                for (_uid, name, cnt) in &act_prof.co_online_peers {
                                    theme::badge_pill(ui, &format!("{} ({}x)", mask_str(name, streamer_mode), cnt), ACCENT_PURPLE);
                                }
                            });
                        }
                        if !multi_place.is_empty() {
                            ui.add_space(4.0);
                            ui.label(RichText::new("Multi-Place / Multi-Day Friend Links:").size(10.5).strong().color(ACCENT_BLUE));
                            for mpl in multi_place.iter().take(6) {
                                ui.label(
                                    RichText::new(format!(
                                        "• {} — {} worlds, {} days, {} shared sessions ({})",
                                        mask_str(&mpl.other_display_name, streamer_mode),
                                        mpl.distinct_worlds,
                                        mpl.distinct_days,
                                        mpl.shared_instances,
                                        mpl.sample_worlds.join(", ")
                                    ))
                                    .size(10.5)
                                    .color(TEXT_MUTED),
                                );
                            }
                        }
                    });

                    ui.add_space(8.0);
                    let co_clusters = &dc.co_clusters;
                    if !co_clusters.is_empty() {
                        ui.label(
                            RichText::new(format!(
                                "Multi-Person Co-Instance Clusters ({})",
                                co_clusters.len()
                            ))
                            .strong()
                            .color(ACCENT_PURPLE),
                        );
                        for cl in co_clusters {
                            theme::highlighted_card_frame(ACCENT_PURPLE, BG_CARD_ALT).show(ui, |ui| {
                                let names: Vec<String> = cl
                                    .members
                                    .iter()
                                    .map(|(_, n)| mask_str(n, streamer_mode))
                                    .collect();
                                ui.horizontal_wrapped(|ui| {
                                    theme::badge_pill(
                                        ui,
                                        &format!("{}x together", cl.shared_instances),
                                        ACCENT_PURPLE,
                                    );
                                    ui.label(RichText::new(names.join(", ")).strong().color(TEXT_MAIN));
                                });
                                if !cl.sample_worlds.is_empty() {
                                    ui.label(
                                        RichText::new(format!("Worlds: {}", cl.sample_worlds.join(", ")))
                                            .size(10.5)
                                            .color(TEXT_DIM),
                                    );
                                }
                            });
                            ui.add_space(3.0);
                        }
                        ui.add_space(6.0);
                    }
                    ui.label(RichText::new("Frequent Co-Instance Players (Verified History)").strong().color(SEV_INFO));
                    for cl in co_links {
                        theme::card_frame().show(ui, |ui| {
                            ui.horizontal(|ui| {
                                ui.label(RichText::new(mask_str(&cl.other_display_name, streamer_mode)).strong().color(TEXT_MAIN));
                                theme::badge_pill(ui, &format!("{} shared instances", cl.shared_instances), ACCENT_CYAN);
                                ui.label(RichText::new(fmt_rel_ago(cl.last_shared_at)).size(10.5).color(TEXT_DIM));
                            });
                        });
                        ui.add_space(2.0);
                    }
                    ui.add_space(6.0);
                    let shared_insts = &dc.shared_insts;
                    if !shared_insts.is_empty() {
                        ui.label(
                            RichText::new(format!("Shared Instance Log ({})", shared_insts.len()))
                                .strong()
                                .color(ACCENT_CYAN),
                        );
                        for si in shared_insts.iter().take(12) {
                            theme::card_frame().show(ui, |ui| {
                                ui.horizontal_wrapped(|ui| {
                                    ui.label(RichText::new(fmt_ts(si.joined_at)).size(10.0).color(TEXT_DIM));
                                    ui.label(RichText::new(mask_str(&si.world_name, streamer_mode)).strong().color(TEXT_MAIN));
                                });
                                if !si.others.is_empty() {
                                    let peers: Vec<String> = si
                                        .others
                                        .iter()
                                        .take(10)
                                        .map(|n| mask_str(n, streamer_mode))
                                        .collect();
                                    ui.label(
                                        RichText::new(format!("With: {}", peers.join(", ")))
                                            .size(10.5)
                                            .color(TEXT_MUTED),
                                    );
                                }
                            });
                            ui.add_space(2.0);
                        }
                    }
                }
            });
        });

    if let Some(next_modal) = jump_to_player {
        *modal_opt = Some(next_modal);
    } else if keep_open {
        *modal_opt = Some(modal);
    }
}

pub struct PastSeenByInstanceCache {
    pub loaded_at: Option<std::time::Instant>,
    pub groups: Vec<(InstanceHistoryRecord, Vec<InstanceParticipantRecord>)>,
    pub expanded_inst_ids: HashSet<String>,
    pub query: String,
    pub only_departed: bool,
}

impl Default for PastSeenByInstanceCache {
    fn default() -> Self {
        Self {
            loaded_at: None,
            groups: Vec::new(),
            expanded_inst_ids: HashSet::new(),
            query: String::new(),
            only_departed: false,
        }
    }
}

pub fn format_participant_time_out(inst_left_at: Option<i64>, pt: &InstanceParticipantRecord) -> String {
    if let Some(t) = pt.left_at {
        fmt_ts(t)
    } else if pt.status == "present" && inst_left_at.is_none() {
        "Still here".to_string()
    } else if let Some(inst_end) = inst_left_at {
        format!("{} (inst. closed)", fmt_ts(inst_end))
    } else {
        "—".to_string()
    }
}

pub fn render_past_seen_by_instance(
    ui: &mut Ui,
    cache: &mut PastSeenByInstanceCache,
    snap: &Snapshot,
    engine: &SentinelEngine,
    modal: &mut Option<PlayerModalTarget>,
    streamer_mode: bool,
    id_prefix: &str,
) {
    let need_refresh = cache
        .loaded_at
        .map(|t| t.elapsed().as_secs_f32() >= 2.5)
        .unwrap_or(true);
    if need_refresh {
        let was_empty = cache.groups.is_empty();
        cache.groups = engine.list_past_seen_by_instance(35, 160);
        cache.loaded_at = Some(std::time::Instant::now());
        if was_empty {
            for (inst, _) in cache.groups.iter().take(2) {
                cache.expanded_inst_ids.insert(inst.id.clone());
            }
        }
    }

    ui.horizontal_wrapped(|ui| {
        ui.add(
            egui::TextEdit::singleline(&mut cache.query)
                .desired_width(250.0)
                .hint_text("Filter Past Seen by world/instance or player name..."),
        );
        ui.checkbox(&mut cache.only_departed, "Only Departed (Left / Disconnected)");
        if ui.small_button("Refresh").clicked() {
            cache.loaded_at = None;
        }
        if ui.small_button("Expand All").clicked() {
            for (inst, _) in &cache.groups {
                cache.expanded_inst_ids.insert(inst.id.clone());
            }
        }
        if ui.small_button("Collapse All").clicked() {
            cache.expanded_inst_ids.clear();
        }
    });
    ui.add_space(5.0);

    let q = cache.query.trim().to_ascii_lowercase();
    egui::ScrollArea::vertical()
        .id_salt(format!("{}_past_seen_scroll", id_prefix))
        .show(ui, |ui| {
            let mut any_shown = false;
            for (inst, parts) in &cache.groups {
                let world_match = q.is_empty()
                    || inst.world_name.to_ascii_lowercase().contains(&q)
                    || inst.location.to_ascii_lowercase().contains(&q);
                let matching_parts: Vec<&InstanceParticipantRecord> = parts
                    .iter()
                    .filter(|pt| {
                        if cache.only_departed && pt.status == "present" && inst.left_at.is_none() {
                            return false;
                        }
                        if world_match {
                            return true;
                        }
                        pt.display_name.to_ascii_lowercase().contains(&q)
                            || pt
                                .user_id
                                .as_deref()
                                .map(|u| u.to_ascii_lowercase().contains(&q))
                                .unwrap_or(false)
                            || pt
                                .last_avatar_name
                                .as_deref()
                                .map(|a| a.to_ascii_lowercase().contains(&q))
                                .unwrap_or(false)
                    })
                    .collect();
                if matching_parts.is_empty() && !world_match {
                    continue;
                }
                if matching_parts.is_empty() && cache.only_departed {
                    continue;
                }
                any_shown = true;

                let is_open = !q.is_empty() || cache.expanded_inst_ids.contains(&inst.id);
                let inst_out = inst
                    .left_at
                    .map(fmt_ts)
                    .unwrap_or_else(|| "Active / Open".to_string());
                let inst_border = if inst.left_at.is_none() {
                    ACCENT_CYAN
                } else {
                    crate::theme::BORDER_CRISP
                };
                theme::highlighted_card_frame(inst_border, BG_CARD).show(ui, |ui| {
                    ui.set_max_width(ui.available_width());
                    theme::split_header_row(
                        ui,
                        |ui| {
                            let arrow = if is_open { "▼" } else { "▶" };
                            if ui
                                .add(
                                    egui::Button::new(
                                        RichText::new(format!(
                                            "{} {}: Recently Seen ({})",
                                            arrow,
                                            theme::truncate_ellipsis(&mask_str(&inst.world_name, streamer_mode), 38),
                                            matching_parts.len()
                                        ))
                                        .size(12.2)
                                        .strong()
                                        .color(TEXT_MAIN),
                                    )
                                    .frame(false),
                                )
                                .clicked()
                            {
                                if is_open {
                                    cache.expanded_inst_ids.remove(&inst.id);
                                } else {
                                    cache.expanded_inst_ids.insert(inst.id.clone());
                                }
                            }
                            if inst.left_at.is_none() {
                                theme::badge_pill(ui, "CURRENT INSTANCE", SEV_TRUSTED);
                            }
                            theme::badge_pill(
                                ui,
                                &format!("{} seen", matching_parts.len()),
                                ACCENT_PURPLE,
                            );
                        },
                        |ui| {
                            ui.label(
                                RichText::new(format!(
                                    "Inst In: {} | Out: {}",
                                    fmt_ts(inst.joined_at),
                                    inst_out
                                ))
                                .size(10.2)
                                .color(TEXT_MUTED),
                            );
                        },
                    );

                    if is_open {
                        ui.add_space(4.0);
                        if matching_parts.is_empty() {
                            ui.label(
                                RichText::new("No recorded participants in this instance yet.")
                                    .size(10.5)
                                    .color(TEXT_DIM),
                            );
                        } else {
                            for pt in matching_parts.iter().take(80) {
                                theme::highlighted_card_frame(
                                    Color32::from_rgb(38, 46, 68),
                                    BG_CARD_ALT,
                                )
                                .show(ui, |ui| {
                                    ui.set_max_width(ui.available_width());
                                    theme::split_header_row(
                                        ui,
                                        |ui| {
                                            if theme::highlighted_username_button(
                                                ui,
                                                &mask_str(&pt.display_name, streamer_mode),
                                                mod_hl_tuple(snap, pt.user_id.as_deref(), Some(&pt.user_key), &pt.display_name),
                                                TEXT_MAIN,
                                                12.0,
                                            )
                                            .clicked()
                                            {
                                                *modal = Some(PlayerModalTarget::open_basic(
                                                    pt.user_key.clone(),
                                                    pt.user_id.clone(),
                                                    pt.display_name.clone(),
                                                ));
                                            }
                                            if let Some(rank) = pt.trust_rank.as_deref() {
                                                theme::badge_pill(ui, rank, trust_rank_color(Some(rank)));
                                            }
                                            let is_here = pt.status == "present" && inst.left_at.is_none();
                                            theme::badge_pill(
                                                ui,
                                                if is_here { "Present" } else { &pt.status },
                                                if is_here { SEV_TRUSTED } else { TEXT_MUTED },
                                            );
                                            if let Some(avi) = pt.last_avatar_name.as_deref() {
                                                theme::badge_pill(ui, avi, ACCENT_PURPLE);
                                            }
                                        },
                                        |ui| {
                                            ui.label(
                                                RichText::new(format!(
                                                    "In: {}  ->  Out: {} ({})",
                                                    fmt_ts(pt.joined_at),
                                                    format_participant_time_out(inst.left_at, pt),
                                                    fmt_duration(pt.dwell_seconds)
                                                ))
                                                .size(10.5)
                                                .color(ACCENT_CYAN),
                                            );
                                            if ui.small_button("Watch").clicked() {
                                                quick_watchlist_upsert(
                                                    engine,
                                                    pt.user_id.as_deref(),
                                                    &pt.display_name,
                                                    Some(&inst.location),
                                                    false,
                                                    "Watch",
                                                    &format!("Added via Past Seen ({})", inst.world_name),
                                                );
                                            }
                                            if theme::danger_button(ui, "P1 Flag").clicked() {
                                                quick_watchlist_upsert(
                                                    engine,
                                                    pt.user_id.as_deref(),
                                                    &pt.display_name,
                                                    Some(&inst.location),
                                                    true,
                                                    "Flagged",
                                                    &format!("Flagged P1 via Past Seen ({})", inst.world_name),
                                                );
                                            }
                                        },
                                    );
                                });
                                ui.add_space(2.0);
                            }
                        }
                    }
                });
                ui.add_space(4.0);
            }
            if !any_shown {
                theme::card_frame().show(ui, |ui| {
                    ui.label(
                        RichText::new("No past instance sightings match this filter yet.")
                            .color(TEXT_DIM),
                    );
                });
            }
        });
}
