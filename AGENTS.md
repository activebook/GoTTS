# AGENTS.md — read this before touching the repo

GoTTS is a lightweight desktop text-to-speech app: **Tauri 2 + Rust core + Svelte 5**, ships **keyless Microsoft Edge TTS** out of the box and BYOK providers (Google Gemini, OpenRouter free-model discovery, others). It is a full rewrite of the Electron app **GVoice**.

> **Status (2026-12-24):** P0 (documentation) and P1 (skeleton) are done on `v2` — the app builds, launches and shows the shell; v1 files are gone from `v2`. Next task is P2 (`docs/08-roadmap.md`).

---

## 1. Branches & repo rules (non-negotiable)

| Branch | Meaning | Rules |
|---|---|---|
| `v1` | Frozen Electron v1 (GVoice) | **Never modify, never merge from, never delete.** Reference only. |
| `v2` | The rewrite (GoTTS) | **All work happens here.** Default target for every commit/PR. |
| `main` | Releases | Only updated by merging `v2` at release time (2.0.0). Do not commit directly. |

- Remotes: `origin` = `https://github.com/activebook/GoTTS.git` (renamed from GVoice; GitHub still shows it as a fork of `activebook/KokoroVoice` — ignore). No `upstream` remote.
- Never commit: `.workbuddy/`, `target/`, `dist/`, `node_modules/`, `.env*`, `src-tauri/gen/*` (except `gen/schemas/`).
- **Never name a doc `design.md`** — the v1 `.gitignore` line for it was removed in P1, so such a file would be committed by accident. Docs are `docs/NN-*.md`; UI mockups live in `docs/design/*.png`.
- Old repo history contains a plaintext GitHub PAT in v1 `build/.env` — never copy secrets from v1 files into anything.
- Commit style: imperative summary scoped (`docs: …`, `feat(core): …`, `chore: …`), one logical change per commit.

---

## 2. Read the right doc before the task

| You are about to… | Read first |
|---|---|
| understand product scope / glossary / doc map | `docs/00-overview.md` |
| touch UI, copy text, tokens, keyboard, flows | `docs/01-product-ux.md` |
| add/change a Tauri command, event, module, security, proxy | `docs/02-architecture.md` |
| add/change a provider, capability flags, voices, API endpoints | `docs/03-providers.md` |
| change DB schema, settings file, caches, migration, keychain | `docs/04-data-and-storage.md` |
| implement text splitting, audio assembly, peaks, retry, discovery, search, titles | `docs/05-algorithms.md` |
| ask "why is it like this / can I change X?" | `docs/06-decisions.md` (ADRs) |
| build, CI, release, version bump, troubleshooting | `docs/07-build-release.md` |
| pick the next task / phase exit criteria | `docs/08-roadmap.md` |
| write or run tests | `docs/09-testing.md` |

`docs/design/main-window.png`, `providers.png`, `voice-picker.png` are the UI targets.

---

## 3. Golden rules (the short version of the ADRs)

**Architecture**
- `crates/gotts-core` is pure Rust — **no `tauri` dependency, no Tauri types** in its public API. `src-tauri` is a thin shell: paths, plugins, commands, events.
- Every provider is a `TtsProvider` adapter behind `ProviderRegistry`; **the UI reads `Caps`/`ProviderDescriptor`, never `if provider === "gemini"`**.
- Provider adapters transform `(ProviderContext, ChunkRequest) → SynthEvent`s or a typed `ProviderError`. They don't split text, retry, touch SQLite, or write files — the engine does.
- One active job at a time (`E_BUSY`); cancel with `CancellationToken`; errors are `AppError { code, message, retryable, detail?, action? }` — UI maps `code`, never parses strings.
- All HTTP in Rust via one shared `reqwest::Client` (rustls + webpki-roots, proxy from `settings.proxy`). The webview never talks to provider APIs. Edge's WebSocket must respect the same proxy setting.

