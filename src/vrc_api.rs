use crate::detection::{
    compute_account_age_days, compute_trust_rank, extract_trailing_4hex, unescape_vrc_log_display_name,
};
use crate::models::{
    AuthSessionState, AuthStatus, AvatarBundleAnalysis, DeviceLoginInfo, GroupAuditEntry,
    GroupBanEntry, GroupInstanceItem, GroupMemberScanRow, ManagedGroupSummary, MutualEntityRef,
    PlayerDetailProfile, PlayerGroupSummary, VrcAvatarModeration, VrcBlockedGroup,
    VrcCalendarEvent, VrcFavoriteItem, VrcFriend, VrcGroupInvite, VrcInviteMessage,
    VrcModerationReport, VrcNotificationItem, VrcOwnAvatarItem, VrcPlayerModeration, VrcPrintItem,
    VrcServerStatus, VrcWorldDetail,
};
use base64::{engine::general_purpose::STANDARD as B64, Engine as _};
use percent_encoding::{utf8_percent_encode, AsciiSet, NON_ALPHANUMERIC};
use serde_json::Value;
use std::collections::{BTreeMap, HashMap, VecDeque};
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use std::sync::mpsc::Sender;
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};
use tungstenite::client::IntoClientRequest;
use tungstenite::http::HeaderValue;
use tungstenite::Message;
use ureq::config::Config;
use ureq::tls::{TlsConfig, TlsProvider};
use ureq::Agent;

const API_BASE: &str = "https://api.vrchat.cloud/api/1";
const USER_AGENT: &str = "AngelVision/0.2 (https://github.com/angel-vision)";

/// Matches JavaScript `encodeURIComponent` (preserves `- _ . ! ~ * ' ( )`).
const JS_URI_COMPONENT: &AsciiSet = &NON_ALPHANUMERIC
    .remove(b'-')
    .remove(b'_')
    .remove(b'.')
    .remove(b'!')
    .remove(b'~')
    .remove(b'*')
    .remove(b'\'')
    .remove(b'(')
    .remove(b')');

pub fn encode_uri_component(s: &str) -> String {
    utf8_percent_encode(s, JS_URI_COMPONENT).to_string()
}

fn pct_encode(s: &str) -> String {
    encode_uri_component(s.trim())
}

#[derive(Debug, Clone)]
pub struct PipelineMsg {
    pub msg_type: String,
    pub content: Value,
}

#[derive(Debug, Clone)]
pub struct UserSearchHit {
    pub id: String,
    pub display_name: String,
    pub state: Option<String>,
    pub trust_rank: String,
    pub thumbnail_url: Option<String>,
}

#[derive(Debug, Clone)]
pub struct WorldSearchHit {
    pub id: String,
    pub name: String,
    pub author_name: String,
    pub occupants: Option<i64>,
    pub thumbnail_url: Option<String>,
}

#[derive(Debug, Clone)]
pub struct GroupSearchHit {
    pub id: String,
    pub name: String,
    pub short_code: Option<String>,
    pub member_count: Option<i64>,
    pub description: Option<String>,
    pub icon_url: Option<String>,
}

#[derive(Debug, Clone)]
pub struct AvtrDbHit {
    pub id: String,
    pub name: String,
    pub author_name: String,
    pub image_url: Option<String>,
}

#[derive(Debug, Clone)]
pub struct UserIconItem {
    pub id: String,
    pub name: String,
    pub url: String,
    pub tag: String,
}

#[derive(Debug, Clone)]
struct WorldCacheEntry {
    name: String,
    fetched_at: Instant,
}

#[derive(Debug, Clone)]
struct ProfileCacheEntry {
    profile: PlayerDetailProfile,
    fetched_at: Instant,
}

#[derive(Debug, Clone)]
struct GroupListCacheEntry {
    groups: Vec<PlayerGroupSummary>,
    fetched_at: Instant,
}

/// Celeste-style global token bucket (`10.0 req/s`, `20.0` burst) smoothing
/// outbound VRChat traffic while absorbing brief bursts instantaneously.
#[derive(Debug)]
struct VrcTokenBucket {
    available: f64,
    max_permits: f64,
    refill_per_sec: f64,
    last_refill: Instant,
}

impl VrcTokenBucket {
    fn new(permits_per_sec: f64, burst: f64) -> Self {
        let max_permits = burst.max(1.0);
        Self {
            available: max_permits,
            max_permits,
            refill_per_sec: permits_per_sec.max(0.05),
            last_refill: Instant::now(),
        }
    }

    fn reconfigure(&mut self, permits_per_sec: f64, burst: f64) {
        self.max_permits = burst.max(1.0);
        self.refill_per_sec = permits_per_sec.max(0.05);
        self.available = self.available.min(self.max_permits);
    }

    fn try_take_or_wait(&mut self) -> Option<Duration> {
        let now = Instant::now();
        let elapsed = now.duration_since(self.last_refill).as_secs_f64();
        if elapsed > 0.0 {
            self.available = (self.available + elapsed * self.refill_per_sec).min(self.max_permits);
            self.last_refill = now;
        }
        if self.available >= 1.0 {
            self.available -= 1.0;
            None
        } else {
            let needed_secs = (1.0 - self.available) / self.refill_per_sec;
            Some(Duration::from_secs_f64(needed_secs).max(Duration::from_millis(5)))
        }
    }
}

pub struct VrcApiClient {
    agent: Agent,
    cookies: Mutex<BTreeMap<String, String>>,
    token_bucket: Mutex<VrcTokenBucket>,
    recent_requests: Mutex<VecDeque<Instant>>,
    cooldown_until: Mutex<Option<Instant>>,
    offline_mode: AtomicBool,
    min_gap_ms: AtomicU64,
    max_req_per_min: AtomicUsize,
    world_cache: Mutex<HashMap<String, WorldCacheEntry>>,
    profile_cache: Mutex<HashMap<String, ProfileCacheEntry>>,
    groups_cache: Mutex<HashMap<String, GroupListCacheEntry>>,
    file_analysis_cache: Mutex<HashMap<String, Option<AvatarBundleAnalysis>>>,
    known_404s: Mutex<HashMap<String, Instant>>,
    my_groups_cache: Mutex<Option<(Instant, Vec<ManagedGroupSummary>)>>,
    pub auth_state: Mutex<AuthSessionState>,
    ws_stop: Mutex<Option<Arc<AtomicBool>>>,
}

impl VrcApiClient {
    pub fn new(stored_cookie_blob: Option<&str>) -> Self {
        let tls = TlsConfig::builder()
            .provider(TlsProvider::NativeTls)
            .build();
        let cfg = Config::builder()
            .tls_config(tls)
            .http_status_as_error(false)
            .timeout_connect(Some(Duration::from_secs(15)))
            .timeout_recv_response(Some(Duration::from_secs(45)))
            .timeout_recv_body(Some(Duration::from_secs(45)))
            .timeout_global(Some(Duration::from_secs(45)))
            .user_agent(USER_AGENT)
            .build();
        let agent = cfg.new_agent();

        let mut map = BTreeMap::new();
        if let Some(blob) = stored_cookie_blob {
            if let Some(plain) = crate::win32::dpapi_unprotect(blob) {
                if let Ok(parsed) = serde_json::from_slice::<BTreeMap<String, String>>(&plain) {
                    map = parsed;
                }
            } else if let Ok(parsed) = serde_json::from_str::<BTreeMap<String, String>>(blob) {
                map = parsed;
            }
        }

        Self {
            agent,
            cookies: Mutex::new(map),
            token_bucket: Mutex::new(VrcTokenBucket::new(10.0, 20.0)),
            recent_requests: Mutex::new(VecDeque::new()),
            cooldown_until: Mutex::new(None),
            offline_mode: AtomicBool::new(false),
            min_gap_ms: AtomicU64::new(100),
            max_req_per_min: AtomicUsize::new(600),
            world_cache: Mutex::new(HashMap::new()),
            profile_cache: Mutex::new(HashMap::new()),
            groups_cache: Mutex::new(HashMap::new()),
            file_analysis_cache: Mutex::new(HashMap::new()),
            known_404s: Mutex::new(HashMap::new()),
            my_groups_cache: Mutex::new(None),
            auth_state: Mutex::new(AuthSessionState::default()),
            ws_stop: Mutex::new(None),
        }
    }

    pub fn set_offline_mode(&self, offline: bool) {
        self.offline_mode.store(offline, Ordering::SeqCst);
        if offline {
            if let Some(flag) = self.ws_stop.lock().unwrap().take() {
                flag.store(true, Ordering::SeqCst);
            }
            if let Ok(mut st) = self.auth_state.lock() {
                st.pipeline_connected = false;
            }
        }
    }

    pub fn is_offline_mode(&self) -> bool {
        self.offline_mode.load(Ordering::SeqCst)
    }

    pub fn set_rate_limits(&self, min_gap_ms: u64, max_req_per_min: usize) {
        let gap = min_gap_ms.clamp(100, 10_000);
        let rpm = max_req_per_min.clamp(10, 600);
        self.min_gap_ms.store(gap, Ordering::Relaxed);
        self.max_req_per_min.store(rpm, Ordering::Relaxed);
        let rps = (1000.0 / gap as f64).min(rpm as f64 / 60.0).clamp(0.15, 10.0);
        let burst = (rps * 2.0).clamp(2.0, 20.0);
        if let Ok(mut b) = self.token_bucket.lock() {
            b.reconfigure(rps, burst);
        }
    }

    pub fn trigger_cooldown_secs(&self, secs: u64) {
        let dur = Duration::from_secs(secs.clamp(1, 300));
        let candidate = Instant::now() + dur;
        let mut guard = self.cooldown_until.lock().unwrap();
        // Keep the longer deadline so overlapping 429s never shorten an existing wait (Celeste pattern).
        match *guard {
            Some(existing) if existing > candidate => {}
            _ => *guard = Some(candidate),
        }
    }

    fn is_known_404(&self, key: &str) -> bool {
        let mut g = self.known_404s.lock().unwrap();
        if let Some(at) = g.get(key) {
            if at.elapsed() < Duration::from_secs(86_400) {
                return true;
            }
            g.remove(key);
        }
        false
    }

    fn mark_known_404(&self, key: &str) {
        let mut g = self.known_404s.lock().unwrap();
        if g.len() > 2000 {
            g.clear();
        }
        g.insert(key.to_string(), Instant::now());
    }

    pub fn cooldown_remaining_secs(&self) -> u64 {
        let mut guard = self.cooldown_until.lock().unwrap();
        if let Some(until) = *guard {
            let now = Instant::now();
            if until > now {
                return (until - now).as_secs().max(1);
            }
            *guard = None;
        }
        0
    }

    pub fn requests_in_last_minute(&self) -> usize {
        let mut q = self.recent_requests.lock().unwrap();
        let cutoff = Instant::now() - Duration::from_secs(60);
        while q.front().map(|t| *t < cutoff).unwrap_or(false) {
            q.pop_front();
        }
        q.len()
    }

    pub fn max_requests_per_minute(&self) -> usize {
        self.max_req_per_min.load(Ordering::Relaxed)
    }

    pub fn export_encrypted_cookies(&self) -> Option<String> {
        let guard = self.cookies.lock().ok()?;
        if guard.is_empty() {
            return None;
        }
        let json = serde_json::to_vec(&*guard).ok()?;
        crate::win32::dpapi_protect(&json)
    }

    pub fn get_auth_state(&self) -> AuthSessionState {
        self.auth_state.lock().map(|g| g.clone()).unwrap_or_default()
    }

    pub fn is_authenticated(&self) -> bool {
        self.get_auth_state().status == AuthStatus::Authenticated
    }

    fn cookie_header(&self) -> String {
        let guard = self.cookies.lock().unwrap();
        guard
            .iter()
            .map(|(k, v)| format!("{}={}", k, v))
            .collect::<Vec<_>>()
            .join("; ")
    }

    fn ingest_set_cookies(&self, headers: &ureq::http::HeaderMap) -> bool {
        let mut changed = false;
        let mut guard = self.cookies.lock().unwrap();
        for val in headers.get_all("set-cookie") {
            if let Ok(line) = val.to_str() {
                if let Some(first) = line.split(';').next() {
                    if let Some((k, v)) = first.split_once('=') {
                        let k = k.trim();
                        let v = v.trim();
                        if !k.is_empty() && !v.is_empty() {
                            guard.insert(k.to_string(), v.to_string());
                            changed = true;
                        }
                    }
                }
            }
        }
        changed
    }

    fn is_cacheable_404_url(url: &str) -> bool {
        url.contains("/users/")
            || url.contains("/worlds/")
            || url.contains("/avatars/")
            || url.contains("/file/")
            || url.contains("/analysis/")
            || url.contains("/groups/")
    }

    fn sleep_abortable_opts(
        &self,
        dur: Duration,
        bypass_offline: bool,
        bypass_cooldown: bool,
    ) -> Result<(), String> {
        let mut remaining = dur;
        while !remaining.is_zero() {
            if !bypass_offline && self.is_offline_mode() {
                return Err("Local-Log-Only Mode active — VRChat API requests paused".to_string());
            }
            if !bypass_cooldown && self.cooldown_remaining_secs() > 0 {
                return Err(format!(
                    "VRChat API cooldown active ({}s remaining) — skipping request",
                    self.cooldown_remaining_secs()
                ));
            }
            let step = remaining.min(Duration::from_millis(50));
            thread::sleep(step);
            remaining = remaining.saturating_sub(step);
        }
        Ok(())
    }

    fn sleep_abortable(&self, dur: Duration, bypass_offline: bool) -> Result<(), String> {
        self.sleep_abortable_opts(dur, bypass_offline, bypass_offline)
    }

