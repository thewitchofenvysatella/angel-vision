# Features, Desktop Views & HUD Overlays — Angel Vision (`v0.2.0`)

This guide covers every desktop tab, overlay HUD window, hotkey, and utility integrated into **Angel Vision** (`src/ui/`).

---

## Desktop Navigation Tabs (`src/ui/mod.rs`)

Angel Vision renders a responsive obsidian-black dashboard (`1240×780` default window, minimum `920×580`) with Frame-1 viewport geometry recovery and lock-free UI updates.

### Monitoring
1. **`Live Roster` (`src/ui/roster.rs`)**
   - Shows the current VRChat instance, active host group, instance capacity, player join banners, and sortable player cards.
   - Displays trust rank badges, account age tags (`NEW Xd`), Bot/Investigate & Kick recommendation pills, custom tags, persistent notes, associate link pills (shared groups, mutual friends/groups, repeated co-instance clusters, multi-place history), current avatar + bundle/perf notices, representing group, **Pronouns** pill (flagged colors when concerning), and **Status** text.
   - Inline quick actions: **Inspect** (opens full Dossier Modal), **Watch**, **P1 Flag**, and `•••` menu (**AI Background Check**, **Refresh API Profile**, **Mark as Staff**, **Trust / Ignore Alerts**).
   - Includes Raid Cohort & Recommended Kick Queue controls (**Protect Lobby**, batch Group Ban when permissions are held) and Recent Leavers list.
2. **`Avatars & Flags` (`src/ui/avatars.rs`)**
   - Live instance avatars table showing everyone currently loaded, avatar name, author/uploader, avatar ID, size/particle/audio telemetry (from logs and `[API]` bundle analysis), persistent avatar notes, and one-click `+ Watch Avi` / `Flag Avi` (P1 Crasher/Blacklisted) actions.
   - Historical avatar ledger searchable by name, ID, or wearer.
3. **`Watchlist` (`src/ui/watchlist.rs`)**
   - Dedicated exclusively to **People (`usr_`)**, **Names / Ban-Evader Aliases**, and **Groups (`grp_`)**.
   - Search & filter pills (`All`, `People usr_`, `Names / Aliases`, `Groups`, plus severity filters Critical/High/Warning/Trusted).
   - Smart add bar with VRChat online user/group lookup, AI web & variant check (`investigate_watchlist_username`), Ban-Evader skeleton branching toggle + inline alias editor, priority/alert/sound/TTS toggles, precomputed relationship/co-instance expandable strips, and `.vrcwatch` JSON Import/Export.
4. **`Alerts & Feed` (`src/ui/watchlist.rs::render_alerts_page`)**
   - Sub-tabs for:
     - **Alerts Feed**: Filterable by severity and category (`Watchlist & Groups`, `Profiles, Notes & Alts`, `Keywords, Speech & Mod`, `Bot Raids & Assets`, `System & Instance`), with `Acknowledge All`, `Test Alert`, and `Clear Alerts DB`.
     - **Custom Tags**: Create and manage color-coded reusable tags (with optional Join Alert per tag).
     - **Profile Edits**: Diff ledger capturing bio, status description, and group membership changes seen across sessions.
     - **Remote Feeds**: Subscribe to external `.vrcwatch` JSON feed URLs and trigger syncs.
5. **`Chat OCR, Audio & Chatpad` (`src/ui/chat_voice.rs`)**
   - Configure **WASAPI Loopback Game Audio Hearing** (Whisper GGML model catalog downloader & runtime manager or Windows Speech; microphone dictation is locked OFF by default unless explicitly unlocked) and **WinRT Desktop OCR** (VRCT chat-bubble, telephoto `3.0x`, and short-range passes).
   - Includes dual-language outbound OSC Chatpad translation (`ai_intel::translate_text`), quick preprogrammed message presets with categories/colors, overhead OSC status ticker preview (`> > >`), OSC parameter toggles, and live captured message feed.
6. **`Moderation & Rules` (`src/ui/tools_settings.rs::render_moderation_chat`)**
   - Keyword & Language Moderation Queue (separating Chatbox/OCR hits and Audio Speaker hits), manual speaker attribution, strike tracking, one-click OSC discouraging warning & Ack, Field Moderation Reports archive sorted by day/code/user, Speaker Trace AI incidents + suspect tallies, and custom AutoMod rule builder + Voicemod/Soundpad hotkey test trigger.

### Social & Intel
7. **`Friends, Feed & Social` (`src/ui/social.rs`, `src/ui/vrcx_panels.rs`)**
   - Live Friends status sidebar/browser, social feed (online/offline/location/avatar updates), friend log, VRCX-style notifications & friend requests manager, invite/request/self-invite actions, local favorites, and VRCX companion panels (invite message slots, avatar moderations, calendar events, group invites/blocked groups, user prints, own avatars).
8. **`Groups & Bulk Tagging` (`src/ui/groups.rs`)**
   - Browse your managed VRChat groups, permissions, active instances, group audit logs, ban list, join requests (batch accept/reject), Sleeper Bot cluster scanner across group member rosters, and bulk-tag / bulk-watchlist group members.
