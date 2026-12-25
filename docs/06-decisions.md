# 06 — Decisions (ADR log)

Every non-obvious choice in GoTTS, with what was rejected and why. **If you are an agent about to "improve" something here, find the ADR first.**
To change a decision: write a new ADR that supersedes it (never edit history), and update the docs it affects.

Format: `ADR-NNN — title` · Status: `accepted` / `superseded by ADR-…` · Date.

---

### ADR-001 — Rewrite GoTTS from scratch; freeze v1 on its own branch
**Status:** accepted · 2026-12-24
- **Context:** v1 (`GVoice`, Electron 37 + vanilla DOM + Tailwind CLI) is ~1.9k LOC, single-provider hard-coded end-to-end, outdated Gemini model list, key stored in plaintext YAML, flat audio folder with no metadata, dead code, dual packaging, and an Intel/arm64 CI mismatch. The change list ("multi-provider, new UX, lighter runtime") touches every file.
- **Decision:** build the new app from zero on branch `v2` (GoTTS); v1 lives untouched on branch `v1` (and `main` until 2.0.0 lands). Release version **2.0.0**.
- **Rejected:** incremental refactor of v1 (no file survives, so it would be a rewrite inside a dead framework); deleting v1 history (lose reference for migration + rollback).
- **Consequences:** nothing in the old folder may be imported into v2 except as reference (`docs/` and the v1 migration spec §04-6).

### ADR-002 — Tauri 2 + Rust over Electron / SwiftUI / Flutter / Wails
**Status:** accepted · 2026-12-24
- **Context:** desktop TTS tool, macOS + Windows in scope, must feel native, small, fast; system WebView is acceptable.
- **Decision:** Tauri 2.x with a Rust core crate (`gotts-core`, no tauri dependency) + thin shell in `src-tauri`.
- **Rejected:**
  - **Electron** — 150 MB+ runtime, Node audio/HTTP stack, security surface, what we're escaping.
  - **SwiftUI** — macOS-only; user on macOS now, Windows must stay possible with the same codebase.
  - **Flutter** — heavy desktop footprint, custom renderer (no native WebView audio/text), Dart toolchain for a small app.
  - **Wails** — Go ecosystem ok, but Rust ecosystem (reqwest/rustls, tokio, symphonia, rusqlite, keyring) is stronger for this; Tauri has first-party plugins (dialog, opener, log, single-instance) and capability system.
- **Consequences:** Tauri capabilities/CSP must be configured carefully (02 §11–12). WebView differences (WKWebView vs WebView2) — code targets the intersection (01 §10).

### ADR-003 — Frontend: Svelte 5 runes + TypeScript strict + Vite + Tailwind 4; no component library
**Status:** accepted · 2026-12-24
- **Context:** small app, custom design (not stock UI kit look), ~20 components.
- **Decision:** Svelte 5 (`$state`/`$derived`/`$props`), TS strict, Vite, Tailwind CSS 4 with CSS-variable design tokens (`01 §7`).
- **Rejected:** **React** (more runtime + boilerplate for this size), **Vue** (fine but no advantage here), **vanilla DOM** (what v1 did — painful state sync for library/job/timer UI), **component libraries** (shadcn/Skeleton/etc. fight the custom dark look; Tailwind utilities suffice), **CSS-in-JS** (runtime cost, Tailwind already covers).
- **Consequences:** Svelte 5 runes syntax, not Svelte 4 stores/`export let`. No SSR (SPA in Tauri).

### ADR-004 — No local/offline TTS models
**Status:** accepted · 2026-12-24 (explicit user decision; supersedes earlier plans to support Kokoro-82M etc.)
- **Context:** local open-weight models (Kokoro-82M/ONNX, Qwen3-TTS, Kyutai Pocket TTS, Chatterbox-Turbo, Piper) were considered as "unlimited free" options. They need 300 MB – 2 GB downloads, ONNX/Candle runtimes, model lifecycle management, GPU/CPU tuning, and a whole secondary voice ecosystem, for quality below hosted models.
- **Decision:** GoTTS ships **no local inference**. Providers are hosted only: Edge TTS (keyless) + BYOK APIs.
- **Consequences:** app stays ≤ 25 MB DMG, cold start budget ≤ 1.5 s is achievable. If a user runs their own OpenAI-compatible server (Kokoro-FastAPI, Speaches…), they can point `openai_compat` at it — that is configuration, not a feature we build or document as supported.
- **Do not:** add `ort`/`candle-core`/`llama` deps, model download UI, or "local" tabs.