    fn pace(&self, bypass_offline: bool) -> Result<(), String> {
        // 1. Sliding 60s ceiling check so telemetry & user ceiling cap remain exact.
        let max_pm = self.max_req_per_min.load(Ordering::Relaxed).max(10);
        loop {
            let wait_for = {
                let mut q = self.recent_requests.lock().unwrap();
                let now = Instant::now();
                let cutoff = now - Duration::from_secs(60);
                while q.front().map(|t| *t < cutoff).unwrap_or(false) {
                    q.pop_front();
                }
                if bypass_offline || q.len() < max_pm {
                    None
                } else {
                    Some(
                        q.front()
                            .map(|t| {
                                (*t + Duration::from_secs(60))
                                    .saturating_duration_since(now)
                                    + Duration::from_millis(25)
                            })
                            .unwrap_or_else(|| Duration::from_millis(100)),
                    )
                }
            };
            match wait_for {
                None => break,
                Some(dur) => self.sleep_abortable(dur, bypass_offline)?,
            }
        }

        // 2. Celeste-style continuous token bucket (`10.0 req/s`, `20.0` burst) —
        // bursts absorb instantaneously without artificial serial lockstep gaps.
        loop {
            if !bypass_offline && self.is_offline_mode() {
                return Err("Local-Log-Only Mode active — VRChat API requests paused".to_string());
            }
            if !bypass_offline && self.cooldown_remaining_secs() > 0 {
                return Err(format!(
                    "VRChat API cooldown active ({}s remaining) — skipping request",
                    self.cooldown_remaining_secs()
                ));
            }
            let wait_opt = {
                let mut bucket = self.token_bucket.lock().unwrap();
                bucket.try_take_or_wait()
            };
            match wait_opt {
                None => {
                    self.recent_requests.lock().unwrap().push_back(Instant::now());
                    return Ok(());
                }
                Some(wait_dur) => {
                    self.sleep_abortable(wait_dur, bypass_offline)?;
                }
            }
        }
    }

    fn request_json(
        &self,
        method: &str,
        url: &str,
        extra_auth: Option<&str>,
        json_body: Option<&Value>,
    ) -> Result<(u16, Value), String> {
        self.request_json_inner(method, url, extra_auth, json_body, 1, false)
    }

    fn request_json_inner(
        &self,
        method: &str,
        url: &str,
        extra_auth: Option<&str>,
        json_body: Option<&Value>,
        retries_429: u8,
        bypass_cooldown_once: bool,
    ) -> Result<(u16, Value), String> {
        let is_vrchat_api = url.starts_with(API_BASE);
        let is_explicit_auth = extra_auth.is_some()
            || url.ends_with("/auth/twofactorauth/totp/verify")
            || url.ends_with("/auth/twofactorauth/emailotp/verify")
            || url.ends_with("/auth/twofactorauth/otp/verify")
            || url.ends_with("/logout");

        if is_vrchat_api && self.is_offline_mode() && !is_explicit_auth {
            return Err("Local-Log-Only Mode active — VRChat API requests paused".to_string());
        }
        if is_vrchat_api
            && method == "GET"
            && Self::is_cacheable_404_url(url)
            && self.is_known_404(url)
        {
            return Ok((404, Value::Null));
        }
        if is_vrchat_api && !is_explicit_auth && !bypass_cooldown_once {
            let rem = self.cooldown_remaining_secs();
            if rem > 0 {
                return Err(format!(
                    "VRChat API cooldown active ({}s remaining) — skipping request",
                    rem
                ));
            }
        }

        if is_vrchat_api {
            self.pace(is_explicit_auth || bypass_cooldown_once)?;
        }

        let cookie = self.cookie_header();

        let resp = match method {
            "GET" => {
                let mut req = self.agent.get(url).header("Accept", "application/json");
                if !cookie.is_empty() {
                    req = req.header("Cookie", &cookie);
                }
                if let Some(auth) = extra_auth {
                    req = req.header("Authorization", auth);
                }
                req.call()
            }
            "POST" => {
                let mut req = self.agent.post(url).header("Accept", "application/json");
                if !cookie.is_empty() {
                    req = req.header("Cookie", &cookie);
                }
                let empty_obj = serde_json::json!({});
                let payload = json_body.unwrap_or(&empty_obj);
                req.send_json(payload)
            }
            "PUT" => {
                let mut req = self.agent.put(url).header("Accept", "application/json");
                if !cookie.is_empty() {
                    req = req.header("Cookie", &cookie);
                }
                let empty_obj = serde_json::json!({});
                let payload = json_body.unwrap_or(&empty_obj);
                req.send_json(payload)
            }
            "DELETE" => {
                let mut req = self.agent.delete(url).header("Accept", "application/json");
                if !cookie.is_empty() {
                    req = req.header("Cookie", &cookie);
                }
                req.call()
            }
            _ => return Err("Unsupported method".to_string()),
        }
        .map_err(|e| format!("Network/TLS error: {}", e))?;

        let status = resp.status().as_u16();
        self.ingest_set_cookies(resp.headers());

        // Handle HTTP 429 cleanly (Celeste pattern): extend shared deadline to `Retry-After` (1..=300s),
        // retry once after short backoff (<= 15s) on the active call while sibling callers hold off.
        if status == 429 {
            let raw_wait = resp
                .headers()
                .get("retry-after")
                .and_then(|v| v.to_str().ok())
                .and_then(|s| s.trim().parse::<u64>().ok())
                .unwrap_or(30)
                .clamp(1, 300);
            self.trigger_cooldown_secs(raw_wait);
            if retries_429 > 0 && raw_wait <= 15 {
                self.sleep_abortable_opts(
                    Duration::from_secs(raw_wait + 1),
                    is_explicit_auth,
                    true,
                )?;
                return self.request_json_inner(
                    method,
                    url,
                    extra_auth,
                    json_body,
                    retries_429 - 1,
                    true,
                );
            }
            return Err(format!(
                "VRChat returned 429 Too Many Requests — pausing all API calls for {}s",
                raw_wait
            ));
        }

        if status == 404 && is_vrchat_api && method == "GET" && Self::is_cacheable_404_url(url) {
            self.mark_known_404(url);
        }

        let mut body = resp.into_body();
        let text = body.read_to_string().unwrap_or_default();
        let parsed = serde_json::from_str::<Value>(&text).unwrap_or(Value::Null);
        Ok((status, parsed))
    }

    pub fn restore_session(&self) -> AuthSessionState {
        let has_auth = self.cookies.lock().unwrap().contains_key("auth");
        if !has_auth {
            let mut st = self.auth_state.lock().unwrap();
            *st = AuthSessionState::default();
            return st.clone();
        }
        match self.request_json("GET", &format!("{}/auth/user", API_BASE), None, None) {
            Ok((200, val)) => self.apply_auth_user_json(&val),
            _ => {
                let mut st = self.auth_state.lock().unwrap();
                *st = AuthSessionState::default();
                st.clone()
            }
        }
    }

    fn apply_auth_user_json(&self, val: &Value) -> AuthSessionState {
        if let Some(arr) = val.get("requiresTwoFactorAuth").and_then(|v| v.as_array()) {
            if !arr.is_empty() {
                let methods = arr
                    .iter()
                    .filter_map(|x| x.as_str().map(|s| s.to_string()))
                    .collect();
                let mut st = self.auth_state.lock().unwrap();
                st.status = AuthStatus::Requires2FA;
                st.two_factor_methods = methods;
                st.error = None;
                return st.clone();
            }
        }
        let tags: Vec<String> = val
            .get("tags")
            .and_then(|v| v.as_array())
            .map(|a| a.iter().filter_map(|x| x.as_str().map(|s| s.to_string())).collect())
            .unwrap_or_default();
        let next = AuthSessionState {
            status: AuthStatus::Authenticated,
            two_factor_methods: Vec::new(),
            error: None,
            user_id: val.get("id").and_then(|v| v.as_str()).map(|s| s.to_string()),
            display_name: val.get("displayName").and_then(|v| v.as_str()).map(|s| s.to_string()),
            username: val.get("username").and_then(|v| v.as_str()).map(|s| s.to_string()),
            status_text: val.get("status").and_then(|v| v.as_str()).map(|s| s.to_string()),
            status_description: val.get("statusDescription").and_then(|v| v.as_str()).map(|s| s.to_string()),
            bio: val.get("bio").and_then(|v| v.as_str()).map(|s| s.to_string()),
            user_icon: val
                .get("userIcon")
                .or_else(|| val.get("currentAvatarThumbnailImageUrl"))
                .and_then(|v| v.as_str())
                .map(|s| s.to_string()),
            is_vrc_plus: tags.iter().any(|t| t == "system_supporter"),
            pipeline_connected: self.auth_state.lock().unwrap().pipeline_connected,
        };
        *self.auth_state.lock().unwrap() = next.clone();
        next
    }

    pub fn login(&self, username_or_email: &str, password: &str) -> AuthSessionState {
        // Clear any stale cookies first and fetch /config just like VRCX before authenticating
        self.cookies.lock().unwrap().clear();
        let _ = self.request_json("GET", &format!("{}/config", API_BASE), None, None);

        let cred = format!(
            "{}:{}",
            encode_uri_component(username_or_email.trim()),
            encode_uri_component(password)
        );
        let auth_header = format!("Basic {}", B64.encode(cred.as_bytes()));
        match self.request_json("GET", &format!("{}/auth/user", API_BASE), Some(&auth_header), None) {
            Ok((status, val)) if status < 300 => self.apply_auth_user_json(&val),
            Ok((status, val)) => {
                let msg = val
                    .get("error")
                    .and_then(|e| e.get("message"))
                    .and_then(|m| m.as_str())
                    .map(|s| format!("HTTP {}: {}", status, s))
                    .unwrap_or_else(|| format!("Login failed (HTTP {})", status));
                let mut st = self.auth_state.lock().unwrap();
                *st = AuthSessionState {
                    status: AuthStatus::Error,
                    error: Some(msg),
                    ..Default::default()
                };
                st.clone()
            }
            Err(e) => {
                let mut st = self.auth_state.lock().unwrap();
                *st = AuthSessionState {
                    status: AuthStatus::Error,
                    error: Some(e),
                    ..Default::default()
                };
                st.clone()
            }
        }
    }

    pub fn verify_2fa(&self, method: &str, code: &str) -> AuthSessionState {
        let lower = method.trim().to_ascii_lowercase();
        let ep = match lower.as_str() {
            "emailotp" => "auth/twofactorauth/emailotp/verify",
            "otp" => "auth/twofactorauth/otp/verify",
            _ => "auth/twofactorauth/totp/verify",
        };
        let clean_raw: String = code.chars().filter(|c| !c.is_whitespace()).collect();
        let formatted_code = if lower == "otp" && clean_raw.len() == 8 && !clean_raw.contains('-') {
            format!("{}-{}", &clean_raw[0..4], &clean_raw[4..8])
        } else {
            clean_raw
        };
        let body = serde_json::json!({ "code": formatted_code });
        match self.request_json("POST", &format!("{}/{}", API_BASE, ep), None, Some(&body)) {
            Ok((status, val))
                if status < 300 && val.get("verified").and_then(|v| v.as_bool()).unwrap_or(false) =>
            {
                self.restore_session()
            }
            Ok((status, val)) => {
                let msg = val
                    .get("error")
                    .and_then(|e| e.get("message"))
                    .and_then(|m| m.as_str())
                    .map(|s| format!("2FA failed (HTTP {}): {}", status, s))
                    .unwrap_or_else(|| format!("Invalid 2FA code for {} (HTTP {})", method, status));
                let mut st = self.auth_state.lock().unwrap();
                st.status = AuthStatus::Requires2FA;
                st.error = Some(msg);
                st.clone()
            }
            Err(e) => {
                let mut st = self.auth_state.lock().unwrap();
                st.status = AuthStatus::Requires2FA;
                st.error = Some(e);
                st.clone()
            }
        }
    }

    /// VRCX Device Code / 1-Click Browser Login (`POST auth/device/code`)
    pub fn start_device_login(&self) -> Result<DeviceLoginInfo, String> {
        self.cookies.lock().unwrap().clear();
        let _ = self.request_json("GET", &format!("{}/config", API_BASE), None, None);
        let (st, v) = self.request_json("POST", &format!("{}/auth/device/code", API_BASE), None, None)?;
        if st >= 300 {
            let msg = v
                .get("error")
                .and_then(|e| e.get("message"))
                .and_then(|m| m.as_str())
                .map(|s| format!("HTTP {}: {}", st, s))
                .unwrap_or_else(|| format!("Device login unavailable (HTTP {})", st));
            return Err(msg);
        }
        let device_code = v
            .get("deviceCode")
            .and_then(|x| x.as_str())
            .ok_or_else(|| "Missing deviceCode in VRChat response".to_string())?
            .to_string();
        let user_code = v
            .get("userCode")
            .and_then(|x| x.as_str())
            .unwrap_or("")
            .to_string();
        let verification_url = v
            .get("verificationUrlComplete")
            .or_else(|| v.get("verificationUrl"))
            .and_then(|x| x.as_str())
            .ok_or_else(|| "Missing verification URL".to_string())?
            .to_string();
        let interval_secs = v.get("interval").and_then(|x| x.as_u64()).unwrap_or(5).clamp(3, 15);
        Ok(DeviceLoginInfo {
            device_code,
            user_code,
            verification_url,
            interval_secs,
        })
    }

    /// Polls `POST auth/device/status` once; returns `Ok(Some(state))` once approved in browser.
    pub fn poll_device_login(&self, device_code: &str) -> Result<Option<AuthSessionState>, String> {
        let (st, v) = self.request_json(
            "POST",
            &format!("{}/auth/device/status", API_BASE),
            None,
            Some(&serde_json::json!({ "deviceCode": device_code })),
        )?;
        if st < 300 && v.get("user").is_some() {
            let auth_st = self.restore_session();
            if auth_st.status == AuthStatus::Authenticated {
                return Ok(Some(auth_st));
            }
            if let Some(u) = v.get("user") {
                return Ok(Some(self.apply_auth_user_json(u)));
            }
        }
        let err_msg = v
            .get("error")
            .and_then(|e| e.get("message"))
            .and_then(|m| m.as_str())
            .unwrap_or("");
        if err_msg.contains("authorization_pending") || err_msg.contains("slow_down") || st == 400 || st == 428 {
            return Ok(None);
        }
        if st >= 400 && !err_msg.is_empty() {
            return Err(format!("Browser sign-in ended: {}", err_msg));
        }
        Ok(None)
    }

