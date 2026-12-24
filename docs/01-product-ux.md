# 01 — Product & UX Spec

Source of truth for layout: the three mockups in `docs/design/`.
This document turns them into buildable specs: layout, components, states, interactions, keyboard, tokens, copy.

Mockups:

| File | Screen |
|---|---|
| `docs/design/main-window.png` | Main window — Library rail + Composer + Player bar |
| `docs/design/providers.png` | Settings → Providers, incl. OpenRouter "Top 5 free TTS models right now" |
| `docs/design/voice-picker.png` | Voice picker popover (historical one-list design — superseded by the two-level picker, §4) |

> The mockups are AI-generated concept art: use them for **layout, order, hierarchy and tone**.
> Exact pixel values and copy in this doc win where they differ.

---

## 1. Design principles

1. **Voice-first.** The single most important control is the voice pill. Provider and model follow from the voice.
2. **Free works instantly.** First launch must be able to synthesize with Edge TTS without opening settings.
3. **One window, two panes, one persistent player.** No modals for core flows; Settings is a full view, not a floating dialog.
4. **Keyboard-first, mouse-friendly.** Every core action has a shortcut (table in §7).
5. **Show state honestly.** Progress is real (chars sent), copy is plain, failures say what to do next.
6. **Calm density.** Dark charcoal surface, one red accent, muted secondary text, no decoration for its own sake.
7. **No dead ends.** Every empty/error state offers the next action.

---

## 2. Window & frame

- Single window, resizable.
  - Default size: **1100 × 720**; min size **960 × 640**. Restore last size/position via `tauri-plugin-window-state` (single owner, ADR-029).
- macOS: **overlay titlebar** (traffic lights over the app chrome), `hiddenTitle: true`, `trafficLightPosition {x: 18, y: 30.5}`. On macOS 26 the three buttons are ~66 px wide, so they occupy **x 18–84** of the top 56 px row. Rule: **no app chrome starts left of x = 96** in that row. **Vertically the pair is coupled:** tao's `inset_traffic_lights` makes the title-bar container `closeButtonHeight + y` tall with the buttons pinned to its bottom, so on macOS 26 the lights' centre = `y − 2.5` px from the window top — `y: 30.5` → lights y 22–34, **centre 28 = the 56 px header's midline** (same line as the rail brand glyph, the Settings chevron and title). `y: 26` put them at 23.5, 4.5 px above the header centre (x was right, y was not). **Change the header height ⇒ re-derive `y`.** The library rail's header uses `pl-3 mac:pl-[96px]` before the GoTTS logo/wordmark; the Settings header uses `pl-4 mac:pl-[88px]` + a 32 px icon button (chevron ink at x ≈ 101, aligned with the rail glyph). Everything else in that row is `data-tauri-drag-region`. The browser mock (`pnpm dev`) draws no traffic lights, so this can only be verified on the real app window.
- Windows / Linux: **no overlay** — `titleBarStyle` / `trafficLightPosition` / `hiddenTitle` are macOS-only keys, so Tauri falls back to the OS title bar (Windows DWM caption; Linux the WM / GTK header bar — measured on Ubuntu 22.04 + Openbox: 20 px bar, title `GoTTS` centred, min/max/close right) and the webview starts below it. The Linux webview follows the **system** light/dark theme. The macOS-only insets are gated by the `mac:` Tailwind variant (see the platform-token bullet below): on Linux the rail brand starts 12 px from the window edge and the Settings chevron ink sits ≈ 16 px from it — no dead space.
- **Platform tokens (one switch for the differences above).** `src-tauri/tauri.conf.json` sets `"create": false` on the `main` window; `lib.rs::create_main_window()` builds it from the config in `setup()` and adds an initialization script `window.__GOTTS_PLATFORM__ = '<os>'` that runs before any page script (no first-frame flash). `src/lib/platform.ts` reads it (UA fallback) → `applyPlatform()` sets `<html data-platform="macos|linux">` before `mount()`, and `shortcut('⌘K')` rewrites the glyphs for non-mac (`⌘→Ctrl+`, `⇧→Shift+`, `↵→Enter`, `⌫→Backspace`). `src/app.css` defines `@custom-variant mac (&:where([data-platform='macos'] *))` — the only visual differences allowed by OS are the two insets (`pl-3 mac:pl-[96px]`, `pl-4 mac:pl-[88px]`). Copy that names the OS file manager is chosen in `en.ts` via `isMac` (`Reveal in Finder` vs `Show in Folder`). **Do not** fork whole components per OS or sniff the UA string; behavioural differences (system proxy, opener) live in Rust `#[cfg(target_os)]`.
- Background: `--bg`. No native macOS vibrancy in v2.
- Zoom: default 100%, `⌘+ / ⌘− / ⌘0` enabled (webview zoom).

---

## 3. Screen 1 — Main window