### ADR-005 — No browser-generator scraping
**Status:** accepted · 2026-12-24
- **Context:** free web tools (freetts.org 2k chars/day, ttsforfree.com, TTSMaker, Luvvoice, Speechma) require no account.
- **Decision:** not supported — no embedded browser automation, no bundled API keys, no scraping.
- **Rejected because:** brittle (captchas, DOM/auth changes), undignified (ToS), and structurally a sidecar-browser inside a TTS app.
- **Consequences:** keyless path is Edge TTS only; everything else needs the user's free key.

### ADR-006 — Provider "capability model" (trait + descriptor + registry)
**Status:** accepted · 2026-12-24
- **Context:** v1 hard-coded Gemini in worker, model list in HTML, filename call, config reader. Adding a provider meant touching 5 files with `if provider ===`.
- **Decision:** `TtsProvider` trait; `Caps` flags; `ProviderDescriptor`; `ProviderRegistry`; capabilities are what the UI reads. See `03-providers.md` §1.
- **Rejected:** a generic "openai_compat" covers-all design (Edge is a WS protocol; Gemini has a different API; voices differ per provider anyway); per-provider JS code in the frontend (moves network out of Rust, breaks capability consistency).
- **Consequences:** a provider adapter is a self-contained module; caps must be honest (checked by `caps_consistency` test against the UI expectations).

### ADR-007 — Edge TTS: speak the WebSocket protocol directly (no `openai-edge-tts`, no Python sidecar)
**Status:** accepted · 2026-12-24
- **Context:** `openai-edge-tts` (Docker/Node) and Python `edge-tts` expose an OpenAI-compatible HTTP endpoint that wraps Microsoft's Edge Read-Aloud WebSocket. Rust crates (`edge-tts`, `edge-tts-rust`, `kothok-edge-tts`) exist.
- **Decision:** integrate the protocol inside `providers/edge/` (crate-first in a P2 spike; owned `protocol.rs` if the crate lacks proxy support or rots). No external server, no sidecar process, **no bundled Python/Node**. No keys, no account.
- **Rejected:** bundling `openai-edge-tts` (a whole Node server in a desktop app — defeats Tauri); requiring the user to run Docker/Python; calling Edge TTS from the webview (CORS, CSP, proxy, streaming WS in WKWebView is a mess).
- **Consequences:** Edge WS traffic must respect the app proxy setting (02 §8) — the reason the spike checks crate proxy support first. `Sec-MS-GEC` token uses system clock; a large clock skew breaks the handshake (error message says so).

### ADR-008 — Gemini: Interactions API only; legacy `generateContent` TTS models dropped
**Status:** accepted · 2026-12-24
- **Context:** v1 used `@google/genai generateContent` with `responseModalities: ['AUDIO']` for `gemini-2.5-flash-preview-tts`, `gemini-2.5-pro-preview-tts`, `gemini-3.1-flash-tts-preview`. Google's migration guide says 3.8 models (`gemini-3.8-flash-tts`, `gemini-3.8-flash-lite-tts`, GA 2026-09-22) use the **Interactions API** (`POST /v1beta/interactions`), with style as `speech_metadata.style` annotation, streaming `step.delta` events, `audio/l16` 24 kHz PCM.
- **Decision:** Gemini adapter speaks only the Interactions API with 3.8 models (list in manifest, editable). Support both unary and `stream:true` response shapes behind fixtures. No second legacy code path.
- **Rejected:** keeping `generateContent` for 2.5/3.1 (dead end, deprecated models, second request/response shape); putting style inside the text prompt as `"Say cheerfully: …"` (3.8 has `speech_metadata.style`).
- **Consequences:** v1 users' saved model ids are mapped (`04 §6`: 2.5-flash-preview/3.1-preview → `gemini-3.8-flash-lite-tts`, 2.5-pro-preview → `gemini-3.8-flash-tts`).