    pub fn logout(&self) {
        self.disconnect_pipeline();
        if self.cookies.lock().unwrap().contains_key("auth") {
            let _ = self.request_json("PUT", &format!("{}/logout", API_BASE), None, None);
        }
        self.cookies.lock().unwrap().clear();
        self.profile_cache.lock().unwrap().clear();
        self.groups_cache.lock().unwrap().clear();
        self.file_analysis_cache.lock().unwrap().clear();
        self.known_404s.lock().unwrap().clear();
        *self.my_groups_cache.lock().unwrap() = None;
        *self.auth_state.lock().unwrap() = AuthSessionState::default();
    }

    pub fn start_pipeline(self: &Arc<Self>, tx: Sender<PipelineMsg>) {
        self.disconnect_pipeline();
        let Some(token) = self.cookies.lock().unwrap().get("auth").cloned() else {
            return;
        };
        let stop = Arc::new(AtomicBool::new(false));
        *self.ws_stop.lock().unwrap() = Some(stop.clone());
        let api = Arc::clone(self);

        thread::spawn(move || {
            while !stop.load(Ordering::Relaxed) {
                let ws_url = format!("wss://pipeline.vrchat.cloud/?authToken={}", pct_encode(&token));
                let Ok(mut req) = ws_url.into_client_request() else {
                    break;
                };
                if let Ok(ua) = HeaderValue::from_str(USER_AGENT) {
                    req.headers_mut().insert("User-Agent", ua);
                }

                match tungstenite::connect(req) {
                    Ok((mut socket, _)) => {
                        api.auth_state.lock().unwrap().pipeline_connected = true;
                        while !stop.load(Ordering::Relaxed) {
                            match socket.read() {
                                Ok(Message::Text(txt)) => {
                                    if let Ok(v) = serde_json::from_str::<Value>(txt.as_ref()) {
                                        if let Some(mtype) = v.get("type").and_then(|t| t.as_str()) {
                                            let content = match v.get("content") {
                                                Some(Value::String(s)) => serde_json::from_str::<Value>(s).unwrap_or(Value::Null),
                                                Some(other) => other.clone(),
                                                None => Value::Null,
                                            };
                                            let _ = tx.send(PipelineMsg {
                                                msg_type: mtype.to_string(),
                                                content,
                                            });
                                        }
                                    }
                                }
                                Ok(Message::Ping(_)) | Ok(Message::Pong(_)) | Ok(Message::Binary(_)) => {}
                                Ok(Message::Close(_)) | Ok(Message::Frame(_)) => break,
                                Err(_) => break,
                            }
                        }
                    }
                    Err(_) => {}
                }
                api.auth_state.lock().unwrap().pipeline_connected = false;
                for _ in 0..30 {
                    if stop.load(Ordering::Relaxed) {
                        return;
                    }
                    thread::sleep(Duration::from_millis(500));
                }
            }
        });
    }

    pub fn disconnect_pipeline(&self) {
        if let Some(flag) = self.ws_stop.lock().unwrap().take() {
            flag.store(true, Ordering::Relaxed);
        }
        self.auth_state.lock().unwrap().pipeline_connected = false;
    }

    pub fn get_world_name(&self, world_id: &str) -> Option<String> {
        if !world_id.starts_with("wrld_") || !self.is_authenticated() {
            return None;
        }
        if let Some(hit) = self.world_cache.lock().unwrap().get(world_id) {
            if hit.fetched_at.elapsed() < Duration::from_secs(1800) {
                return Some(hit.name.clone());
            }
        }
        if let Ok((200, val)) = self.request_json("GET", &format!("{}/worlds/{}", API_BASE, pct_encode(world_id)), None, None) {
            let name = val.get("name").and_then(|s| s.as_str()).unwrap_or(world_id).to_string();
            let mut wc = self.world_cache.lock().unwrap();
            if wc.len() > 500 {
                wc.clear();
            }
            wc.insert(
                world_id.to_string(),
                WorldCacheEntry {
                    name: name.clone(),
                    fetched_at: Instant::now(),
                },
            );
            return Some(name);
        }
        None
    }

    pub fn fetch_user_quick_status(&self, user_id: &str) -> Option<(String, Option<String>, Option<String>)> {
        if !self.is_authenticated() {
            return None;
        }
        let (status, v) = self
            .request_json("GET", &format!("{}/users/{}", API_BASE, pct_encode(user_id)), None, None)
            .ok()?;
        if status != 200 {
            return None;
        }
        let st = v.get("state").and_then(|x| x.as_str()).unwrap_or("offline").to_string();
        let loc = v.get("location").and_then(|x| x.as_str()).map(|s| s.to_string());
        let dn = v.get("displayName").and_then(|x| x.as_str()).map(|s| s.to_string());
        Some((st, loc, dn))
    }

    pub fn get_online_friends(&self) -> Vec<VrcFriend> {
        if !self.is_authenticated() {
            return Vec::new();
        }
        let Ok((200, Value::Array(arr))) = self.request_json(
            "GET",
            &format!("{}/auth/user/friends?offline=false&n=100&offset=0", API_BASE),
            None,
            None,
        ) else {
            return Vec::new();
        };
        arr.iter().filter_map(|u| self.parse_friend(u, false)).collect()
    }

    pub fn get_all_friends(&self) -> Vec<VrcFriend> {
        if !self.is_authenticated() {
            return Vec::new();
        }
        let mut results = Vec::new();
        let mut seen = std::collections::HashSet::new();
        for offline in [false, true] {
            for offset in (0..500).step_by(100) {
                let url = format!("{}/auth/user/friends?offline={}&n=100&offset={}", API_BASE, offline, offset);
                let Ok((200, Value::Array(arr))) = self.request_json("GET", &url, None, None) else {
                    break;
                };
                let count = arr.len();
                for u in &arr {
                    if let Some(f) = self.parse_friend(u, offline) {
                        if seen.insert(f.id.clone()) {
                            results.push(f);
                        }
                    }
                }
                if count < 100 {
                    break;
                }
            }
        }
        results
    }

    fn parse_friend(&self, u: &Value, offline: bool) -> Option<VrcFriend> {
        let id = u.get("id")?.as_str()?.to_string();
        let display_name = u.get("displayName").and_then(|v| v.as_str()).unwrap_or(&id).to_string();
        let raw_state = u.get("state").and_then(|v| v.as_str()).unwrap_or("");
        let loc = u.get("location").and_then(|v| v.as_str()).map(|s| s.to_string());
        let state = if offline {
            "offline".to_string()
        } else if raw_state == "active" || loc.as_deref() == Some("offline") {
            "active".to_string()
        } else {
            "online".to_string()
        };
        let (world_id, instance_id) = match &loc {
            Some(l) if l.starts_with("wrld_") => {
                if let Some((w, i)) = l.split_once(':') {
                    (Some(w.to_string()), Some(i.to_string()))
                } else {
                    (Some(l.clone()), None)
                }
            }
            _ => (None, None),
        };
        let world_name = world_id
            .as_deref()
            .and_then(|wid| self.world_cache.lock().unwrap().get(wid).map(|c| c.name.clone()));
        let tags: Vec<String> = u
            .get("tags")
            .and_then(|t| t.as_array())
            .map(|a| a.iter().filter_map(|x| x.as_str().map(|s| s.to_string())).collect())
            .unwrap_or_default();

        Some(VrcFriend {
            id,
            display_name,
            state,
            status: u.get("status").and_then(|v| v.as_str()).map(|s| s.to_string()),
            status_description: u.get("statusDescription").and_then(|v| v.as_str()).map(|s| s.to_string()),
            location: loc,
            world_id,
            instance_id,
            world_name,
            trust_rank: compute_trust_rank(&tags),
            thumbnail_url: u
                .get("currentAvatarThumbnailImageUrl")
                .or_else(|| u.get("userIcon"))
                .and_then(|v| v.as_str())
                .map(|s| s.to_string()),
            last_login: u.get("last_login").and_then(|v| v.as_str()).map(|s| s.to_string()),
            bio: u.get("bio").and_then(|v| v.as_str()).map(|s| s.to_string()),
        })
    }

    pub fn get_user_full_profile(&self, user_id: &str, force_refresh: bool) -> Option<PlayerDetailProfile> {
        self.fetch_user_profile_internal(user_id, force_refresh, true, true)
    }

    fn fetch_mutual_counts(&self, enc_uid: &str) -> (Option<i64>, Option<i64>) {
        if let Ok((200, mc)) = self.request_json("GET", &format!("{}/users/{}/mutuals", API_BASE, enc_uid), None, None) {
            (
                mc.get("friends").and_then(|v| v.as_i64()),
                mc.get("groups").and_then(|v| v.as_i64()),
            )
        } else {
            (None, None)
        }
    }

    fn fetch_mutual_friends_list(&self, enc_uid: &str) -> Vec<MutualEntityRef> {
        let mut out = Vec::new();
        if let Ok((200, Value::Array(arr))) = self.request_json(
            "GET",
            &format!("{}/users/{}/mutuals/friends?n=50", API_BASE, enc_uid),
            None,
            None,
        ) {
            for f in arr {
                if let Some(fid) = f.get("id").and_then(|v| v.as_str()) {
                    out.push(MutualEntityRef {
                        id: fid.to_string(),
                        name: f.get("displayName").and_then(|v| v.as_str()).unwrap_or(fid).to_string(),
                    });
                }
            }
        }
        out
    }

    fn fetch_mutual_groups_list(&self, enc_uid: &str) -> Vec<MutualEntityRef> {
        let mut out = Vec::new();
        if let Ok((200, Value::Array(arr))) = self.request_json(
            "GET",
            &format!("{}/users/{}/mutuals/groups?n=50", API_BASE, enc_uid),
            None,
            None,
        ) {
            for g in arr {
                if let Some(gid) = g.get("id").and_then(|v| v.as_str()) {
                    out.push(MutualEntityRef {
                        id: gid.to_string(),
                        name: g.get("name").and_then(|v| v.as_str()).unwrap_or(gid).to_string(),
                    });
                }
            }
        }
        out
    }

    fn fetch_user_profile_internal(
        &self,
        user_id: &str,
        force_refresh: bool,
        resolve_world: bool,
        include_mutuals: bool,
    ) -> Option<PlayerDetailProfile> {
        if !self.is_authenticated()
            || !user_id.starts_with("usr_")
            || self.is_offline_mode()
            || self.cooldown_remaining_secs() > 0
        {
            return None;
        }
        if !force_refresh {
            if let Some(hit) = self.profile_cache.lock().unwrap().get(user_id) {
                if hit.fetched_at.elapsed() < Duration::from_secs(2700) {
                    if !include_mutuals || hit.profile.mutual_friends_count.is_some() {
                        return Some(hit.profile.clone());
                    }
                }
            }
        }

        let enc_uid = pct_encode(user_id);
        let user_url = format!("{}/users/{}", API_BASE, enc_uid);
        let (status, u) = self.request_json("GET", &user_url, None, None).ok()?;
        if status != 200 {
            return None;
        }

        let loc = u.get("location").and_then(|v| v.as_str()).map(|s| s.to_string());
        let world_wid = if resolve_world {
            loc.as_deref()
                .and_then(|l| if l.starts_with("wrld_") { l.split(':').next() } else { None })
                .map(|w| w.to_string())
        } else {
            None
        };

        // Run cached groups + optional mutual counts (+ world lookup) concurrently.
        let (groups, (mf_count, mg_count), world_name) = thread::scope(|s| {
            let h_grp = s.spawn(|| self.fetch_user_groups_cached(user_id, force_refresh));
            let h_mut = s.spawn(|| {
                if include_mutuals {
                    self.fetch_mutual_counts(&enc_uid)
                } else {
                    (None, None)
                }
            });
            let h_wld = s.spawn(|| world_wid.as_deref().and_then(|wid| self.get_world_name(wid)));
            (
                h_grp.join().unwrap_or_default(),
                h_mut.join().unwrap_or((None, None)),
                h_wld.join().unwrap_or(None),
            )
        });

        // Only query mutual lists if VRChat actually reports > 0 mutuals, and fetch both concurrently!
        let (mutual_friends, mutual_groups) = if include_mutuals && (mf_count.unwrap_or(0) > 0 || mg_count.unwrap_or(0) > 0) {
            thread::scope(|s| {
                let h_mf = s.spawn(|| {
                    if mf_count.unwrap_or(0) > 0 {
                        self.fetch_mutual_friends_list(&enc_uid)
                    } else {
                        Vec::new()
                    }
                });
                let h_mg = s.spawn(|| {
                    if mg_count.unwrap_or(0) > 0 {
                        self.fetch_mutual_groups_list(&enc_uid)
                    } else {
                        Vec::new()
                    }
                });
                (
                    h_mf.join().unwrap_or_default(),
                    h_mg.join().unwrap_or_default(),
                )
            })
        } else {
            (Vec::new(), Vec::new())
        };

        let profile = self.build_player_detail_profile(
            user_id,
            &u,
            loc,
            world_name,
            mf_count,
            mg_count,
            mutual_friends,
            mutual_groups,
            groups,
        );
        self.cache_profile(user_id, &profile);
        Some(profile)
    }

