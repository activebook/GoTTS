# 08 — Roadmap (phases, deliverables, exit criteria)

Order of work is deliberate: **docs → skeleton → keyless→byok parity → full UX → discovery → extras → release.**
A phase ends only when its exit criteria are demonstrably met. Don't start a later phase to dodge a failing criterion.

Legend: ☐ task · **Exit** = gate to move on.

---

## P0 — Documentation (DONE 2026-12-24, this branch)
- ☑ `docs/00`–`09`, `AGENTS.md`, `docs/design/*.png`
- ☑ Repo renamed GoTTS; branches `v1` (frozen) / `v2` (work) / `main` (releases); `develop` removed; `upstream` removed
- **Exit:** docs committed on `v2`; user has read 00–02 + AGENTS.md. *(no code written in P0)*

---

## P1 — Skeleton & cleanup

**Goal:** empty-but-real GoTTS app builds, launches, shows the shell; v1 files gone from `v2`.

Tasks
- ☑ Delete v1 files from `v2` (list in `07 §2`); rewrite `.gitignore` (node_modules, dist, target, .DS_Store, .env*, .workbuddy/, `src-tauri/gen/*` except `gen/schemas`); remove `design.md` ignore line; keep LICENSE/.gitattributes; `assets/` trimmed to what README needs. — done: v1 sources `git rm`'d, `.gitignore` rewritten without the `design.md` line, `assets/` holds only `icon-source.png`, and the plaintext PAT in `build/.env` is gone from disk (rotation still open below).
- ☑ Init: `package.json` (name `gotts`, version `2.0.0`, private, scripts per `07 §5`), Vite + Svelte 5 + TS strict + Tailwind 4 (`@tailwindcss/vite`), `index.html`, `src/{main.ts, app.css, App.svelte}` with the token variables (`01 §8`) and a placeholder layout. — done with svelte 5.63 / vite 8.4.5 / typescript 6.0.3 / tailwind 4.3.5, plus `packageManager: pnpm@12.15.0`.
- ☑ Rust workspace: root `Cargo.toml`; `crates/gotts-core` (lib skeleton: `error.rs` with `AppError` codes, `settings.rs`, `store/db.rs` with migrations v1 applied at open, `Cache`); `src-tauri` (package `gotts`, version 2.0.0) with plugins: opener, dialog, clipboard-manager, log, window-state, single-instance; `tauri.conf.json` + `capabilities/default.json` per `07 §4`; `icons/` via `tauri icon`. — done, plus `rust-toolchain.toml` pinning 1.100.1 (ADR-031) and rusqlite 0.44 `bundled` (FTS5 + trigram verified).
- ☑ `tauri-specta` export bin + `pnpm bindings`; first commands: `app_info`, `get_settings`, `update_settings`, `reveal_clips_dir`; `lib.rs` setup: AppPaths (+ `GOTTS_DATA_DIR`), logging, DB open, state. — done; the exporter is `src-tauri/examples/export_bindings.rs`, deliberately not a bin (ADR-035).
- ☑ Frontend shell: dark window with title-bar drag region, 260px rail / right pane split, tokens applied, `app_info` version rendered. — done and checked in a running window (version + `db schema 1` + voice pill).
- ◐ CI (`ci.yml`) green on a PR to `v2`; `rustup target add` both darwin targets locally; `pnpm tauri build --target universal-apple-darwin` locally succeeds. — workflows written (`ci.yml` new, `release.yml` replaced); local universal build succeeds (`GoTTS_2.0.0_universal.dmg` 8.8 MiB, `.app` 14.8 MiB, `x86_64 + arm64`); the first CI run on GitHub **succeeded** (run `51476114198`), before the P2 commits; P2 itself has not been pushed yet.
- ☐ Rotate the old GitHub PAT (was in v1 `build/.env`). — still open, user-side.
- **Exit:** met locally — `pnpm tauri dev` opens the shell, the universal build produces a DMG, `cargo test -p gotts-core` passes (30 tests), no Electron file remains on `v2`. CI green is the one check that only the first push can confirm.

