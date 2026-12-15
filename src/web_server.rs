use crate::engine::SentinelEngine;
use serde_json::json;
use std::collections::HashMap;
use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::{
    atomic::{AtomicBool, Ordering},
    Arc,
};
use std::thread::{self, JoinHandle};
use std::time::Duration;

/// Lightweight, stdlib-only built-in HTTP server for remote live monitoring and alerts.
pub struct RemoteWebServerHandle {
    stop_flag: Arc<AtomicBool>,
    pub listen_addr: String,
    pub port: u16,
    pub bind_all: bool,
    pub token: String,
    thread_handle: Option<JoinHandle<()>>,
}

impl RemoteWebServerHandle {
    pub fn start(
        engine: SentinelEngine,
        bind_all: bool,
        port: u16,
        token: String,
    ) -> Result<Self, String> {
        let host = if bind_all { "0.0.0.0" } else { "127.0.0.1" };
        let addr = format!("{}:{}", host, port);
        let listener = TcpListener::bind(&addr)
            .map_err(|e| format!("Failed to bind web server on {}: {}", addr, e))?;
        listener
            .set_nonblocking(true)
            .map_err(|e| format!("set_nonblocking failed: {}", e))?;

        let stop_flag = Arc::new(AtomicBool::new(false));
        let stop_clone = stop_flag.clone();
        let tok_clone = token.clone();
        let listen_addr = addr.clone();

        let thread_handle = thread::Builder::new()
            .name("vrc-sentinel-web".to_string())
            .spawn(move || {
                while !stop_clone.load(Ordering::Relaxed) {
                    match listener.accept() {
                        Ok((stream, _peer)) => {
                            let eng = engine.clone();
                            let tok = tok_clone.clone();
                            thread::spawn(move || {
                                handle_client(stream, &eng, &tok);
                            });
                        }
                        Err(ref e) if e.kind() == std::io::ErrorKind::WouldBlock => {
                            thread::sleep(Duration::from_millis(60));
                        }
                        Err(_) => {
                            thread::sleep(Duration::from_millis(150));
                        }
                    }
                }
            })
            .map_err(|e| format!("Failed to spawn web server thread: {}", e))?;

        Ok(Self {
            stop_flag,
            listen_addr,
            port,
            bind_all,
            token,
            thread_handle: Some(thread_handle),
        })
    }

    pub fn stop(&mut self) {
        self.stop_flag.store(true, Ordering::Relaxed);
        // Nudge non-blocking loop / join cleanly
        if let Some(h) = self.thread_handle.take() {
            let _ = h.join();
        }
    }
}

impl Drop for RemoteWebServerHandle {
    fn drop(&mut self) {
        self.stop();
    }
}

fn send_response(stream: &mut TcpStream, status: &str, content_type: &str, body: &[u8]) {
    let header = format!(
        "HTTP/1.1 {}\r\nContent-Type: {}\r\nContent-Length: {}\r\nCache-Control: no-store\r\nConnection: close\r\n\r\n",
        status,
        content_type,
        body.len()
    );
    let _ = stream.write_all(header.as_bytes());
    let _ = stream.write_all(body);
    let _ = stream.flush();
}

fn extract_query_param(target: &str, key: &str) -> Option<String> {
    let (_, qs) = target.split_once('?')?;
    for pair in qs.split('&') {
        if let Some((k, v)) = pair.split_once('=') {
            if k == key {
                return Some(v.to_string());
            }
        }
    }
    None
}

fn constant_time_eq(a: &str, b: &str) -> bool {
    if a.len() != b.len() {
        return false;
    }
    let mut diff: u8 = 0;
    for (x, y) in a.bytes().zip(b.bytes()) {
        diff |= x ^ y;
    }
    diff == 0
}