    fn fetch_user_groups_cached(&self, user_id: &str, force: bool) -> Vec<PlayerGroupSummary> {
        if !force {
            if let Some(hit) = self.groups_cache.lock().unwrap().get(user_id) {
                if hit.fetched_at.elapsed() < Duration::from_secs(900) {
                    return hit.groups.clone();
                }
            }
        }
        let groups = self.fetch_user_groups_only(user_id);
        let mut g_cache = self.groups_cache.lock().unwrap();
        if g_cache.len() > 1000 {
            g_cache.clear();
        }
        g_cache.insert(
            user_id.to_string(),
            GroupListCacheEntry {
                groups: groups.clone(),
                fetched_at: Instant::now(),
            },
        );
        groups
    }

    fn fetch_user_groups_only(&self, user_id: &str) -> Vec<PlayerGroupSummary> {
        let enc_uid = pct_encode(user_id);
        let mut groups = Vec::new();
        if let Ok((200, Value::Array(arr))) = self.request_json(
            "GET",
            &format!("{}/users/{}/groups", API_BASE, enc_uid),
            None,
            None,
        ) {
            for g in arr {
                let gid = g
                    .get("groupId")
                    .or_else(|| g.get("id"))
                    .and_then(|v| v.as_str())
                    .unwrap_or("")
                    .to_string();
                if gid.is_empty() {
                    continue;
                }
                groups.push(PlayerGroupSummary {
                    name: g.get("name").and_then(|v| v.as_str()).unwrap_or(&gid).to_string(),
                    id: gid,
                    short_code: g.get("shortCode").and_then(|v| v.as_str()).map(|s| s.to_string()),
                    discriminator: g.get("discriminator").and_then(|v| v.as_str()).map(|s| s.to_string()),
                    member_count: g.get("memberCount").and_then(|v| v.as_i64()),
                    icon_url: g.get("iconUrl").and_then(|v| v.as_str()).map(|s| s.to_string()),
                    is_representing: g.get("isRepresenting").and_then(|v| v.as_bool()).unwrap_or(false),
                });
            }
        }
        groups
    }

    /// Stage-2 mutuals enrichment without re-fetching `/users/{id}` or `/groups`.
    pub fn fetch_mutuals_only(
        &self,
        user_id: &str,
    ) -> (Option<i64>, Option<i64>, Vec<MutualEntityRef>, Vec<MutualEntityRef>) {
        if !self.is_authenticated()
            || !user_id.starts_with("usr_")
            || self.is_offline_mode()
            || self.cooldown_remaining_secs() > 0
        {
            return (None, None, Vec::new(), Vec::new());
        }
        let enc_uid = pct_encode(user_id);
        let (mf_count, mg_count) = self.fetch_mutual_counts(&enc_uid);
        let (mutual_friends, mutual_groups) = if mf_count.unwrap_or(0) > 0 || mg_count.unwrap_or(0) > 0 {
            thread::scope(|s| {
                let h_mf = s.spawn(|| {
                    if mf_count.unwrap_or(0) > 0 {
                        self.fetch_mutual_friends_list(&enc_uid)
                    } else {
                        Vec::new()
                    }
                });
                let h_mg = s.spawn(|| {
                    if mg_count.unwrap_or(0) > 0 {
                        self.fetch_mutual_groups_list(&enc_uid)
                    } else {
                        Vec::new()
                    }
                });
                (
                    h_mf.join().unwrap_or_default(),
                    h_mg.join().unwrap_or_default(),
                )
            })
        } else {
            (Vec::new(), Vec::new())
        };
        if let Some(hit) = self.profile_cache.lock().unwrap().get_mut(user_id) {
            hit.profile.mutual_friends_count = mf_count;
            hit.profile.mutual_groups_count = mg_count;
            hit.profile.mutual_friends = mutual_friends.clone();
            hit.profile.mutual_groups = mutual_groups.clone();
        }
        (mf_count, mg_count, mutual_friends, mutual_groups)
    }

    /// Resolves exact avatar bundle metadata + performance rating from `[API] .../analysis/file_...`
    /// log lines (`GET /file/{fileId}` + `GET /analysis/{fileId}/{version}[/{qualifier}]`), cached.
    pub fn fetch_avatar_bundle_analysis(
        &self,
        file_id: &str,
        version: u32,
        qualifier: Option<&str>,
    ) -> Option<AvatarBundleAnalysis> {
        if !self.is_authenticated()
            || !file_id.starts_with("file_")
            || self.is_offline_mode()
            || self.cooldown_remaining_secs() > 0
        {
            return None;
        }
        let qual = qualifier.map(str::trim).filter(|s| !s.is_empty());
        let cache_key = format!("{}:{}:{}", file_id, version, qual.unwrap_or(""));
        if let Some(cached) = self.file_analysis_cache.lock().unwrap().get(&cache_key) {
            return cached.clone();
        }

        let enc_fid = pct_encode(file_id);
        let file_url = format!("{}/file/{}", API_BASE, enc_fid);
        let analysis_url = match qual {
            Some(q) => format!("{}/analysis/{}/{}/{}", API_BASE, enc_fid, version, pct_encode(q)),
            None => format!("{}/analysis/{}/{}", API_BASE, enc_fid, version),
        };

        let (file_res, analysis_res) = thread::scope(|s| {
            let h_f = s.spawn(|| self.request_json("GET", &file_url, None, None));
            let h_a = s.spawn(|| self.request_json("GET", &analysis_url, None, None));
            (h_f.join().ok(), h_a.join().ok())
        });

        let mut out = AvatarBundleAnalysis {
            file_id: file_id.to_string(),
            version,
            qualifier: qual.map(|s| s.to_string()),
            ..Default::default()
        };
        let mut any_ok = false;

        if let Some(Ok((200, f_val))) = file_res {
            any_ok = true;
            let file_name = f_val.get("name").and_then(|v| v.as_str()).map(|s| s.to_string());
            if let Some(ref name) = file_name {
                if let Some(after_prefix) = name.strip_prefix("Avatar - ") {
                    if let Some(cut) = after_prefix.rfind(" - Asset bundle - ") {
                        out.avatar_name = Some(after_prefix[..cut].to_string());
                    }
                }
            }
            out.file_name = file_name;
            out.owner_id = f_val.get("ownerId").and_then(|v| v.as_str()).map(|s| s.to_string());
            if let Some(vers) = f_val.get("versions").and_then(|v| v.as_array()) {
                let target_v = vers
                    .iter()
                    .find(|v| v.get("version").and_then(|n| n.as_u64()) == Some(version as u64))
                    .or_else(|| vers.last());
                if let Some(tv) = target_v {
                    out.file_size_bytes = tv
                        .pointer("/file/sizeInBytes")
                        .and_then(|v| v.as_i64())
                        .or_else(|| tv.get("sizeInBytes").and_then(|v| v.as_i64()));
                }
            }
        }

        if let Some(Ok((200, a_val))) = analysis_res {
            any_ok = true;
            out.performance_rating = a_val
                .get("performanceRating")
                .or_else(|| a_val.pointer("/performance/rating"))
                .and_then(|v| v.as_str())
                .map(|s| s.to_string());
            out.polygons = a_val
                .get("polygons")
                .or_else(|| a_val.get("triangleCount"))
                .or_else(|| a_val.pointer("/stats/polygons"))
                .and_then(|v| v.as_i64());
            out.particle_systems = a_val
                .get("particleSystems")
                .or_else(|| a_val.pointer("/stats/particleSystems"))
                .and_then(|v| v.as_i64());
            out.audio_sources = a_val
                .get("audioSources")
                .or_else(|| a_val.pointer("/stats/audioSources"))
                .and_then(|v| v.as_i64());
        }

        let final_res = any_ok.then_some(out);
        let mut fc = self.file_analysis_cache.lock().unwrap();
        if fc.len() > 1000 {
            fc.clear();
        }
        fc.insert(cache_key, final_res.clone());
        final_res
    }

    #[allow(clippy::too_many_arguments)]
    fn build_player_detail_profile(
        &self,
        user_id: &str,
        u: &Value,
        loc: Option<String>,
        world_name: Option<String>,
        mf_count: Option<i64>,
        mg_count: Option<i64>,
        mutual_friends: Vec<MutualEntityRef>,
        mutual_groups: Vec<MutualEntityRef>,
        groups: Vec<PlayerGroupSummary>,
    ) -> PlayerDetailProfile {
        let tags: Vec<String> = u
            .get("tags")
            .and_then(|t| t.as_array())
            .map(|a| a.iter().filter_map(|x| x.as_str().map(|s| s.to_string())).collect())
            .unwrap_or_default();
        let date_joined = u.get("date_joined").and_then(|v| v.as_str()).map(|s| s.to_string());

        PlayerDetailProfile {
            user_id: user_id.to_string(),
            display_name: u.get("displayName").and_then(|v| v.as_str()).unwrap_or(user_id).to_string(),
            bio: u.get("bio").and_then(|v| v.as_str()).map(|s| s.to_string()),
            bio_links: u
                .get("bioLinks")
                .and_then(|v| v.as_array())
                .map(|a| a.iter().filter_map(|x| x.as_str().map(|s| s.to_string())).collect())
                .unwrap_or_default(),
            status: u.get("status").and_then(|v| v.as_str()).map(|s| s.to_string()),
            status_description: u.get("statusDescription").and_then(|v| v.as_str()).map(|s| s.to_string()),
            pronouns: u.get("pronouns").and_then(|v| v.as_str()).map(|s| s.to_string()),
            trust_rank: compute_trust_rank(&tags),
            account_age_days: compute_account_age_days(date_joined.as_deref()),
            account_created_at: date_joined,
            last_login: u
                .get("last_login")
                .or_else(|| u.get("last_activity"))
                .and_then(|v| v.as_str())
                .map(|s| s.to_string()),
            last_platform: u.get("last_platform").and_then(|v| v.as_str()).map(|s| s.to_string()),
            is_vrc_plus: tags.iter().any(|t| t == "system_supporter"),
            age_verified: u.get("ageVerified").and_then(|v| v.as_bool()).unwrap_or(false)
                || u.get("ageVerificationStatus")
                    .and_then(|v| v.as_str())
                    .is_some_and(|s| s == "18+" || s.eq_ignore_ascii_case("verified")),
            is_friend: u.get("isFriend").and_then(|v| v.as_bool()).unwrap_or(false),
            user_icon: u.get("userIcon").and_then(|v| v.as_str()).map(|s| s.to_string()),
            thumbnail_url: u
                .get("currentAvatarThumbnailImageUrl")
                .or_else(|| u.get("currentAvatarImageUrl"))
                .and_then(|v| v.as_str())
                .map(|s| s.to_string()),
            location: loc,
            world_name,
            mutual_friends_count: mf_count,
            mutual_groups_count: mg_count,
            mutual_friends,
            mutual_groups,
            groups,
        }
    }

    fn cache_profile(&self, user_id: &str, profile: &PlayerDetailProfile) {
        let mut pc = self.profile_cache.lock().unwrap();
        if pc.len() > 500 {
            pc.clear();
        }
        pc.insert(
            user_id.to_string(),
            ProfileCacheEntry {
                profile: profile.clone(),
                fetched_at: Instant::now(),
            },
        );
    }

    /// Stage-1 fast join probe (Celeste pattern): fetches user profile + cached groups concurrently (1-2 API calls),
    /// deferring slow mutual-friend/mutual-group/world queries until dossier inspect or Stage-2 enrichment.
    pub fn fetch_user_fast_join(&self, user_id: &str, force_refresh: bool) -> Option<PlayerDetailProfile> {
        self.fetch_user_profile_internal(user_id, force_refresh, false, false)
    }

    /// Full probe used for flagged/watched/inspected players: adds mutuals in Stage-2 or dossier inspect.
    pub fn fetch_user_bot_probe(&self, user_id: &str) -> Option<PlayerDetailProfile> {
        self.fetch_user_profile_internal(user_id, false, false, true)
    }

    /// Concurrently resolves missing `usr_` IDs and runs Stage-1 fast lobby lookups across up to 6 workers
    /// backed by the Celeste-speed token bucket, streaming each profile via `tx`.
    pub fn fetch_lobby_profiles_batch(
        &self,
        targets: Vec<(String, Option<String>, String)>,
        concurrency: usize,
        force_refresh: bool,
        tx: &Sender<(String, Option<String>, String, Option<PlayerDetailProfile>)>,
    ) {
        if targets.is_empty()
            || !self.is_authenticated()
            || self.is_offline_mode()
            || self.cooldown_remaining_secs() > 0
        {
            return;
        }
        let workers = concurrency.clamp(1, 6).min(targets.len());
        let queue = Mutex::new(VecDeque::from(targets));
        thread::scope(|s| {
            for _ in 0..workers {
                s.spawn(|| loop {
                    if self.is_offline_mode() || self.cooldown_remaining_secs() > 0 {
                        break;
                    }
                    let next = { queue.lock().unwrap().pop_front() };
                    let Some((player_key, uid_opt, display_name)) = next else {
                        break;
                    };
                    let resolved_uid = uid_opt
                        .filter(|u| u.starts_with("usr_"))
                        .or_else(|| self.resolve_user_id_by_name(&display_name));
                    let prof = resolved_uid
                        .as_deref()
                        .and_then(|u| self.fetch_user_fast_join(u, force_refresh));
                    let _ = tx.send((player_key, resolved_uid, display_name, prof));
                });
            }
        });
    }