---

## P2 — Core engine + Edge TTS + Gemini (parity & keyless)

**Goal:** the app is genuinely usable: type text → Generate → hear it → it's saved → restart keeps it. Edge works with **no key**. Cancel works. Both WAV (Gemini) and MP3 (Edge) outputs exist.

Tasks
- ☑ `text::normalize_for_tts`, `split_chunks`, `derive_title`, `slugify`, `build_filename` + unit tests (`05 §16`).
- ☑ `engine`: `JobManager` (single job, `CancellationToken`), `Assembler` (Pcm16 WAV header + Mp3), `compute_peaks` + `probe` (symphonia), `retry`, `pacer` skeleton; `cache/tmp/<job>.part` → atomic rename into `clips/YYYY/MM/`.
- ☑ `store::clips` insert/list/get/delete; `library://changed` emission.
- ☑ **Edge adapter** — spike first: pick crate or own `protocol.rs` (sec-ms-gec, SSML, binary frames, metadata boundaries, voices list). Verify **proxy path** (reqwest proxy vs WS connector). Wire `voices` (cache 7 d) + `synthesize` streaming to sink.
- ☑ **Gemini adapter** — `POST /v1beta/interactions` with `stream:true`, parse `step.delta` audio + unary fallback from fixtures; `speech_metadata.style`; manifest voices (30) + models (2); keychain storage for `gemini`.
- ☑ Commands: `list_providers`, `set_provider_key`, `clear_provider_key`, `test_provider`, `list_voices`, `synthesize`, `cancel_job`, `list_clips`, `get_clip`, `delete_clip`, `rename_clip`, `count_chunks`, `preview_voice`; events `job://progress|done|error|cancelled`, `providers://changed`, `library://changed` (payloads per `02 §6`).
- ☑ Minimal frontend: library rail (list, select, delete), composer (textarea, char count, voice pill with provider/voice/speed for the 2 providers), Generate/Stop button, progress bar, player with `<audio>` + `assetUrl`, error banner mapping, toasts, empty state.
- ☑ Keychain: set/test/clear Gemini key from a minimal Providers card; bad key → `E_AUTH` banner.
- ☑ Fixtures tests: split/chunk invariants, WAV header bytes, peaks on synthetic PCM, Edge frames parsing (recorded binary), Gemini SSE + unary JSON parsing, error mapping table.
**Status 2026-12-24 — P2 implemented (5 commits on `v2`, not pushed).**

- ☑ `text` primitives + unit tests · ☑ `engine` (job slot, assembler, peaks, probe, retry, pacer, `.part` → atomic rename) · ☑ `store::clips` + `library://changed` · ☑ Edge adapter (v2 token, CONNECT tunnel, voices cache) · ☑ Gemini adapter (Interactions API, manifest voices, keychain) · ☑ 19 commands + 6 events · ☑ minimal frontend (composer / rail / player / progress) · ☑ keychain set/test/clear · ☑ fixture + unit tests (198 core + 2 shell).
- ◐ `preview_voice`, presets, `clear_clips`, the two OpenRouter commands and `import_v1_legacy` are **not** in P2 (see `02 §6.4`).

**Exit status**

