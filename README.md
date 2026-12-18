<div align="center">
  <img src="assets/logo.jpg" alt="Angel Vision Logo" width="220" />
  <h1>Angel Vision</h1>
  <p><strong>Native Rust VRChat Tactical Companion, Watchlist, Relationship Graph &amp; Moderation Suite (v0.2.0)</strong></p>
  <p>
    <a href="https://github.com/thewitchofenvysatella/angel-vision/releases/latest"><strong>Download Latest Release</strong></a> ·
    <a href="docs/ARCHITECTURE.md">Architecture</a> ·
    <a href="docs/FEATURES_AND_UI.md">Features &amp; UI Guide</a> ·
    <a href="docs/DETECTION_AND_SAFETY.md">Detection &amp; ToS Safety</a>
  </p>
</div>

> [!WARNING]
> **Beta Software Notice:** Angel Vision is actively developed beta software (`v0.2.0`) and is not guaranteed to be bug-free. Heuristic risk scores, bot/raid indicators, and optional AI checks are **advisory investigative signals — never proof**. Verified core capabilities—including **watchlists (people, names/aliases, groups, avatars), persistent notes, relationship & shared-instance cluster linking, moderation action logs, alerts, transparent HUD overlays, and VRChat companion tools**—are tested via `cargo test` (`51` passing unit tests).

> [!NOTE]
> **VRChat Terms of Service Compliance:** Angel Vision operates purely as an **external desktop companion**. It uses only VRChat's official REST API & Pipeline WebSocket, local `output_log_*.txt` files, standard UDP OSC (`/chatbox/input`, `/avatar/parameters/*`), and Windows audio/OCR/ETW APIs. It never injects into, modifies, or bypasses the VRChat client.

---

## Documentation Index

| Document | Contents |
| --- | --- |
| **[docs/ARCHITECTURE.md](docs/ARCHITECTURE.md)** | Internal architecture, lock-free `SnapshotPublisher` UI model, VRChat token-bucket API pipeline (`10 req/s`, `429` backoff, `known_404s`, Stage-1/Stage-2 enrichment, `[API]` avatar bundle resolution), log parser events, telemetry, SQLite schema (`32` tables), and DPAPI storage |
| **[docs/FEATURES_AND_UI.md](docs/FEATURES_AND_UI.md)** | Complete walkthrough of all 12 desktop tabs, Player Dossier Modal, transparent Single Instance HUD (including the interactive **Online** people browser), Mini Windows, **F12** Radial Moderation Report (`01–40` reason codes), and global hotkeys |
| **[docs/DETECTION_AND_SAFETY.md](docs/DETECTION_AND_SAFETY.md)** | Exact Bot/Raid wave & Lead Actor scoring rules, anti-false-positive human guards, VRChat lookalike-normalized Pronouns/Status/Bio scanner, relationship & ban-evader branching, WASAPI loopback vs locked-off mic capture, and ToS posture |

---

## Key Highlights

- **Fast VRChat API Enrichment**: Continuous `10.0 req/s` (`20.0` burst) token bucket, longest-deadline `Retry-After` `429` cooldown recovery, `known_404s` negative cache, 5-worker Stage-1 lobby join enrichment (`GET /users/{id}` + cached `/groups`), Stage-2 background mutuals lookup, and exact `[API] .../analysis/file_...` avatar bundle rating resolution.
- **Dedicated Watchlist (`Watchlist` Left Tab)**: Focused strictly on **People (`usr_`)**, **Names / Ban-Evader Aliases**, and **Groups (`grp_`)** with `.vrcwatch` sharing, remote subscriptions, custom tags, persistent notes, and precomputed relationship/co-instance cards.
- **Pronouns, Status & Bio Scanner**: Reverses VRChat API lookalike punctuation (`․`, `⁄`, `˸`, `＠`) to catch self-harm directives, slurs, external invites, and client/crasher references in `pronouns`, `statusDescription`, and `bio` without false-positiving normal pronouns (`she/her puppy`).
- **Transparent Overlays & HUDs**: Draggable layered Win32 overlays with click-through locking (`Ctrl+Alt+L`), Single Instance HUD (`All` / `New-Bots` / `Kick` / interactive `Online` browser), live DXGI FPS & region ping HUD, Chatbox/Audio Keyword HUDs, Quick Chatpad, and **F12** structured incident reporting (`01–40`).
- **Audio, WinRT OCR & OSC Companion**: WASAPI loopback speaker listening (via local `whisper.cpp` models or Windows Speech; mic dictation locked off by default), WinRT screen OCR, multi-language OSC chatpad translation, overhead status ticker, optional Voicemod hotkey SFX trigger, and optional read-only web monitor.

---

## Global Hotkeys

| Hotkey | Action |
| --- | --- |
| `Ctrl+Alt+H` | Show / Hide Single Instance HUD |
| `Ctrl+Alt+L` | Toggle click-through HUD lock |
| `Ctrl+Alt+O` | Trigger immediate WinRT OCR scan |
| `Ctrl+Alt+P` | Streamer Panic (hide all overlay HUDs) |
| `F12` | Toggle Field Moderation Radial Report Overlay (`01–40` codes) |

---

## Quick Start & Building from Source (Windows)

### Prebuilt Binary
Download `angel-vision.exe` or `Angel-Vision-v0.2.0-windows-x64.zip` from **[Releases](https://github.com/thewitchofenvysatella/angel-vision/releases)**.  
Data is stored locally in `%AppData%\angel-vision\angel-vision.sqlite3` (or `./Angel-Vision-Data/angel-vision.sqlite3` if you place an empty `portable.txt` next to `angel-vision.exe`).

### Build from Source
Requires Rust (`cargo` / `rustc`) and Visual Studio C++ build tools on Windows:

```powershell
git clone https://github.com/thewitchofenvysatella/angel-vision.git
cd angel-vision

# Run all 51 unit tests
cargo test

# Build optimized release binary (target\release\angel-vision.exe)
cargo build --release
```

---

## Credits & Inspirations

- **VRCX** — Inspiration for companion layout, instance/encounter history, mutuals & feeds, and moderation logging.
- **VRCT** — Inspiration for live speech/translation companion workflows and chat-bubble concepts.
- **[whisper.cpp](https://github.com/ggml-org/whisper.cpp)** — Optional downloadable local speech recognition engine & GGML models.
- **AvtrDB** — Optional avatar metadata lookup (`search_avtrdb`).
- Built in Rust with `eframe`, `egui`, `rusqlite`, `ureq`, `tungstenite`, `regex`, `image`, `chrono`, `uuid`, and `windows-sys`.