    /// Resolves a VRChat user ID by exact display name (supporting `<stem> <4-hex>` suffix matching).
    pub fn resolve_user_id_by_name(&self, display_name: &str) -> Option<String> {
        if !self.is_authenticated() || self.is_offline_mode() || self.cooldown_remaining_secs() > 0 {
            return None;
        }
        let unescaped = unescape_vrc_log_display_name(display_name);
        let trimmed = unescaped.trim();
        if trimmed.is_empty() {
            return None;
        }
        let hex4 = extract_trailing_4hex(trimmed);
        let stem = trimmed
            .rsplit_once(' ')
            .filter(|(_, s)| s.len() == 4 && s.chars().all(|c| c.is_ascii_hexdigit()))
            .map(|(a, _)| a.trim())
            .filter(|a| !a.is_empty())
            .unwrap_or(trimmed);

        let hits = self.search_users(stem);
        if let Some(exact) = hits.iter().find(|h| {
            h.display_name.eq_ignore_ascii_case(trimmed)
                && hex4
                    .as_deref()
                    .map(|hx| h.id.to_ascii_lowercase().ends_with(hx))
                    .unwrap_or(true)
        }) {
            return Some(exact.id.clone());
        }
        // Fallback: if exact search by stem has unique hex4 match even with Unicode variations
        if let Some(hx) = hex4.as_deref() {
            let suffix_matches: Vec<_> = hits
                .iter()
                .filter(|h| h.id.to_ascii_lowercase().ends_with(hx))
                .collect();
            if suffix_matches.len() == 1 {
                return Some(suffix_matches[0].id.clone());
            }
        }
        if stem != trimmed {
            let hits2 = self.search_users(trimmed);
            if let Some(exact) = hits2.iter().find(|h| h.display_name.eq_ignore_ascii_case(trimmed)) {
                return Some(exact.id.clone());
            }
        }
        None
    }

    pub fn get_my_groups(&self) -> Vec<ManagedGroupSummary> {
        self.get_my_groups_cached(true)
    }

    pub fn get_my_groups_cached(&self, force: bool) -> Vec<ManagedGroupSummary> {
        if !force {
            if let Some((fetched_at, cached)) = &*self.my_groups_cache.lock().unwrap() {
                if fetched_at.elapsed() < Duration::from_secs(900) {
                    return cached.clone();
                }
            }
        }
        let auth = self.get_auth_state();
        let Some(uid) = auth.user_id else {
            return Vec::new();
        };
        let Ok((200, Value::Array(arr))) = self.request_json("GET", &format!("{}/users/{}/groups", API_BASE, pct_encode(&uid)), None, None) else {
            return Vec::new();
        };
        let gids: Vec<String> = arr
            .iter()
            .take(25)
            .filter_map(|g| {
                let gid = g.get("groupId").or_else(|| g.get("id")).and_then(|v| v.as_str()).unwrap_or("").trim();
                (!gid.is_empty()).then(|| gid.to_string())
            })
            .collect();
        let queue = Mutex::new(VecDeque::from(gids));
        let out_mu = Mutex::new(Vec::new());
        thread::scope(|s| {
            for _ in 0..3 {
                s.spawn(|| loop {
                    if self.is_offline_mode() || self.cooldown_remaining_secs() > 0 {
                        break;
                    }
                    let gid_opt = { queue.lock().unwrap().pop_front() };
                    let Some(gid) = gid_opt else {
                        break;
                    };
                    if let Ok((200, full)) = self.request_json("GET", &format!("{}/groups/{}?includeRoles=true", API_BASE, pct_encode(&gid)), None, None) {
                        let my_mem = full.get("myMember").unwrap_or(&Value::Null);
                        let my_role_ids: Vec<String> = my_mem
                            .get("roleIds")
                            .and_then(|v| v.as_array())
                            .map(|a| a.iter().filter_map(|x| x.as_str().map(|s| s.to_string())).collect())
                            .unwrap_or_default();
                        let my_role_names: Vec<String> = full
                            .get("roles")
                            .and_then(|v| v.as_array())
                            .map(|roles| {
                                roles
                                    .iter()
                                    .filter_map(|r| {
                                        let rid = r.get("id")?.as_str()?;
                                        if my_role_ids.iter().any(|x| x == rid) {
                                            r.get("name")?.as_str().map(|s| s.to_string())
                                        } else {
                                            None
                                        }
                                    })
                                    .collect()
                            })
                            .unwrap_or_default();
                        let my_perms: Vec<String> = my_mem
                            .get("permissions")
                            .and_then(|v| v.as_array())
                            .map(|a| a.iter().filter_map(|x| x.as_str().map(|s| s.to_string())).collect())
                            .unwrap_or_default();
                        let owner_id = full.get("ownerId").and_then(|v| v.as_str()).map(|s| s.to_string());
                        let is_owner = owner_id.as_deref() == Some(&uid);

                        out_mu.lock().unwrap().push(ManagedGroupSummary {
                            id: gid,
                            name: full.get("name").and_then(|v| v.as_str()).unwrap_or("Group").to_string(),
                            short_code: full.get("shortCode").and_then(|v| v.as_str()).map(|s| s.to_string()),
                            discriminator: full.get("discriminator").and_then(|v| v.as_str()).map(|s| s.to_string()),
                            member_count: full.get("memberCount").and_then(|v| v.as_i64()),
                            owner_id,
                            is_owner,
                            my_role_names,
                            my_permissions: my_perms,
                            join_state: full.get("joinState").and_then(|v| v.as_str()).map(|s| s.to_string()),
                        });
                    }
                });
            }
        });
        let out = out_mu.into_inner().unwrap();
        if !out.is_empty() {
            *self.my_groups_cache.lock().unwrap() = Some((Instant::now(), out.clone()));
        }
        out
    }

    pub fn get_group_instances(&self, group_id: &str) -> Vec<GroupInstanceItem> {
        if !self.is_authenticated() || group_id.is_empty() {
            return Vec::new();
        }
        let Ok((200, Value::Array(arr))) = self.request_json("GET", &format!("{}/groups/{}/instances", API_BASE, pct_encode(group_id)), None, None) else {
            return Vec::new();
        };
        arr.iter()
            .map(|i| GroupInstanceItem {
                location: i.get("location").and_then(|v| v.as_str()).unwrap_or("").to_string(),
                instance_id: i.get("instanceId").and_then(|v| v.as_str()).unwrap_or("").to_string(),
                world_id: i
                    .get("world")
                    .and_then(|w| w.get("id"))
                    .or_else(|| i.get("worldId"))
                    .and_then(|v| v.as_str())
                    .unwrap_or("")
                    .to_string(),
                world_name: i
                    .get("world")
                    .and_then(|w| w.get("name"))
                    .and_then(|v| v.as_str())
                    .map(|s| s.to_string()),
                user_count: i.get("memberCount").and_then(|v| v.as_i64()),
                age_gate: i.get("ageGate").and_then(|v| v.as_bool()).unwrap_or(false),
            })
            .collect()
    }

    pub fn get_group_audit_logs(&self, group_id: &str) -> Vec<GroupAuditEntry> {
        if !self.is_authenticated() || group_id.is_empty() {
            return Vec::new();
        }
        let Ok((200, val)) = self.request_json("GET", &format!("{}/groups/{}/auditLogs?n=50", API_BASE, pct_encode(group_id)), None, None) else {
            return Vec::new();
        };
        val.get("results")
            .and_then(|v| v.as_array())
            .map(|arr| {
                arr.iter()
                    .map(|r| GroupAuditEntry {
                        id: r.get("id").and_then(|v| v.as_str()).unwrap_or("").to_string(),
                        created_at: r.get("created_at").and_then(|v| v.as_str()).unwrap_or("").to_string(),
                        event_type: r.get("eventType").and_then(|v| v.as_str()).unwrap_or("").to_string(),
                        actor_id: r.get("actorId").and_then(|v| v.as_str()).map(|s| s.to_string()),
                        actor_display_name: r.get("actorDisplayName").and_then(|v| v.as_str()).map(|s| s.to_string()),
                        target_id: r.get("targetId").and_then(|v| v.as_str()).map(|s| s.to_string()),
                        target_display_name: r.get("targetDisplayName").and_then(|v| v.as_str()).map(|s| s.to_string()),
                        description: r.get("description").and_then(|v| v.as_str()).map(|s| s.to_string()),
                    })
                    .collect()
            })
            .unwrap_or_default()
    }

    pub fn get_group_bans(&self, group_id: &str) -> Vec<GroupBanEntry> {
        if !self.is_authenticated() || group_id.is_empty() {
            return Vec::new();
        }
        let Ok((200, Value::Array(arr))) = self.request_json("GET", &format!("{}/groups/{}/bans?n=60", API_BASE, pct_encode(group_id)), None, None) else {
            return Vec::new();
        };
        arr.iter()
            .map(|b| {
                let u = b.get("user").unwrap_or(&Value::Null);
                let uid = b.get("userId").or_else(|| u.get("id")).and_then(|v| v.as_str()).unwrap_or("").to_string();
                let dn = u.get("displayName").and_then(|v| v.as_str()).unwrap_or(&uid).to_string();
                GroupBanEntry {
                    id: b.get("id").and_then(|v| v.as_str()).unwrap_or(&uid).to_string(),
                    user_id: uid,
                    display_name: dn,
                    reason: b.get("reason").and_then(|v| v.as_str()).map(|s| s.to_string()),
                    created_at: b.get("createdAt").or_else(|| b.get("created_at")).and_then(|v| v.as_str()).map(|s| s.to_string()),
                }
            })
            .collect()
    }

    pub fn scan_group_members(&self, group_id: &str, count: usize) -> Result<Vec<GroupMemberScanRow>, String> {
        if !self.is_authenticated() {
            return Err("Sign in to VRChat API first".to_string());
        }
        let (status, val) = self.request_json(
            "GET",
            &format!("{}/groups/{}/members?n={}&offset=0", API_BASE, pct_encode(group_id), count.clamp(1, 100)),
            None,
            None,
        )?;
        if status != 200 {
            let msg = val.get("error").and_then(|e| e.get("message")).and_then(|m| m.as_str()).unwrap_or("Group member listing requires permission or membership");
            return Err(format!("HTTP {}: {}", status, msg));
        }
        let Some(arr) = val.as_array() else {
            return Ok(Vec::new());
        };
        Ok(arr
            .iter()
            .filter_map(|m| {
                let u = m.get("user").unwrap_or(&Value::Null);
                let uid = m.get("userId").or_else(|| u.get("id")).and_then(|v| v.as_str())?.to_string();
                let dn = u.get("displayName").and_then(|v| v.as_str()).unwrap_or(&uid).to_string();
                Some(GroupMemberScanRow {
                    user_id: uid,
                    display_name: dn,
                    role_names: m
                        .get("roleIds")
                        .and_then(|v| v.as_array())
                        .map(|a| a.iter().filter_map(|x| x.as_str().map(|s| s.to_string())).collect())
                        .unwrap_or_default(),
                    joined_at: m.get("joinedAt").or_else(|| m.get("createdAt")).and_then(|v| v.as_str()).map(|s| s.to_string()),
                    flagged_watchlist: false,
                    note_count: 0,
                    tag_names: Vec::new(),
                })
            })
            .collect())
    }

    pub fn ban_group_member(&self, group_id: &str, user_id: &str) -> Result<(), String> {
        let (st, v) = self.request_json(
            "POST",
            &format!("{}/groups/{}/bans", API_BASE, pct_encode(group_id)),
            None,
            Some(&serde_json::json!({ "userId": user_id })),
        )?;
        if st < 300 {
            Ok(())
        } else {
            Err(v.get("error").and_then(|e| e.get("message")).and_then(|m| m.as_str()).unwrap_or(&format!("HTTP {}", st)).to_string())
        }
    }

    pub fn kick_group_member(&self, group_id: &str, user_id: &str) -> Result<(), String> {
        let (st, v) = self.request_json(
            "DELETE",
            &format!("{}/groups/{}/members/{}", API_BASE, pct_encode(group_id), pct_encode(user_id)),
            None,
            None,
        )?;
        if st < 300 {
            Ok(())
        } else {
            Err(v.get("error").and_then(|e| e.get("message")).and_then(|m| m.as_str()).unwrap_or(&format!("HTTP {}", st)).to_string())
        }
    }

    pub fn unban_group_member(&self, group_id: &str, user_id: &str) -> Result<(), String> {
        let (st, v) = self.request_json(
            "DELETE",
            &format!("{}/groups/{}/bans/{}", API_BASE, pct_encode(group_id), pct_encode(user_id)),
            None,
            None,
        )?;
        if st < 300 {
            Ok(())
        } else {
            Err(v.get("error").and_then(|e| e.get("message")).and_then(|m| m.as_str()).unwrap_or(&format!("HTTP {}", st)).to_string())
        }
    }

    pub fn create_group_announcement(&self, group_id: &str, title: &str, text: &str, send_notification: bool) -> Result<(), String> {
        let (st, v) = self.request_json(
            "POST",
            &format!("{}/groups/{}/announcement", API_BASE, pct_encode(group_id)),
            None,
            Some(&serde_json::json!({ "title": title.trim(), "text": text.trim(), "sendNotification": send_notification })),
        )?;
        if st < 300 {
            Ok(())
        } else {
            Err(v.get("error").and_then(|e| e.get("message")).and_then(|m| m.as_str()).unwrap_or(&format!("HTTP {}", st)).to_string())
        }
    }

    pub fn close_instance(&self, world_id: &str, instance_id: &str) -> Result<(), String> {
        self.close_instance_ex(world_id, instance_id, true)
    }

    pub fn close_instance_ex(&self, world_id: &str, instance_id: &str, hard_close: bool) -> Result<(), String> {
        let qs = if hard_close { "?hardClose=true" } else { "" };
        let (st, v) = self.request_json(
            "DELETE",
            &format!("{}/instances/{}:{}{}", API_BASE, pct_encode(world_id), pct_encode(instance_id), qs),
            None,
            None,
        )?;
        if st < 300 {
            Ok(())
        } else {
            Err(v.get("error").and_then(|e| e.get("message")).and_then(|m| m.as_str()).unwrap_or(&format!("HTTP {}", st)).to_string())
        }
    }

