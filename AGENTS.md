# AGENTS.md — read this before touching the repo

GoTTS is a lightweight desktop text-to-speech app: **Tauri 2 + Rust core + Svelte 5**, ships **keyless Microsoft Edge TTS** out of the box and BYOK providers (Google Gemini, OpenRouter free-model discovery, others). It is a full rewrite of the Electron app **GVoice**.

> **Status (2026-12-24):** P0 (documentation) is done. **No v2 code exists yet.** The `v2` branch still contains the old v1 Electron files, to be deleted in P1 (`docs/08-roadmap.md`). Next task is P1.

---

## 1. Branches & repo rules (non-negotiable)

| Branch | Meaning | Rules |
|---|---|---|
| `v1` | Frozen Electron v1 (GVoice) | **Never modify, never merge from, never delete.** Reference only. |
| `v2` | The rewrite (GoTTS) | **All work happens here.** Default target for every commit/PR. |
| `main` | Releases | Only updated by merging `v2` at release time (2.0.0). Do not commit directly. |

- Remotes: `origin` = `https://github.com/activebook/GoTTS.git` (renamed from GVoice; GitHub still shows it as a fork of `activebook/KokoroVoice` — ignore). No `upstream` remote.
- Never commit: `.workbuddy/`, `target/`, `dist/`, `node_modules/`, `.env*`, `src-tauri/gen/*` (except `gen/schemas/`).
- **Never name a doc `design.md`** — `.gitignore` has a `design.md` line (leftover from v1). UI mockups live in `docs/design/*.png`.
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
- Tailwind 4 utilities + the CSS variable tokens from `01 §7`. No component library, no router, no state library, no icon library.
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
3. **Edge TTS**: `Sec-MS-GEC = HEX(SHA256(str(ticks) + TrustedClientToken))`, `ticks = round_down((unix+11644473600)*10^7, 3e9)`; handshake needs Edge/Chromium `User-Agent` + `Origin: chrome-extension://jdiccldimpdaibmpdkjnbmckianbfold`; 2-byte big-endian header length on binary frames; XML-escape text in SSML; `audio.metadata` offsets are in 100 ns units. Proxy for WS is NOT automatic with reqwest — verify the crate or use a CONNECT connector.
4. **PCM is headerless** s16le 24 kHz mono from Gemini/OpenRouter/Deepgram/ElevenLabs/Cartesia — the engine writes the 44-byte WAV header itself (`05 §4`). Edge returns MP3 → `.mp3`.
5. **Chunking**: split at sentence boundaries, pack ≤ `caps.max_chars`; hard-split long sentences at whitespace or char boundary — never mid-codepoint. `count_chunks` command is the single source of truth for the "N requests" hint.
6. **SQLite FTS5 uses `tokenize='trigram'`** (works for CJK + substrings, needs ≥3 chars; fallback LIKE below that). DB `user_version` = schema version.
7. **Identifier is `com.activebook.gotts`** → data dir `~/Library/Application Support/com.activebook.gotts/` (Windows `%APPDATA%\com.activebook.gotts\`). Old v1 dir `~/Library/Application Support/GVoice/` is **read-only** migration input. Dev override: `GOTTS_DATA_DIR`.
8. **Version single source = `src-tauri/Cargo.toml`**; `package.json` mirrors it; `tauri.conf.json` has **no** `version` field; `scripts/bump-version.sh X.Y.Z` is the only way to bump. First release = `2.0.0`.
9. **macOS asset URLs**: clip audio plays via `convertFileSrc(path)` → CSP must allow `asset: http://asset.localhost`, assetProtocol scope `$APPDATA/clips/**`; clip paths stay in Rust (commands return `assetUrl`, not raw paths). `WKWebView` ≠ Chromium: no exotic web APIs; test audio in it.
10. **CI builds universal** (`--target universal-apple-darwin`; the dev machine is Intel x86_64, `macos-latest` is arm64). No signing/notarization.
11. **`settings.json` has no secrets, no window geometry** (window-state plugin owns geometry). Keychain = `keyring` v3.
12. **v1 legacy filenames**: `^(\d{6})-(\d{6})_(.+)\.wav$` → `YYMMDD-HHMMSS` local time; old model ids map per `04 §6`.
13. `tauri-specta` bindings are generated: change a command signature → run `pnpm bindings` → commit `bindings.ts`.
14. Never edit `v1` branch or copy v1 files (`src/*.ts`, `forge.config.js`, …) into v2.

---

## 5. Workflow for a change

1. Read `08-roadmap.md` for the current phase; pick a task, don't skip exit criteria.
2. Read the relevant docs (§2). If the task contradicts an ADR, stop and raise it — don't silently diverge.
3. Implement in `crates/gotts-core` first (pure, testable) → unit/fixture tests (`09-testing.md`) → `src-tauri` command/event wiring → `pnpm bindings` → Svelte UI.
4. Verify: `cargo test -p gotts-core`, `cargo clippy --workspace --all-targets -- -D warnings`, `pnpm check`, and for UI changes `pnpm tauri dev` manual check of the affected `09 §6` items.
5. Update docs in the same change: at minimum the `docs/` file describing the changed behaviour; provider API changes → `03` matrix/fixtures; decisions → new ADR.
6. Commit on `v2` with a scoped message. Never push `v1`/`main`.

**Definition of done:** code + tests + docs updated (+ ADR if a decision changed) + checks green + no secret in diff.

---

## 6. Target commands (exist after P1 — see `07-build-release.md`)

```bash
pnpm install
pnpm tauri dev                     # run app in dev
pnpm bindings                      # regenerate src/lib/api/bindings.ts
pnpm check                         # svelte-check + tsc
cargo test -p gotts-core           # fast, no network
cargo clippy --workspace --all-targets -- -D warnings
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