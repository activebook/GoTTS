# 00 — Overview

**GoTTS** is a small desktop text-to-speech app: paste text, pick a voice, get an audio clip, keep it in a local library.
It is a ground-up rewrite (v2.0.0) of the old Electron app *GVoice* (kept frozen on branch `v1`).

- **Platforms**: macOS 13+ (primary), Windows 10+ (secondary). Linux is not a target.
- **Stack**: Tauri 2 + Rust (`gotts-core` + `src-tauri`), Svelte 5 + Tailwind CSS 4, SQLite, OS keychain.
- **Branch `v2`** is the active rewrite; `main` is the release trunk (still v1.0.9 until 2.0.0 merges); `v1` is the frozen old app. **Never touch `v1`.**

---

## What makes GoTTS different

1. **Works out of the box, no account, no key.** Microsoft Edge TTS is built in as a keyless provider,
   so a fresh install can synthesize speech the moment it opens. No onboarding, no settings wall.
2. **Voice-first, not provider-first.** There is one searchable palette of voices across all providers.
   Picking a voice picks its provider and model implicitly. Providers are configured in Settings, not in the main flow.
3. **Free is a first-class tier, and it's kept current.**
   OpenRouter's free TTS models change every few weeks, so GoTTS **never hardcodes them**:
   it queries OpenRouter for the *top 5 free speech models right now*, caches them for 24 h, and lets you pin one.
4. **Bring your own key for everything else** (Gemini, Deepgram, ElevenLabs, Cartesia, Fish Audio) — keys live in the OS keychain, never in files, logs or the webview.
5. **Local-first library.** Clips, metadata, presets and settings are on your disk (SQLite + files). No account, no sync, no telemetry.
6. **No hidden costs.** No background LLM calls. Titles are derived from the text locally.
7. **Small.** Tauri instead of Electron: target ≤ 25 MB DMG (v1 was 109 MB), idle memory well under Electron's.

---

## Provider matrix (what v2 supports)

| Provider | Tier | Auth | In v2 | Phase | Notes |
|---|---|---|---|---|---|
| **Microsoft Edge TTS** | keyless | none | yes | P2 | 400+ neural voices / 140+ locales; unofficial WebSocket protocol; default voice on first launch |
| **Google Gemini TTS** (`gemini-3.8-flash-tts`, `gemini-3.8-flash-lite-tts`) | byok | API key | yes | P2 | Interactions API, per-turn `speech_metadata.style`, streaming L16 PCM |
| **OpenRouter** | byok (free models available) | API key | yes | P4 | OpenAI-compatible `/audio/speech`; auto "top 5 free" list; pin a model |
| **OpenAI-compatible (custom base URL)** | byok / none | optional | yes | P4 | Same code as OpenRouter with a custom base URL — also lets a user point at their own local OpenAI-compatible server (not a shipped feature) |
| **Deepgram Aura-2** | byok (free credit) | API key | later | P5 | REST `/v1/speak` |
| **ElevenLabs** | byok (free tier) | API key | later | P5 | REST `/v1/text-to-speech/{voice_id}` |
| **Cartesia** | byok (free tier) | API key | later | P5 | REST `/tts/bytes` |
| **Fish Audio** | byok (free tier) | API key | later | P5 | REST `/v1/tts` |
| Local open-weight models (Kokoro, Qwen3-TTS, …) | — | — | **no** | — | Explicitly dropped — see ADR-004 |
| Browser-only generators (freetts.org, TTSMaker, …) | — | — | **no** | — | Scraping rejected — see ADR-005 |

Full API details for each adapter live in `docs/03-providers.md`.

---

## Glossary

| Term | Meaning |
|---|---|
| **Provider** | A speech service/endpoint (Edge, Gemini, OpenRouter, …). Identified by a stable string id: `edge`, `gemini`, `openrouter`, `openai_compat`, `deepgram`, `elevenlabs`, `cartesia`, `fish`. |
| **Adapter** | The Rust implementation of `TtsProvider` for one provider. Lives in `crates/gotts-core/src/providers/<id>/`. |
| **Tier** | `keyless` (Edge: no account at all) or `byok` (user supplies a key; some have free tiers). |
| **Voice** | A selectable voice: `{ id, name, lang, gender, tags }`. Edge ids look like `en-US-AriaNeural`, Gemini's are `Kore`, OpenRouter's come from `supported_voices`. |
| **Model** | A provider-specific model id (`gemini-3.8-flash-tts`, `inworld/inworld-tts-2:free`, …). Edge has no model concept. |
| **Clip** | One generated audio file + its metadata row in SQLite. |
| **Preset** | A saved bundle of style + provider/voice/speed settings, shown as chips above the composer. |
| **Job** | One synthesis run: text → chunks → provider calls → assembled file → clip. One job at a time (ADR-016). |
| **Chunk** | A slice of the input text that fits a provider's per-request character limit. |
| **Boundary** | Word/sentence timing metadata some providers return (Edge does; used for future highlighting). |
| **Caps / Capabilities** | The flag set that describes what a provider can do (`streaming`, `style_prompt`, `speed`, `max_chars`, …). The UI reads caps; it never hardcodes provider behaviour. |
| **Discovery** | Runtime fetching of provider metadata — voices (Edge), top-5-free models (OpenRouter), extended voice library (Gemini). |
| **Pinned model** | A chosen OpenRouter free model that survives list refreshes even if it later leaves the top 5. |
| **Keyless / BYOK** | "no key needed" / "bring your own key". |

---

## Document map

| Doc | Read when you need… |
|---|---|
| [`AGENTS.md`](../AGENTS.md) | the 60-second orientation, golden rules, do-not list |
| `docs/01-product-ux.md` | screens, layout, tokens, interaction & keyboard specs (with mockups) |
| `docs/02-architecture.md` | stack, crate layout, IPC contract, concurrency, error model, security |
| `docs/03-providers.md` | capability model + exact API spec of every provider adapter |
| `docs/04-data-and-storage.md` | data dir layout, SQLite schema, settings.json, keychain, v1 migration |
| `docs/05-algorithms.md` | chunking, PCM→WAV assembly, peaks/duration, top-5-free ranking, retry/backoff, titles |
| `docs/06-decisions.md` | ADR log: what we decided, what we rejected and why; non-goals |
| `docs/07-build-release.md` | toolchain, commands, CI, versioning, release flow, signing stance |
| `docs/08-roadmap.md` | phase plan with acceptance criteria + status ledger |
| `docs/09-testing.md` | test strategy, fixtures, live probe scripts, manual QA checklist |
| `docs/design/*.png` | the three UI mockups (source of truth for layout) |

---

## Naming & conventions

- App display name **GoTTS**; bundle identifier **`com.activebook.gotts`** (fixed — data dir & keychain depend on it; never change).
- Crate names: `gotts-core` (library), `gotts` (Tauri binary crate directory is still `src-tauri/`, package name `gotts`).
- Version: `2.0.0` for the first rewrite release. Previous line: v1.0.9 (`v1` branch, tag `v1.0.9`).
- Docs are dated and living: when a decision changes, **edit or append an ADR** in `06-decisions.md` in the same commit as the code.
- Rust: edition 2024, `cargo fmt` + `cargo clippy -D warnings`.
- Frontend: Svelte 5 runes, TypeScript strict, Tailwind 4 utility classes + a small token layer (no component library).
- Identifiers in JSON/IPC: camelCase on the wire (serde `rename_all = "camelCase"` on DTOs); snake_case inside Rust.
- Times: unix epoch **milliseconds** in DB/IPC. UI displays local time.
- Money: USD, floats only for estimates; never used for billing logic.