    /// Updates a group's `joinState` (`"open" | "request" | "invite" | "closed"`).
    /// Requires `group-data-manage` permission.
    pub fn set_group_join_state(&self, group_id: &str, join_state: &str) -> Result<String, String> {
        let valid = match join_state {
            "open" | "request" | "invite" | "closed" => join_state,
            _ => return Err(format!("Unsupported joinState '{}'", join_state)),
        };
        let (st, v) = self.request_json(
            "PUT",
            &format!("{}/groups/{}", API_BASE, pct_encode(group_id)),
            None,
            Some(&serde_json::json!({ "joinState": valid })),
        )?;
        if st < 300 {
            Ok(valid.to_string())
        } else {
            Err(v.get("error").and_then(|e| e.get("message")).and_then(|m| m.as_str()).unwrap_or(&format!("HTTP {}", st)).to_string())
        }
    }

    /// Lists pending join requests (`GET /groups/{groupId}/requests`) and flags throwaway bot applicants.
    pub fn get_group_join_requests(&self, group_id: &str) -> Result<Vec<crate::models::GroupJoinRequestItem>, String> {
        if !self.is_authenticated() {
            return Err("Sign in to VRChat API first".to_string());
        }
        let (st, v) = self.request_json(
            "GET",
            &format!("{}/groups/{}/requests?n=100&offset=0", API_BASE, pct_encode(group_id)),
            None,
            None,
        )?;
        if st != 200 {
            return Err(v.get("error").and_then(|e| e.get("message")).and_then(|m| m.as_str()).unwrap_or(&format!("HTTP {}", st)).to_string());
        }
        let arr = v.as_array().cloned().unwrap_or_default();
        Ok(arr
            .into_iter()
            .filter_map(|r| {
                let u = r.get("user").unwrap_or(&Value::Null);
                let uid = r.get("userId").or_else(|| u.get("id")).and_then(|x| x.as_str())?.to_string();
                let dn = u.get("displayName").and_then(|x| x.as_str()).unwrap_or(&uid).to_string();
                let tags: Vec<String> = u
                    .get("tags")
                    .and_then(|t| t.as_array())
                    .map(|a| a.iter().filter_map(|x| x.as_str().map(|s| s.to_string())).collect())
                    .unwrap_or_default();
                let rank = compute_trust_rank(&tags);
                let dj = u.get("date_joined").and_then(|x| x.as_str()).map(|s| s.to_string());
                let age = compute_account_age_days(dj.as_deref());
                let has_4hex = crate::detection::extract_trailing_4hex(&dn).is_some();
                let mut reasons = Vec::new();
                if rank == "Visitor" || rank.contains("Nuisance") {
                    reasons.push(format!("Rank: {}", rank));
                }
                if age.is_some_and(|d| d <= 7) {
                    reasons.push(format!("Fresh {}d old account", age.unwrap_or(0)));
                }
                if has_4hex {
                    reasons.push("<4-hex> platform name".to_string());
                }
                let is_suspect_bot = reasons.len() >= 2 || rank.contains("Nuisance") || age.is_some_and(|d| d <= 1 && rank == "Visitor");
                Some(crate::models::GroupJoinRequestItem {
                    user_id: uid,
                    display_name: dn,
                    trust_rank: rank,
                    account_age_days: age,
                    account_created_at: dj,
                    created_at: r.get("createdAt").and_then(|x| x.as_str()).map(|s| s.to_string()),
                    has_4hex,
                    is_suspect_bot,
                    reasons,
                })
            })
            .collect())
    }

    /// Accepts or denies a pending Group Join Request (`PUT /groups/{groupId}/requests/{userId}`).
    pub fn respond_group_join_request(&self, group_id: &str, user_id: &str, accept: bool) -> Result<(), String> {
        let action = if accept { "accept" } else { "deny" };
        let (st, v) = self.request_json(
            "PUT",
            &format!("{}/groups/{}/requests/{}", API_BASE, pct_encode(group_id), pct_encode(user_id)),
            None,
            Some(&serde_json::json!({ "action": action })),
        )?;
        if st < 300 {
            Ok(())
        } else {
            Err(v.get("error").and_then(|e| e.get("message")).and_then(|m| m.as_str()).unwrap_or(&format!("HTTP {}", st)).to_string())
        }
    }

    /// Creates a real VRChat Group instance via `POST /instances` with optional 18+ `ageGate` & `queueEnabled`.
    pub fn create_group_instance(
        &self,
        world_id: &str,
        group_id: &str,
        group_access: &str,
        region: &str,
        age_gate: bool,
        queue_enabled: bool,
    ) -> Result<(String, String), String> {
        let ga = match group_access {
            "public" | "plus" => group_access,
            _ => "members",
        };
        let reg = match region {
            "use" | "eu" | "jp" => region,
            _ => "us",
        };
        let body = serde_json::json!({
            "worldId": world_id,
            "type": "group",
            "ownerId": group_id,
            "groupAccessType": ga,
            "region": reg,
            "ageGate": age_gate,
            "queueEnabled": queue_enabled,
        });
        let (st, v) = self.request_json("POST", &format!("{}/instances", API_BASE), None, Some(&body))?;
        if st < 300 {
            let iid = v
                .get("instanceId")
                .or_else(|| v.get("name"))
                .and_then(|x| x.as_str())
                .map(|s| s.to_string())
                .or_else(|| {
                    v.get("location")
                        .and_then(|x| x.as_str())
                        .and_then(|loc| loc.split_once(':').map(|(_, id)| id.to_string()))
                })
                .ok_or_else(|| "Instance created but response lacked instanceId".to_string())?;
            Ok((world_id.to_string(), iid))
        } else {
            Err(v.get("error").and_then(|e| e.get("message")).and_then(|m| m.as_str()).unwrap_or(&format!("HTTP {}", st)).to_string())
        }
    }

    pub fn search_users(&self, query: &str) -> Vec<UserSearchHit> {
        if !self.is_authenticated() || query.trim().is_empty() {
            return Vec::new();
        }
        let Ok((200, Value::Array(arr))) = self.request_json("GET", &format!("{}/users?search={}&n=60", API_BASE, pct_encode(query)), None, None) else {
            return Vec::new();
        };
        arr.iter()
            .filter_map(|u| {
                let id = u.get("id")?.as_str()?.to_string();
                let tags: Vec<String> = u
                    .get("tags")
                    .and_then(|t| t.as_array())
                    .map(|a| a.iter().filter_map(|x| x.as_str().map(|s| s.to_string())).collect())
                    .unwrap_or_default();
                Some(UserSearchHit {
                    id: id.clone(),
                    display_name: u.get("displayName").and_then(|v| v.as_str()).unwrap_or(&id).to_string(),
                    state: u.get("state").and_then(|v| v.as_str()).map(|s| s.to_string()),
                    trust_rank: compute_trust_rank(&tags),
                    thumbnail_url: u.get("currentAvatarThumbnailImageUrl").or_else(|| u.get("userIcon")).and_then(|v| v.as_str()).map(|s| s.to_string()),
                })
            })
            .collect()
    }

    pub fn search_worlds(&self, query: &str) -> Vec<WorldSearchHit> {
        if !self.is_authenticated() || query.trim().is_empty() {
            return Vec::new();
        }
        let Ok((200, Value::Array(arr))) = self.request_json("GET", &format!("{}/worlds?search={}&n=20", API_BASE, pct_encode(query)), None, None) else {
            return Vec::new();
        };
        arr.iter()
            .filter_map(|w| {
                let id = w.get("id")?.as_str()?.to_string();
                Some(WorldSearchHit {
                    id: id.clone(),
                    name: w.get("name").and_then(|v| v.as_str()).unwrap_or(&id).to_string(),
                    author_name: w.get("authorName").and_then(|v| v.as_str()).unwrap_or("Unknown").to_string(),
                    occupants: w.get("occupants").and_then(|v| v.as_i64()),
                    thumbnail_url: w.get("thumbnailImageUrl").and_then(|v| v.as_str()).map(|s| s.to_string()),
                })
            })
            .collect()
    }

    pub fn search_groups(&self, query: &str) -> Vec<GroupSearchHit> {
        if !self.is_authenticated() || query.trim().is_empty() {
            return Vec::new();
        }
        let Ok((200, Value::Array(arr))) = self.request_json("GET", &format!("{}/groups?query={}&n=20", API_BASE, pct_encode(query)), None, None) else {
            return Vec::new();
        };
        arr.iter()
            .filter_map(|g| {
                let id = g.get("id")?.as_str()?.to_string();
                Some(GroupSearchHit {
                    id: id.clone(),
                    name: g.get("name").and_then(|v| v.as_str()).unwrap_or(&id).to_string(),
                    short_code: g.get("shortCode").and_then(|v| v.as_str()).map(|s| s.to_string()),
                    member_count: g.get("memberCount").and_then(|v| v.as_i64()),
                    description: g.get("description").and_then(|v| v.as_str()).map(|s| s.to_string()),
                    icon_url: g.get("iconUrl").and_then(|v| v.as_str()).map(|s| s.to_string()),
                })
            })
            .collect()
    }

    pub fn search_avtrdb(&self, query: &str) -> Vec<AvtrDbHit> {
        if query.trim().is_empty() {
            return Vec::new();
        }
        let url = format!("https://api.avtrdb.com/v2/avatar/search/vrcx?search={}&n=20", pct_encode(query));
        let Ok(resp) = self.agent.get(&url).call() else {
            return Vec::new();
        };
        let Ok(txt) = resp.into_body().read_to_string() else {
            return Vec::new();
        };
        let Ok(Value::Array(arr)) = serde_json::from_str::<Value>(&txt) else {
            return Vec::new();
        };
        arr.iter()
            .take(20)
            .filter_map(|a| {
                let id = a.get("id").or_else(|| a.get("avatarId")).and_then(|v| v.as_str())?.to_string();
                Some(AvtrDbHit {
                    id,
                    name: a.get("name").or_else(|| a.get("avatarName")).and_then(|v| v.as_str()).unwrap_or("Unknown").to_string(),
                    author_name: a.get("authorName").or_else(|| a.get("author_name")).and_then(|v| v.as_str()).unwrap_or("Unknown").to_string(),
                    image_url: a.get("thumbnailImageUrl").or_else(|| a.get("imageUrl")).and_then(|v| v.as_str()).map(|s| s.to_string()),
                })
            })
            .collect()
    }

    pub fn get_notifications(&self) -> Vec<VrcNotificationItem> {
        if !self.is_authenticated() {
            return Vec::new();
        }
        let Ok((200, Value::Array(arr))) = self.request_json("GET", &format!("{}/auth/user/notifications?n=60", API_BASE), None, None) else {
            return Vec::new();
        };
        arr.iter()
            .filter_map(|n| {
                Some(VrcNotificationItem {
                    id: n.get("id")?.as_str()?.to_string(),
                    created_at: n.get("created_at").and_then(|v| v.as_str()).unwrap_or("").to_string(),
                    notif_type: n.get("type").and_then(|v| v.as_str()).unwrap_or("unknown").to_string(),
                    sender_user_id: n.get("senderUserId").and_then(|v| v.as_str()).map(|s| s.to_string()),
                    sender_username: n.get("senderUsername").and_then(|v| v.as_str()).map(|s| s.to_string()),
                    message: n.get("message").and_then(|v| v.as_str()).map(|s| s.to_string()),
                    world_id: n.get("details").and_then(|d| d.get("worldId")).and_then(|v| v.as_str()).map(|s| s.to_string()),
                })
            })
            .collect()
    }

    pub fn accept_friend_request(&self, notification_id: &str) -> Result<(), String> {
        let (st, _) = self.request_json(
            "PUT",
            &format!("{}/auth/user/notifications/{}/accept", API_BASE, pct_encode(notification_id)),
            None,
            None,
        )?;
        if st < 300 { Ok(()) } else { Err(format!("HTTP {}", st)) }
    }

    pub fn hide_notification(&self, notification_id: &str) -> Result<(), String> {
        let (st, _) = self.request_json(
            "PUT",
            &format!("{}/auth/user/notifications/{}/hide", API_BASE, pct_encode(notification_id)),
            None,
            None,
        )?;
        if st < 300 { Ok(()) } else { Err(format!("HTTP {}", st)) }
    }

    pub fn send_invite(&self, user_id: &str, instance_location: &str) -> Result<(), String> {
        let (st, _) = self.request_json(
            "POST",
            &format!("{}/invite/{}", API_BASE, pct_encode(user_id)),
            None,
            Some(&serde_json::json!({ "instanceId": instance_location })),
        )?;
        if st < 300 { Ok(()) } else { Err(format!("HTTP {}", st)) }
    }

    pub fn send_request_invite(&self, user_id: &str) -> Result<(), String> {
        let (st, _) = self.request_json(
            "POST",
            &format!("{}/requestInvite/{}", API_BASE, pct_encode(user_id)),
            None,
            Some(&serde_json::json!({})),
        )?;
        if st < 300 { Ok(()) } else { Err(format!("HTTP {}", st)) }
    }

    pub fn self_invite(&self, world_id: &str, instance_id: &str) -> Result<(), String> {
        let (st, _) = self.request_json(
            "POST",
            &format!("{}/invite/myself/to/{}:{}", API_BASE, pct_encode(world_id), pct_encode(instance_id)),
            None,
            None,
        )?;
        if st < 300 { Ok(()) } else { Err(format!("HTTP {}", st)) }
    }

    pub fn send_friend_request(&self, user_id: &str) -> Result<(), String> {
        let (st, _) = self.request_json(
            "POST",
            &format!("{}/user/{}/friendRequest", API_BASE, pct_encode(user_id)),
            None,
            None,
        )?;
        if st < 300 { Ok(()) } else { Err(format!("HTTP {}", st)) }
    }

    pub fn unfriend_user(&self, user_id: &str) -> Result<(), String> {
        let (st, _) = self.request_json(
            "DELETE",
            &format!("{}/auth/user/friends/{}", API_BASE, pct_encode(user_id)),
            None,
            None,
        )?;
        if st < 300 { Ok(()) } else { Err(format!("HTTP {}", st)) }
    }

