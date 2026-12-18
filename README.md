<div align="center">
  <img src="assets/logo.jpg" alt="Angel Vision Logo" width="220" />
  <h1>Angel Vision</h1>
  <p><strong>Native Rust VRChat Tactical Companion, Watchlist &amp; Moderation Suite (v0.2.0)</strong></p>
</div>

> [!WARNING]
> **Beta Software Notice:** Angel Vision is actively developed beta software and is not guaranteed to be bug-free. Heuristic risk scores, bot/raid indicators, and AI background checks are **advisory investigative signals — never proof** on their own. Core tracking features—including **watchlists (people, names/aliases, groups, avatars), persistent notes, relationship & shared-instance linking, moderation action logging, alerts, HUD overlays, and VRChat companion tools**—are implemented and verified with unit tests.

> [!NOTE]
> **VRChat Terms of Service Compliance:** Angel Vision is strictly an **external desktop companion**. It reads only VRChat's local `output_log_*.txt` files, VRChat's official REST API (`api.vrchat.cloud/api/1`) and Pipeline WebSocket (`wss://pipeline.vrchat.cloud`), standard UDP OSC (`/chatbox/input`, `/avatar/parameters/*`), and local Windows audio/OCR capture. It never hooks, injects into, or modifies the VRChat client or Photon memory.

---

## Features

- **Fast Token-Bucket VRChat API Pipeline (`src/vrc_api.rs`)**
  - Continuous token bucket (`10.0 req/s`, `20.0` burst) with `Retry-After` longest-deadline backoff on HTTP `429` and a `known_404s` negative cache.
  - Concurrent Stage-1 lobby join enrichment (`GET /users/{id}` + cached `GET /users/{id}/groups`) with Stage-2 background mutuals enrichment for flagged or watched users.
  - Exact `[API] .../analysis/file_...` avatar bundle resolution (`GET /file/{id}` + `GET /analysis/...`).
  - Optional **Local-Log-Only Mode** to pause all VRChat API and WebSocket requests cleanly.
- **Dedicated Watchlist & Relationship Intelligence (`src/ui/watchlist.rs`, `src/detection.rs`)**
  - Left-sidebar **Watchlist** tab dedicated to **People (`usr_`)**, **Names / Ban-Evader Aliases** (confusable/leet skeleton matching), and **Groups (`grp_`)**, plus `.vrcwatch` JSON import/export and remote watchlist feeds.
  - Persistent user, group, avatar, and world notes shown automatically on join and in user dossiers.
  - Automatic associate detection (shared groups, mutual friends/groups, repeated co-instance clusters, multi-place friends) and username/bio/pronoun/status monitoring.
- **Pronouns, Status & Bio Scanner (`src/detection.rs`)**
  - Reverses VRChat profile API lookalike punctuation (`․`, `⁄`, `˸`, `＠`) and checks pronouns and status descriptions for self-harm directives, slurs, external invite links, abnormal field shapes, and configurable custom keyword lists without false-positiving ordinary pronoun sets.
- **Transparent Overlays, Online HUD Browser & Hotkeys (`src/ui/overlays.rs`, `src/win32.rs`)**
  - Draggable transparent desktop/overlay HUDs (Single Instance HUD with **All**, **New/Bots**, **Kick**, and interactive **Online** people browser tabs), FPS & region ping telemetry HUD, Chatbox & Audio Keyword HUDs, Quick Chatpad, and **F12** radial moderation report builder (`01–40` incident codes).
  - Global hotkeys: `Ctrl+Alt+H` (toggle HUD), `Ctrl+Alt+L` (toggle click-through HUD lock), `Ctrl+Alt+O` (trigger WinRT OCR scan), `Ctrl+Alt+P` (streamer panic hide HUDs), `F12` (radial report overlay).
- **Audio, WinRT OCR, OSC & Remote Monitor (`src/speech.rs`, `src/ocr.rs`, `src/osc.rs`, `src/web_server.rs`)**
  - Optional Windows WASAPI loopback speaker recognition (Whisper `whisper.cpp` models or Windows Speech; microphone dictation locked off by default), multi-pass WinRT screen OCR, OSC chatbox overhead status ticker, optional Voicemod/soundpad `SendInput` hotkey trigger on rule breaks, optional local web monitor, and optional Gemini / OpenAI-compatible avatar & background checks.

---

## Navigation & Architecture

Main desktop tabs in `src/ui/mod.rs`:
`Live Roster` · `Avatars & Flags` · `Watchlist` · `Alerts & Feed` · `Chat OCR, Audio & Chatpad` · `Moderation & Rules` · `Friends, Feed & Social` · `Groups & Bulk Tagging` · `Connections, Notes & AI Reports` · `History, Charts & Media` · `Tools & Launcher` · `Settings`

Data storage:
- Local SQLite (`rusqlite` bundled with WAL mode + `busy_timeout = 3000`) stored in `%AppData%\angel-vision\angel-vision.sqlite3` (or `./Angel-Vision-Data/angel-vision.sqlite3` when `portable.txt` is placed beside `angel-vision.exe`).
- Windows DPAPI (`CryptProtectData`) encrypts saved session cookies and optional AI API keys at rest.

---

## Building from Source (Windows)

Requires the Rust toolchain (`cargo` / `rustc`) and Visual Studio C++ build tools on Windows:

```powershell
git clone https://github.com/thewitchofenvysatella/angel-vision.git
cd angel-vision

# Run unit tests
cargo test

# Build optimized release executable
cargo build --release
```

The compiled executable is written to `target\release\angel-vision.exe`.

---

## Credits & Inspirations

- **VRCX** — Inspiration for companion layout, instance/encounter history, mutual tracking, feeds, and moderation logs.
- **VRCT** — Inspiration for speech/translation workflows and chat bubble companion concepts.
- **[whisper.cpp](https://github.com/ggml-org/whisper.cpp)** — Optional downloadable local speech-to-text runtime & GGML models.
- **AvtrDB** — Optional avatar metadata lookup integration (`search_avtrdb`).
- Built in Rust with `eframe`/`egui`, `rusqlite`, `ureq`, `tungstenite`, `regex`, `image`, and `windows-sys`.