fn check_auth(headers: &HashMap<String, String>, target: &str, expected_token: &str) -> bool {
    if expected_token.trim().is_empty() {
        return true;
    }
    if let Some(auth) = headers.get("authorization") {
        if let Some(bearer) = auth.strip_prefix("Bearer ").or_else(|| auth.strip_prefix("bearer ")) {
            if constant_time_eq(bearer.trim(), expected_token) {
                return true;
            }
        }
    }
    if let Some(xtok) = headers.get("x-sentinel-token") {
        if constant_time_eq(xtok.trim(), expected_token) {
            return true;
        }
    }
    if let Some(qtok) = extract_query_param(target, "token") {
        if constant_time_eq(qtok.trim(), expected_token) {
            return true;
        }
    }
    false
}

fn handle_client(mut stream: TcpStream, engine: &SentinelEngine, expected_token: &str) {
    let _ = stream.set_read_timeout(Some(Duration::from_secs(3)));
    let _ = stream.set_write_timeout(Some(Duration::from_secs(3)));

    let mut buf = Vec::with_capacity(4096);
    let mut chunk = [0u8; 2048];
    let mut header_end = None;

    while buf.len() < 32 * 1024 {
        match stream.read(&mut chunk) {
            Ok(0) => break,
            Ok(n) => {
                buf.extend_from_slice(&chunk[..n]);
                if let Some(pos) = buf.windows(4).position(|w| w == b"\r\n\r\n") {
                    header_end = Some(pos + 4);
                    break;
                }
            }
            Err(_) => break,
        }
    }

    let Some(hdr_end) = header_end else {
        send_response(&mut stream, "400 Bad Request", "text/plain", b"Bad Request");
        return;
    };

    let hdr_str = String::from_utf8_lossy(&buf[..hdr_end]);
    let mut lines = hdr_str.lines();
    let Some(req_line) = lines.next() else {
        send_response(&mut stream, "400 Bad Request", "text/plain", b"Empty request");
        return;
    };
    let mut parts = req_line.split_whitespace();
    let method = parts.next().unwrap_or("GET");
    let target = parts.next().unwrap_or("/");
    let path = target.split('?').next().unwrap_or("/");

    let mut headers = HashMap::new();
    for line in lines {
        if let Some((k, v)) = line.split_once(':') {
            headers.insert(k.trim().to_ascii_lowercase(), v.trim().to_string());
        }
    }

    let content_len: usize = headers
        .get("content-length")
        .and_then(|v| v.parse::<usize>().ok())
        .unwrap_or(0)
        .min(64 * 1024);

    let mut body = buf[hdr_end..].to_vec();
    while body.len() < content_len {
        match stream.read(&mut chunk) {
            Ok(0) | Err(_) => break,
            Ok(n) => body.extend_from_slice(&chunk[..n]),
        }
    }
    body.truncate(content_len);

    match (method, path) {
        ("GET", "/") | ("GET", "/index.html") => {
            send_response(
                &mut stream,
                "200 OK",
                "text/html; charset=utf-8",
                DASHBOARD_HTML.as_bytes(),
            );
        }
        ("GET", "/api/health") => {
            send_response(
                &mut stream,
                "200 OK",
                "application/json; charset=utf-8",
                br#"{"ok":true}"#,
            );
        }
        ("GET", "/api/state") => {
            if !check_auth(&headers, target, expected_token) {
                send_response(
                    &mut stream,
                    "401 Unauthorized",
                    "application/json; charset=utf-8",
                    br#"{"error":"Unauthorized: missing or invalid token"}"#,
                );
                return;
            }
            let payload = engine.build_remote_web_state_json();
            send_response(
                &mut stream,
                "200 OK",
                "application/json; charset=utf-8",
                payload.as_bytes(),
            );
        }
        ("POST", "/api/action") => {
            if !check_auth(&headers, target, expected_token) {
                send_response(
                    &mut stream,
                    "401 Unauthorized",
                    "application/json; charset=utf-8",
                    br#"{"error":"Unauthorized"}"#,
                );
                return;
            }
            let body_val: serde_json::Value = match serde_json::from_slice(&body) {
                Ok(v) => v,
                Err(_) => {
                    send_response(
                        &mut stream,
                        "400 Bad Request",
                        "application/json; charset=utf-8",
                        br#"{"error":"Invalid JSON"}"#,
                    );
                    return;
                }
            };
            match engine.execute_remote_web_action(&body_val) {
                Ok(msg) => {
                    let resp = json!({ "ok": true, "message": msg }).to_string();
                    send_response(
                        &mut stream,
                        "200 OK",
                        "application/json; charset=utf-8",
                        resp.as_bytes(),
                    );
                }
                Err((code, err)) => {
                    let status = if code == 403 {
                        "403 Forbidden"
                    } else {
                        "400 Bad Request"
                    };
                    let resp = json!({ "ok": false, "error": err }).to_string();
                    send_response(
                        &mut stream,
                        status,
                        "application/json; charset=utf-8",
                        resp.as_bytes(),
                    );
                }
            }
        }
        _ => {
            send_response(&mut stream, "404 Not Found", "text/plain", b"Not Found");
        }
    }
}