```
┌───────────────────────────┬─────────────────────────────────────────────────────┐
│ ●●●  ♪ GoTTS              │  ( Voice pill: avatar · "Aria — Edge TTS" · FREE )  [⌘K] [⚙] │
│ ┌───────────────────────┐ │  ( News host · 1.5× ) ( Calm narrator ) ( Podcast ) (+Preset)  │
│ │ ⌕ Search clips      ⌘F│ │                                                     │
│ └───────────────────────┘ │  ┌───────────────────────────────────────────────┐  │
│ (All) (Edge) (Gemini) (OR)│  │  textarea: Paste or type text to synthesize…  │  │
│                           │  │                                   312 chars·1 req│  │
│ Today                     │  └───────────────────────────────────────────────┘  │
│ ▸ The Future of AI in …   │  ┌ Style: Fast, clear news anchor tone ─────────┐    │
│   0:42  [EDGE · FREE]   ⋮ │  └──────────────────────────────────────────────┘  │
│ ▌Building better habits  │                                   [ Generate  ⌘↵ ]   │
│   1:18  [EDGE · FREE]   ⋮ │                                                     │
│   A quiet morning         │  ┌───────────────────────────────────────────────┐  │
│   0:35  [GEMINI]        ⋮ │  │ ▶  ▁▂▃▅▆▇▆▅▃▂▁ ………   0:12 / 0:48  1.0×  EDGE  Reveal│ │
│   Tech briefing           │  └───────────────────────────────────────────────┘  │
│   2:10  [OPENROUTER·FREE] │                                                     │
│                           │                                                     │
│ 47 clips · 312 MB         │                                                     │
│ 📁 Open folder            │                                                     │
└───────────────────────────┴─────────────────────────────────────────────────────┘
```

### 3.1 Left rail — Library (fixed 260 px, full height)

- **Header** (56 px, `pl-3 mac:pl-[96px]`): logo (red waveform glyph, 18 px) + wordmark `GoTTS` (16 px semibold). macOS traffic lights sit left of this row (x 18–84); 96 px leaves a 12 px gap before the glyph (Linux: 12 px from the window edge, same as the search field below).
- **Search field**: 32 px tall, rounded 8 px, `⌕ Search clips`, right-aligned `⌘F` hint (`Ctrl+F` off macOS). Debounced 150 ms. Searches `title` + `text` via FTS5 (`clips_fts`); empty query = browse.
- **Filter chips row**: horizontally scrollable; chips `All`, `Edge`, `Gemini`, `OpenRouter`, then `+1` overflow for BYOK providers that have clips. Single-select; `All` default. Persisted per session only.
- **Clip list**: virtualized or simple windowed list (50/page, "load more" on scroll near bottom).
  - Group headers: `Today`, `Yesterday`, `Previous 7 days`, `Earlier` — or `December 2026` for older. 11 px uppercase muted.
  - **Clip row** (56 px):
    - Line 1: title — 13 px, max 2 lines (ellipsis). Playing row shows a small animated equalizer icon in place of nothing.
    - Line 2: `0:42` (duration, muted 12 px) · provider badge pill (`EDGE · FREE` | `GEMINI` | `OPENROUTER · FREE` | provider name) · optional `★` if it's the newest clip.
    - Right: `⋮` (appears on hover/focus) opens context menu.
    - States: default / hover (surface-2) / selected (surface-2 + 2 px accent bar on the left) / playing (accent bar + equalizer + accent title color).
    - **Click** = select + play (see §6.2). **Double-click** = also focus composer with clip text? No — double-click does nothing special.
  - Empty state: centered muted text `No clips yet` + sub `Type something and hit ⌘↵ — Edge TTS works without a key.`
  - Filtered-empty state: `No clips match "…"`.
- **Footer** (pinned bottom): `47 clips · 312 MB` (11 px muted) and a link-button `Reveal in Finder` (macOS) / `Open Folder` (Linux) that reveals `clips/`.

### 3.2 Right pane — Composer

- **Top bar** (56 px):
  - **Voice pill** (left): 36 px tall, pill, surface-2, hover surface-3. Contents:
    - 24 px circular avatar (provider-tinted letter or voice art; see §8.5)
    - two lines: `Aria — Edge TTS` (13 px semibold) over `FREE · no key` / `Key saved` / `Add key to use` (11 px; FREE = success tint, others muted/warn)
    - trailing chevron `⌄`.
    - Click → opens **Voice picker popover** (§4). Shortcut `⌘K` focuses the same popover's search.
    - If the active voice's provider lost its key or the pinned model vanished: pill turns `warn` outline and the sublabel becomes `Needs attention — open Providers`; clicking opens Providers instead of the picker.
  - **Right icon buttons**: `⌘K` (command palette; 28×28, surface-2, shows keycap glyph) and gear `⚙` (Settings; `⌘,`).