### ADR-009 — OpenRouter: discover the top 5 free TTS models dynamically, never hardcode ids
**Status:** accepted · 2026-12-24
- **Context:** "free" OpenRouter speech models churn monthly (`inworld/inworld-tts-2:free`, `resembleai/chatterbox-turbo:free`, `mistralai/voxtral-mini-tts-2603`, …). Any hardcoded list is stale within weeks.
- **Decision:** `GET /api/v1/models?output_modalities=speech` → filter `is_free` (all-zero pricing, `supported_voices` non-empty) → sort by `created` desc → **top 5**; cache 24 h; user can pin one (pin survives list changes, shown as `no-longer-free` if dropped). Full algorithm `05 §8`.
- **Rejected:** shipping a static JSON list (the v1 mistake); showing all free models (dozens, overwhelming); auto-switching to whichever free model works (silent quality changes).
- **Consequences:** the UI must handle empty/stale/error/no-key states (`01 §5.2`). Requests to OpenRouter must set `response_format` explicitly (`pcm` is the default but the format is read from response `Content-Type`).

### ADR-010 — Audio pipeline: PCM → WAV by prepending a 44-byte header; MP3 pass-through; no ffmpeg, no encoder
**Status:** accepted · 2026-12-24
- **Context:** Gemini/OpenRouter/Deepgram/ElevenLabs/Cartesia return raw PCM (24 kHz mono s16le); Edge returns MP3 (24 kHz 48 kbps).
- **Decision:** assemble streams in a `.part` file; for PCM write placeholder 44 bytes then backfill the canonical RIFF header at finalize → `.wav`; for MP3 concatenate frames → `.mp3`. No transcoding, no `ffmpeg`, no WAV-only.
- **Rejected:** **MP3 encoder** (licensing, extra dep, quality loss); **ffmpeg sidecar** (binary size, process management); **WAV only** (Edge mp3 → forcing a decoder/encoder); **in-memory buffer** (jobs can be > 100 MB).
- **Consequences:** output sample rate follows the provider (24 kHz typically). Player and `symphonia` handle both.

### ADR-011 — No LLM call for filenames (drop AI titles)
**Status:** accepted · 2026-12-24
- **Context:** v1 made a second `generateContent` call (`gemini-2.0-flash-lite`) to invent a filename. It costs latency/quotas, fails without a key (impossible for keyless Edge), and produces unpredictable names.
- **Decision:** deterministic `derive_title` (first sentence ≤ 60 chars) + `slugify` + timestamped filename (`05 §11`). User can rename.
- **Rejected:** keeping an LLM naming call behind a flag (a second provider dependency for cosmetics).

### ADR-012 — Storage: SQLite (`rusqlite` bundled, WAL, FTS5) for metadata + files under `clips/`
**Status:** accepted · 2026-12-24
- **Context:** v1 had 45 WAVs (~470 MB) in a flat folder, zero metadata, no search, no delete-in-app.
- **Decision:** `gotts.db` with `clips`, `presets`, `clips_fts` (trigram), `legacy_import`; audio files in `clips/YYYY/MM/`. Single connection behind `Mutex`, accessed via `spawn_blocking`. Migrations via `PRAGMA user_version`.
- **Rejected:** **plain JSON index** (no atomic updates/search/pagination at scale); **IndexedDB/localStorage in the webview** (data dies with cache; no filesystem truth); **SQLx + async pool** (heavier, compile-time macros need DB at build; single-user local app doesn't need a pool); **sled/redb** (FTS needed); **keeping flat files + scanning** (v1's pain).
- **Consequences:** `rusqlite` with `bundled` (FTS5 feature verified in P1). FTS trigram supports CJK + substrings; <3-char queries use LIKE.

