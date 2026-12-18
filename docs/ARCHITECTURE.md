# Architecture & Internals — Angel Vision (`v0.2.0`)

This document describes how **Angel Vision** collects, enriches, stores, and renders VRChat instance intelligence while keeping the desktop UI non-blocking and staying outside the VRChat client process.

---

## High-Level Data Flow

```mermaid
flowchart LR
    LOG["VRChat output_log_*.txt"] --> LW["log_watcher + log_parser"]
    WS["VRChat Pipeline WebSocket"] --> VRC["vrc_api (VrcApiClient)"]
    REST["VRChat REST API (Token Bucket 10/s)"] --> VRC
    LW --> ENG["engine (EngineCore + Workers)"]
    VRC --> ENG
    AUDIO["WASAPI Loopback Audio + whisper.cpp"] --> ENG
    OCR["WinRT Desktop OCR (dxgi / screen)"] --> ENG
    ETW["telemetry (DXGI ETW FPS + UDP/ICMP Ping)"] --> SNAP
    ENG --> DB["db (SQLite WAL + DPAPI Secrets)"]
    ENG --> SNAP["SnapshotPublisher -> latest_snapshot Arc"]
    SNAP --> UI["egui/eframe UI + HUD Overlays"]
    SNAP --> WEB["web_server (Optional Remote Monitor)"]
    ENG --> OSC["osc (UDP Port 9000)"]
```

---

## Concurrency & Anti-Freeze Model (`src/engine.rs`)

Earlier synchronous UI stalls happened when the UI thread waited on background SQLite queries or blocking startup tools. Angel Vision isolates background I/O using a lock-free snapshot model:

1. **`SnapshotPublisher` & `latest_snapshot: Arc<Mutex<Arc<Snapshot>>>`**
   - Background threads (`vrc-sentinel-loop`, `vrc-api-worker`, `vrc-lobby-scanner`) and UI/state mutators acquire `EngineCore`, update state/DB, and publish an immutable `Arc<Snapshot>` into `latest_snapshot`.
   - The `egui` render loop calls `SentinelEngine::get_snapshot_arc()`, which only clones the `Arc<Snapshot>` handle without acquiring `core` or running synchronous SQLite queries during painting.
2. **Precomputed `WatchlistCardIntel` & Action Caches**
   - When `db_cache_dirty` is flagged (or on the periodic 2.5 s cache refresh), `EngineCore::snapshot()` precomputes `watchlist_card_intel` for watched users, `cached_watchlist`, `cached_alerts`, `cached_instance_groups`, `cached_instance_actions`, and `cached_mod_highlights` once inside the snapshot instead of running per-card SQLite queries every frame.
3. **Non-Blocking Startup**
   - `SentinelEngine::open_with_options` opens SQLite cleanly, migrates legacy Electron/Rust DBs and legacy speed settings (`settings_celeste_speed_v1`), builds an initial `Snapshot`, and defers `powershell.exe` SAPI voice enumeration and VRChat registry/config reads (`vrc_system::read_vrc_config_and_cache`) to `BgCmd::RefreshStartupEnv` on `vrc-api-worker`.
   - `spawn_background_loop` triggers Frame-1 paint before running the initial `tick_poll(true)` log catch-up.
4. **Windows Single-Instance Guard (`src/win32.rs`)**
   - `win32::acquire_single_instance("Local\\AngelVisionSingleInstanceMutex")` prevents duplicate processes from competing over SQLite locks or VRChat API quota; launching a second instance focuses any visible `"Angel Vision"` window and exits.

---

## VRChat API Pipeline (`src/vrc_api.rs`)

Angel Vision connects to VRChat's official API (`https://api.vrchat.cloud/api/1`) and push Pipeline WebSocket (`wss://pipeline.vrchat.cloud`) using explicit user authentication (cookie session + 2FA TOTP / email OTP / browser device login, persisted encrypted via Windows DPAPI):