- **Preset chips row** (36 px): horizontal scroll.
  - Each chip: `Name` or `Name · 1.5×` (if speed ≠ 1). Selected chip = accent outline + accent text; unselected = surface-2 muted.
  - `+ Preset` dashed chip → opens the preset editor popover (`Name`, `Style`, `Speed`, `Save` / `Delete` for existing).
  - Clicking a preset applies its `style`, `speed` (and `provider/voice/model` if it saved them — presets do save them; applying also switches the voice pill).
  - Long-press / right-click a chip → `Edit`, `Delete`.
  - No presets shipped by default? Ship **three** built-in presets on first run (seeded rows, editable/deletable): `News host · 1.5×` (style: "Fast, clear news anchor tone", speed 1.5), `Calm narrator` (style: "Calm, warm narrator", speed 1.0), `Podcast` (style: "Conversational podcast host, relaxed pacing", speed 1.0). They are ordinary presets the user can delete.
- **Textarea**:
  - Auto-grows between 120 px and 320 px; then scrolls. Rounded 12 px, surface, 1 px line; focus = accent border 1.5 px + soft ring.
  - Placeholder: `Paste or type text to synthesize…`
  - Counter (bottom-right inside the box, 11 px mono-ish muted): `312 chars · 1 request`. Turns warn above 20 000 chars with a warning tooltip; at > 50 000 the Generate button disables with `Text is too long (max 50,000 chars)`.
  - `1 request` = number of chunks the engine would make right now, returned by the `count_chunks(text, provider)` command (same `split_chunks` code as the engine — TS never re-implements it; debounced 200 ms, refreshes on provider change).
  - Paste (`⌘V` native) and drag-drop `.txt` / `.md` files into the textarea (replace content, show toast `Loaded notes.md`).
  - `⌘⌫` clears the text (no confirm; text is kept in a one-slot undo via toast `Cleared — Undo`, 5 s).