### ADR-013 — Bundle identifier `com.activebook.gotts` (new data dir) + read-only migration from `GVoice`
**Status:** accepted · 2026-12-24
- **Context:** product renamed GoTTS; identifier determines `app_data_dir` and keychain service. Reusing `com.activebook.gvoice` would mix v1 and v2 state in one directory.
- **Decision:** `identifier = "com.activebook.gotts"`; `app_data_dir` = `…/com.activebook.gotts/`; one-time, idempotent, read-only import from the old `GVoice` dir (`04 §6`), tracked in `legacy_import` + `settings.migration.v1DoneAt`. The old folder is never modified or deleted.
- **Rejected:** reusing the GVoice identifier and dropping v2 files into the v1 folder (mixing schemas; v1's `settings.yaml` vs `settings.json`; rollback impossible); migrating the folder by move (destructive).

### ADR-014 — API keys in the OS keychain only (`keyring` crate)
**Status:** accepted · 2026-12-24
- **Context:** v1 stored the Gemini key in plaintext `settings.yaml`; a plaintext GitHub PAT was also found in `build/.env` (a lesson, not a pattern).
- **Decision:** `keyring` v3, service `com.activebook.gotts`, account = provider id. IPC exposes `hasKey` only; `set_provider_key` is write-only; `Secret` newtype never logged/serialized. `settings.json` has no secrets.
- **Rejected:** encrypted file with a local key (theater); env vars (bad desktop UX); key in SQLite (plaintext).

### ADR-015 — One active job at a time; no queue; cancellation via `CancellationToken`
**Status:** accepted · 2026-12-24
- **Context:** typical use is "paste text → generate → listen". A queue adds UI surface (queue list, reorder, pause) with little value, and rate-limited free tiers make parallel jobs worse.
- **Decision:** `JobManager` holds `Option<ActiveJob>`; a second `synthesize` → `E_BUSY`; UI disables the button while busy; Esc/Stop cancels the token → `job://cancelled`, tmp file removed.
- **Rejected:** queue with concurrency 2 (free-tier 429 storms); blocking the command until completion (no progress/cancel).
- **Consequences:** a job is a `tokio::spawn` task; state changes always go through events (`02 §6`).

### ADR-016 — Typed IPC with `tauri-specta` v2; events for job progress
**Status:** accepted · 2026-12-24
- **Context:** hand-written TS types drift from Rust.
- **Decision:** Rust `#[tauri::command]`s + `specta::Type` → generate `src/lib/api/bindings.ts` at build (dev command `pnpm bindings`). Progress/done/errors are **events**; one-shot queries are invoke calls.
- **Rejected:** raw `invoke` strings with manual interfaces (v1-style drift); a local HTTP server in the app (unnecessary surface).

### ADR-017 — HTTP: `reqwest` + rustls (webpki roots) with system-proxy support; no custom proxy scraping
**Status:** accepted · 2026-12-24 · *amended by ADR-036* (desktop proxy on Linux is read by us; reqwest only does it on macOS)
- **Context:** v1 shelled out to `scutil --proxy` on macOS, fed `undici` a proxy agent; the Windows branch didn't parse anything, and WS ignored it.
- **Decision:** one shared `reqwest::Client` built from `settings.proxy {mode: system|manual|off}` (reqwest `system-proxy` feature + `no_proxy` when off); TLS via rustls + `webpki-roots` (no OpenSSL/system CA surprises).
- **Rejected:** OS-specific proxy scraping; `native-tls` (OpenSSL build issues cross-platform); per-provider proxy config.
- **Consequences:** **WebSocket (Edge) doesn't go through reqwest** — the Edge adapter must use the same resolved proxy (HTTP CONNECT through `tokio-tungstenite` or the chosen crate's connector). This is checked in the P2 spike (`03 §5.1`).