### Rate Limiting, Backoff & 404 Cache
- **Continuous Token Bucket (`VrcTokenBucket`)**: Configured at **`10.0 req/s`** refill with a **`20.0` request burst** (respecting configured `api_rate_limit_ms` default `100` ms and `api_max_req_per_min` default `600`, sliding 60-second window). Bursts absorb immediately while sustained traffic stays capped.
- **`429 Retry-After` Handling**: On HTTP `429`, `VrcApiClient` parses `retry-after` (defaulting to `30` s when missing, clamped `1..=300` s) and updates a shared **longest-deadline cooldown** (`trigger_cooldown_secs`) so overlapping requests never truncate an active backoff. Short `<= 15s` `429`s perform one guarded retry after sleeping while sibling callers hold off.
- **Negative `404` Cache (`known_404s`)**: `GET` `404` responses on entity paths (`/users/`, `/worlds/`, `/avatars/`, `/file/`, `/analysis/`, `/groups/`) are cached for 24 hours so repeated scans skip deleted/unavailable records with zero network traffic.

### Two-Stage Lobby Join Scan & Bundle Resolution
1. **Stage 1 (`fetch_lobby_profiles_batch` + `fetch_user_fast_join`)**
   - `vrc-lobby-scanner` collects uncached lobby targets via `collect_lobby_scan_targets` (prioritized by bot risk, alt pattern matches, `<4-hex>` suffix, and missing creation date) and runs up to **5 concurrent workers** (clamped `1..=6` in `fetch_lobby_profiles_batch`).
   - Each player requires only **1–2 API calls**: `GET /users/{id}` and cached `GET /users/{id}/groups` (15-minute TTL in `groups_cache`). Transient resolved-UID failures are retried on the next 15 s scan pass rather than permanently blacklisted.
2. **Stage 2 (`BgCmd::FetchMutualsOnly`)**
   - Slow mutual calls (`GET /users/{id}/mutuals`, `/mutuals/friends`, `/mutuals/groups`) run asynchronously afterward only when a user matches a watchlist, associate link, factual flag, exceeds `bot_investigate_threshold` (`45` default), or is opened in the Profile Modal (`get_user_full_profile`).
3. **Exact `[API]` Avatar Bundle Resolution (`BgCmd::FetchFileAnalysis`)**
   - When VRChat's local log emits `[API] Sending GET request to .../api/1/analysis/file_<uuid>/<ver>[/<qualifier>]` (`log_parser.rs`), `fetch_avatar_bundle_analysis` queries `GET /file/{fileId}` (extracting `<avatar_name>` from `Avatar - <name> - Asset bundle - ...`, `ownerId`, and version `sizeInBytes`) and `GET /analysis/{fileId}/{ver}[/{qualifier}]` (extracting `performanceRating`, polygons, particle systems, and audio sources), applying the real bundle rating to matching players and `avatar_history`.

---

## Local Log Watcher & Telemetry (`src/log_watcher.rs`, `src/log_parser.rs`, `src/telemetry.rs`)

### Log Tailer (`log_watcher.rs` + `log_parser.rs`)
Continuously tails the newest VRChat `output_log_*.txt` file (`%LocalAppData%\..\LocalLow\VRChat\VRChat`), maintaining byte offset and emitting typed `ParsedTelemetry` events inside a SQLite transaction batch:
- **Instance & Session**: `user-authenticated`, `destination-fetching`, `location` (`wrld_...`), `world-name`, `left-room`, `instance-master`, `desktop-mode`, `openvr-init`, `user-quit`.
- **Players & Avatars**: `player-joined` (extracts display name + optional `(usr_...)` ID), `player-left`, `avatar-switch`, `avatar-unpack`, `avatar-id`, `avatar-analysis-request`, `avatar-loading`, `avatar-download-complete`, `avatar-components` (`ParticleSystems`, `AudioSources`), `avatar-colliders`.
- **Moderation & World Activity**: `vote-kick`, `vote-kick-succeeded`, `mod-action`, `portal-spawn`, `video-play`, `video-error`, `nowplaying`, `resource-load-image`, `resource-load-string`, `pedestal-spawn`, `sticker-spawn`, `prop-spawn`, `screenshot`, `disconnected`, `join-blocked`, `instance-reset-warning`, `shader-keywords-limit`, `oom-crash`, `gpu-driver-crash`, `osc-bind-error`, and Photon network events (`photon-configuring`, `photon-setprops`, `photon-event`, `photon-netlog`, `instance-network-log`).

### Real-Time FPS & Network Ping (`src/telemetry.rs`)
- **DXGI Frame Pacing**: Optional Windows ETW session (`angel-vision-etw`, tracing DXGI present timestamps in 100 ns ticks when VRChat PID is active) computing live FPS & rolling frame history.
- **Photon / Region Ping**: Tracks VRChat's active public UDP peers and performs clean ICMP echo checks (`icmp_ping_ipv4`) against active peers or region Photon endpoints (`usw`, `use`, `eu`, `jp`, `us` -> `ns.exitgames.com`).