- **Style field** (one line under the textarea): `Style:` label + inline editable text input (placeholder `Describe delivery, e.g. "warm, brisk, slightly amused"`).
  - Visible & enabled only if `activeVoiceProvider.caps.style_prompt === true` (Gemini today). If `caps.style_prompt === false`, hide the field (and show nothing — don't render disabled).
  - The style text used for a generation is: preset.style (if a preset is selected and user hasn't typed a custom one) → else this field → else none.
  - If `caps.style_prompt === false` the preset still applies `speed` (if `caps.speed`).
- **Generate button** (right-aligned, 36 px tall, solid accent, white text, rounded 10 px):
  - Idle: `Generate  ⌘↵` — disabled if text empty.
  - Busy: the button becomes `■ Stop  Esc` (surface-2, accent text) and the counter area shows the progress bar: `Synthesizing chunk 1/2 · 38%` with a 3 px accent bar under the top bar (indeterminate before first chunk).
  - On error: button returns to idle; error banner appears above the textarea (§3.4).
  - `⌘↵` = generate (when idle) / no-op when busy. `Esc` = cancel when busy.
- **Player bar** (bottom, 64 px card, surface, rounded 12 px; always present):
  - States: `empty` (muted placeholder `Nothing playing`), `loading` (`…`), `playing/paused`, `error` (red dot + `Couldn't load clip` + `Reveal`).
  - Controls: play/pause circle (36 px, accent); **waveform scrubber** — 96 bars from `clip.peaks`, played part accent, unplayed `--line`; click/drag seeks; hover shows time tooltip; keyboard ←/→ = ±5 s.
  - Time: `0:12 / 0:48` (12 px, tabular).
  - Speed button cycles `1.0× → 1.25× → 1.5× → 1.75× → 2.0× → 0.75× → 1.0×` (playback rate only; does not re-synthesize).
  - Provider tag (`EDGE · FREE` etc., non-interactive).
  - `Reveal` button → reveals the file in Finder.
  - `…` overflow: `Copy file path`, `Copy text`, `Re-generate` (prefills composer with clip text + its provider/voice/style/speed).
  - On job completion the completed clip auto-loads and **auto-plays** (toggle `Auto-play completed clips`, default on, Settings → General).

### 3.3 Right pane — alternate view: Settings

Full-window view (replaces the library rail and the composer). Header (56 px, `pl-4 mac:pl-[88px]`): **icon-only back button** on the left — 32 × 32 hit area, 20 px chevron at `strokeWidth 2.4` (no "Back" word; `aria-label`/`title` keep the accessible name), chevron ink at x ≈ 101 on macOS, clear of the traffic lights (Linux: ink ≈ 16 px from the window edge) — and **`Settings` centred over the whole window** (`text-16 font-semibold tracking-tight`, absolutely centred, `pointer-events-none` so it never blocks `data-tauri-drag-region`); `Esc` returns to composer.

Tabs (vertical mini-nav on the left, 172 px): `General`, `Providers`, `Shortcuts`, `About`.
- **General**: Theme (`System / Light / Dark` segmented), Auto-play after generate (switch), Clean Markdown before speaking (switch, default on), Proxy (`System / Off / Manual` + URL field when Manual; when `System` is selected a hint under the row says `System uses macOS Network, GNOME or KDE proxy settings, or HTTPS_PROXY / ALL_PROXY env vars.`), Default style text (input, used when no preset), `Import v1 data…` button (re-runs migration attempt; shows result), `Reveal data folder`. Switch (`Toggle.svelte`): 44 × 26 track, 20 px white knob, 3 px inset on every side (knob `left-[3px] top-[3px]`, on = `translate-x-[18px]`), on-track `--accent`, off-track `--line-strong`.
- **Providers**: see §5.
- **Shortcuts**: read-only table of the keyboard map (§7).
- **About**: version, links (GitHub repo, docs, license Apache-2.0), `Check for updates` (only if updater enabled later), `Clear all clips` (danger, double-confirm typing count? simple confirm dialog via native `ask`).

### 3.4 Error banner & toasts

- **Inline error banner** — directly above the textarea: rounded 10 px, `--danger-bg` tint, red left bar, 13 px message, optional action button, close ×.
  - Content mapping (from `AppError.code`):

    | Code | Message | Action |
    |---|---|---|
    | `E_AUTH` | `Your <Provider> key was rejected. Check it in Providers.` | `Open Providers` |
    | `E_MISSING_KEY` | `<Provider> needs an API key first.` | `Add key` |
    | `E_RATE_LIMIT` | `<Provider> is rate-limited right now. Try again in <n>s.` | `Retry` (enabled after n s) |
    | `E_QUOTA` | `<Provider> says you're out of quota/credit.` | `Open Providers` |
    | `E_NETWORK` | `Couldn't reach <Provider>. Check your connection or proxy.` | `Retry` |
    | `E_TIMEOUT` | `<Provider> took too long to respond.` | `Retry` |
    | `E_INVALID_VOICE` | `This voice isn't available on <Provider> anymore. Pick another.` | `Pick voice` (opens picker) |
    | `E_UPSTREAM` | `<Provider> returned an error (<status>).` + detail (monospace, truncated) | `Retry` |
    | `E_TEXT_TOO_LONG` | `Text is too long (max 50,000 chars).` | — |
    | `E_EMPTY_TEXT` | (never shown — button disabled) | — |
    | `E_BUSY` | `Another clip is still generating.` | — |
    | `E_IO` | `Couldn't save the clip to disk.` | `Reveal data folder` |
    | `E_IO` (non-clip local failure: data dir, task join, opener) | `Something went wrong on this computer.` | `Reveal data folder` |
  - Dismiss on new generate attempt.
- **Toasts** (bottom-center of right pane, 4 s): `Copied`, `Deleted`, `Cleared — Undo`, `Loaded notes.md`, `Clip saved`.
- **Destructive confirmations**: use the native dialog (`@tauri-apps/plugin-dialog` `ask`) only for `Clear all clips`.

---

## 4. Voice picker popover

Anchored under the voice pill; **600 × 460 px** (`max-h: calc(100vh - 150px)`); surface-2, 1 px line, radius 14 px, shadow. **Two levels — pick a provider first, then a voice.** (A single flat list of every provider's voices was one long scroll where you couldn't tell where Edge ended and Gemini began; Edge alone ships 300+ voices.)

- **Search field** (top, full width, autofocus): placeholder follows the active provider — `Search Edge TTS voices…`. Matches name, id, lang, gender, tags, provider name **within the active provider**; prefix matches rank before substring. Typing is still global in effect: when the active provider has no hit but another one does, the picker jumps to the first provider with hits (typing `kore` from Edge lands on Gemini → Kore). The clear button (shown when non-empty) resets query + cursor.
- **Level 1 — provider column** (left, 196 px, `bg-surface`, `role=tablist` vertical, label `Providers`): one row per provider, **all providers always listed** in store order (Edge TTS, Gemini, OpenRouter, OpenAI-compatible). Each row: 18 px provider avatar, name, a 6 px accent dot when this provider holds the active voice, and at the right edge one of: total voice count; hit count while searching (dim `0` on no match); a lock glyph when `needsKey && !hasKey`; a spinner when its catalog is loading and still empty. Active row: `bg-surface-2`, semibold, 2 px accent bar on the left edge. **Click (or `Enter` on the tab) selects the provider and sends the caret to the search field**; `↑ / ↓` (roving tabindex) only moves between providers.
- **Level 2 — detail pane** (right, fills the rest, `role=tabpanel` `#voice-panel`): header = provider name (13 px semibold) + the same tier tag the Providers card uses (`FREE · NO KEY` / `KEY · FREE TIER` / `KEY · FREE MODELS` / `KEY OPTIONAL`), sub-line `N voices` — or `N matches` while searching; OpenRouter's sub-line appends `· updated <relative>` and its `Refresh` button sits at the header's right (spinner while loading). Below: `role=listbox` `#voice-listbox` scroll area, at most `DETAIL_CAP = 60` voice rows at once; a truncated list ends with `Showing 60 of N — keep typing to narrow`.
- **Detail states**: **locked** → centered lock avatar (provider color at 25 %), copy `Add a <Provider> key to see voices` (OpenRouter: `Add an OpenRouter key to see free models`), button `Open Providers →` (closes the picker, opens Settings → Providers); **error with no rows** → `Couldn’t load voices` + `Retry`; **loading with no rows** → 5 pulsing skeleton rows; **nothing to show** → `No voices match that search` (query non-empty) / `No free speech models on OpenRouter right now.` (OpenRouter with key) / `No voices available yet.`
- **Voice row**: 28 px round avatar (initials), `Aria` (13 px medium), sub `en-US · Female · News` (lang · gender · up to two non-model tags; `· key required` when the provider needs a key; tags that are model ids like `a/b:free` stay out of the visible sub and only appear in the row `title`). Right side: ✓ when selected, otherwise a ▶ preview button that is **revealed on hover or keyboard cursor only** (not when selected/idle). States: default / hover or cursor `surface-3` / selected `bg-accent-soft` + 2 px accent bar + accent name + ✓.
- **OpenRouter detail**: pinned model's voices are ordinary voice rows; below them, when other free models exist, an `OTHER FREE MODELS` sub-header (or `Click a model to pin it` when nothing is pinned) and one row per other free model (model name + `slug · N voices`, accent `Use`). Clicking pins the model **without closing the popover** (`pinOpenRouterModel`), resets query/cursor, the store reloads the derived voices (the newly pinned model's) and the left-column count updates. A pinned model that vanished shows `no longer free` / `couldn’t check — offline` in `text-warn`; clicking it closes the picker and opens Providers.
- **Preview** (`▶`): synthesizes `"Hi, this is <voice name>."` via the preview path, cached per voice for the session (24 entries, insertion-LRU); clicking ▶ while playing stops it; failures show `· Preview unavailable` inline in the row sub.
- **Keyboard**: in search — `↑↓` voice cursor, `↵` select, `Esc` close, `Tab` → the active provider tab (`Shift+Tab` → clear button when present); on a provider tab — `↑↓` / `Home` / `End` switch provider (no focus jump), `Enter` selects it and returns to search, `→` returns to search, `Tab` continues to the list. Mouse hover sets the cursor.
- **Select**: sets `activeVoice = {provider, model?, voiceId, voiceName}` → persisted to `settings.json`; popover closes; pill updates; if a preset was selected, preset selection is cleared (it no longer matches) unless preset.voice == selection.
- **Footer**: left hint `↑↓ voices · tab providers · ↵ select · esc close`; right `Reload` (re-fetches every provider's voices + OpenRouter models).

---

## 5. Providers page (Settings → Providers)

Header: `Providers` (28 px bold) + sub `Bring your own key, or use the keyless ones. Free tiers are marked.`

A vertical stack of **Provider cards** (radius 14 px, surface, 1 px line, 12 px gap). Each card:

```
● Microsoft Edge TTS   [FREE · no key]                                   [ Test ]
  400+ neural voices, works out of the box
```

| Card | Status dot | Tag | Body | Right |
|---|---|---|---|---|
| **Microsoft Edge TTS** | green (always ready) | `FREE · NO KEY` | `400+ neural voices, works out of the box. Unofficial service — may occasionally be unavailable.` | `Test` |
| **Google Gemini** | green if key saved (after Test: `last_test.ok`), grey if no key | `KEY · FREE TIER` | model select (`gemini-3.8-flash-tts` default, `gemini-3.8-flash-lite-tts`; list comes from the manifest — no legacy models, ADR-008) | `Test`, key field |
| **OpenRouter** | green if key saved | `KEY · FREE MODELS` | model panel (below) + key field | `Test`, key field |
| **Deepgram Aura-2** | grey until key; green when saved | `KEY · FREE CREDIT` | `$200 one-time credit` | `Test`, key field (collapsed `Add key`) |
| **ElevenLabs** | same | `KEY · FREE TIER` | `10k credits/month (personal)` | same |
| **Cartesia** | same | `KEY · FREE TIER` | `20k credits/month (personal)` | same |
| **Fish Audio** | same | `KEY · FREE TIER` | `8k credits/month (personal)` | same |

### 5.1 Key field behaviour

- Unconfigured: a row of `Add key` (text button) → expands an inline password input (`type=password`, placeholder `Paste API key…`) + `Save` + `Cancel`, and a `Get a key ↗` link to the provider's console.
- Configured: shows `Key saved ✓` (never the key), with `Replace` and `Remove` (Remove confirms via native `ask`).
- On save: key goes straight to the OS keychain via IPC; the field clears; card status becomes "key saved — not tested yet"; auto-runs `Test`.
- The frontend only ever receives `hasKey: boolean`. **Never** a key, not even masked.

### 5.2 OpenRouter — "Top 5 free TTS models right now" panel

Inside the OpenRouter card (surface-2 inner panel, radius 10 px):

```
Top 5 free TTS models right now                                   [↻ Refresh]
──────────────────────────────────────────────────────────────────────────────
  inworld/inworld-tts-2:free               8 voices      [Use]
  inworld/inworld-tts-2-flash:free         6 voices      [Use]
  mistralai/voxtral-mini-tts:free          9 voices      [Use]
  google/gemini-3.8-flash-tts:free        30 voices      [Use]
  resembleai/chatterbox-turbo:free         4 voices      [Use]
  Auto-refreshes · updated 2 min ago
```

States:
- **Loading (first time)**: 3 skeleton rows.
- **Loaded**: 5 rows sorted by newest-first (algorithm: `docs/05-algorithms.md` §8). Each row: model slug (mono 12 px), `N voices`, `Use` button.
  - The **pinned/active** row is highlighted and its button reads `In use ✓`.
  - `Use` → pins that model (`settings.providers.openrouter.pinnedModel`) and sets the OpenRouter voice (`activeVoice` = first voice of that model, provider `openrouter`). Toast: `OpenRouter free model pinned`.
- **Stale** (cache > 24 h and refresh failed): rows shown greyed with caption `Showing cached list (couldn’t refresh — check key or network)` and `Retry`.
- **Empty**: `No free speech models on OpenRouter right now.` + `Refresh`.
- **Error (no cache)**: `Couldn’t load free models: <message>` + `Retry`.
- **Pinned model no longer free**: the pinned row stays visible at top with a warn dot, label `no longer free`, its `Use` replaced by `Pick another`. Never silently delete the user's choice.
- Caption line always shows freshness: `Auto-refreshes · updated <relative time>` (relative: `just now`, `2 min ago`, `3 h ago`).
- No key: panel shows a locked state — `Add your OpenRouter key to load free models.`

**As built (P4):** each row is `name` (13 px medium) + sub `#n · updated <relative> · N voices`, button `Use` (spinner while pinning) or `In use ✓` (text-accent, row `bg-accent-soft`); the header button is `↻ Refresh` (spinner while loading). The pinned-lost row shows `no longer free` (fresh list) or `couldn’t check — offline` (stale cache) in `text-warn` with a warn dot; `Pick another` triggers a forced refresh. The footer adds `Showing 5 of N free models` when `freeTotal > 5` (live API 2026-12-24 returned only one free model — fewer than 5 rows is normal, no filler). The card's `Test` button is disabled with a tooltip until a model is pinned. Skeleton = 3 pulsing rows. `providers://changed` / boot / opening the Providers tab (`ensureOpenRouterModels`) / mounting the panel all trigger the load; the store keeps the last result on error so a failed refresh falls back to the stale path returned by Rust. Voice picker: the OpenRouter section header shows `updated <relative>` + `Refresh`; pinned model voices come first, then an `OTHER FREE MODELS` sub-header (`Click a model to pin it` when nothing is pinned) with model rows (name + `slug · N voices`, accent `Use`); clicking pins without closing the popover. Locked section copy: `Add an OpenRouter key to see free models`. OpenAI-compatible card: inline form (Base URL / Model / Voice / Format / Send speed checkbox, explicit `Save` enabled when dirty, URL must start with `http://`/`https://`), key section reads `Key is optional — leave empty for local servers.` + `Add key (optional)`. Tier tags: OpenRouter `KEY · FREE MODELS`, OpenAI-compatible `KEY OPTIONAL` (the picker's left column lists provider names only; the tier tag sits in the detail-pane header — `01 §4`).

### 5.3 Test button

- Click → spinner in button (`Testing…`), calls `test_provider(provider)`.
- Success: inline toast-ish line under the card: `✓ Edge TTS works · 0.8 s · mp3 24 kHz` (2 s), dot green.
- Failure: red line `✗ <mapped error message>` + the error detail in a tooltip.
- Test synthesizes the short sentence `Hello from GoTTS.` with the provider's first/cheapest voice, **not saved** to the library.
- `Test` is disabled while another test or a generation is running.

---

## 6. Core flows

### 6.1 First launch (no state at all)

1. Window opens on Main; library empty; player empty.
2. Voice pill pre-set to **Edge TTS → `en-US-AriaNeural`** (if the Edge voice list can’t be fetched yet: pill shows `Edge TTS · loading voices…` and retries in background; generation stays disabled with tooltip `Loading voices…`).
3. Placeholder text visible; no dialogs, no onboarding, no banner.
4. User types, presses `⌘↵` → clip appears in Library, plays, is selected. Done.

### 6.2 Generate (happy path)

1. `⌘↵` (or button). Frontend validates: non-empty text.
2. `invoke("synthesize", { … })` → returns `jobId` in < 30 ms (engine runs in a spawned task).
3. UI enters busy state: button → `Stop`, progress bar under top bar, counter shows `Synthesizing…`.
4. Events: `job://progress` (preparing → synthesizing per chunk with `charsDone/charsTotal` → assembling → finalizing), then `job://done { clip }`.
5. On done: clip inserted at top of Library (Today group), selected; player loads clip and auto-plays; toast `Clip saved`; composer keeps the text (so the user can re-run with another voice). Selected preset stays.
6. `job://error` → banner per §3.4 mapping; busy state clears; nothing written to library (temp removed).

### 6.3 Cancel

`Stop` or `Esc` while busy → `invoke("cancel_job", { jobId })` → engine cancels token → temp file deleted → `job://cancelled` → UI idle, toast `Generation cancelled`. Nothing appears in library.

### 6.4 Playback / library

- Click clip row → select + load into player + play (if same clip already playing: toggle pause).
- Player `Reveal`, `…` menu per §3.2.
- Clip `⋮` menu: `Play`, `Re-generate (prefill composer)`, `Copy text`, `Copy file path`, `Reveal in Finder` (macOS) / `Show in Folder` (Linux), `Rename…` (inline edit → `rename_clip`), `Delete` (immediate; toast `Deleted — Undo`? Undo of a delete needs file restore — implement as soft-restore: keep file, delete row in a 5 s undo window, then really unlink. Simpler v2: immediate hard delete + confirm via native ask when holding ⌥, otherwise immediate).

### 6.5 Provider failure during a job

The engine retries per §5.9 algorithm (bounded). If still failing: job errors with mapped code; banner offers `Retry` (re-invokes with same args) or action button. No auto-fallback to another provider in v2 (ADR: user should know which provider produced what; optional banner `Try with Edge TTS instead` if the failed provider ≠ edge — one-click re-run swapping provider to edge with the closest voice).
`Try with Edge TTS` is a P3 nicety: enabled only when active provider ≠ edge.

### 6.6 Voice changed while a job is running

The job keeps the args it started with (provider/voice/model are snapshotted into the job). Changing the pill mid-job doesn't affect it.

### 6.7 Key removed / invalidated

If a provider's key is removed while its voice is active → pill warn state; generating → `E_MISSING_KEY` banner. Provider voices remain reachable in the picker: its tab shows a lock glyph and its detail pane shows the locked state with `Open Providers`.

---

## 7. Keyboard map

| Shortcut | Action | Scope |
|---|---|---|
| `⌘↵` / `Ctrl+Enter` | Generate (idle) | composer |
| `Esc` | Cancel job (busy) / close popover / back from Settings | global |
| `⌘K` | Open voice picker (focus its search) | global |
| `⌘⇧K` | Command palette (P3: switch provider, open settings, reveal folder, toggle theme) | global |
| `⌘F` | Focus library search | global |
| `⌘1` | Focus composer textarea; `⌘2` focus library search | global |
| `⌘,` | Open Settings | global |
| `⌘O` | Reveal clips folder | global |
| `⌘⌫` | Clear composer text (undo toast) | composer |
| `Space` | Play/pause current clip | when focus is not in an input/button |
| `←` `→` | Seek ±5 s | player focused |
| `↑` `↓` `↵` | Navigate / select in popover, palette, clip list | lists |
| `⌘1…9` on a preset chip? | — | not in v2 |

On Linux every label is rendered by `shortcut()` (`src/lib/platform.ts`): `⌘→Ctrl+`, `⇧→Shift+`, `↵→Enter`, `⌫→Backspace` → `Ctrl+Shift+K`, `Ctrl+Backspace`, `Ctrl+Enter`, `Ctrl+F`, `Ctrl+,`, `Ctrl+O`; the key handler itself accepts `metaKey || ctrlKey`.

(Global shortcuts *while the app is in the background* — `tauri-plugin-global-shortcut` — are a P5 nicety, not v2 core.)

---

## 8. Visual tokens

All tokens live in `src/app.css` as CSS variables (Tailwind 4 `@theme`). Components use semantic names only.

### 8.1 Colors — dark (default)

| Token | Value | Use |
|---|---|---|
| `--bg` | `#0E1014` | window background |
| `--surface` | `#151920` | cards, composer box, player bar, rail |
| `--surface-2` | `#1B2029` | inputs, chips, popover, hover |
| `--surface-3` | `#232936` | hover on surface-2, pressed |
| `--line` | `#272D38` | 1 px borders, dividers |
| `--line-strong` | `#343C4B` | focus-adjacent, selected outline |
| `--text` | `#E8EAF0` | primary text |
| `--text-dim` | `#8A92A3` | secondary text, icons |
| `--text-faint` | `#5C6474` | hints, counters, placeholders |
| `--accent` | `#E5484D` | brand red: primary button, selected, waveform played |
| `--accent-hover` | `#F05A5F` | hover |
| `--accent-press` | `#C93A3F` | active |
| `--accent-soft` | `rgba(229,72,77,.14)` | selected tint, active pill |
| `--success` | `#34C77B` | FREE / ready dots |
| `--warn` | `#F5A524` | stale, needs attention |
| `--danger` | `#E5484D` | error banner & dots |
| `--danger-bg` | `rgba(229,72,77,.10)` | error banner bg |
| `--overlay` | `rgba(0,0,0,.55)` | popover scrim (none — popover has no scrim) |

### 8.2 Colors — light

`--bg #F6F7F9`, `--surface #FFFFFF`, `--surface-2 #F1F3F6`, `--surface-3 #E8EBF0`, `--line #E1E5EC`, `--line-strong #CDD3DE`, `--text #14171C`, `--text-dim #5B6472`, `--text-faint #8A93A3`, accent/success/warn/danger unchanged (check contrast), `--accent-soft rgba(229,72,77,.10)`, `--danger-bg rgba(229,72,77,.08)`.

### 8.3 Typography

- UI font: `-apple-system, BlinkMacSystemFont, "SF Pro Text", "Segoe UI", system-ui, sans-serif`.
- Mono: `ui-monospace, "SF Mono", "Cascadia Code", Menlo, monospace` (counters, model slugs, detail text, keycap hints).
- Scale: 11 / 12 / 13 / 14 / 16 / 20 / 28 px. Base body 13 px, line-height 1.4.
- Weights: 400 regular, 500 medium, 600 semibold (titles), 700 bold (page headings only).
- Tracking: none; uppercase only for section headers (11 px, `letter-spacing: .04em`).

### 8.4 Spacing, radius, elevation, motion

- Spacing scale: 4 / 8 / 12 / 16 / 20 / 24 px. Rail padding 12 px; pane padding 16–20 px.
- Radius: 6 (chips, small buttons) / 8 (inputs) / 10 (buttons, panels) / 12 (textarea, player) / 14 (cards, popover) / full (pills, avatars).
- Elevation: popover `0 12px 40px rgba(0,0,0,.45)`; cards none (border only).
- Motion: 120 ms ease-out for hovers/focus; 180 ms for popover open/close (fade + 4 px translate); respect `prefers-reduced-motion`.
- Focus ring: 2 px accent at 60% offset by 2 px (`:focus-visible` only).

### 8.5 Provider identity (badges & avatars)

| Provider | Badge text | Badge tone | Avatar |
|---|---|---|---|
| edge | `EDGE · FREE` | neutral (surface-3, text-dim) | rounded square, `E`, #4B5563 |
| gemini | `GEMINI` | neutral | `G`, gradient #4285F4 → #9B72CB |
| openrouter | `OPENROUTER · FREE` (when free model) / `OPENROUTER` | neutral | `OR`, #6366F1 |
| openai_compat | `CUSTOM` | neutral | `C`, #0EA5E9 |
| deepgram | `DEEPGRAM` | neutral | `D`, #13EF93 on dark |
| elevenlabs | `ELEVENLABS` | neutral | `11`, #111 |
| cartesia | `CARTESIA` | neutral | `C`, #F97316 |
| fish | `FISH` | neutral | `F`, #22C55E |

Voices avatar inside the picker: circular 28 px, initials of voice name, background = provider color at 25% alpha, text = `--text`.

Badges: 10 px uppercase, 600 weight, 2 px 6 px padding, radius 4, `--surface-3` bg, `--text-dim`.

---

## 9. Copy (all strings centralized in `src/lib/i18n/en.ts`)

Key strings (exact):
- App tagline (About): `GoTTS — text to speech, without the setup.`
- Composer placeholder: `Paste or type text to synthesize…`
- Generate button: `Generate` · busy: `Stop`
- Counter: `${chars} chars · ${n} request(s)` · warn: `${chars} chars — long, may take a while`
- Free pill sublabels: `FREE · no key` · `Key saved` · `Add key to use` · `Needs attention — open Providers`
- Rail footer: `${n} clips · ${size}` · `Open folder`
- Empty library: `No clips yet` / `Type something and hit ⌘↵ — Edge TTS works without a key.`
- Providers subtitle: `Bring your own key, or use the keyless ones. Free tiers are marked.`
- OpenRouter panel title: `Top 5 free TTS models right now` · caption: `Auto-refreshes · updated ${relative}`
- Test success: `✓ ${provider} works · ${secs} s · ${format}`
- Toast: `Clip saved`, `Generation cancelled`, `Copied`, `Deleted`, `Cleared — Undo`, `OpenRouter free model pinned`
- Confirm clear-all: title `Delete all clips?`, body `This removes ${n} audio files from disk. This can't be undone.`

---

## 10. Platform & accessibility notes

- Contrast: body text ≥ 4.5:1 on surface; dim text ≥ 3:1 for secondary labels; don't use `--text-faint` for anything actionable.
- Every icon-only button has `aria-label` and a `title` tooltip; visible `:focus-visible` ring everywhere.
- Hit targets ≥ 28×28 px (icon buttons), 32 px rows in lists.
- Respect `prefers-reduced-motion`, `prefers-color-scheme` (when theme = System).
- macOS: standard app menu (Edit: undo/cut/copy/paste/select all must work — wire Tauri menu defaults; the webview doesn't provide them by default for text inputs on macOS).
- Native clipboard: paste button not needed (⌘V works); use `@tauri-apps/plugin-clipboard-manager` only for Copy actions inside the app (copy text/path).
- Screen-reader: list rows are `<button role="listitem">`-ish (use role="listbox"/"option" for pickers), live region for toasts, `aria-live=polite` for job progress summary.

---

## 11. Deliberately NOT in the v2 UI

- No local models page / download manager (ADR-004).
- No provider dropdown in the main flow (provider follows the voice).
- No onboarding wizard / tour.
- No multi-window, no mini-player, no menu-bar extra.
- No batch queue / text file splitting UI (single composer; drag-drop replaces text).
- No waveform editor, trimming, or audio effects.
- No voice cloning UI (capability reserved in the model, not exposed).
- No i18n switcher (strings centralized in `en.ts`, single language for v2).
- No light/dark per-pane theming (one theme for the window).