### ADR-018 — No code signing / notarization for 2.x (for now)
**Status:** accepted · 2026-12-24 (carried over from v1)
- **Context:** Apple Developer ID + notarization needs paid credentials and CI secrets; v1 shipped unsigned.
- **Decision:** keep unsigned builds; release notes explain right-click → Open (macOS) / "More info → Run anyway" (Windows).
- **Rejected:** self-signed certs (useless on other machines); auto-updater (needs signed updates to verify; deferred until signing exists).
- **Consequences:** no `tauri-plugin-updater` in 2.0.

### ADR-019 — CI builds a **universal** macOS binary (x86_64 + aarch64); Windows optional later
**Status:** accepted · 2026-12-24
- **Context:** v1 CI used `macos-latest` (arm64) while the author's machine is Intel x86_64 — released artifacts didn't match local builds.
- **Decision:** `pnpm tauri build --target universal-apple-darwin` (needs `rustup target add x86_64-apple-darwin aarch64-apple-darwin`); CI `macos-latest` produces `GoTTS_<ver>_universal.dmg`. Windows job added when the code compiles there (P5+).
- **Rejected:** arm64-only (breaks the author's machine); separate arch DMGs (two artifacts to test for a tiny app).

### ADR-020 — Single version source: `src-tauri/Cargo.toml`; `package.json` mirrors it; `tauri.conf.json` omits `version`
**Status:** accepted · 2026-12-24
- **Context:** v1 had a version in `package.json` and forge/builder configs drifting apart.
- **Decision:** `scripts/bump-version.sh X.Y.Z` edits `Cargo.toml` + `package.json`; Tauri reads the Cargo version. CI creates tag `vX.Y.Z` when missing. Release 2.0.0.
- **Consequences:** never edit versions by hand; bump script is the only entry point.

### ADR-021 — Docs policy: numbered docs in `docs/` + `AGENTS.md` at repo root; English
**Status:** accepted · 2026-12-24
- **Context:** user asked for thorough build-ready docs that record *what not to do and why*; agents must find the rules instantly.
- **Decision:** `docs/00…09-*.md` (this set) + `docs/design/*.png`; root `AGENTS.md` is the short normative rulebook (principles, do-not list, doc map, workflow). Docs in English (code, identifiers, provider APIs are English).
- **Rejected:** a single giant `design.md` — **and** note: `.gitignore` contains `design.md`, so no doc may be named that; comments-only "docs in code" (invisible to reviewers); Chinese docs (mixed audience / toolchain).

### ADR-022 — No telemetry, no analytics, no network calls except the selected provider
**Status:** accepted · 2026-12-24
- **Context:** desktop privacy tool; also CSP/Capabilities compliance.
- **Decision:** outbound network = (a) the active provider's API, (b) Edge voice-list fetch once per week, (c) OpenRouter model discovery (24 h TTL). Nothing else. No crash reporting, no usage pings, no update checks in 2.0.
- **Do not:** add `tauri-plugin-http` usage with permissive scopes (use Rust-side reqwest), add Sentry/PostHog etc.

### ADR-023 — Theming: dark default, light available, via CSS variables only
**Status:** accepted · 2026-12-24
- **Context:** design mockups are dark-first; users may want light.
- **Decision:** `:root` dark tokens + `[data-theme="light"]` overrides (`01 §7`); `theme` setting `system|light|dark` sets `data-theme` on `<html>`.
- **Rejected:** runtime Tailwind `dark:` class explosion (tokens are simpler here); a UI kit theme provider.

### ADR-024 — BYOK providers in scope: Deepgram, ElevenLabs, Cartesia, Fish Audio (P5)
**Status:** accepted · 2026-12-24
- **Context:** user wants "others, especially free ones"; these give free monthly credits/one-time credit with no card.
- **Decision:** implement as ordinary adapters behind the trait, in P5, after Edge/Gemini/OpenRouter work. Endpoints in `03 §5.5–5.8` are "verify before implementing".
- **Rejected:** adding a provider without a free allowance; adding providers whose free tier forbids commercial use without a clear card note (cards show `note`).
- **Note:** list of BYOK providers is not closed — adding one is checklist `03 §3`.

### ADR-025 — Product & repo renamed to **GoTTS**; branches `main` / `v1` / `v2`
**Status:** accepted · 2026-12-24
- **Context:** GitHub repo `activebook/GVoice` renamed to `activebook/GoTTS`; local folder `~/Github/GoTTS`; `upstream` remote removed; `develop` deleted. Repo remains a GitHub fork of `activebook/KokoroVoice` (cannot be un-forked in place) — accepted.
- **Branch model:** `v1` = frozen Electron code; `v2` = rewrite (all work happens here); `main` = releases (stays at v1.0.9 until 2.0.0 is merged from `v2`).
- **Rule:** never commit to `v1`; PRs go to `v2`; `v2 → main` only at release.

### ADR-026 — Reserved but NOT in v2 UI: multi-speaker, voice cloning, voice design, custom voices
**Status:** accepted · 2026-12-24
- **Context:** Gemini supports conversational multi-speaker (`speech_config.speakers`), voice design/replication ids; ElevenLabs/Cartesia support cloning. All need new UI and state models.
- **Decision:** caps flags exist (`multi_speaker`, `voice_clone = false`), no UI, no commands. Revisit after 2.0.0.

### ADR-027 — No automatic cross-provider fallback inside a job
**Status:** accepted · 2026-12-24
- **Context:** could hide failures, e.g. silently switch Gemini → Edge.
- **Decision:** a job uses exactly the selected provider/voice. On failure the banner offers a one-click "Try with Edge TTS" action (new job, user-visible).
- **Rationale:** output quality and voice identity change drastically; a silent fallback produces a clip that doesn't match what the user picked.

### ADR-028 — Presets live in SQLite (`presets` table); 3 builtins seeded, all deletable
**Status:** accepted · 2026-12-24
- Builtins: `News host · 1.5×`, `Calm narrator`, `Podcast` (mapping in `01 §3.2`). `is_builtin=1` is informational only; `delete_preset` works on any row; no "reset presets" in v2.

### ADR-029 — Window geometry: `tauri-plugin-window-state` owns it
**Status:** accepted · 2026-12-24
- Single owner for size/position; `settings.window` is **not** used (dropped — see `04 §3`). Default 1100×720, min 960×640 set in `tauri.conf.json`.

### ADR-030 — Library list rendering: plain keyed list + "Load more" (50/page); no virtualization library
**Status:** accepted · 2026-12-24
- **Context:** library usually < 500 rows; perf budget says 500-row list ≤ 30 ms.
- **Decision:** `{#each}` keyed by `clip.id`; 50 per page; `Load more` button + infinite-scroll sentinel (IntersectionObserver) when list height grows. When rows > 300, render only visible window (simple slice virtualization, no dependency) — only if perf test fails.
- **Rejected:** `svelte-virtual-list`/TanStack Virtual dependency up-front; loading all rows at once.

### ADR-031 — Toolchain pinned in `rust-toolchain.toml` (1.100.1); MSRV 1.95
**Status:** accepted · 2026-12-24
- **Context:** `specta 2.0.0-rc.29` (pulled in by `tauri-specta 2.0.0-rc.30` and by `tauri 2.13`'s `specta` feature) declares `rust-version = "1.95"`; the dev machine's default stable was 1.93. `tauri 2.13.1` itself needs 1.92.
- **Decision:** repo-local `rust-toolchain.toml` pins channel `1.100.1` + components (rustfmt, clippy) + both Apple targets. `workspace.package.rust-version = "1.95"` records the floor. rustup installs the pinned toolchain on the first `cargo` call inside the repo — the machine's default toolchain is never changed.
- **Rejected:** downgrading to `tauri-specta rc.29` + `tauri 2.12` (older typed-IPC API: every command needs `#[specta::specta]`, and `tauri 2.13`'s specta impls do not compile against `specta rc.28`); bumping the machine's global default toolchain (touches unrelated projects); `--ignore-rust-version` (breaks the moment a crate uses a newer feature).
- **Consequences:** CI and local builds use the same compiler; a fresh clone needs network once for `rustup toolchain install`.

### ADR-032 — Typed IPC: `ErrorHandlingMode::Result` + wide integers as `number`
**Status:** accepted · 2026-12-24
- **Context:** tauri-specta can throw (`Throw`) or return a discriminated result (`Result`). Specta also refuses to export `i64`/`u64` because JSON numbers lose precision past 2^53.
- **Decision:** `Result` mode — every command resolves to `{ status: "ok", data }` or `{ status: "error", error }`, so the frontend receives the typed `AppError`; `src/lib/api/client.ts` unwraps that into an `ApiError`. Wide integers that cross IPC are annotated `#[specta(type = f64)]` / `#[specta(type = Option<f64>)]` and must stay below 2^53 — today: unix-ms timestamps and `retryAfterMs`. Anything that could exceed 2^53 must be a `String`.
- **Rejected:** `Throw` mode (the error type vanishes from the bindings, so the UI would need hand-written error types); `Builder::dangerously_cast_bigints_to_number()` (blanket opt-out that silently accepts precision loss for fields added later); `specta_typescript::BigInt` (values arrive as JSON numbers, so `BigInt(value)` is not actually lossless).
- **Consequences:** one unwrap layer in TS; `pnpm bindings` fails loudly when an unannotated wide integer reaches an exported type — which is the point.

### ADR-033 — Accept `tauri-specta` 2.0.0-rc.30 (prerelease) for typed IPC
**Status:** accepted · 2026-12-24 · revisit when a stable 2.x ships
- **Context:** there is no stable `tauri-specta` 2.x. The newest release is `2.0.0-rc.30`, which requires `tauri >= 2.13, < 3.0.0-beta`, `specta =2.0.0-rc.29` and `specta-typescript ^0.0.16`.
- **Decision:** pin the trio exactly in `[workspace.dependencies]` (`tauri-specta = "=2.0.0-rc.30"`, `specta = "=2.0.0-rc.29"`, `specta-typescript = "=0.0.16"`) and commit `Cargo.lock`. Commands carry only `#[tauri::command]` — rc.30 reads Tauri's own command metadata, so `#[specta::specta]` is not needed.
- **Rejected:** hand-written TS wrappers per command (Rust↔TS drift is exactly what ADR-016 set out to kill); `specta` without tauri-specta (no invoke-handler / event plumbing); waiting for a stable release (nothing to ship with).
- **Consequences:** expect API churn on rc bumps — read the crate source before upgrading, re-run `pnpm bindings`, re-read the generated file. If an rc breaks us badly, the fallback is pinning the last working rc, never abandoning typed IPC.

### ADR-034 — Capabilities grow per phase, not up front
**Status:** accepted · 2026-12-24
- **Context:** `02 §9` used to list opener / dialog / clipboard / log / window-state permissions for the webview, but every one of those plugins is called from Rust, where the ACL does not apply — and the webview has no reason to call them yet.
- **Decision:** `capabilities/default.json` ships with `core:default` + `core:window:allow-start-dragging` only. A plugin permission is added in the phase where the webview actually invokes that plugin (`dialog:allow-ask` for "Clear all clips" in P3).
- **Rejected:** pre-granting the full list "so it works later" (wider attack surface for a webview that never needed it); any `fs` / `shell` / `http` permission, ever.
- **Consequences:** a JS-side plugin call without its permission fails with an ACL error — that is the intended tripwire.

---

### ADR-035 — Exactly one binary in the app package; dev tools live in `examples/`
**Status:** accepted · 2026-12-24
- **Context:** `pnpm bindings` (the tauri-specta exporter) started as a second `[[bin]]` in `src-tauri`. The app compiled fine, but `pnpm tauri build --target universal-apple-darwin` failed at bundling: `Failed to copy binary from .../target/universal-apple-darwin/release/export_bindings`. The CLI builds each arch separately, lipo's **only** the main binary into the universal dir, and the bundler then copies **every** bin declared by the package — so any extra bin is missing.
- **Decision:** `src-tauri` declares one `[[bin]]` (`gotts`). The exporter is `src-tauri/examples/export_bindings.rs`, run with `cargo run -p gotts --example export_bindings`. `src-tauri/src/bin/` does not exist (the CLI treats every file there as a bin even without a manifest entry).
- **Rejected:** `mainBinaryName` in `tauri.conf.json` (it only renames the main binary — the bundler still copies the others); keeping the bin and building the universal bundle by hand with `lipo` (CI would need a custom script for something the toolchain already does); a separate `gotts-bindings` crate (an app package as a path dependency of another crate is odd, and it buys nothing over an example).
- **Consequences:** examples are still covered by `cargo clippy --all-targets` and never enter the bundle. `pnpm bindings` builds in dev profile and needs `dist/` to exist (the app lib embeds the frontend via `generate_context!`), i.e. run `pnpm build` first on a clean checkout.

---

### ADR-036 — Platform differences as tokens, not forks; Linux desktop proxy read by us
**Status:** accepted · 2026-12-25
- **Context:** after the first Linux real-window run (AGENTS #50) the macOS-only traffic-light insets (96/88 px) left ~96 px of dead space on Linux, and every shortcut label still showed `⌘…`. Separately, reqwest's `system-proxy` feature reads desktop proxy settings **only on macOS** (`hyper-util`'s resolver has `mac.rs`/`win.rs`; Linux reads env vars only), so with a GNOME/KDE system proxy (Clash "system proxy" on Linux) HTTP providers went direct while only Edge's WS path used the proxy.
- **Decision:**
  - Rust injects `window.__GOTTS_PLATFORM__ = '<std::env::consts::OS>'` as a webview initialization script (`"create": false` in `tauri.conf.json`; window built in `lib.rs::create_main_window()`, still inside `setup()`). `src/lib/platform.ts` mirrors it to `<html data-platform="macos|linux">` before `mount()` and exposes `shortcut()` for key labels. CSS has one Tailwind custom variant, `mac:` (`@custom-variant mac (&:where([data-platform='macos'] *))`), used for the two insets only; OS-named copy (`Reveal in Finder` / `Show in Folder`, `Open Folder`) is picked in `en.ts` via `isMac`.
  - `http::desktop_proxy_url()` reads macOS `scutil --proxy` or Linux GNOME `gsettings` / KDE `kioslaverc` (HTTPS → HTTP, manual mode only). `build_client` attaches it on Linux via `Proxy::all` only when no env proxy is set; `system_proxy_url()` (Edge WS) uses it on both OSes.
- **Rejected:** UA sniffing (fragile, wrong in the browser mock, arrives after first paint); forking components per OS (`MainView.mac.svelte` …); `navigator.platform`; drawing a fake overlay title bar on Linux (fights the WM — the native title bar is the expected chrome); `libproxy`/GLib bindings for Linux proxy detection (new C deps for what `gsettings`/`kioslaverc` already give); PAC script evaluation (needs a JS engine); SOCKS system proxy (WS tunnel needs HTTP `CONNECT`); Windows (explicitly out of scope for now).
- **Consequences:** the whole visual platform layer is one small file (`platform.ts`) plus one CSS variant — add OS-conditional styling only through `mac:` (or a sibling variant), never by branching inside components; behavioural differences stay in Rust `#[cfg(target_os)]`. Linux proxy exceptions (`ignore-hosts`, `NoProxyFor`) and PAC are not honoured, the same as macOS today (`02 §8`). `gsettings` is spawned once per process for the WS cache and once per settings save (cheap; returns `None` when the binary/schema is missing).

---

## Open questions parked for later (not decisions)

- **Escaping in Gemini text**: whether `<sigh>`-style tags are still supported in 3.8 Interactions `text` content — verify with a live call in P2; if not, they pass through as plain text harmlessly.
- **OpenRouter `speed`/`instructions` support per model** — best-effort; auto-disable on 400 (`03 §5.3`).
- **Extended Gemini voice library** (`GET /v1beta/voices`) — P5; manifest of 30 prebuilt voices is the P2 baseline.
- **Windows** CI target — after macOS universal is green.
- **Auto-update** — only after code signing exists (ADR-018).