---

## SQLite Schema & Persistence (`src/db.rs`, `src/main.rs`)

Databases open with `PRAGMA journal_mode = WAL`, `PRAGMA synchronous = NORMAL`, `PRAGMA temp_store = MEMORY`, `PRAGMA cache_size = -16000`, and `PRAGMA busy_timeout = 3000`.

| Location Mode | Database Path |
| --- | --- |
| Standard (Installed) | `%AppData%\angel-vision\angel-vision.sqlite3` |
| Portable (`portable.txt` next to `.exe`) | `./Angel-Vision-Data/angel-vision.sqlite3` |

### Core Tables (`init_schema`)
- **Configuration & Secrets**: `settings`, `kv_secrets` (Windows DPAPI encrypted VRChat auth cookies & optional AI API key), `automod_rules`, `user_shield_overrides`.
- **Watchlist & Relationships**: `watchlist`, `watchlist_subscriptions`, `persistent_notes`, `custom_tags`, `entity_tags`, `encounters`, `player_groups`, `player_mutuals`, `player_profile_snapshots`, `profile_changes`.
- **Logs, Moderation & Feeds**: `alerts`, `instance_history`, `instance_participants`, `instance_action_logs`, `avatar_history`, `local_favorites`, `crash_snapshots`, `social_feed`, `friend_log`, `friends_snapshot`, `world_visits`, `moderation_incidents`, `chat_messages`, `resource_loads`, `online_presence_logs`, `ai_intel_reports`, `field_mod_reports`, `speaker_trace_incidents`.

### Built-In Read-Only & Portable Importers
- Legacy Electron `vrc-sentinel` read-only importer and `VRCX.sqlite3` read-only importer (`db.rs`), plus `.vrcwatch` JSON export/import for sharing watchlists & notes.

---

## Module Reference (`src/`)

| Module | Purpose |
| --- | --- |
| `src/main.rs` | Entry point, single-instance guard, DB path resolution, logging/panic hook, and `51` unit tests |
| `src/models.rs` | Core data types, settings defaults, alert toggles, behavior codes, `MODERATION_REASON_CODES` (`01–40`) |
| `src/engine.rs` | `SentinelEngine`, `EngineCore`, `Snapshot`, background workers, event correlation & reconnect recovery |
| `src/vrc_api.rs` | VRChat REST client (`ureq` + native TLS), Pipeline WebSocket (`tungstenite`), token bucket & caches |
| `src/db.rs` | SQLite persistence layer, indexed encounter/relationship queries, importers |
| `src/detection.rs` | Watchlists, ban-evader name matching, pronouns/status/bio scanner, bot/raid scoring, AutoMod |
| `src/alerts.rs` | Alert dispatch, throttle windows, floating popups, SAPI TTS, XSOverlay UDP, Discord webhooks |
| `src/log_watcher.rs` & `src/log_parser.rs` | Live tailing and structured parsing of VRChat `output_log_*.txt` |
| `src/ocr.rs` & `src/speech.rs` | Multi-pass WinRT screen OCR (`vrct_bubble`, tele, short) and WASAPI loopback + Whisper/Windows STT |
| `src/osc.rs` | UDP `/chatbox/input`, overhead ticker formatter, `/avatar/parameters/*` toggles, OSC listener |
| `src/ai_intel.rs` | Optional Gemini / OpenAI-compatible avatar check, account background check, nametag screenshot trace, translation |
| `src/telemetry.rs` | DXGI ETW frame timer & UDP/ICMP latency probes |
| `src/screenshots.rs` & `src/vrc_system.rs` | VRChat photo XMP/VRCX metadata reader, `.vrcset` local shields, launch args, cache sweep, registry backup |
| `src/web_server.rs` | Optional token-authenticated HTTP monitoring dashboard (`/` / `/api/health` / `/api/state` / `/api/action`) |
| `src/win32.rs` | DPAPI encryption, transparency (`WS_EX_LAYERED` + region clipping), global hotkeys, `SendInput`, Job Objects |
| `src/theme.rs` & `src/ui/` | Obsidian black UI theme, 12 desktop views, HUD viewports, F12 radial report overlay, Player Modal |