9. **`Connections, Notes & AI Reports` (`src/ui/notes_connections.rs`)**
   - Full searchable persistent notes manager (User, Group, Avatar, World), historical encounters directory, known groups & cached members browser, past-seen-by-instance breakdown (`render_past_seen_by_instance`), online presence history, and saved AI Avatar & Account Background reports.
10. **`History, Charts & Media` (`src/ui/analytics_media.rs`)**
    - Instance visit history (with participant join/leave timelines and instance action logs), 24-hour encounter/alert heatmaps, top worlds/companions, AvtrDB search browser, and VRChat PNG screenshot gallery reading embedded VRCX / XMP world & player metadata (`src/screenshots.rs`).

### System
11. **`Tools & Launcher` (`src/ui/tools_settings.rs::render_tools_view`)**
    - VRChat launcher with flags (`--enable-sdk-log-levels`, `--enable-debug-gui`, `--enable-udon-debug-logging`, custom FPS cap, extra args), VRChat cache sweeper, Windows registry VRChat config editor & backup/restore (`src/vrc_system.rs`), VRC/User/World search, CSV exporters (Discord names, friends, notes, own avatars), and Remote Web Monitor server controls.
12. **`Settings` (`src/ui/tools_settings.rs::render_settings_view`)**
    - VRChat Account Auth (username/password + 2FA or browser Device Login) & Local-Log-Only toggle, rate-limiter controls (`Min gap ms`, `Max req/min`), **Pronouns, Status & Bio Scanner** keyword editors, Bot/Raid sensitivity & corroboration guards, Alert category toggles (including `Concerning Pronouns & Status`), Popup/Sound/SAPI TTS/XSOverlay/Discord webhook settings, Auto-Reconnect crash/hang watchdog, Voicemod SFX hotkey combo, and Database cleanup/maintenance.

---

## Floating Overlays, Mini Windows & Hotkeys (`src/ui/overlays.rs`, `src/ui/radial_report.rs`)

Overlay HUDs use Win32 layered transparency (`WS_EX_LAYERED` + `LWA_ALPHA`), DWM shadow stripping, circular/rounded clipping, cached HWND lookups, and toggleable click-through passthrough:

- **Single Instance HUD** (`All (Grp+Users)` · `New/Bots` · `Kick` · **`Online` People Browser**):
  - Shows live user count/capacity, FPS & ping pills, host group ban permissions, lobby groups, and sorted instance roster.
  - **`Online` Tab**: Browse online Friends + online Watchlist users right inside the HUD with search bar, filter pills (`All`, `Friends`, `Watchlist`, `Joinable`), live status color & concerning status warning icon (`⚠`), `Inspect` dossier trigger, and one-click `Join` launcher.
- **Performance Telemetry HUD**: Compact live DXGI FPS, frame time, and UDP/ICMP ping monitor.
- **Mini Windows**: `Groups & Mod Mini`, `Quick Chatpad Mini`, `Mini Roster Overlay`, **Category Minis** (`Watchlist Alerts`, `Persistent Notes`, `Vote-Kicks`, `Kicks/Bans/AutoMod`, `Watchlist Online`), **Chatbox Keyword Offenders HUD**, **Audio Keyword Recognition HUD**, **Language & Mod Queue HUD**, and **Instance Mod Actions HUD**.
- **F12 Radial Report Overlay (`src/ui/radial_report.rs`)**:
  - Toggle at any time with **`F12`**. Pick a player (in lobby or custom entry), select one or more **01–40** moderation reason codes (`MODERATION_REASON_CODES` in `src/models.rs`), attach video clip URL + tags + comments, copy codes-only or the formatted structured report (`User name vrc`, `Code`, `Video Clip Link`, `Comments`), and save to the persistent day/instance archive.

### Global Hotkeys (`src/win32.rs`)

| Hotkey | Action |
| --- | --- |
| `Ctrl+Alt+H` | Toggle Single Instance HUD |
| `Ctrl+Alt+L` | Toggle HUD click-through lock (`WS_EX_TRANSPARENT`) |
| `Ctrl+Alt+O` | Trigger immediate WinRT OCR scan |
| `Ctrl+Alt+P` | Streamer Panic — hide all overlay HUD windows |
| `F12` | Toggle F12 Field Moderation Radial Report Overlay |

### Player Profile Modal (`src/ui/helpers.rs::render_player_modal`)
Clicking any player anywhere (Live Roster, Watchlist, Friends, Online HUD tab, Encounters) opens the unified Dossier Modal showing thumbnail, trust rank, account age, platform, `VRC+` / `18+` badges, flagged/normal **Pronouns**, **Status**, **Bio**, custom tags, persistent notes, shared groups (clickable to inspect/flag groups), mutual friends & groups, associate links, multi-person co-instance clusters, common worn avatars (`get_user_common_avatars`), last-seen world & co-players (`get_user_last_seen_detail`), moderation history highlights (`BANNED`, `KICKED`, `WARNED`, `BLOCKED`, `MUTED`), and shareable `AV1:` behavior code encoder.
