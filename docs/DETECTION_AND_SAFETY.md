# Detection Signals, Audio/OCR Isolation & VRChat ToS Notes

> [!IMPORTANT]
> **Advisory Signals Only:** No score or automated badge inside Angel Vision is proof of client modification or malicious intent. Automated client/EAC claims and made-up telemetry metrics (such as fabricated per-avatar RPC/net flood claims for other players) are intentionally omitted; Angel Vision evaluates only verifiable profile metadata, local VRChat log events, local encounter history, and explicit user-curated watchlists, notes, and keywords.

---

## 1. Bot & Raid Wave Scoring (`src/detection.rs`)

Angel Vision separates **individual suspect bot scoring** (`compute_bot_account_assessment`), **lead/puppet-master scoring** (`compute_raid_lead_assessment`), and **group sleeper clustering** (`cluster_sleeper_group_members`).

### Individual Bot Assessment (`compute_bot_account_assessment`)
When `auto_bot_raid_detection` is enabled (and the user is not `local_player`, `staff`, `utility_bot`, `friend`, or `trusted_ignored`), signals contribute up to 100 points:
- **Synchronized Burst Arrival (`+25`)**: Arrived inside an active join/Photon burst wave exceeding `bot_raid_burst_threshold` (`5` default).
- **Unlinked `<name> <4-hex>` Suffix (`+8` default via `bot_4hex_weight`, max `25`)**: Awarded only when paired with Visitor rank or `< 7d` account age.
- **Brand-New Account**: `<= 1d` (`+18`, hard corroborator) or `<= 7d` (`+6`).
- **Bare Android Visitor (`+10`)**: Android platform + Visitor + empty bio + 0 groups.
- **Avatar & Uploader Cohort**:
  - `"Robot"` in burst / 4-hex / brand-new / cohort (`+24`, hard corroborator)
  - Shared non-public clone avatar worn by `>= 4` (`+20`, hard corroborator) or `>= 3` (`+14`), or normalized avatar stem cohort (`+12`)
  - Shared non-public avatar author/uploader (`+16`, avoiding double-counting common public starter avatars when `bot_ignore_public_avatars` is true)
- **Same-Day Account Creation Batch (`+32`, hard corroborator)**: `>= 3` `<= 3d` accounts sharing the exact `YYYY-MM-DD` `date_joined`.
- **Shared Suspect Raid Group (`+47`, hard corroborator)**: Member of a group shared across wave suspects.

### Anti-False-Positive Guards
- **18+ Age-Verified Guard (`-40`)** when not on watchlist.
- **Organic Profile Guard (`-20`)** when user has `>= 4` groups, a non-empty bio, and no cohort key.
- **Corroboration Gate (`bot_require_corroboration = true`)**: Without at least one hard corroborator (0–1d age, shared raid group, same-day creation batch, clone/Robot cohort, or multi-avatar suspect uploader), score is capped below `bot_raid_action_threshold` (`75` default) so ordinary new Steam/Quest newcomers top out at **Investigate** (`45` default) instead of triggering confirmed bot alerts.

### Raid Lead / Orchestrator Assessment (`compute_raid_lead_assessment`)
When an active wave is present (or a user appeared in `>= 2` prior crash/raid snapshots):
- Pre-wave temporal anchor (5 s–180 s ahead of burst, `+25`) and pre-wave Portal spawn anchor (`+25`).
- Relational bridges required alongside timing to escalate cleanly: shared raid group (`+35`), avatar uploader for `>= 2` wave bots (`+40`), shared wave avatar creator (`+30`), or cross-raid persistence across `>= 2` separate incidents (`+45`).

---

## 2. Pronouns, Status & Bio Profile Scanner (`src/detection.rs`)

Because VRChat's API substitutes punctuation in profile text (`.` -> `․` U+2024, `/` -> `⁄` U+2044, `:` -> `˸` U+02F8, `@` -> `＠` U+FF20, fullwidth ASCII, and zero-width characters), `normalize_vrc_profile_text` restores standard ASCII before matching.

