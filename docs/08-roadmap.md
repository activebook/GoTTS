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

## P3 — Full UX polish

**Goal:** matches the mockups (`docs/design/*.png`) and `01-product-ux.md`.

Tasks
- ☐ Rail: search box (⌘F) with FTS query, filter chips with counts (`All / Edge / Gemini / …`), date grouping (Today/Yesterday/This week/Earlier), row anatomy (title, meta, duration, relative time, context menu: Copy text / Rename / Reveal / Delete), footer (`N clips · size` + Open folder), `Load more`/sentinel pagination.
- ☐ Composer: preset chips (seeded 3 builtins; save/rename/delete via menu), style row (only when `caps.style_prompt`), chars + `N request` via `count_chunks`, limits (warn > 20 000, disable > 50 000), `Generate ⌘↵` ↔ busy `■ Stop Esc`, error banner (code → message → action buttons), empty-text state.
- ☐ Player: 64px card with 96-bar waveform from peaks, play/pause, seek on waveform click, time `0:12 / 0:48`, speed cycle `1.0→1.25→1.5→1.75→2.0→0.75`, `Reveal`, `…` menu (Rename, Copy text, Delete), Space toggle, ←/→ seek 5 s.
- ☐ **Voice picker popover** (420px, anchored to pill, Esc/outside click closes, ↑↓↵ keyboard, search, grouped EDGE·FREE / GEMINI / …, `Preview` on hover after 300 ms, auto-close on select, focus returns to pill).
- ☐ Providers page (`ProvidersView`): nav, cards (status dot, tier tag, note, model select, key field password + Save & test + Remove, Test), state per `01 §5`.
- ☐ Settings page: General (theme, autoPlay, cleanMarkdown, migration/import button), Shortcuts list (read-only), About (version, links, licenses).
- ☐ Command palette `⌘K` / `⌘⇧K`, shortcuts per `01 §6` (incl. `⌘1/⌘2`, `⌘,`, `⌘O`, `⌘⌫`).
- ☐ Light theme tokens + `theme: system|light|dark` handling (`prefers-color-scheme`).
- ☐ Empty states: no clips, no text, provider missing key, voices empty/offline.
- ☐ Accessibility pass: focus rings, labels, aria roles for list/tab/popover, contrast check (text-dim on surface ≥ 4.5:1 where used for text).
- ☐ Perf check per `07 §10` (500-row list, cold start, idle RSS).
- **Exit:** side-by-side with the 3 mockups: no missing element; every control in `01` exists and works; `pnpm check` clean; keyboard-only flow "paste → generate → play → next clip" works.

---

## P4 — OpenRouter + OpenAI-compatible + top-5-free discovery

Tasks
- ☐ `providers::openrouter`: `free_models()` (fetch/filter/rank/top5/cache 24 h/pin states, `05 §8`) + `synthesize` (`/api/v1/audio/speech`, `response_format: "pcm"`, content-type parsing, `speed` best-effort) + fixture tests.
- ☐ Commands: `openrouter_free_models(forceRefresh)`, `openrouter_pin_model(modelId)`; `list_voices("openrouter", refresh)` returns the pinned model's `supported_voices`.
- ☐ UI: Providers page OpenRouter card with the embedded **"Top 5 free TTS models right now"** panel: rows (`name`, `#n · updated`, `Use` / `In use ✓`), `Refresh` + "updated Xh ago", states: loading / loaded / stale / empty / error / pinned-unavailable / no-key (`01 §5.2`).
- ☐ Voice picker: `OPENROUTER · TOP 5 FREE` group (models → voices), pinned row on top, `Use` from picker updates pin; active voice must belong to the pinned model.
- ☐ `providers::openai_compat`: base URL, optional key, model/voice/format/speed settings; card + voice row; test.
- ☐ Error copy for OpenRouter specifics (402 no credits, "model may have changed — Refresh").
- **Exit:** with a real OpenRouter key: top-5 list loads from live API; `Use` on a model → pick a voice → generate WAV works; offline refresh → stale banner + cached list usable; pinned model that vanished shows `no-longer-free` and is not auto-deleted; openai_compat against a local OpenAI-compatible server works without a key.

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