    pub fn get_favorites(&self) -> Vec<VrcFavoriteItem> {
        if !self.is_authenticated() {
            return Vec::new();
        }
        let Ok((200, Value::Array(arr))) = self.request_json("GET", &format!("{}/favorites?n=100", API_BASE), None, None) else {
            return Vec::new();
        };
        arr.iter()
            .filter_map(|f| {
                Some(VrcFavoriteItem {
                    id: f.get("id")?.as_str()?.to_string(),
                    fav_type: f.get("type")?.as_str()?.to_string(),
                    favorite_id: f.get("favoriteId")?.as_str()?.to_string(),
                    tags: f.get("tags").and_then(|v| v.as_array()).map(|a| a.iter().filter_map(|x| x.as_str().map(|s| s.to_string())).collect()).unwrap_or_default(),
                })
            })
            .collect()
    }

    pub fn get_player_moderations(&self) -> Vec<VrcPlayerModeration> {
        if !self.is_authenticated() {
            return Vec::new();
        }
        let Ok((200, Value::Array(arr))) = self.request_json("GET", &format!("{}/auth/user/playermoderations", API_BASE), None, None) else {
            return Vec::new();
        };
        arr.iter()
            .filter_map(|m| {
                let target_uid = m.get("targetUserId")?.as_str()?.to_string();
                Some(VrcPlayerModeration {
                    id: m.get("id")?.as_str()?.to_string(),
                    mod_type: m.get("type")?.as_str()?.to_string(),
                    target_display_name: m.get("targetDisplayName").and_then(|v| v.as_str()).unwrap_or(&target_uid).to_string(),
                    target_user_id: target_uid,
                    created: m.get("created").and_then(|v| v.as_str()).unwrap_or("").to_string(),
                })
            })
            .collect()
    }

    pub fn moderate_player(&self, target_user_id: &str, mod_type: &str) -> Result<(), String> {
        let (st, _) = self.request_json(
            "POST",
            &format!("{}/auth/user/playermoderations", API_BASE),
            None,
            Some(&serde_json::json!({ "moderated": target_user_id, "type": mod_type })),
        )?;
        if st < 300 { Ok(()) } else { Err(format!("HTTP {}", st)) }
    }

    pub fn unmoderate_player(&self, target_user_id: &str, mod_type: &str) -> Result<(), String> {
        let (st, _) = self.request_json(
            "PUT",
            &format!("{}/auth/user/unplayermoderate", API_BASE),
            None,
            Some(&serde_json::json!({ "moderated": target_user_id, "type": mod_type })),
        )?;
        if st < 300 { Ok(()) } else { Err(format!("HTTP {}", st)) }
    }

    pub fn update_self_status(&self, status: &str, desc: &str, bio: Option<&str>, user_icon: Option<&str>) -> Result<(), String> {
        let Some(uid) = self.get_auth_state().user_id else {
            return Err("Not authenticated".to_string());
        };
        let mut map = serde_json::Map::new();
        map.insert("status".to_string(), Value::String(status.to_string()));
        map.insert("statusDescription".to_string(), Value::String(desc.to_string()));
        if let Some(b) = bio {
            map.insert("bio".to_string(), Value::String(b.to_string()));
        }
        if let Some(ic) = user_icon {
            map.insert("userIcon".to_string(), Value::String(ic.to_string()));
        }
        let (st, v) = self.request_json("PUT", &format!("{}/users/{}", API_BASE, pct_encode(&uid)), None, Some(&Value::Object(map)))?;
        if st < 300 {
            let mut g = self.auth_state.lock().unwrap();
            g.status_text = Some(status.to_string());
            g.status_description = Some(desc.to_string());
            if let Some(b) = bio { g.bio = Some(b.to_string()); }
            if let Some(ic) = user_icon { g.user_icon = Some(ic.to_string()); }
            Ok(())
        } else {
            Err(v.get("error").and_then(|e| e.get("message")).and_then(|m| m.as_str()).unwrap_or(&format!("HTTP {}", st)).to_string())
        }
    }

    pub fn select_avatar(&self, avatar_id: &str) -> Result<(), String> {
        let clean = avatar_id.trim();
        if !clean.starts_with("avtr_") {
            return Err("Must start with avtr_".to_string());
        }
        let (st, _) = self.request_json("PUT", &format!("{}/avatars/{}/select", API_BASE, pct_encode(clean)), None, None)?;
        if st < 300 { Ok(()) } else { Err(format!("HTTP {} (may be private/unavailable)", st)) }
    }

    pub fn list_user_icons(&self) -> Vec<UserIconItem> {
        if !self.is_authenticated() {
            return Vec::new();
        }
        let mut out = Vec::new();
        for tag in ["icon", "gallery", "emoji", "print"] {
            if let Ok((200, Value::Array(arr))) = self.request_json("GET", &format!("{}/files?tag={}&n=30", API_BASE, tag), None, None) {
                for f in arr {
                    let id = f.get("id").and_then(|v| v.as_str()).unwrap_or("").to_string();
                    if id.is_empty() { continue; }
                    let latest_url = f.get("versions")
                        .and_then(|v| v.as_array())
                        .and_then(|a| a.last())
                        .and_then(|ver| ver.get("file"))
                        .and_then(|file| file.get("url"))
                        .and_then(|u| u.as_str())
                        .map(|s| s.to_string())
                        .or_else(|| f.get("fileUrl").and_then(|u| u.as_str()).map(|s| s.to_string()))
                        .unwrap_or_else(|| format!("{}/file/{}/1/file", API_BASE, id));
                    out.push(UserIconItem {
                        name: f.get("name").and_then(|v| v.as_str()).unwrap_or(&id).to_string(),
                        id,
                        url: latest_url,
                        tag: tag.to_string(),
                    });
                }
            }
        }
        out
    }

    pub fn fetch_text_url(&self, url: &str) -> Result<String, String> {
        let resp = self.agent.get(url).call().map_err(|e| e.to_string())?;
        if resp.status().as_u16() >= 400 {
            return Err(format!("HTTP {}", resp.status().as_u16()));
        }
        resp.into_body().read_to_string().map_err(|e| e.to_string())
    }

    fn extract_array(val: &Value) -> &[Value] {
        if let Some(arr) = val.as_array() {
            arr.as_slice()
        } else if let Some(arr) = val.get("results").and_then(|v| v.as_array()) {
            arr.as_slice()
        } else {
            &[]
        }
    }

    fn parse_invite_messages(val: &Value, message_type: &str) -> Vec<VrcInviteMessage> {
        Self::extract_array(val)
            .iter()
            .filter_map(|m| {
                Some(VrcInviteMessage {
                    id: m.get("id").and_then(|v| v.as_str()).unwrap_or("").to_string(),
                    slot: m.get("slot").and_then(|v| v.as_i64())? as i32,
                    message: m.get("message").and_then(|v| v.as_str()).unwrap_or("").to_string(),
                    message_type: m
                        .get("messageType")
                        .and_then(|v| v.as_str())
                        .unwrap_or(message_type)
                        .to_string(),
                    can_be_updated: m.get("canBeUpdated").and_then(|v| v.as_bool()).unwrap_or(true),
                    remaining_cooldown_minutes: m
                        .get("remainingCooldownMinutes")
                        .and_then(|v| v.as_i64())
                        .unwrap_or(0),
                })
            })
            .collect()
    }

    pub fn get_invite_messages(&self, message_type: &str) -> Result<Vec<VrcInviteMessage>, String> {
        let uid = self
            .get_auth_state()
            .user_id
            .ok_or_else(|| "Not authenticated".to_string())?;
        let url = format!("{}/message/{}/{}", API_BASE, pct_encode(&uid), pct_encode(message_type));
        let (st, v) = self.request_json("GET", &url, None, None)?;
        if st >= 300 {
            return Err(format!("HTTP {}", st));
        }
        Ok(Self::parse_invite_messages(&v, message_type))
    }

    pub fn edit_invite_message(
        &self,
        message_type: &str,
        slot: i32,
        message: &str,
    ) -> Result<Vec<VrcInviteMessage>, String> {
        let uid = self
            .get_auth_state()
            .user_id
            .ok_or_else(|| "Not authenticated".to_string())?;
        let url = format!(
            "{}/message/{}/{}/{}",
            API_BASE,
            pct_encode(&uid),
            pct_encode(message_type),
            slot
        );
        let (st, v) = self.request_json(
            "PUT",
            &url,
            None,
            Some(&serde_json::json!({ "message": message })),
        )?;
        if st >= 300 {
            let msg = v
                .get("error")
                .and_then(|e| e.get("message"))
                .and_then(|m| m.as_str())
                .map(|s| s.to_string())
                .unwrap_or_else(|| format!("HTTP {}", st));
            return Err(msg);
        }
        Ok(Self::parse_invite_messages(&v, message_type))
    }

    pub fn get_avatar_moderations(&self) -> Vec<VrcAvatarModeration> {
        if !self.is_authenticated() {
            return Vec::new();
        }
        let Ok((200, v)) = self.request_json(
            "GET",
            &format!("{}/auth/user/avatarmoderations", API_BASE),
            None,
            None,
        ) else {
            return Vec::new();
        };
        Self::extract_array(&v)
            .iter()
            .filter_map(|m| {
                Some(VrcAvatarModeration {
                    moderation_type: m.get("avatarModerationType")?.as_str()?.to_string(),
                    target_avatar_id: m.get("targetAvatarId")?.as_str()?.to_string(),
                    created: m.get("created").and_then(|v| v.as_str()).unwrap_or("").to_string(),
                })
            })
            .collect()
    }

    pub fn send_avatar_moderation(
        &self,
        target_avatar_id: &str,
        moderation_type: &str,
    ) -> Result<(), String> {
        let (st, _) = self.request_json(
            "POST",
            &format!("{}/auth/user/avatarmoderations", API_BASE),
            None,
            Some(&serde_json::json!({
                "targetAvatarId": target_avatar_id.trim(),
                "avatarModerationType": moderation_type
            })),
        )?;
        if st < 300 { Ok(()) } else { Err(format!("HTTP {}", st)) }
    }

    pub fn delete_avatar_moderation(
        &self,
        target_avatar_id: &str,
        moderation_type: &str,
    ) -> Result<(), String> {
        let url = format!(
            "{}/auth/user/avatarmoderations?targetAvatarId={}&avatarModerationType={}",
            API_BASE,
            pct_encode(target_avatar_id),
            pct_encode(moderation_type)
        );
        let (st, _) = self.request_json("DELETE", &url, None, None)?;
        if st < 300 { Ok(()) } else { Err(format!("HTTP {}", st)) }
    }

    pub fn get_group_invites(&self) -> Vec<VrcGroupInvite> {
        let Some(uid) = self.get_auth_state().user_id else {
            return Vec::new();
        };
        let Ok((200, v)) = self.request_json(
            "GET",
            &format!("{}/users/{}/groups/invited", API_BASE, pct_encode(&uid)),
            None,
            None,
        ) else {
            return Vec::new();
        };
        Self::extract_array(&v)
            .iter()
            .filter_map(|g| {
                let gid = g
                    .get("groupId")
                    .or_else(|| g.get("id"))
                    .and_then(|x| x.as_str())?
                    .to_string();
                let id = g
                    .get("id")
                    .and_then(|x| x.as_str())
                    .unwrap_or(&gid)
                    .to_string();
                Some(VrcGroupInvite {
                    id,
                    group_id: gid.clone(),
                    name: g.get("name").and_then(|x| x.as_str()).unwrap_or(&gid).to_string(),
                    short_code: g.get("shortCode").and_then(|x| x.as_str()).map(|s| s.to_string()),
                    member_count: g.get("memberCount").and_then(|x| x.as_i64()),
                })
            })
            .collect()
    }

    pub fn accept_group_invite(&self, group_id: &str) -> Result<(), String> {
        let (st, _) = self.request_json(
            "POST",
            &format!("{}/groups/{}/join", API_BASE, pct_encode(group_id)),
            None,
            None,
        )?;
        if st < 300 { Ok(()) } else { Err(format!("HTTP {}", st)) }
    }

    pub fn decline_or_unblock_group(&self, group_id: &str) -> Result<(), String> {
        let uid = self
            .get_auth_state()
            .user_id
            .ok_or_else(|| "Not authenticated".to_string())?;
        let (st, _) = self.request_json(
            "DELETE",
            &format!(
                "{}/groups/{}/members/{}",
                API_BASE,
                pct_encode(group_id),
                pct_encode(&uid)
            ),
            None,
            None,
        )?;
        if st < 300 { Ok(()) } else { Err(format!("HTTP {}", st)) }
    }

    pub fn get_blocked_groups(&self) -> Vec<VrcBlockedGroup> {
        let Some(uid) = self.get_auth_state().user_id else {
            return Vec::new();
        };
        let Ok((200, v)) = self.request_json(
            "GET",
            &format!("{}/users/{}/groups/userblocked", API_BASE, pct_encode(&uid)),
            None,
            None,
        ) else {
            return Vec::new();
        };
        Self::extract_array(&v)
            .iter()
            .filter_map(|g| {
                let gid = g
                    .get("groupId")
                    .or_else(|| g.get("id"))
                    .and_then(|x| x.as_str())?
                    .to_string();
                let id = g
                    .get("id")
                    .and_then(|x| x.as_str())
                    .unwrap_or(&gid)
                    .to_string();
                Some(VrcBlockedGroup {
                    id,
                    group_id: gid.clone(),
                    name: g.get("name").and_then(|x| x.as_str()).unwrap_or(&gid).to_string(),
                    short_code: g.get("shortCode").and_then(|x| x.as_str()).map(|s| s.to_string()),
                    member_count: g.get("memberCount").and_then(|x| x.as_i64()),
                })
            })
            .collect()
    }