### Pronoun Check Order (`scan_pronouns_concerning`)
1. **Self-Harm / Severe Abuse (`Critical`)**: Checks `ABUSE_SUBSTRINGS` (after `leet_fold_alpha`) and `ABUSE_TOKENS` (`kys`, `kms`, `kysw`, `csam`) **first**, catching disguised entries even alongside valid pronouns (e.g., `she/kys`, `k1ll y0urs3lf`).
2. **Customizable Deny-List (`High`)**: Matches `settings.flagged_pronoun_keywords` (whitespace/domain-aware).
3. **Links / Invites (`Warning`)**: Flags `http://`, `https://`, `www.`, `discord.gg`, `discord.com/invite`, `t.me/`, and common TLDs (`.com`, `.net`, `.org`, `.gg`, `.io`, `.xyz`, `.me`).
4. **Recognized Pronoun Whitelist**: If any known pronoun token (`PRONOUN_TOKENS`, covering binary, `they/them`, neopronouns like `ze/hir`, `xe/xem`, `fae/faer`, and catch-alls like `any`/`ask`/`none`) is present and rules 1–3 did not trigger, extra words (`she/her puppy`) pass cleanly without false positives.
5. **Structural Fallback (`Warning`)**: Flags non-pronoun strings exceeding `80` characters or `6` delimiter segments.

### Status & Bio Checks (`scan_status_concerning`, `detect_bio_keyword`)
- Scans `statusDescription` and `bio` after lookalike normalization against `ABUSE_SUBSTRINGS`, `ABUSE_TOKENS`, `flagged_status_keywords`, and `flagged_bio_keywords` (default markers include `hexed.cc`, `hexxed.cc`, `crasher`, `ripper`, `nuker`, `ddos`, `doxx`, `doxing`).
- Emits `pronoun_flagged`, `status_flagged`, and `bio_keyword` flags and dispatches configurable `concerning_profile` alerts.

---

## 3. Relationships, Ban-Evader Branching & Watchlist Matching

- **Watchlist Types (`match_watchlist_for_player`)**: Matches `usr_` IDs, display names (exact, substring `>= 4` chars, confusable skeletons, Levenshtein/leet variants via `are_name_variants` when Ban-Evader Branching + aliases are enabled), VRChat groups (`grp_` ID or shortCode), and avatars (ID, name, or author).
- **Associate Detection (`detect_associate_links_from_intel`)**: Computes live links to any watched user via shared groups, shared mutual friends, shared mutual groups, or repeated co-instance history (`co_instance_links`, `co_instance_clusters`).
- **Multi-Account & Avatar Cross-Links (`detect_alt_and_repeat_offender_patterns`, `enrich_alt_patterns_with_avatar_links`)**: Flags shared normalized avatars, shared uploaders, confusable/leet name variants, and close account creation dates against historical encounters.

---

## 4. Audio Capture, WinRT OCR, OSC & ToS Boundaries

### Audio Capture Isolation (`src/speech.rs`, `src/engine.rs`)
- **Game Audio Hearing Only by Default**: Microphone capture (`chatbox.allow_mic_capture`, `stt_mic_enabled`, `stt_auto_send_mic_osc`) is disabled at startup (enforced via `disable_mic_capture_v2` DB migration) so your voice is never accidentally transcribed into VRChat chat.
- Speaker loopback (`stt_speaker_enabled`) listens strictly to Windows loopback audio (`WASAPI`) via local `whisper.cpp` models or Windows Speech for keyword alerts and moderation queues.
- Spawned `whisper-cli.exe` worker processes are bound to a Windows Job Object with `JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE` (`src/win32.rs`) so child processes terminate when Angel Vision closes.

### OSC Chatbox & Overhead Ticker (`src/osc.rs`, `src/engine.rs`)
- Sends packets to `127.0.0.1:9000` (configurable). When the overhead running ticker is enabled, it formats a `> > >` chevron ticker cleanly without injecting FPS telemetry noise, and keeps ear/chatbox monitoring icons active when audio or chatbox/OCR keyword scanning is enabled.
- Automated moderation rules can enqueue warnings to the Language Moderation Queue, optionally send discouraging OSC replies when triggered, and optionally trigger a Voicemod/Soundpad hotkey via Win32 `SendInput`.

### VRChat Terms of Service Posture
- **Allowed Companion Mechanisms Used**:
  - Official VRChat REST API & Pipeline WebSocket (authenticated as the user, throttled and `429`-compliant).
  - Official local VRChat text logs (`output_log_*.txt`) & `.vrcset` local player moderation preference files (`read_local_vrcset_moderations`).
  - Standard UDP OSC chatbox & avatar parameter endpoints (`127.0.0.1:9000`).
  - External OS screen OCR (WinRT), WASAPI loopback audio, ETW DXGI frame timing, and public UDP/ICMP latency checks.
- **Disallowed Mechanisms Excluded**:
  - **No** DLL injection, Harmony/MelonLoader/BepInEx hooking, IL2CPP reading, EAC bypass, Photon packet modification, automatic instance moderation outside official group permissions, or remote shield toggling (VRChat does not expose remote programmatic avatar-shield control via third-party APIs).