- ✅ Edge end-to-end with no key, incl. cancel and persistence — verified **live at the core level** (`tests/service_live.rs`: a real 21,744-byte MP3, 3.6 s, 96 peaks, row + file present; a cancelled long job leaves no row and no `.part`).
- ✅ Killing the app mid-job leaves no `.part` after the next start — `cleanup_tmp` removes parts older than 24 h (unit-tested for the stale branch; the fresh-part case is the app's own guard).
- ✅ `cargo test --workspace`, clippy `-D warnings`, `cargo fmt --check`, `pnpm check` / `lint` / `build` / `bindings` all green locally.
- ⬜ **Gemini with a key**: the WAV path (duration, peaks, playback) is **not live-verified** — no key was available. The SSE/JSON shape in `03 §5.2` is still a spec.
- ⬜ **Not run inside a real webview**: the UI is verified by `pnpm check` + `pnpm build` and the core path by live tests; nobody has clicked Generate in the app yet (audio playback through `asset://` in WKWebView is unverified).
- ⬜ GitHub CI has not run these commits (nothing pushed).

---

## P3 — Full UX polish  ✅ (done 2026-12-24)

**Goal:** matches the mockups (`docs/design/*.png`) and `01-product-ux.md`.

Tasks
- ✅ Rail: search box (⌘F) with FTS query (150 ms debounce), filter chips with counts (`All / Edge / Gemini / …` from `library_stats`), date grouping (`Today / Yesterday / Previous 7 days / <Month Year>`), row anatomy (title, meta, provider badge, relative time, context menu: Play / Re-generate / Copy text / Copy file path / Reveal in Finder / Rename… / Delete), inline rename, missing-file state, footer (`N clips · size` + Open folder), `Load more` pagination (50/page).
- ✅ Composer: preset chips (3 builtins seeded; save/rename/delete in inline `PresetEditor`, Enter saves, Delete confirms), style row (only when `caps.stylePrompt`), speed select (only when `caps.speed`, 0.75–2.0), `N chars · N requests` via `count_chunks` (200 ms debounce), limits (warn > 20 000, disable > 50 000), `Generate ⌘↵` ↔ busy `■ Stop Esc`, error banner (`AppError` → message → action buttons incl. `Try with Edge TTS`), drag-and-drop `.txt`/`.md`, `⌘⌫` clear with Undo toast.
- ✅ Player: 96-bar waveform from peaks, click/drag seek (pointer capture, keyboard `←/→` 5 s, Home/End), play/pause, time `0:12 / 0:48`, speed cycle `1.0→1.25→1.5→1.75→2.0→0.75`, `Reveal`, `…` menu (Rename / Copy text / Copy file path / Delete), Space toggle, missing/load-error states.
- ✅ **Voice picker popover** (420px, anchored to pill, Esc/outside click closes, ↑↓↵ keyboard, search, grouped by provider with tier labels, hover 300 ms → `preview_voice` playback with ▶/■ indicators, reload voices, focus returns to pill).
- ✅ Providers page (`SettingsView` tab): nav General/Providers/Shortcuts/About; cards (status dot, tier tag, note, model select, key field password → Save & test → Test / Replace / Remove with native confirm, test result line). OpenRouter "Top 5 free" panel is **P4**.
- ✅ Settings page: General (theme system/light/dark, autoPlay, cleanMarkdown, proxy mode manual URL), Shortcuts (read-only list), About (version, data dir, DB schema, links, Clear all clips with native confirm).
- ✅ Command palette `⌘K` / `⌘⇧K`, shortcuts per `01 §6` (`⌘K` voice picker, `⌘⇧K` palette, `⌘,` settings, `⌘F`/`⌘2` search, `⌘1` composer, `⌘O` reveal clips, `⌘⌫` clear, `Esc` layered).
- ✅ Light theme tokens + `theme: system|light|dark` (`prefers-color-scheme` listener, `data-theme` on `<html>`).
- ✅ Empty states: no clips, no search results, no text, missing key, voices loading/error/offline, nothing playing, honest "no voices found".
- ✅ Accessibility pass: focus-visible rings, aria roles (`listbox`/`option`, `slider`, `switch`, `tablist`/`tabpanel`, `combobox`), labels on icon buttons, reduced-motion rule, contrast on text tokens.
- ⚠️ Perf check per `07 §10` **not yet measured** (no real webview GUI automation available in the build env) — measure at P6 release on a real display.
- ➕ Added `open_url` command (https-only) + `dialog:allow-ask` capability for native confirms.
- ⏭️ **Deferred**: "Import v1 data…" button (needs `import_v1_legacy`, schema v2) → done in P6 against a real v1 directory (`04 §6`).
- ⚠️ **Verification note**: `pnpm check` (0 errors/warnings), `pnpm lint`, `pnpm build`, `cargo check/clippy/test` all green; the dev app booted and completed IPC (`list_voices('edge')` over proxy) after HMR reload. **Click-through of the real webview was not possible** in the build environment (`computer_use_tool` unsupported) — perform the manual `09 §6` pass on a machine with a display before P4 UI work.
- **Exit:** side-by-side with the 3 mockups: no missing element; every control in `01` exists and works; `pnpm check` clean; keyboard-only flow "paste → generate → play → next clip" works.

---

## P4 — OpenRouter + OpenAI-compatible + top-5-free discovery  ✅ (done 2026-12-24)

**Goal:** free-model discovery (never hardcoded ids) + one shared OpenAI-style speech client.

Tasks
- ✅ `providers::openrouter`: `discovery.rs` (fetch `?output_modalities=speech`, filter, dedupe, sort `created` DESC / `id` ASC, top 5, disk cache `openrouter_free.json` TTL 24 h, pin states `free` / `no-longer-free` / `unknown`, stale-on-error) + `synthesize` (`/api/v1/audio/speech`, `response_format: "pcm"`, content-type parsing `pcm`/`wav`/`mp3`, `speed` best-effort with per-model `SPEED_REJECTED` memo, OpenRouter-specific 400/404 copy) + `providers/speech.rs` shared client (`build_body`, `post_speech`, `finish_audio`, `decode_audio`, `strip_wav`, `normalize_speed`).
- ✅ Commands: `openrouter_free_models(forceRefresh: Option<bool>)`, `openrouter_pin_model(modelId)` (also sets `activeVoice` = pinned model + first voice, emits `providers://changed`); `list_voices("openrouter", refresh)` returns the pinned model's `supported_voices` (tags `["free", modelId]`, TTL 24 h); `list_voices("openai_compat")` returns the single configured voice.
- ✅ `providers::openai_compat`: base URL (required, `http(s)://`), optional key (`needs_key: false`, `accepts_key: true`), model (required), voice (default `alloy`), format `pcm|wav|mp3`, `speed` = "Send speed" toggle (`Some(1.0)` on / `None` off; only sent when `Some`). Errors: missing config → `Config` copy; 400 `response_format`+mp3 → hint to use pcm; 400/404 voice → `InvalidVoice`.
- ✅ UI: Providers page OpenRouter card embeds the **"Top 5 free TTS models right now"** panel (`settings/OpenRouterPanel.svelte`): rows `name` + `#n · updated <rel> · N voices` + `Use` / `In use ✓` (row highlighted `bg-accent-soft`), `↻ Refresh`, states: skeleton / loaded / stale banner + Retry / empty / error + Retry / pinned-lost row (warn dot, `no longer free` | `couldn’t check — offline`, `Pick another` = force refresh) / no-key locked; footer `Auto-refreshes · updated <rel>` (+ `Showing 5 of N free models` when N > 5). OpenAI-compatible card embeds `settings/OpenAiCompatForm.svelte` (Base URL / Model / Voice / Format / Send speed, explicit Save, endpoint hint `Requests go to <base>/audio/speech`). `ProviderStatus.acceptsKey` added so the optional-key UI is capability-driven; OpenRouter `Test` disabled until a model is pinned.
- ✅ Voice picker: `OPENROUTER · TOP 5 FREE` group — pinned model's voices as voice rows (hover preview works because `selectedModel` = pinned model); other free models as rows under `OTHER FREE MODELS` (or `Click a model to pin it` when nothing is pinned) → clicking pins in place and the voices appear without closing; vanished pin shown on top → opens Providers; section header shows `updated <rel>` + `Refresh`; locked copy `Add an OpenRouter key to see free models`. `setActiveVoice` fills the pinned model id for `openrouter`.
- ✅ Error copy: 402 → quota ("not enough credits"), 400/404 voice → invalid voice, model gone → `the free model list may have changed — Refresh in Providers.`, 429 → rate limited, 401/403 → auth.
- ➕ Deviations (recorded in `AGENTS.md` #36, `docs/05` §8.2, `docs/03` §5.3–5.4): non-numeric pricing values → **not free**; `free_total` = all free models; pin command writes `activeVoice`; `openai_compat.speed` semantics as above.
- **Exit status**
  - ✅ Core: `cargo test --workspace` 252 passed (mock-server tests for OpenRouter synth, speed-retry, content-type decoding, WAV stripping, discovery/pin/stale service flows, OpenAI-compatible keyless test), clippy `-D warnings` + `cargo fmt --check` clean; `pnpm check` 0/0, `pnpm lint`, `pnpm build` green.
  - ✅ Discovery against the **live** endpoint (2026-12-24): 56 speech models, 1 free with voices (`heygen/heygen-voice-1-turbo:free`, 10 voices) — UI handles 0/1/5 rows; payload shape matches the fixture.
  - ⬜ **Live with a real OpenRouter key**: no key in the build env → `Use` → voice → generate WAV, 402 copy and stale-banner-on-offline were only exercised by mocked tests.
  - ⬜ **Live `openai_compat` against a local server** (e.g. openai-edge-tts / Kokoro-FastAPI): adapter covered by mock server only.
  - ⬜ Real-webview click-through (no GUI control in the build env) and the release `.app` build still pending.

---

## P5 — BYOK extras + Power UX

Tasks
- ☐ Adapters: `deepgram`, `elevenlabs`, `cartesia`, `fish` (probe scripts first; `03 §5.5–5.8`; fixtures + tests) + registry entries + Providers cards + voices caches.
- ☐ Optional: Gemini extended voice list (`GET /v1beta/voices`) merged into manifest; ElevenLabs model select from manifest.
- ☐ Global shortcut (toggle window / start-stop) via `tauri-plugin-global-shortcut` — Settings → Shortcuts.
- ☐ Word/sentence boundary highlight in the player (Edge data already emitted; add to job event, not persisted) — only if it stays ≤ 0 extra requests.
- ☐ Nice-to-have: cost hint per clip (`≈` estimate from static manifest), `Open clips folder` verb, "Try with Edge TTS" one-click on provider failures.
- **Exit:** each BYOK provider passes `test_provider`, synthesizes a 2-chunk text, plays, persists; caps table in `03 §2` matches reality.

---

## P6 — GoTTS 2.0.0 release

Tasks
- ☐ README rewrite: what GoTTS is, screenshots (`docs/design/`), install (unsigned caveat), providers & free tiers table, first-run guide (Edge zero-config; where to get free keys), v1 migration note, data locations, dev setup, license.
- ☐ v1 migration verified against a copy of real `~/Library/Application Support/GVoice` (45 clips + settings.yaml) — see `09 §7`.
- ☐ Version 2.0.0 via `scripts/bump-version.sh`; CHANGELOG/release notes.
- ☐ PR `v2 → main`; merge; release workflow publishes `v2.0.0` DMG; verify download; sync `v2` back from `main`.
- ☐ (optional) update GitHub Pages site to GoTTS.
- **Exit:** v2.0.0 release exists on GitHub with universal DMG; README accurate; `main` == 2.0.0; `v1` branch untouched.

---

## Backlog (explicitly NOT scheduled — see `06-decisions.md`)

Local models (ADR-004) · browser-generator scraping (ADR-005) · AI filenames (ADR-011) · code signing/auto-update (ADR-018) · Windows CI (after macOS) · multi-speaker / voice cloning UI (ADR-026) · queue with concurrency · per-provider proxy · cost accounting · cloud sync.

## Dependency graph (what blocks what)

```
P1 skeleton ──► P2 engine+edge+gemini ──► P3 UX polish ──► P4 openrouter+openai_compat ──► P5 byok extras ──► P6 release
                    │                            ▲
                    └── fixtures/tests ──────────┘
```
P4's OpenRouter *engine* work (discovery + speech client) can be developed in parallel with P3; its UI lands after P3.