**Product scope (what we do NOT build)**
- ❌ Local/offline TTS models (Kokoro, Qwen3-TTS, Chatterbox local, Piper, ONNX, Candle…) — ADR-004. (A user *may* point `openai_compat` at their own local OpenAI-compatible server; we don't build or manage it.)
- ❌ Browser-generator scraping (freetts.org, ttsforfree, TTSMaker, Luvvoice, Speechma) — ADR-005.
- ❌ `openai-edge-tts` Docker/Node shim or any bundled Node/Python/ffmpeg sidecar — ADR-007, ADR-010. Edge TTS = WS protocol (crate or own `protocol.rs`).
- ❌ Legacy Gemini `generateContent` TTS path / 2.5 & 3.1 preview models — ADR-008. Interactions API + `gemini-3.8-flash-tts` / `gemini-3.8-flash-lite-tts` only.
- ❌ Hardcoding OpenRouter model ids — discovery top-5-free only — ADR-009.
- ❌ A second LLM call for filenames/titles — ADR-011.
- ❌ ffmpeg / audio re-encoding — ADR-010. (PCM → 44-byte WAV header; MP3 pass-through.)
- ❌ Keys in files/SQLite/logs — keychain only (service `com.activebook.gotts`, account = provider id) — ADR-014.
- ❌ Telemetry, analytics, auto-updater, signing/notarization in 2.x — ADR-018, ADR-022.
- ❌ Multi-speaker / voice cloning / voice design UI — ADR-026.
- ❌ Silent cross-provider fallback inside a job — ADR-027.
- ❌ A queue with concurrency — ADR-015.

**Frontend**
- Svelte 5 runes (`$state`, `$derived`, `$props`, `.svelte.ts` stores) — not Svelte 4 syntax.
- TypeScript strict, no `any`; IPC types come from generated `src/lib/api/bindings.ts` (`pnpm bindings`) — never hand-edit, never invent command names.
- Tailwind 4 utilities + the CSS variable tokens from `01 §8`. No component library, no router, no state library, no icon library.
- No new npm/cargo dependency without an ADR entry in `06-decisions.md`.

**Rust**
- `thiserror` for errors; no `unwrap`/`expect` outside tests (except `main()` startup where a panic message is fine).
- `tracing` macros, never `println!`.
- Never block the async runtime: rusqlite/keyring/symphonia on whole files → `spawn_blocking`.
- `Secret` newtype: never `Debug`/log/serialize a key; redact `Authorization`/`x-goog-api-key`/`xi-api-key` headers.

**Docs & decisions**
- Changing a decision = new ADR in `06-decisions.md` that supersedes the old one (never rewrite history) + update every affected doc in the same PR.
- Docs are in English, in `docs/NN-*.md`. Keep them build-ready: what, and what not + why.

---

## 4. Gotchas (facts that are easy to get wrong — verified 2026-12-24)

1. **Gemini TTS is the Interactions API**, not `generateContent`: `POST https://generativelanguage.googleapis.com/v1beta/interactions`, header `x-goog-api-key`, style in `annotations[].speech_metadata.style` (NOT inside the text), `response_format: {type:"audio", mime_type:"audio/l16", sample_rate:24000}`, streaming `step.delta` audio events; if deltas arrived, ignore the final `model_output` audio block (`03 §5.2`).
2. **OpenRouter `/api/v1/audio/speech`**: send `response_format: "pcm"` explicitly; the format really comes from the response `Content-Type` (`audio/pcm;rate=24000;channels=1`, `audio/mpeg`, `audio/wav`). Voices are per-model: `supported_voices` from discovery. Speech-capable models: `GET /api/v1/models?output_modalities=speech`; free = **all** pricing values 0; top-5 = `created` desc (`05 §8`).
3. **Edge TTS needs the v2 token** (verified live 2026-12-24; the v1 form below now gets **403** on the WS handshake): `Sec-MS-GEC = "<CS64 16hex upper>-<custom SHA256 variant 64hex upper>"`, `Sec-MS-GEC-Version = "2-143.0.3650.75"`, and the handshake must send `Cookie: muid=<32 hex upper>;`. `ticks = ((unix+11644473600) - ((unix+11644473600) % 300)) * 10^7`; the digest is a byte-for-byte port of `edge-tts` 7.4.2 `drm.py` — read `providers/edge/token.rs` and its known-answer vectors before touching it. Handshake also needs the Edge/Chromium `User-Agent` + `Origin: chrome-extension://jdiccldimpdaibmpdkjnbmckianbfold`; 2-byte big-endian header length on binary frames; XML-escape text in SSML; `audio.metadata` offsets are in 100 ns units. Proxy for WS is NOT automatic with reqwest — we use our own HTTP `CONNECT` tunnel (SOCKS is deliberately unsupported).
4. **PCM is headerless** s16le 24 kHz mono from Gemini/OpenRouter/Deepgram/ElevenLabs/Cartesia — the engine writes the 44-byte WAV header itself (`05 §4`). Edge returns MP3 → `.mp3`.
5. **Chunking**: split at sentence boundaries, pack ≤ `caps.max_chars`; hard-split long sentences at whitespace or char boundary — never mid-codepoint. `count_chunks` command is the single source of truth for the "N requests" hint.
6. **SQLite FTS5 uses `tokenize='trigram'`** (works for CJK + substrings, needs ≥3 chars; fallback LIKE below that). DB `user_version` = schema version.
7. **Identifier is `com.activebook.gotts`** → data dir `~/Library/Application Support/com.activebook.gotts/` (Windows `%APPDATA%\com.activebook.gotts\`). Old v1 dir `~/Library/Application Support/GVoice/` is **read-only** migration input. Dev override: `GOTTS_DATA_DIR`.
8. **Version single source = `src-tauri/Cargo.toml`**; `package.json` mirrors it; `tauri.conf.json` has **no** `version` field; `scripts/bump-version.sh X.Y.Z` is the only way to bump. First release = `2.0.0`.
9. **macOS asset URLs**: the **shell** builds them (`src-tauri/src/dto.rs::asset_url`) as `asset://localhost/<percent-encoded absolute path>` — byte-for-byte what `convertFileSrc()` produces, so the webview can put it straight in `<audio src>` and never sees a path. CSP allows `asset: http://asset.localhost`, assetProtocol scope is `$APPDATA/clips/**`. `WKWebView` ≠ Chromium: no exotic web APIs; test audio in it.
10. **CI builds universal** (`--target universal-apple-darwin`; the dev machine is Intel x86_64, `macos-latest` is arm64). No signing/notarization.
11. **`settings.json` has no secrets, no window geometry** (window-state plugin owns geometry). Keychain = `keyring` 4.x — note that 4.2 dropped the `apple-native`/`windows-native`/`sync-secret-service` features docs used to assume; verify the API in P2 before writing the secrets module.
12. **v1 legacy filenames**: `^(\d{6})-(\d{6})_(.+)\.wav$` → `YYMMDD-HHMMSS` local time; old model ids map per `04 §6`.
13. `tauri-specta` bindings are generated: change a command signature → run `pnpm bindings` → commit `bindings.ts`. CI fails on a stale file.
14. Never edit `v1` branch or copy v1 files (`src/*.ts`, `forge.config.js`, …) into v2.
15. **Toolchain is pinned in `rust-toolchain.toml` (1.100.1)** and `rustup` installs it on the first `cargo` call inside the repo — the machine's default toolchain is untouched. MSRV is `1.95` because `specta 2.0.0-rc.29` declares it (`tauri 2.13` needs 1.92). Do not "helpfully" downgrade deps to fit an older rustc.
16. **`tauri-specta` has no stable 2.x** — we pin `2.0.0-rc.30` with `specta =2.0.0-rc.29` + `specta-typescript =0.0.16`. In rc.30 commands need only `#[tauri::command]` (no `#[specta::specta]`), `mount_events` returns `Result`, and we use `ErrorHandlingMode::Result`. Expect churn on the next rc; re-read the crate source before upgrading.
17. **specta refuses to export `i64`/`u64`/`usize`** (BigInt-style) — `pnpm bindings` fails on the first one it meets (`Caps::max_chars` did). We call `.dangerously_cast_bigints_to_number()` on the tauri-specta builder, so **every** integer exports as `number`: that is exact only because all of ours are unix ms, byte counts, char counts and durations. A field that could exceed 2^53 must become `String` instead. The per-field `#[specta(type = …)]` annotations in `settings.rs` are now redundant but harmless.
18. **Generated types come in pairs** (`Settings_Serialize` / `Settings_Deserialize`) because the structs use `#[serde(default)]`. Reads use `*_Serialize`, writes use `*_Deserialize`; `src/lib/api/client.ts` re-exports the right ones — import from there, not from `bindings.ts`.
19. **Frontend toolchain traps (verified):** TypeScript 7 breaks `svelte-check` (`.svelte` not recognised) → stay on `typescript 6.0.3`; a standalone `tsc --noEmit` cannot resolve `.svelte` imports, so `pnpm check` runs **only** `svelte-check`; Vite 8 has no esbuild → `build.minify: 'oxc'`.
20. **rusqlite `bundled` already includes FTS5 with the `trigram` tokenizer** (verified in P1 tests) — `bundled-full` is not needed. Built-in presets are seeded **only when the schema is created**, never on every open, so a user who deletes them keeps them deleted.
21. **Capabilities are minimal by design:** `core:default` + `core:window:allow-start-dragging`. Add a plugin permission only in the phase where the webview actually calls that plugin (dialog `ask` in P3). Rust-side plugin calls need no permission.
22. `pnpm lint` is Prettier over `src/**` and root configs; `src/lib/api/bindings.ts` is prettier-ignored (generated). Run `pnpm format` before committing UI code.
23. Network flakiness seen on 2026-12-24: crates.io `/api/v1/crates/<n>/<v>/download` and `static.rust-lang.org` intermittently fail TLS. Retry; for crates use `https://static.crates.io/crates/<name>/<name>-<ver>.crate`.
25. **`AppService` (`crates/gotts-core/src/service.rs`) owns everything long-lived** — paths, db, settings, keychain, registry, voice cache, job slot, pacer, HTTP client. The shell only wires commands/events. Blocking work (SQLite, keychain, file I/O) is moved onto `spawn_blocking` **inside the service**, so a command must not add its own. `AppService::new` takes secrets + registry so tests can inject fakes; `AppService::open` is the production wiring.
26. **A clip crosses IPC as `ClipDto`** (`src-tauri/src/dto.rs`): no `rel_path`, only `assetUrl` + `missing`. `list_clips` returns `ClipPageDto`. `get_clip` / `rename_clip` return `ClipDto` and map a missing row to `E_UNSUPPORTED` ("That clip is no longer in your library.") — v2 has no `E_NOT_FOUND`.
27. **Events are not registered with tauri-specta.** Names live in `src-tauri/src/events.rs`, payload types in `src/lib/api/events.ts`; `JobProgress` is hand-written there because specta only exports command types. If you change `engine::JobProgress` or an event payload, update that file by hand.
28. **The shell now implements 31 commands (after P4).** P3 added: `list_presets`/`save_preset`/`delete_preset`, `preview_voice`, `library_stats`, `clear_clips`, `set_provider_model`, `copy_clip_path`, `reveal_data_dir`, `open_url` (https-only). P4 added: `openrouter_free_models(forceRefresh: Option<bool>)`, `openrouter_pin_model(modelId)` (emits `providers://changed`). Not yet: `import_v1_legacy` (P6 — the General-tab import button is deliberately absent until then). `list_voices`' `refresh` argument is required-but-nullable in TS (`commands.listVoices(provider, refresh)`).
32. **Frontend layer rule**: only `src/lib/api/client.ts` imports `bindings.ts`; everything else imports types/functions from `client.ts` (`Settings = Settings_Serialize`, `SettingsPatch = SettingsPatch_Deserialize`, `Preset = Preset_Serialize`, `PresetInput = PresetInput_Deserialize`, `ProxyMode` re-exported there).
33. **P3 UI as-built facts** (don't re-derive from the mockups):
    - Store singleton `app` in `src/lib/state/app.svelte.ts`; `app.report(err, args?)` shows the banner **except** in Settings view (toast instead) so form failures never cover the form.
    - `activePresetId` is session-only; `styleText` is the single style source (debounced 400 ms → `settings.style`). `effectiveStyle`/`effectiveSpeed` = preset override → manual value.
    - `selectedCache` holds the last selected `ClipDto` so a page reset (refresh/filter) that drops it from `clips` doesn't stop the player.
    - `PresetEditor` must stay in the outer `relative` wrapper — **not** inside the `overflow-x-auto` chip strip (it gets clipped). Same for `VoicePicker` relative to the voice pill wrapper.
    - `Menu.svelte`: `position: fixed z-70`, props `x,y | anchor,align,placement`, clamps after measuring, outside `pointerdown` ignores its `anchor`; ↑↓/Enter/Esc captured.
    - Native confirms (`Remove key`, `Clear all clips`) = `ask` from `@tauri-apps/plugin-dialog` (2.9.0) — the only dialog permission granted is `dialog:allow-ask`.
    - Voice preview cache: module-level `Map` in `VoicePicker.svelte`, max 24 entries, hover delay 300 ms; `preview_voice` never writes disk.
    - Esc layering + all shortcuts live in one `window` keydown listener in `App.svelte` (palette → picker → preset editor → stop job → close settings).
    - `open_url` accepts only `https://` URLs without whitespace; settings links call `app.openUrl(url)`.
34. **Svelte 5 runes**: `{@const}` is deprecated in runes mode — compute rows in a helper/`$derived` instead (see `VoicePicker.flat`, `CommandPalette.groupHeaderAt`). `role="option"` needs `tabindex="-1"`; a `role="tablist"` must not be on a `<nav>` element (a11y warning) — use `<div>`.
35. **GUI verification**: the build environment has no working computer control (`computer_use_tool` unsupported). Boot evidence from `pnpm tauri dev` + `GOTTS_DATA_DIR=/tmp/...` is the log line `starting new connection 'Some("speech.platform.bing.com")'` right after start/HMR reload — that means the webview loaded, `boot()` ran and IPC works. A manual click-through (`09 §6`) is still required before release.
36. **P4 as-built facts** (verified 2026-12-24):
    - **`ProviderStatus.acceptsKey`** (`bool`, new in P4) means "this provider stores a key at all" — true for required-key providers *and* `openai_compat` (optional key). **`needsKey`** keeps its meaning "key required to use". UI gates the key field on `needsKey || acceptsKey`, never on the id.
    - **`openrouter_pin_model` writes the pin AND `activeVoice`** (= pinned model + its first voice) inside the backend command; the store re-reads settings, drops `voices.openrouter` and reloads it (the catalog is derived from the pin — never hand-patch it).
    - **`openai_compat.speed` is the "Send speed" toggle**: `Some(1.0)` = send `speed` (the request's speed, else 1.0); `None` = omit the field entirely. `speed` is only sent when `cfg.speed` is `Some` (OpenRouter always sends it when the composer has one, unless the model is in the per-process `SPEED_REJECTED` set).
    - **Discovery deviation from `05 §8.2`**: a pricing value that is present but not numeric (e.g. `"unknown"`) makes the model **not free** (the doc said ignore). Covered by `acme/weird-pricing` in the fixture. Also `free_total` = all free models (not just top 5); UI prints `Showing 5 of N free models` only when N > 5.
    - **Live API caveat**: `GET /api/v1/models?output_modalities=speech` returned 56 rows but only **1** free model with voices on 2026-12-24 (`heygen/heygen-voice-1-turbo:free`). The panel/picker must look right with 0, 1 or 5 rows — never assume 5.
    - **OpenRouter / OpenAI-compat UI components**: `settings/OpenRouterPanel.svelte` (Top-5 list, stale banner, pinned-lost row, skeleton, locked/error/empty) and `settings/OpenAiCompatForm.svelte` (base URL / model / voice / format / Send speed; local `dirty` state, explicit Save). `ProviderCard` mounts them by `card.id` — the only two id checks allowed in UI; everything capability-driven stays on `needsKey` / `acceptsKey`.
    - **Discovery load triggers** (store `app.svelte.ts`): `boot()` when openrouter is usable, `openSettings('providers')` → `ensureOpenRouterModels()`, `providers://changed` when result is `null`, `OpenRouterPanel` mount, and `VoicePicker` mount. `pinOpenRouterModel` awaits `loadVoices('openrouter', true)` so the picker can stay open. **`ensureOpenRouterModels` must read state inside `untrack`**: it is called from `$effect`s, and a tracked `openrouterLoading` read made every settled request re-run the effect and fire the next one — an endless fetch loop that pegged the renderer whenever discovery kept failing. A failed load is therefore sticky until Retry / re-saving the key calls `loadOpenRouterModels` directly.
    - **Voice picker OpenRouter detail**: pinned model's voices are real voice rows; other free models are `ModelRow` buttons (`data-model-row`, `chooseModel` → pin) under `OTHER FREE MODELS` in the OpenRouter detail pane; a vanished pin (`no-longer-free` / `unknown`) shows on top and clicking it closes the picker + opens Providers. `setActiveVoice` fills `model = settings.providers.openrouter.pinnedModel` when the caller passes `null` for `openrouter`. Locked providers are not filtered out: their tab shows a lock glyph and the detail pane shows `Open Providers`.
    - **No live OpenRouter synth verified** (no key in the build env): the adapter is covered by mock-server unit tests; discovery was checked against the live models endpoint.
37. **Status dot semantics are tri-state** (`ProviderStatus.testedOk: Option<bool>` → `null` = saved but never tested). Green is a *claim about health*: only `true` may be green, `false` is red, `null` is **amber** ("Key saved, not tested"). A keyless provider is green only when it is actually usable (`openai_compat` needs a base URL). Do not collapse `null` into green — that is how "Key saved" used to look healthy before any request had ever succeeded.
38. **Composer busy state must not look like an error.** The accent is red, so `focus-within:border-accent` + `ring-accent/20` on the whole writing surface during a job reads as a validation failure (it did, at 960 px). Busy keeps a neutral/`accent/40` border, the 3 px top bar carries the progress, and the `Synthesizing chunk 1/2 · 40%` text lives in the action row next to Stop — never in the 11 px corner where it is unreadable and far from the control that cancels it.
39. **The 260 px rail cannot fit four filter chips in one row** (All/Edge/Gemini/OpenRouter + counts ≈ 257 px). They wrap (`flex-wrap`) instead of scrolling behind a `mask-image` fade: the fade clipped "OpenRouter 1" mid-word, and a fade is only honest when the row can actually be scrolled to reveal the rest.
40. **The library rail belongs to the library, not to Settings.** Settings is a full window: its own 150 px nav already says where you are, and a search box + provider chips + clip list next to it is a second, dead context (and stole 260 px from the provider forms). `MainView` renders `<LibraryRail />` only for `app.view === 'main'`; the toast's `pl-[260px]` centering offset follows the same condition.
41. **No player bar without a clip.** An 84 px "Nothing playing" strip on every view is pure dead weight — it dominated the first impression and sat under every settings page. The bar renders only when `app.selected !== null`; `playerVisible` in `App.svelte` (toast offset) derives from the same check.
42. **A red frame around a 980 px writing surface reads as an error, focus or not.** The composer keeps `border-line` at rest and `border-accent/35` on `focus-within` — enough to see the caret is live, not enough to look like validation. Same rule for any large surface; only 30–40 px controls may use full `accent` on focus.
43. **Light theme borders need their own value.** `--line: #e1e5ec` on `--bg: #f6f7f9` is ~1.1:1 — the composer edge and every card boundary disappear. Light uses `--line #d7dce4` / `--line-strong #c2c9d6`; the busy track is `bg-line-strong/50` so it is visible in both themes.
44. **Per-row preview buttons must not look like navigation.** An always-visible 12 px triangle at the right edge of all 24 voice rows read as a drill-in chevron. It is now `opacity-0` and revealed by `group-hover` / `group-data-[cursor=true]` / `focus-visible`, and stays visible while it is the active preview. Model-id tags (`inworld/inworld-tts-2:free`) are filtered out of the visible subtitle (`voiceSub`) and kept in the row `title`.
29. **Keychain accounts are whitelisted** (`secrets::ACCOUNTS`). A test fake that needs a key must use a real account id (`"gemini"` works) — `SecretStore::set` rejects anything else, which looks like a broken fake.
30. **Edge connect retries**: the first 1–2 TLS handshakes to `speech.platform.bing.com` are often EOF'd by a proxy/middlebox. `edge::connect` retries up to 3 times **before** the upgrade (nothing has been sent yet, so nothing is synthesized twice). A keyless 403/non-101 is mapped to a retryable `ProviderError::Network`, never `E_AUTH`.
31. **Live (network) tests are `#[ignore]`d**: `cargo test -p gotts-core --test edge_live -- --ignored --nocapture --test-threads=1` (adapter) and `… --test service_live -- --ignored --nocapture --test-threads=1` (AppService → engine → file → DB row, plus a real cancel). Run them before claiming a provider change works.
24. **`src-tauri` must have exactly one binary.** `tauri build` copies *every* bin of the app package into the bundle, but for `--target universal-apple-darwin` it lipo's only the main one → bundling dies with `Failed to copy binary from .../export_bindings`. `mainBinaryName` does not help. Dev tools live in `src-tauri/examples/` (`pnpm bindings` = `cargo run -p gotts --example export_bindings`); never create `src-tauri/src/bin/`.

---

## 5. Workflow for a change

1. Read `08-roadmap.md` for the current phase; pick a task, don't skip exit criteria.
2. Read the relevant docs (§2). If the task contradicts an ADR, stop and raise it — don't silently diverge.
3. Implement in `crates/gotts-core` first (pure, testable) → unit/fixture tests (`09-testing.md`) → `src-tauri` command/event wiring → `pnpm bindings` → Svelte UI.
4. Verify: `cargo test -p gotts-core`, `cargo clippy --workspace --all-targets -- -D warnings`, `cargo fmt --all -- --check`, `pnpm check`, `pnpm lint`, and for UI changes `pnpm tauri dev` manual check of the affected `09 §6` items.
5. Update docs in the same change: at minimum the `docs/` file describing the changed behaviour; provider API changes → `03` matrix/fixtures; decisions → new ADR.
6. Commit on `v2` with a scoped message. Never push `v1`/`main`.

**Definition of done:** code + tests + docs updated (+ ADR if a decision changed) + checks green + no secret in diff.

---

## 6. Target commands (exist after P1 — see `07-build-release.md`)

```bash
pnpm install
pnpm tauri dev                     # run app in dev
pnpm bindings                      # regenerate src/lib/api/bindings.ts
pnpm check                         # svelte-check (covers .ts + .svelte; no separate tsc)
pnpm lint                          # prettier --check
pnpm format                        # prettier --write
cargo test -p gotts-core           # fast, no network
cargo test -p gotts-core --test edge_live -- --ignored --nocapture --test-threads=1     # live Edge adapter
cargo test -p gotts-core --test service_live -- --ignored --nocapture --test-threads=1  # live end-to-end
cargo clippy --workspace --all-targets -- -D warnings
cargo fmt --all -- --check
pnpm tauri build --target universal-apple-darwin
scripts/bump-version.sh X.Y.Z
GOTTS_DATA_DIR=/tmp/gotts-dev pnpm tauri dev   # throwaway profile
```

If a command doesn't exist yet, it's because you're before/at P1 — create it as the docs specify, don't substitute alternatives (no npm, no yarn, no `electron-forge`, no `tsc`-only builds).

---

## 7. Quick "don't do this" list

- Don't add Electron, React, Vue, a component library, `lodash`, a router, or `tauri-plugin-http`/`shell`/`fs` permissions.
- Don't call provider APIs from the webview, and don't add `connect-src` for provider domains to the CSP.
- Don't hardcode model/voice lists for OpenRouter (or Edge voices) — fetch + cache.
- Don't put keys in `settings.json`, SQLite, logs, error `detail`, or the webview.
- Don't retry non-retryable errors (auth/quota/4xx) or sleep > 60 s on `Retry-After`.
- Don't write temp files anywhere except `cache/tmp/`, and never rename across volumes.
- Don't change the bundle identifier, branch layout, or storage paths without a new ADR.
- Don't add tests that hit the network in CI; live probes are `#[ignore]` + env keys.
- Don't "fix" the v1 `design.md` ignore line by deleting the rule for a new doc — name docs `NN-*.md`.

---

## 8. UX gotchas — second review round (2026-12-24)

45. **Settings has exactly one content measure.** It used to nest four widths (1040 shell → 880 column → 640 or 560 panel) and each panel capped itself differently, so the page changed width when you switched tabs and the centred shell left the dead space on the right only. Now: nav `w-[172px]` at the window's 24 px inset (under the Back button, same grammar as the library rail), content `max-w-[660px]`, and no panel sets its own width — add a new tab, keep `w-full`. Verify by comparing `[role=tabpanel] > div` rects across all tabs; they must be identical.
46. **A popover must hand the caret back.** Both the command palette and the voice picker autofocus their own search field, so closing one left `document.activeElement` on `<body>`: Esc in the composer and the next keystroke went nowhere. `src/lib/focus.ts#restoreFocusOnClose` remembers the opener and restores it on unmount, but only when nothing else claimed focus (a command like "Focus composer" wins). Any new popover needs the same line.
47. **A switch knob needs a `left` anchor and a visible rim.** First bug: `absolute top-0.5` with no `left-*` resolved the knob's static position *after* the track, so `Toggle.svelte` rendered a red pill with a white ball floating outside it. Second bug: after re-anchoring, a 36 × 20 track with a 16 px knob left only a 2 px rim — at 1× it still read as a white ball stuck on the end of a red pill. Now: **44 × 26 track (`h-[26px] w-11`), 20 px knob, 3 px inset** — knob `absolute left-[3px] top-[3px] h-5 w-5`, on = `translate-x-[18px]`, off = `translate-x-0`, shadow `0 1px 3px rgb(0 0 0/.45) + 0 0 0 .5px rgb(0 0 0/.08)`, off-track `bg-line-strong`, `cursor-pointer`. Verify by geometry AND at 1× scale: knob rect inside track rect with a ≥ 3 px rim on all four sides, on/off × dark/light.
48. **The voice picker is two-level — provider column → voice list — never one flat list.** Level 1 is a 196 px `role=tablist` provider column: all four providers always present in store order, right edge shows count / hit count (dim `0`) / lock (`needsKey && !hasKey`) / spinner, accent dot when the provider holds the active voice; clicking a tab (or Enter) selects the provider **and focuses the search field**, ↑↓ only move between tabs. Level 2 is the detail pane (`#voice-panel`): header = name + tier tag + `N voices` (or `N matches`) + OpenRouter's `· updated <rel>` on the sub-line, `Refresh` button on the right; listbox capped at `DETAIL_CAP = 60` with `Showing 60 of N — keep typing to narrow`. Search filters inside the active provider, but if it has 0 hits and another provider has some, `activeId` follows the hits (typing `kore` from Edge must land on Gemini). Keep the OpenRouter freshness note on the sub-line — next to the title it squeezed `OpenRouter` down to `Ope…`.
49. **Under the macOS overlay titlebar, nothing starts left of x = 96 in the top 56 px, and the lights sit on the header's midline (y = 28).** The real traffic lights are wider than the old 72–78 px guess: `trafficLightPosition {x: 18}` + macOS 26 buttons ≈ **x 18–84**. `LibraryRail.svelte` header is `pl-3 mac:pl-[96px]` (brand glyph at 96 on macOS; 12 px from the edge elsewhere — the `mac:` variant only matches `<html data-platform="macos">`, see #51); `SettingsView.svelte` header is `pl-4 mac:pl-[88px]` + a 32 px icon-only back button (20 px chevron, `strokeWidth 2.4`) → chevron ink at x ≈ 101 on macOS (≈ 16 on Linux); the `Settings` title is centred (`text-16`, absolute, `pointer-events-none`). `pl-3` on the Settings header put `‹ Back` straight under the red/yellow/green buttons. **Vertically the two numbers are coupled:** tao's `inset_traffic_lights` sizes the title-bar container `closeButtonHeight + y` with the buttons pinned in it, so on macOS 26 the lights' centre = `y − 2.5` from the window top. `y: 30.5` → lights y 22–34 (centre 28) = chevron / title / brand midline; `y: 26` gave 23.5 (4.5 px high) with x already right. Change the 56 px header height ⇒ re-derive `y`. **The browser mock never draws traffic lights**, so any header change in the top row must be checked on the real macOS window (`pnpm tauri build` → `open GoTTS.app`), not in Playwright. Capture geometry from a **screen region** (`screencapture -x -R "x,y,w,h"` using the AX window position/size), never from `screencapture -l <windowId>` — `-l` draws the lights ~9 px off (x 9–68 / y 9–22). Pixel-check: traffic-light group right edge ≤ 84, first app ink ≥ 96, lights centre y = 28 ± 1.
50. **Windows/Linux have no overlay titlebar — never judge their look from the Vite mock.** Tauri 2's `titleBarStyle` / `trafficLightPosition` / `hiddenTitle` are macOS-only; on Linux/Windows the OS draws a native title bar (Ubuntu 22.04 + Openbox, measured: 20 px, title `GoTTS`, buttons right) and the webview starts below it. To see the real thing, build and run the Linux app on the 云主机 VM: `sudo apt-get install libwebkit2gtk-4.1-dev libgtk-3-dev libsoup-3.0-dev libayatana-appindicator3-dev librsvg2-dev libxdo-dev patchelf` (archive.ubuntu.com was unreachable → temporarily point `/etc/apt/sources.list` at `mirrors.aliyun.com`, restore afterwards), then `PATH=$HOME/.cargo/bin:$PATH pnpm tauri build --debug --no-bundle` (427 crates, ~5m19s; binary `target/debug/gotts`). Run: `DISPLAY=:99 GOTTS_DATA_DIR=/tmp/gotts-linux-profile WEBKIT_DISABLE_COMPOSITING_MODE=1 WEBKIT_DISABLE_SANDBOX_THIS_IS_DANGEROUS=1 setsid nohup target/debug/gotts` (Xvfb 1920×1080 + Openbox already run on :99). Window id: `xdotool search --onlyvisible --name GoTTS`; Settings: `xdotool windowactivate --sync <id>; xdotool key --clearmodifiers ctrl+comma`; shot: `import -window root` then `convert -crop <frameW>x<frameH>+<fx>+<fy> +repage` with the frame from the client's parent in `xwininfo -id <id> -tree`. The WebKitGTK webview follows the **system** theme (light on the VM). The macOS insets are gated by the `mac:` Tailwind variant since #51 — on Linux the brand / chevron sit 12 / 16 px from the edge. If you ever see ~96 px of dead space on Linux again, `data-platform` wasn't applied (init script or `platform.ts`); never fix that by dropping the macOS inset.
51. **Platform differences are tokens, not forks (`data-platform` + `mac:` + `#[cfg]`).** Tauri 2 has no config key for webview init scripts, so `tauri.conf.json` sets `"create": false` on the main window and `lib.rs::create_main_window()` (in `setup()`, after `manage(state)` + `mount_events`) builds it with `WebviewWindowBuilder::from_config(app.handle(), &cfg)?.initialization_script("window.__GOTTS_PLATFORM__ = '<std::env::consts::OS>';")`. `window-state` geometry restore still works (its `on_window_ready` hook also runs for windows built in setup). `src/lib/platform.ts` mirrors the value to `<html data-platform="macos|linux">` **before `mount()`** (no first-frame flash; UA fallback if missing) and `shortcut('⌘K')` rewrites glyphs for non-mac (`⌘→Ctrl+`, `⇧→Shift+`, `↵→Enter`, `⌫→Backspace`); `en.ts` uses `isMac` for OS-named copy (`Reveal in Finder` / `Show in Folder`, `Open Folder`). `app.css` has one custom variant: `@custom-variant mac (&:where([data-platform='macos'] *));` (verified in the built CSS: `[data-platform=macos] *` selectors). Rules: **never** sniff the UA string, **never** fork whole components per OS, **never** add an unconditional OS-specific inset — the only visual differences are `mac:pl-[96px]` (rail) and `mac:pl-[88px]` (Settings), and every shortcut label goes through `shortcut()` (doing this also fixed the palette button: it showed `⌘K`, the voice-picker chord, instead of `⌘⇧K`). Behaviour differences stay in Rust `#[cfg(target_os)]`. Proxy (ADR-036): macOS keeps reqwest's own `SCDynamicStore` reader; Linux gets `http::linux_system_proxy_url()` — GNOME `gsettings` (`org.gnome.system.proxy` mode `manual`, `.https` then `.http`) then KDE `~/.config/kioslaverc` (`ProxyType=1`, `httpsProxy`→`httpProxy`; values like `http://user:pass@host 8080` or `localhost 7890`) — attached in `build_client` via `Proxy::all` **only when no env proxy is set** (env path keeps reqwest's `NO_PROXY`), and used by Edge's WS `system_proxy_url()`. PAC and proxy exceptions are not evaluated (same as macOS); SOCKS-only system proxies are ignored for WS. Parsers are plain `pub fn`s tested on macOS (`gnome_gsettings_output_is_parsed`, `kioslaverc_is_parsed`). Settings → General shows a one-line hint under Proxy only when `System` is selected. Key chips (`span.kbd`) that hold a `shortcut()` label need `whitespace-nowrap` and room: the Shortcuts table's keys column is `w-[150px]` because `Ctrl+F / Ctrl+2` wrapped inside the chip when it was 110 px (macOS `⌘F / ⌘2` hid the bug).