    pub fn block_group(&self, group_id: &str) -> Result<(), String> {
        let (st, _) = self.request_json(
            "POST",
            &format!("{}/groups/{}/block", API_BASE, pct_encode(group_id)),
            None,
            None,
        )?;
        if st < 300 { Ok(()) } else { Err(format!("HTTP {}", st)) }
    }

    pub fn get_calendar_events(&self, mode: &str) -> Vec<VrcCalendarEvent> {
        if !self.is_authenticated() {
            return Vec::new();
        }
        let path = match mode {
            "following" => "calendar/following",
            "featured" => "calendar/featured",
            _ => "calendar",
        };
        let date_iso = chrono::Utc::now().format("%Y-%m-%dT00:00:00Z").to_string();
        let url = format!("{}/{}?n=60&offset=0&date={}", API_BASE, path, pct_encode(&date_iso));
        let Ok((200, v)) = self.request_json("GET", &url, None, None) else {
            return Vec::new();
        };
        Self::extract_array(&v)
            .iter()
            .filter_map(|e| {
                Some(VrcCalendarEvent {
                    id: e.get("id")?.as_str()?.to_string(),
                    title: e.get("title").and_then(|v| v.as_str()).unwrap_or("").to_string(),
                    category: e.get("category").and_then(|v| v.as_str()).unwrap_or("").to_string(),
                    description: e.get("description").and_then(|v| v.as_str()).unwrap_or("").to_string(),
                    owner_id: e.get("ownerId").and_then(|v| v.as_str()).unwrap_or("").to_string(),
                    starts_at: e.get("startsAt").and_then(|v| v.as_str()).unwrap_or("").to_string(),
                    ends_at: e.get("endsAt").and_then(|v| v.as_str()).unwrap_or("").to_string(),
                    user_followed: e
                        .get("userFollows")
                        .or_else(|| e.get("isFollowing"))
                        .and_then(|v| v.as_bool())
                        .unwrap_or(mode == "following"),
                    featured: e.get("featured").and_then(|v| v.as_bool()).unwrap_or(mode == "featured"),
                })
            })
            .collect()
    }

    pub fn follow_calendar_event(
        &self,
        group_id: &str,
        event_id: &str,
        is_following: bool,
    ) -> Result<(), String> {
        let (st, _) = self.request_json(
            "POST",
            &format!(
                "{}/calendar/{}/{}/follow",
                API_BASE,
                pct_encode(group_id),
                pct_encode(event_id)
            ),
            None,
            Some(&serde_json::json!({ "isFollowing": is_following })),
        )?;
        if st < 300 { Ok(()) } else { Err(format!("HTTP {}", st)) }
    }

    pub fn get_moderation_reports(&self) -> Vec<VrcModerationReport> {
        let Some(uid) = self.get_auth_state().user_id else {
            return Vec::new();
        };
        let url = format!(
            "{}/moderationReports?reportingUserId={}&n=50&offset=0",
            API_BASE,
            pct_encode(&uid)
        );
        let Ok((200, v)) = self.request_json("GET", &url, None, None) else {
            return Vec::new();
        };
        Self::extract_array(&v)
            .iter()
            .filter_map(|r| {
                Some(VrcModerationReport {
                    id: r.get("id")?.as_str()?.to_string(),
                    report_type: r.get("type").and_then(|v| v.as_str()).unwrap_or("").to_string(),
                    target_id: r.get("contentId").and_then(|v| v.as_str()).unwrap_or("").to_string(),
                    target_display_name: r
                        .get("contentName")
                        .or_else(|| r.get("targetDisplayName"))
                        .and_then(|v| v.as_str())
                        .map(|s| s.to_string()),
                    reason: r
                        .get("reason")
                        .or_else(|| r.get("details"))
                        .or_else(|| r.get("category"))
                        .and_then(|v| v.as_str())
                        .unwrap_or("")
                        .to_string(),
                    created_at: r
                        .get("created_at")
                        .or_else(|| r.get("created"))
                        .and_then(|v| v.as_str())
                        .unwrap_or("")
                        .to_string(),
                })
            })
            .collect()
    }

    pub fn submit_moderation_report(
        &self,
        target_id: &str,
        target_type: &str,
        category: &str,
        reason: &str,
    ) -> Result<(), String> {
        let (st, v) = self.request_json(
            "POST",
            &format!("{}/moderationReports", API_BASE),
            None,
            Some(&serde_json::json!({
                "type": target_type,
                "contentId": target_id.trim(),
                "category": category,
                "reason": reason,
                "details": reason,
            })),
        )?;
        if st < 300 {
            Ok(())
        } else {
            let msg = v
                .get("error")
                .and_then(|e| e.get("message"))
                .and_then(|m| m.as_str())
                .map(|s| s.to_string())
                .unwrap_or_else(|| format!("HTTP {}", st));
            Err(msg)
        }
    }

    pub fn get_user_prints(&self) -> Vec<VrcPrintItem> {
        let Some(uid) = self.get_auth_state().user_id else {
            return Vec::new();
        };
        let Ok((200, v)) = self.request_json(
            "GET",
            &format!("{}/prints/user/{}?n=60", API_BASE, pct_encode(&uid)),
            None,
            None,
        ) else {
            return Vec::new();
        };
        Self::extract_array(&v)
            .iter()
            .filter_map(|p| {
                Some(VrcPrintItem {
                    id: p.get("id")?.as_str()?.to_string(),
                    note: p.get("note").and_then(|v| v.as_str()).map(|s| s.to_string()),
                    world_name: p.get("worldName").and_then(|v| v.as_str()).map(|s| s.to_string()),
                    author_name: p.get("authorName").and_then(|v| v.as_str()).map(|s| s.to_string()),
                    created_at: p
                        .get("timestamp")
                        .or_else(|| p.get("createdAt"))
                        .and_then(|v| v.as_str())
                        .unwrap_or("")
                        .to_string(),
                })
            })
            .collect()
    }

    pub fn delete_print(&self, print_id: &str) -> Result<(), String> {
        let (st, _) = self.request_json(
            "DELETE",
            &format!("{}/prints/{}", API_BASE, pct_encode(print_id)),
            None,
            None,
        )?;
        if st < 300 { Ok(()) } else { Err(format!("HTTP {}", st)) }
    }

    pub fn get_own_avatars(&self) -> Vec<VrcOwnAvatarItem> {
        if !self.is_authenticated() {
            return Vec::new();
        }
        let Ok((200, v)) = self.request_json(
            "GET",
            &format!(
                "{}/avatars?releaseStatus=all&organization=vrchat&sort=updated&order=descending&user=me&n=100",
                API_BASE
            ),
            None,
            None,
        ) else {
            return Vec::new();
        };
        Self::extract_array(&v)
            .iter()
            .filter_map(|a| {
                Some(VrcOwnAvatarItem {
                    id: a.get("id")?.as_str()?.to_string(),
                    name: a.get("name").and_then(|v| v.as_str()).unwrap_or("").to_string(),
                    release_status: a
                        .get("releaseStatus")
                        .and_then(|v| v.as_str())
                        .unwrap_or("private")
                        .to_string(),
                    tags: a
                        .get("tags")
                        .and_then(|v| v.as_array())
                        .map(|arr| arr.iter().filter_map(|t| t.as_str().map(|s| s.to_string())).collect())
                        .unwrap_or_default(),
                    version: a.get("version").and_then(|v| v.as_i64()).unwrap_or(1),
                    updated_at: a
                        .get("updated_at")
                        .or_else(|| a.get("updatedAt"))
                        .and_then(|v| v.as_str())
                        .unwrap_or("")
                        .to_string(),
                })
            })
            .collect()
    }

    pub fn get_world_detail(&self, world_id: &str) -> Result<VrcWorldDetail, String> {
        if !world_id.trim().starts_with("wrld_") {
            return Err("World ID must start with wrld_".to_string());
        }
        let (st, w) = self.request_json(
            "GET",
            &format!("{}/worlds/{}", API_BASE, pct_encode(world_id)),
            None,
            None,
        )?;
        if st >= 300 {
            return Err(format!("World fetch failed (HTTP {})", st));
        }
        let upkgs = w.get("unityPackages").and_then(|v| v.as_array());
        let is_pc = upkgs
            .map(|arr| {
                arr.iter().any(|p| {
                    p.get("platform")
                        .and_then(|x| x.as_str())
                        .map(|s| s == "standalonewindows")
                        .unwrap_or(false)
                })
            })
            .unwrap_or(true);
        let is_quest = upkgs
            .map(|arr| {
                arr.iter().any(|p| {
                    p.get("platform")
                        .and_then(|x| x.as_str())
                        .map(|s| s == "android")
                        .unwrap_or(false)
                })
            })
            .unwrap_or(false);
        Ok(VrcWorldDetail {
            id: w.get("id").and_then(|v| v.as_str()).unwrap_or(world_id).to_string(),
            name: w.get("name").and_then(|v| v.as_str()).unwrap_or(world_id).to_string(),
            author_id: w.get("authorId").and_then(|v| v.as_str()).unwrap_or("").to_string(),
            author_name: w.get("authorName").and_then(|v| v.as_str()).unwrap_or("").to_string(),
            description: w.get("description").and_then(|v| v.as_str()).unwrap_or("").to_string(),
            capacity: w.get("capacity").and_then(|v| v.as_i64()).unwrap_or(0),
            recommended_capacity: w
                .get("recommendedCapacity")
                .and_then(|v| v.as_i64())
                .unwrap_or(0),
            occupants: w.get("occupants").and_then(|v| v.as_i64()).unwrap_or(0),
            visits: w.get("visits").and_then(|v| v.as_i64()).unwrap_or(0),
            favorites: w.get("favorites").and_then(|v| v.as_i64()).unwrap_or(0),
            release_status: w
                .get("releaseStatus")
                .and_then(|v| v.as_str())
                .unwrap_or("public")
                .to_string(),
            tags: w
                .get("tags")
                .and_then(|v| v.as_array())
                .map(|arr| arr.iter().filter_map(|t| t.as_str().map(|s| s.to_string())).collect())
                .unwrap_or_default(),
            is_pc,
            is_quest,
            thumbnail_url: w
                .get("thumbnailImageUrl")
                .or_else(|| w.get("imageUrl"))
                .and_then(|v| v.as_str())
                .map(|s| s.to_string()),
            updated_at: w
                .get("updated_at")
                .or_else(|| w.get("updatedAt"))
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .to_string(),
        })
    }

    pub fn get_server_status(&self) -> Option<VrcServerStatus> {
        let resp = self
            .agent
            .get("https://status.vrchat.com/api/v2/summary.json")
            .call()
            .ok()?;
        let txt = resp.into_body().read_to_string().ok()?;
        let val: Value = serde_json::from_str(&txt).ok()?;
        let st = val.get("status")?;
        Some(VrcServerStatus {
            indicator: st.get("indicator").and_then(|v| v.as_str()).unwrap_or("none").to_string(),
            description: st
                .get("description")
                .and_then(|v| v.as_str())
                .unwrap_or("All Systems Operational")
                .to_string(),
        })
    }

    pub fn add_vrc_favorite(&self, fav_type: &str, favorite_id: &str, tag: &str) -> Result<(), String> {
        let (st, v) = self.request_json(
            "POST",
            &format!("{}/favorites", API_BASE),
            None,
            Some(&serde_json::json!({
                "type": fav_type,
                "favoriteId": favorite_id.trim(),
                "tags": [tag]
            })),
        )?;
        if st < 300 {
            Ok(())
        } else {
            let msg = v
                .get("error")
                .and_then(|e| e.get("message"))
                .and_then(|m| m.as_str())
                .map(|s| s.to_string())
                .unwrap_or_else(|| format!("HTTP {}", st));
            Err(msg)
        }
    }

    pub fn delete_vrc_favorite(&self, favorite_id: &str) -> Result<(), String> {
        let (st, _) = self.request_json(
            "DELETE",
            &format!("{}/favorites/{}", API_BASE, pct_encode(favorite_id)),
            None,
            None,
        )?;
        if st < 300 { Ok(()) } else { Err(format!("HTTP {}", st)) }
    }

    pub fn set_vrc_user_note(&self, target_user_id: &str, note: &str) -> Result<(), String> {
        let (st, _) = self.request_json(
            "POST",
            &format!("{}/userNotes", API_BASE),
            None,
            Some(&serde_json::json!({
                "targetUserId": target_user_id.trim(),
                "note": note.trim()
            })),
        )?;
        if st < 300 { Ok(()) } else { Err(format!("HTTP {}", st)) }
    }
}

/// Builds a VRChat instance identifier matching VRCX `NewInstanceDialog` tags.
pub fn build_vrc_instance_id(
    instance_type: &str,
    user_id: &str,
    group_id: &str,
    group_access: &str,
    region: &str,
    age_gate: bool,
) -> String {
    let rand_num: u32 = (chrono::Utc::now().timestamp_subsec_nanos() % 89999) + 10000;
    let nonce = uuid::Uuid::new_v4().simple().to_string();
    let reg = match region {
        "use" | "eu" | "jp" => region,
        _ => "us",
    };
    let mut out = match instance_type {
        "friends_plus" => format!("{}~hidden({})~region({})~nonce({})", rand_num, user_id, reg, nonce),
        "friends" => format!("{}~friends({})~region({})~nonce({})", rand_num, user_id, reg, nonce),
        "invite_plus" => format!(
            "{}~private({})~canRequestInvite~region({})~nonce({})",
            rand_num, user_id, reg, nonce
        ),
        "invite" => format!("{}~private({})~region({})~nonce({})", rand_num, user_id, reg, nonce),
        "group" => {
            let ga = match group_access {
                "public" | "plus" => group_access,
                _ => "members",
            };
            format!(
                "{}~group({})~groupAccessType({})~region({})",
                rand_num, group_id, ga, reg
            )
        }
        _ => format!("{}~region({})", rand_num, reg),
    };
    if age_gate && instance_type == "group" {
        out.push_str("~ageGate");
    }
    out
}