const DASHBOARD_HTML: &str = r#"<!DOCTYPE html>
<html lang="en">
<head>
<meta charset="utf-8" />
<meta name="viewport" content="width=device-width, initial-scale=1.0" />
<title>Angel Vision — Live Remote Monitor</title>
<style>
  :root {
    --bg: #05070d;
    --panel: #080c15;
    --card: #0d121e;
    --card2: #121828;
    --border: #283554;
    --text: #ecf1fa;
    --muted: #9aa8c2;
    --cyan: #22d3ee;
    --purple: #a78bfa;
    --gold: #f5c85c;
    --crit: #f43f5e;
    --high: #fb923c;
    --warn: #fbbf24;
    --ok: #10b981;
  }
  * { box-sizing: border-box; }
  body { margin: 0; font-family: system-ui, -apple-system, Segoe UI, Roboto, sans-serif; background: var(--bg); color: var(--text); font-size: 13px; }
  header { display: flex; flex-wrap: wrap; align-items: center; justify-content: space-between; gap: 10px; padding: 10px 14px; background: var(--panel); border-bottom: 1px solid var(--border); position: sticky; top: 0; z-index: 20; }
  .brand { font-weight: 700; font-size: 15px; color: var(--cyan); display: flex; align-items: center; gap: 8px; letter-spacing: 0.4px; }
  .pill { display: inline-block; padding: 2px 8px; border-radius: 999px; font-size: 11px; font-weight: 600; border: 1px solid var(--border); background: var(--card2); }
  .p-crit { color: var(--crit); border-color: rgba(244,63,94,.6); background: rgba(244,63,94,.12); }
  .p-high { color: var(--high); border-color: rgba(251,146,60,.6); background: rgba(251,146,60,.12); }
  .p-ok { color: var(--ok); border-color: rgba(16,185,129,.6); background: rgba(16,185,129,.12); }
  .p-cyan { color: var(--cyan); border-color: rgba(34,211,238,.5); background: rgba(34,211,238,.12); }
  .p-purple { color: var(--purple); border-color: rgba(167,139,250,.5); background: rgba(167,139,250,.12); }
  main { padding: 12px; display: grid; grid-template-columns: repeat(auto-fit, minmax(330px, 1fr)); gap: 12px; max-width: 1600px; margin: 0 auto; }
  .card { background: var(--card); border: 1px solid var(--border); border-radius: 10px; padding: 10px; display: flex; flex-direction: column; gap: 8px; }
  .card h2 { margin: 0; font-size: 13.5px; color: var(--cyan); display: flex; justify-content: space-between; align-items: center; }
  .scroll { max-height: 440px; overflow-y: auto; display: flex; flex-direction: column; gap: 6px; padding-right: 4px; }
  .row { background: var(--card2); border: 1px solid var(--border); border-radius: 7px; padding: 7px 9px; }
  .row.crit { border-color: rgba(244,63,94,.75); background: #1a0b11; }
  .row.high { border-color: rgba(251,146,60,.7); background: #1a100b; }
  .meta { color: var(--muted); font-size: 11.5px; margin-top: 3px; }
  button { cursor: pointer; border-radius: 6px; border: 1px solid var(--border); background: #151b28; color: var(--text); padding: 4px 9px; font-size: 11.5px; font-weight: 600; }
  button:hover { border-color: var(--cyan); background: #162636; }
  button.danger { border-color: rgba(244,63,94,.7); background: rgba(244,63,94,.16); color: #fecdd3; }
  input { background: #070911; color: var(--text); border: 1px solid var(--border); border-radius: 6px; padding: 5px 8px; font-size: 12px; }
  .bar { display: flex; flex-wrap: wrap; gap: 6px; align-items: center; }
  #authBox { max-width: 420px; margin: 60px auto; }
</style>
</head>
<body>
<header>
  <div class="brand">
    <span>ANGEL VISION</span>
    <span id="liveBadge" class="pill">Connecting...</span>
    <span id="worldBadge" class="pill p-cyan">No Lobby</span>
  </div>
  <div class="bar">
    <span id="actionMode" class="pill">Read-Only</span>
    <button id="soundBtn" onclick="toggleSound()">Sound Alerts: OFF</button>
    <button onclick="fetchState()">Refresh</button>
  </div>
</header>

<div id="authBox" class="card" style="display:none;">
  <h2>Authentication Required</h2>
  <div class="meta">Enter the Sentinel Remote Web Token shown in Settings -> Remote Web Monitor.</div>
  <div class="bar">
    <input id="tokInput" type="password" placeholder="Paste access token..." style="flex:1;" />
    <button onclick="saveToken()">Unlock</button>
  </div>
  <div id="authErr" class="meta" style="color:var(--crit);"></div>
</div>

<main id="dash" style="display:none;">
  <section class="card">
    <h2><span>Raid Leads, Wave Bots & Group Controls</span><span id="botCount" class="pill">0 suspects</span></h2>
    <div id="groupActions" class="bar"></div>
    <div id="raidList" class="scroll"></div>
  </section>

  <section class="card">
    <h2><span>Live Alerts Feed</span><span class="bar"><span id="alertCount" class="pill">0</span><button id="ackAllBtn" onclick="postAction({action:'ack_all'})">Ack All</button></span></h2>
    <div id="alertList" class="scroll"></div>
  </section>

  <section class="card">
    <h2><span>Chatbox & Audio Keyword Hits</span><span id="kwCount" class="pill">0 hits</span></h2>
    <div id="kwList" class="scroll"></div>
  </section>

  <section class="card">
    <h2><span>Lobby Roster / Memory</span><span id="playerCount" class="pill">0</span></h2>
    <div id="playerList" class="scroll"></div>
  </section>
</main>

<script>
const params = new URLSearchParams(location.search);
if (params.get('token')) {
  sessionStorage.setItem('sentinel_web_token', params.get('token'));
  history.replaceState({}, '', location.pathname);
}
let token = sessionStorage.getItem('sentinel_web_token') || '';
let soundOn = false;
let seenCriticalIds = new Set();
let allowActions = false;

function toggleSound() {
  soundOn = !soundOn;
  document.getElementById('soundBtn').textContent = 'Sound Alerts: ' + (soundOn ? 'ON' : 'OFF');
}

function beepAlert() {
  if (!soundOn) return;
  try {
    const ctx = new (window.AudioContext || window.webkitAudioContext)();
    const osc = ctx.createOscillator();
    const gain = ctx.createGain();
    osc.frequency.value = 880;
    gain.gain.value = 0.08;
    osc.connect(gain); gain.connect(ctx.destination);
    osc.start(); setTimeout(() => { osc.stop(); ctx.close(); }, 180);
  } catch (_) {}
}

function esc(s) {
  return String(s ?? '').replace(/[&<>"']/g, c => ({'&':'&amp;','<':'&lt;','>':'&gt;','"':'&quot;',"'":'&#39;'}[c]));
}

function saveToken() {
  token = document.getElementById('tokInput').value.trim();
  sessionStorage.setItem('sentinel_web_token', token);
  fetchState();
}

async function postAction(payload) {
  const res = await fetch('/api/action', {
    method: 'POST',
    headers: {'Content-Type':'application/json', 'X-Sentinel-Token': token},
    body: JSON.stringify(payload)
  });
  const data = await res.json();
  if (!res.ok) alert(data.error || 'Action failed');
  fetchState();
}

async function fetchState() {
  try {
    const res = await fetch('/api/state', { headers: { 'X-Sentinel-Token': token } });
    if (res.status === 401) {
      document.getElementById('dash').style.display = 'none';
      document.getElementById('authBox').style.display = 'flex';
      document.getElementById('authErr').textContent = token ? 'Invalid token' : '';
      return;
    }
    const d = await res.json();
    document.getElementById('authBox').style.display = 'none';
    document.getElementById('dash').style.display = 'grid';
    allowActions = !!d.allow_actions;
    document.getElementById('ackAllBtn').style.display = allowActions ? 'inline-block' : 'none';
    document.getElementById('actionMode').textContent = allowActions ? 'Actions Enabled' : 'Read-Only';
    document.getElementById('actionMode').className = 'pill ' + (allowActions ? 'p-high' : 'p-cyan');

    const liveB = document.getElementById('liveBadge');
    liveB.textContent = d.process.vrchat_running ? 'VRChat Running' : 'VRChat Offline';
    liveB.className = 'pill ' + (d.process.vrchat_running ? 'p-ok' : '');

    const wName = d.instance.world_name || (d.last_disconnected_instance ? d.last_disconnected_instance.world_name + ' (Last Mem)' : 'No Active Instance');
    document.getElementById('worldBadge').textContent = wName + (d.instance.is_age_gated ? ' [18+]' : '');

    // Group & wave quick actions
    const gBar = document.getElementById('groupActions');
    let gHtml = '';
    if (d.instance.active_group_id) {
      gHtml += `<span class="pill p-purple">Host: ${esc(d.instance.active_group_id)}</span>`;
    }
    if (allowActions && d.instance.active_group_id) {
      gHtml += `<button class="danger" onclick="postAction({action:'ban_wave'})">Ban Wave + Lead (Group)</button>`;
      gHtml += `<button onclick="postAction({action:'lock_group', group_id:'${esc(d.instance.active_group_id)}', join_state:'request'})">Lock Group (Request)</button>`;
      if (d.instance.world_id && d.instance.instance_id) {
        gHtml += `<button class="danger" onclick="if(confirm('Close active instance?')) postAction({action:'close_instance', world_id:'${esc(d.instance.world_id)}', instance_id:'${esc(d.instance.instance_id)}'})">Close Instance</button>`;
      }
    }
    gBar.innerHTML = gHtml;

    const players = (d.players && d.players.length > 0) ? d.players : (d.last_disconnected_instance ? d.last_disconnected_instance.players : []);
    const suspects = players.filter(p => p.bot_lead_score >= 55 || p.bot_risk_score >= 45);
    document.getElementById('botCount').textContent = suspects.length + ' suspects';
    document.getElementById('raidList').innerHTML = suspects.length ? suspects.map(p => `
      <div class="row ${(p.bot_lead_score >= 60 || p.bot_risk_score >= 75) ? 'crit' : 'high'}">
        <div class="bar">
          ${p.bot_lead_score >= 55 ? `<span class="pill p-crit">LEAD ${p.bot_lead_score}</span>` : ''}
          ${p.bot_risk_score >= 45 ? `<span class="pill p-high">BOT ${p.bot_risk_score}</span>` : ''}
          <strong>${esc(p.display_name)}</strong>
          <span class="meta">${esc(p.trust_rank || 'Unknown')} • ${p.account_age_days != null ? p.account_age_days + 'd' : '?d'}</span>
          ${allowActions && d.instance.active_group_id && p.user_id ? `<button class="danger" style="margin-left:auto" onclick="postAction({action:'ban_user', group_id:'${esc(d.instance.active_group_id)}', user_id:'${esc(p.user_id)}', display_name:'${esc(p.display_name)}'})">Ban</button>` : ''}
        </div>
        <div class="meta">${esc([...p.bot_lead_reasons, ...p.bot_signals].slice(0,3).join(' • '))}</div>
      </div>`).join('') : '<div class="meta">No active Raid Leads or Bot Wave suspects right now.</div>';

    // Alerts
    const unacked = d.alerts.filter(a => !a.acknowledged);
    document.getElementById('alertCount').textContent = unacked.length + ' unacked / ' + d.alerts.length;
    for (const a of unacked) {
      if ((a.severity === 'Critical' || a.severity === 'High') && !seenCriticalIds.has(a.id)) {
        seenCriticalIds.add(a.id);
        if (seenCriticalIds.size > 1) beepAlert();
      }
    }
    document.getElementById('alertList').innerHTML = d.alerts.slice(0, 35).map(a => `
      <div class="row ${a.severity === 'Critical' ? 'crit' : (a.severity === 'High' ? 'high' : '')}">
        <div class="bar">
          <span class="pill ${a.severity === 'Critical' ? 'p-crit' : (a.severity === 'High' ? 'p-high' : 'p-cyan')}">${esc(a.severity)}</span>
          <strong>${esc(a.title)}</strong>
          ${allowActions && !a.acknowledged ? `<button style="margin-left:auto" onclick="postAction({action:'ack_alert', id:'${esc(a.id)}'})">Ack</button>` : ''}
        </div>
        <div class="meta">${esc(a.message)}</div>
      </div>`).join('') || '<div class="meta">No alerts recorded.</div>';

    // Keyword Moderation Hits (Chatbox + Audio)
    const kws = d.keyword_mod_hits || [];
    document.getElementById('kwCount').textContent = kws.length + ' hits';
    document.getElementById('kwList').innerHTML = kws.map(h => `
      <div class="row ${h.strike_count >= 2 ? 'crit' : 'high'}">
        <div class="bar">
          <span class="pill ${h.channel === 'audio' ? 'p-purple' : 'p-cyan'}">${esc(h.channel.toUpperCase())}</span>
          <strong>${esc(h.display_name)}</strong>
          <span class="pill p-crit">${esc((h.matched_keywords || []).join(', '))}</span>
          <span class="meta">${esc(h.attribution_confidence)} • ${h.strike_count}x</span>
        </div>
        <div class="meta">"${esc(h.snippet)}"</div>
      </div>`).join('') || '<div class="meta">No keyword matches captured.</div>';

    // Roster
    document.getElementById('playerCount').textContent = players.length + ' users';
    document.getElementById('playerList').innerHTML = players.map(p => `
      <div class="row">
        <div class="bar">
          <strong>${esc(p.display_name)}</strong>
          <span class="pill">${esc(p.trust_rank || 'Unknown')}</span>
          ${p.age_verified ? '<span class="pill p-ok">18+</span>' : ''}
          ${p.account_age_days != null ? `<span class="meta">${p.account_age_days}d</span>` : ''}
        </div>
        ${p.primary_note ? `<div class="meta" style="color:var(--cyan);">${esc(p.primary_note)}</div>` : ''}
      </div>`).join('') || '<div class="meta">Lobby empty.</div>';
  } catch (e) {
    document.getElementById('liveBadge').textContent = 'Offline / Error';
  }
}

fetchState();
setInterval(fetchState, 1500);
</script>
</body>
</html>
"#;
