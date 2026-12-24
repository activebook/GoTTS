# 02 — Architecture & Tech Stack

Status: **target design** for the v2 rewrite (branch `v2`). Nothing here is built yet — P1 starts from an empty Tauri skeleton.
See `docs/06-decisions.md` for why each choice was made and what was rejected.

---

## 1. Stack at a glance

| Layer | Choice | Notes |
|---|---|---|
| Shell | **Tauri 2.x** | WKWebView (macOS) / WebView2 (Windows); system webview, no bundled Chromium |
| Core logic | **Rust** (edition 2024, stable toolchain; 1.93 tested locally) | `crates/gotts-core` — pure lib, **no Tauri dependency**, unit-testable with `cargo test` |
| App shell crate | `src-tauri/` (package `gotts`) | commands, events, plugin wiring, window config; thin |
| Frontend | **Svelte 5** (runes) + **TypeScript** (strict) + **Vite** | no router lib — two views switched by state |
| Styling | **Tailwind CSS 4** + CSS vars (`src/app.css`) | tokens per `docs/01-product-ux.md` §8; no component library |
| Typed IPC | `tauri-specta` v2 (commands + events → `src/lib/api/bindings.ts`) | generated, committed; regenerate via `pnpm bindings` |
| HTTP | `reqwest` 0.13 (rustls) | shared client; env vars + desktop proxy (macOS `scutil`, Linux GNOME/KDE — §8) |
| Async runtime | `tokio` 1 | Tauri's runtime; `tokio-util::sync::CancellationToken` |
| SQLite | `rusqlite` (bundled sqlite, FTS5) | single writer connection behind a `Mutex`; WAL |
| Keychain | `keyring` 3 | macOS Keychain / Windows Credential Manager |
| Audio decode/probe | `symphonia` 0.5 (mp3, wav) | duration + peaks for encoded outputs (Edge mp3) |
| Misc crates | `serde`/`serde_json`, `thiserror`, `tracing`, `ulid`, `regex`, `unicode-segmentation` | |
| Tauri plugins | `tauri-plugin-opener`, `tauri-plugin-dialog`, `tauri-plugin-clipboard-manager`, `tauri-plugin-log`, `tauri-plugin-window-state` | P5: `global-shortcut`; updater deferred (ADR-018) |
| Package manager | **pnpm** | `package.json` is the frontend manifest only |
| Node | ≥ 22 (local: 22.23) | build-time only; no Node at runtime |

Nothing JavaScript runs as a sidecar. **No Node/Python process at runtime.**

---

## 2. System diagram

```
┌──────────────────────────── Svelte 5 webview (no network access) ────────────────────────────┐
│  views/MainView · SettingsView(General|Providers|Shortcuts|About)                             │
│  components/*   stores/* (settings, library, job, voices — runes)   lib/api/bindings.ts       │
└───────────────────────────────────▲───────────────────────────┬───────────────────────────────┘
                 events (job://progress, job://done, …)        │ invoke(cmd, args)
┌───────────────────────────────────┴───────────────────────────▼───────────────────────────────┐
│ src-tauri/ (package `gotts`)  — thin: state, commands, events, capabilities, plugins          │
│   AppState = Arc<AppService> { db, settings, secrets, registry, jobs, http, paths }           │
└───────────────────────────────────────────────────────────────┬───────────────────────────────┘
┌───────────────────────────────────────────────────────────────▼───────────────────────────────┐
│ crates/gotts-core (lib, no tauri)                                                              │
│  ├─ engine/   JobManager, job state machine, chunk loop, pacer, retry, assemble               │
│  ├─ providers/ TtsProvider trait + registry + adapters: edge, gemini, openrouter,             │
│  │             openai_compat, byok/{deepgram,elevenlabs,cartesia,fish}                        │
│  ├─ text/     normalize, split_chunks, derive_title, slug                                     │
│  ├─ audio/    wav writer, pcm sink, probe (symphonia), peaks                                  │
│  ├─ store/    db (rusqlite), settings.json, secrets (keyring), migrations, v1 import          │
│  └─ manifests/ gemini_voices.json, provider_meta (static descriptors)                          │
└───────────────────────────────────┬───────────────────────────────────────────────────────────┘
                 reqwest / websocket │                       SQLite file · clips/ · keychain
                 ↓                   ↓                                  ↓
        Edge WS · Gemini · OpenRouter · BYOK APIs        app_data_dir (see 04-data-and-storage.md)
```

**Dependency rule:** `gotts-core` must never `use tauri::*`. The shell maps `AppError` → IPC, spawns engine futures, and emits events. If a feature can't be tested with `cargo test -p gotts-core`, it's in the wrong crate.

---

## 3. Workspace layout (as built in P1; entries marked `(P2+)` arrive later)

```
GoTTS/
├─ AGENTS.md
├─ docs/                          # these documents + docs/design/*.png
├─ Cargo.toml                     # [workspace] members = ["crates/gotts-core", "src-tauri"]
├─ Cargo.lock                     # committed — exact dependency versions
├─ rust-toolchain.toml            # channel 1.100.1 + components + both Apple targets (ADR-031)
├─ crates/gotts-core/
│  ├─ Cargo.toml
│  └─ src/
│     ├─ lib.rs                   # module list, re-exports, now_ms()
│     ├─ error.rs                 # AppError, ProviderError, ErrorCode, ErrorAction
│     ├─ paths.rs                 # AppPaths (data-root layout)
│     ├─ cache.rs                 # CacheEntry + JsonCache (atomic write, TTL helpers)
│     ├─ settings.rs              # Settings / SettingsPatch / SettingsStore (settings.json)
│     ├─ store/
│     │  ├─ mod.rs
│     │  ├─ db.rs                 # Db = Mutex<Connection>, WAL, open + migrate
│     │  └─ migrations.rs         # MIGRATIONS (schema v1), backup, builtin-preset seed
│     ├─ models.rs                # (P2) DTOs: Clip, Voice, ProviderStatus, Preset, JobEvents
│     ├─ providers/ …             # (P2+) edge / gemini / openrouter / openai_compat / byok
│     ├─ engine/ …                # (P2) job, chunk, assemble, retry, pacer
│     ├─ audio/ …                 # (P2) wav, pcm, probe, peaks
│     ├─ text/ …                  # (P2) normalize, split, title
│     ├─ migration/v1.rs          # (P5) one-time GVoice import
│     └─ manifests/gemini_voices.json  # (P2)
│  └─ tests/ …                    # (P2+) fixtures + integration tests
├─ src-tauri/
│  ├─ Cargo.toml                  # package `gotts`; version = single source of truth (ADR-020)
│  ├─ tauri.conf.json  build.rs
│  ├─ capabilities/default.json   # core:default + window drag only (ADR-034)
│  ├─ icons/ (32x32.png, 128x128.png, 128x128@2x.png, icon.icns, icon.ico)
│  ├─ examples/export_bindings.rs # `pnpm bindings` — dev tool, deliberately NOT a bin (ADR-035)
│  └─ src/
│     ├─ main.rs                  # calls gotts_lib::run()
│     ├─ lib.rs                   # specta_builder(), run(), data root, logging, state
│     ├─ state.rs                 # AppState { paths, db, settings }
│     └─ commands/ (mod.rs, app.rs, settings.rs, library.rs)
├─ src/
│  ├─ main.ts  App.svelte  app.css
│  ├─ views/ (MainView.svelte)    # SettingsView / ProvidersView arrive in P3
│  ├─ lib/
│  │  ├─ api/bindings.ts          # tauri-specta output (generated, committed, prettier-ignored)
│  │  ├─ api/client.ts            # typed wrappers + ApiError — import from here, not bindings.ts
│  │  ├─ components/ (LibraryRail, Composer, PlayerBar, …)   # P2/P3 add the rest
│  │  ├─ stores/ …                # (P2+) settings / library / job / voices runes stores
│  │  ├─ i18n/en.ts
│  │  ├─ format.ts
│  │  ├─ platform.ts              # data-platform + shortcut() glyphs (docs/01 §2)
│  │  └─ theme.ts
├─ scripts/ (bump-version.sh)
├─ assets/icon-source.png         # source image for `pnpm tauri icon`
├─ package.json  pnpm-lock.yaml  vite.config.ts  svelte.config.js  tsconfig.json
├─ .prettierrc.json  .prettierignore
└─ .github/workflows/ (ci.yml, release.yml, jekyll-gh-pages.yml)
```

---

## 4. `gotts-core` module responsibilities

### 4.1 `AppService` (facade — the only thing the shell talks to)

```rust
pub struct AppService {
    pub paths: AppPaths,                     // app_data_dir, clips_dir, cache_dir, tmp_dir, logs_dir
    pub db: Db,                              // Mutex<rusqlite::Connection>
    pub settings: SettingsStore,             // settings.json, Mutex + atomic write
    pub secrets: SecretStore,                // keyring wrapper
    pub registry: ProviderRegistry,          // built once, holds Arc<dyn TtsProvider> map
    pub jobs: JobManager,                    // single active job slot
    pub http: reqwest::Client,               // shared, proxy-configured (see §8)
    pub voices: VoicesCache,                 // in-memory + disk cache of voice lists
}
```
Everything public on `AppService` is async and takes `&self`; it returns `Result<T, AppError>`.
The shell's commands are 1–5 lines each.

### 4.2 `Db`

- One `rusqlite::Connection` behind a `std::sync::Mutex`, opened at startup in `app_data_dir/gotts.db`, `PRAGMA journal_mode=WAL; foreign_keys=ON`.
- All queries are short and synchronous; called inside `spawn_blocking` from async paths.
- Schema & migrations: `docs/04-data-and-storage.md`. `migrate()` runs at startup.
- Methods: `insert_clip`, `get_clip`, `list_clips(query) -> ClipPage`, `delete_clip`, `rename_clip`, `clear_clips`, `clip_exists`, `list_presets`, `upsert_preset`, `delete_preset`, `seed_default_presets`.

### 4.3 `SettingsStore`

- `settings.json` in `app_data_dir` (serde struct `Settings`, schema version field).
- Write = write temp + `fs::rename` (atomic), guarded by a `Mutex`.
- Secrets are **not** in this file — only `has_key` is derived live from `SecretStore`.

### 4.4 `SecretStore`

- `keyring::Entry::new("com.activebook.gotts", account)` where account ∈ `gemini | openrouter | openai_compat | deepgram | elevenlabs | cartesia | fish`.
- API: `get(provider) -> Option<String>`, `set(provider, &str)`, `delete(provider)`, `has(provider) -> bool`.
- Never logged; `Debug`/`Serialize` for anything containing a key is forbidden (a newtype `Secret(String)` with redacted `Debug`).
- If the keychain is locked/unavailable: treat as `has_key=false` and surface a warning in Providers (`Keychain unavailable — key not saved`).

### 4.5 `VoicesCache` + `ProviderRegistry`

- `ProviderRegistry::new(http, settings, secrets) -> Result<Self>` builds all adapters that apply (all of them; BYOK adapters simply report `has_key=false`).
- `registry.list() -> Vec<ProviderDescriptor>`, `registry.get(id) -> Option<Arc<dyn TtsProvider>>`.
- Voice lists are cached on disk (`cache/voices/<provider>.json` with `fetched_at`), TTL: Edge 7 days, Gemini = manifest (no fetch unless "extended voices" is on), OpenRouter top-5 = 24 h (see 05 §8). Access pattern: `voices(provider, force_refresh)` → cache hit or fetch → on fetch error, fall back to stale cache (mark `stale: true` in result).

### 4.6 `JobManager`

- Holds `active: Mutex<Option<ActiveJob>>`; `ActiveJob { id, cancel: CancellationToken, started_at }`.
- `start(args) -> Result<JobId>`:
  - if an active job exists → `Err(AppError::busy())` (`E_BUSY`);
  - resolves provider adapter + voice + caps; snapshots args;
  - creates `jobId = ulid`; spawns `tokio::spawn(run_job(...))`; returns `job_id`.
- `cancel(job_id)` → token.cancel() (ignores unknown id).
- `run_job` is the state machine in §5.

### 4.7 `ProviderRegistry` providers list

| id | Adapter | Tier | Built in | Phase |
|---|---|---|---|---|
| `edge` | Edge WebSocket | keyless | yes | P2 |
| `gemini` | Gemini Interactions API | byok | yes | P2 |
| `openrouter` | OpenAI-compat + discovery | byok | yes | P4 |
| `openai_compat` | Custom base URL | byok/optional | yes | P4 |
| `deepgram` | Deepgram REST | byok | yes | P5 |
| `elevenlabs` | ElevenLabs REST | byok | yes | P5 |
| `cartesia` | Cartesia REST | byok | yes | P5 |
| `fish` | Fish Audio REST | byok | yes | P5 |

Adapters are compiled in (no dynamic plugins). The full trait + per-provider API specs are in `docs/03-providers.md`.

---

## 5. Job lifecycle (engine)

```
IDLE
 └─ start(args)
      PREPARING   validate: text non-empty (≤ 50_000 chars), provider exists, voice exists (or trust id),
                  caps read; normalize text; split into chunks (text::split_chunks); compute total_chars
        │            emit Progress{ phase: preparing, 0/total }
      SYNTHESIZING
        for (i, chunk) in chunks:
            check cancel
            pacer.wait(provider.min_interval)  (cancel-aware)
            adapter.synthesize(ctx, ChunkRequest{ chunk, voice, style, speed, format }, sink).await
                sink emits Progress(chars_done) and Boundary events; collects audio into assembler
            retry::run(...) per 05 §9 (max 3 attempts)
        │            emit Progress{ phase: synthesizing, charsDone/charsTotal } continuously
      ASSEMBLING
        assembler.finalize(final_path)   # PCM → WAV header or MP3 concat; see 05 §4
        │            emit Progress{ phase: assembling }
      FINALIZING
        probe duration + peaks (symphonia for mp3; direct for pcm);
        derive title + filename; move tmp → clips/YYYY/MM/<name>; insert DB row
        │            emit Progress{ phase: finalizing }
      DONE → emit job://done { clip }
```

- **Cancelled** at any await point → delete tmp file → emit `job://cancelled`. Token is checked with `tokio::select!` in the chunk loop, pacer sleep, retry backoff and around each provider await (the provider's request future is dropped → connection closed).
- **Error** at any point → delete tmp file → emit `job://error { error }` (with mapped `AppError`).
- Temp files: `cache/tmp/<job_id>.part` (always in the same volume as `clips/` so the final move is a rename).
- Single active job (ADR-016). Cancel-before-new is the UI's job (the button is Stop while busy).
- The job emits through a `JobSink` trait implemented in `src-tauri` (forwards to Tauri events) and in tests (collects into a Vec).

Event payloads (serde, camelCase):

```ts
// job://progress
{ jobId: string; phase: 'preparing'|'synthesizing'|'assembling'|'finalizing';
  charsDone: number; charsTotal: number; chunkIndex: number; chunkTotal: number; percent: number }
// job://done
{ jobId: string; clip: Clip }
// job://error
{ jobId: string; error: AppError }
// job://cancelled
{ jobId: string }
```

Frontend never computes progress from anything but `percent` (0–100) — keep one source of truth.

---

## 6. IPC contract

All commands are `#[tauri::command] async fn`s registered via `tauri::generate_handler![…]` and exported to TS with `tauri-specta`.
DTOs derive `serde::{Serialize, Deserialize}` with `#[serde(rename_all = "camelCase")]`.
**The webview never sees a secret.**

### 6.1 Commands

| Command | Args | Returns | Notes |
|---|---|---|---|
| `app_info` | — | `AppInfo { version, dataDir, clipsDir, platform, dbSchema }` | About panel + rail footer; `dbSchema` = `PRAGMA user_version` |
| `get_settings` | — | `Settings` | |
| `update_settings` | `patch: SettingsPatch` | `Settings` | partial merge; `theme`, `autoPlay`, `cleanMarkdown`, `activeVoice`, `style`, `proxy`, `providers` (whole blocks for the last two) |
| `list_providers` | — | `Vec<ProviderStatus>` | descriptor + `hasKey`, `testedOk`, `selectedModel`, `voicesCached` |
| `set_provider_key` | `provider: string, key: string` | `ProviderStatus` | writes keychain; runs no network |
| `clear_provider_key` | `provider: string` | `ProviderStatus` | deletes from keychain |
| `test_provider` | `provider: string` | `TestResult { ok, elapsedMs, detail, error? }` | synth "Hello from GoTTS." not saved |
| `list_voices` | `provider: string, refresh?: boolean` | `VoiceList { voices: Voice[], stale: boolean, fetchedAt?: number }` | uses cache |
| `list_presets` | — | `Vec<Preset>` | |
| `save_preset` | `preset: PresetInput` | `Preset` | create (`id` null) or update |
| `delete_preset` | `id: string` | `()` | |
| `synthesize` | `args: SynthArgs` | `{ jobId: string }` | starts job; results via events |
| `cancel_job` | `jobId: string` | `()` | idempotent |
| `list_clips` | `query: ClipQuery` | `ClipPage { clips, total, nextOffset? }` | `{ text?, provider?, limit (default 50), offset }` |
| `get_clip` | `id: string` | `Clip` | |
| `delete_clip` | `id: string` | `()` | removes row + file |
| `rename_clip` | `id: string, title: string` | `Clip` | title only (filename unchanged) |
| `clear_clips` | — | `{ deleted: number }` | danger; UI confirms first |
| `reveal_clip` | `id: string` | `()` | opener plugin reveal file |
| `reveal_clips_dir` | — | `()` | |
| `copy_text` | `text: string` | `()` | clipboard-manager (Copy actions) |
| `openrouter_free_models` | `forceRefresh?: boolean` | `FreeModelsResult { models: FreeModel[], fetchedAt: number, stale: boolean, pinned: PinnedState?, error?: string }` | see 05 §8 |
| `openrouter_pin_model` | `modelId: string` | `FreeModelsResult` | persists pin in settings |
| `import_v1_legacy` | — | `ImportReport { imported: number, skipped: number, errors: string[] }` | also run once at startup |
| `count_chunks` | `text: string, provider: string` | `{ chunks: number, chars: number, limit: number }` | same `split_chunks` code as the engine; drives the composer's `N request` hint (05 §2) |
| `preview_voice` | `args: SynthArgs` (short text, voice) | `{ audioBase64: string, format: string }` | P3: voice picker preview; in-memory only, nothing persisted (05 §14) |

```ts
type SynthArgs = {
  provider: string; model?: string | null; voiceId: string; voiceName?: string;
  text: string; style?: string | null; speed?: number | null;
  presetId?: string | null;              // for telemetry-free analytics only in UI; engine ignores
};
```

### 6.2 Events (Rust → webview)

| Event | Payload | When |
|---|---|---|
| `job://progress` | see §5 | during a job |
| `job://done` | see §5 | terminal |
| `job://error` | see §5 | terminal |
| `job://cancelled` | see §5 | terminal |
| `providers://changed` | `Vec<ProviderStatus>` | after `set_provider_key` / `clear_provider_key` / `test_provider` (so any open view refreshes) |
| `library://changed` | `{ kind: 'added'|'removed'|'renamed', id }` | after clip mutations from Rust (v1 import, delete) |

### 6.3 `AppError` (wire shape)

```ts
type AppError = {
  code: ErrorCode;        // 'E_AUTH' | 'E_MISSING_KEY' | 'E_RATE_LIMIT' | 'E_QUOTA' | 'E_NETWORK' |
                          // 'E_TIMEOUT' | 'E_INVALID_VOICE' | 'E_UPSTREAM' | 'E_TEXT_TOO_LONG' |
                          // 'E_EMPTY_TEXT' | 'E_BUSY' | 'E_IO' | 'E_CANCELLED' | 'E_UNSUPPORTED'
  message: string;        // user-facing, already mapped (see 01 §3.4)
  detail?: string;        // dev detail: upstream body snippet ≤ 300 chars, no secrets
  retryable: boolean;
  retryAfterMs?: number;  // set for E_RATE_LIMIT
  action?: 'open_providers' | 'retry' | 'pick_voice' | 'reveal_data' | null;
};
```

Rust: `thiserror` enums `ProviderError` (adapter-level) and `AppError` (user-level); one function `AppError::from_provider_err(provider_name, ProviderError)` owns the code→message mapping so the UI only renders fields.

---

### 6.4 As built in P2–P3 (where the code differs from §6.1)

The contract above is the target; these are the deliberate deviations, all verified:

- **`AppService` owns the state** (`crates/gotts-core/src/service.rs`); `AppState` in the shell is a one-field wrapper. Blocking work is moved onto `spawn_blocking` **inside the service**, so commands never decide what blocks.
- **`ProviderStatus` is flat** (descriptor fields + `hasKey`, `acceptsKey`, `testedOk`, `selectedModel`, `voicesCached`, `defaultVoice`) instead of nesting a descriptor — `#[serde(flatten)]` is not worth the specta risk. `defaultVoice` exists so no view hardcodes a provider's default voice.
- **`testedOk` is session-only** (in memory): a key that worked yesterday may be revoked today.
- **Clip DTOs**: `list_clips` → `ClipPageDto`, `get_clip`/`rename_clip` → `ClipDto`. `ClipDto` has no `rel_path`; `assetUrl` is built in Rust (`dto::asset_url`) and `missing` reports a deleted file. A missing row maps to `E_UNSUPPORTED` (no `E_NOT_FOUND` in v2).
- **`delete_clip` is idempotent** and returns `()`; `cancel_job` is idempotent and returns `()`.
- **`list_voices(provider, refresh)`**: `refresh` is `Option<bool>` — required-but-nullable in the generated TS.
- **P3 added 10 commands — the shell now has 29** (`src/lib/api/bindings.ts`): presets CRUD (`list_presets`, `save_preset`, `delete_preset`), `preview_voice` (returns `VoicePreview { audioBase64, format }`, 12 s timeout, never persisted), `library_stats` (`LibraryStats { total, bytes, byProvider }`), `clear_clips` (emits `library://changed { kind: "removed", id: "" }`), `set_provider_model`, `copy_clip_path`, `reveal_data_dir`, `open_url` (https-only, no whitespace; opens the system browser for GitHub/docs links).
- **`ProviderStatus` gained `models: ModelOption[]`** (`{ id, name, note }`) in P3 so the Providers page model select and the voice picker work off one descriptor. `set_provider_model` patches `settings.providers[id].model` and rebuilds statuses.
- **P4 added 2 commands — the shell now has 31** (`src/lib/api/bindings.ts`): `openrouter_free_models(forceRefresh: Option<bool>)` → `FreeModelsResult { models, freeTotal, fetchedAt, stale, pinned, error }`, and `openrouter_pin_model(modelId)` (validates the id against the cached free list, writes `pinnedModel/pinnedModelName/pinnedAt` **and** `activeVoice` = model + first voice, clears the `openrouter` voice cache, emits `providers://changed`, returns the refreshed `FreeModelsResult`).
- **`ProviderStatus` gained `acceptsKey: bool`** in P4: "a key can be stored for this provider" (true for `needs_key` providers and for `openai_compat`, whose key is optional). `needsKey` keeps "a key is required to use". Commands that touch keys gate on `adapter.accepts_key()`; `MissingKey` still depends on `descriptor.needs_key`.
- **`ProviderRegistry::new(cache_dir)` owns the OpenRouter discovery cache** (`providers::openrouter::OpenRouterCacheStore`, disk file `cache/openrouter_free.json`, shape `{fetchedAt, free, top5}` — its own serde code, not the generic `JsonCache` envelope). `AppService::openrouter_cache()` errors `Unsupported` for test registries built without one.
- **`ProviderConfig` gained `speed: Option<f32>`** (derive lost `Eq`, keeps `PartialEq`) — OpenAI-compatible only: `Some(1.0)` = "Send speed" enabled, `None` = omit `speed`; see `03 §5.4`.
- **`ProviderError::Config(String)`** → `AppError::unsupported(message)` verbatim (user-actionable setup copy, not retryable). Used for "Set the Base URL/Model…", "Pick a free OpenRouter model…".
- **Still not implemented**: `import_v1_legacy` (deferred: needs schema v2 + WAV probing + keychain seed; spec in `04 §6`; lands with P6 against a real v1 dir). The Settings → General "Import v1 data…" button is therefore not rendered (no dead controls).
- **Dialogs**: destructive confirms (`Remove key`, `Clear all clips`) use `@tauri-apps/plugin-dialog` `ask` from the webview → capability `dialog:allow-ask` (plus `dialog:default` not needed; only `ask` is granted).
- **P3 frontend as-built conventions** (`src/lib/state/app.svelte.ts`, `src/lib/components/*`):
  - `src/lib/api/client.ts` is the **only** module that imports `bindings.ts`; components and the store import from `client.ts` (types re-exported there).
  - One store singleton (`app`) with runes; `app.report(err, args?)` maps an `AppError` to the banner state, but **toasts instead when `view === 'settings'`** so a failed "Save & test" never covers the form.
  - `activePresetId` is **session-only** (not written to `settings.json`); the style text (`styleText`) is the single source and is persisted (debounced 400 ms) as `settings.style`. Effective style/speed = active preset override → manual value.
  - `selectedCache` keeps the `selected` clip playable when a library page reset drops it from `clips`.
  - Voice picker previews (`preview_voice`) are cached in a module-level `Map` capped at 24 entries (LRU-ish by insertion), hover delay 300 ms.
  - `Menu.svelte` renders `position: fixed` (z-70), clamps to viewport after measuring, ignores outside clicks inside its `anchor`; `VoicePicker`/`PresetEditor` are absolutely positioned popovers inside their own `relative` wrapper — **never put `PresetEditor` inside the `overflow-x-auto` chip strip** (it gets clipped).
  - Keyboard map is one `window` keydown listener in `App.svelte`; Esc order = palette → voice picker → preset editor → stop job → close settings.
- **Events are not specta-registered**: names live in `src-tauri/src/events.rs`, payload types in `src/lib/api/events.ts` (`JobProgress` is hand-written there).
- **Bigints**: the builder calls `dangerously_cast_bigints_to_number()` — every exported integer is a unix ms, byte count, char count or duration, all far below 2^53.
- **`get_clip`/`rename_clip`/`delete_clip` also emit `library://changed`** (`removed` / `renamed`); a finished job emits `added` alongside `job://done`.

---

## 7. Concurrency & runtime rules

- **One active job** (see §5). UI disables Generate while busy; engine rejects concurrent `synthesize` with `E_BUSY`.
- **Sequential chunks** inside a job. No parallel requests (ordering + free-tier rate limits + mp3/пcm ordering).
- **Pacer**: per-provider minimum gap between requests (`min_interval_ms`, table in 05 §10) — implemented in the engine, checked before every chunk request and before retries.
- **Blocking work** (SQLite, file hashing, symphonia decode, peaks) → `tokio::task::spawn_blocking`.
- **CPU-heavy peaks** only after finalize; UI updates via one `job://done`.
- No `unsafe`. No panics on user input: all parsing paths return `Result`.
- Timers/sleeps are cancel-aware (`tokio::select! { _ = token.cancelled() => …, _ = sleep(..) => … }`).

---

## 8. Network, TLS, proxy

- One shared `reqwest::Client` built at startup from settings:
  - `proxy.mode = "system"` (default): environment first (`HTTPS_PROXY`/`https_proxy`/`ALL_PROXY`/`all_proxy`), then the desktop's settings — macOS `scutil --proxy`, Linux GNOME `gsettings` (`org.gnome.system.proxy` mode=`manual` → `.https` then `.http` host/port) and KDE `kioslaverc` (`[Proxy Settings]` `ProxyType=1` → `httpsProxy` then `httpProxy`). Clash & co. set the system proxy, so this is what users expect on both OSes.
    - ⚠️ **reqwest's `system-proxy` only reads desktop settings on macOS** (`hyper-util`'s resolver has `mac.rs`/`win.rs`; Linux reads env vars only). Hence `http::desktop_proxy_url()` is read by us and, on Linux only, attached with `reqwest::Proxy::all(url)` in `build_client` when no env proxy is set (env stays on reqwest's path so `NO_PROXY` keeps working). macOS leaves reqwest's own `SCDynamicStore` reader in charge.
    - Limits (deliberate, ADR-036): HTTPS wins over HTTP; `socksProxy`/SOCKS-only is ignored (Edge's WS tunnel needs HTTP `CONNECT`; `reqwest` still reads `ALL_PROXY=socks5://…` via env); **PAC scripts (`auto`/`ProxyType=2`) are not evaluated**; proxy exception lists (`ExceptionsList`, GNOME `ignore-hosts`, KDE `NoProxyFor`) are not applied on either OS — same behaviour as reqwest's macOS reader; `NO_PROXY` covers the env-var path only. `system_proxy_url()` caches per process for the WS path; `build_client` re-reads on every settings save.
  - `"manual"`: `reqwest::Proxy::all(url)`; invalid URL → settings save error.
  - `"off"`: `.no_proxy()`.
- TLS: rustls with webpki roots (`rustls-tls-webpki-roots` feature) — no OpenSSL dependency; note: corporate MITM CAs won't be trusted in v2 (acceptable; documented in FAQ).
- Timeouts: connect 10 s, per-request total 120 s (TTS can be slow for long chunks), read idle 30 s.
- Retry/backoff: 05 §9.
- ⚠️ **Edge TTS is a WebSocket, not HTTP** — `reqwest`'s proxy settings don't apply automatically.
  - P2 spike: verify whether the chosen crate accepts a proxy or a custom connector.
  - Plan: if the crate can't take a proxy, implement the WS client in `providers/edge/protocol.rs` with `tokio-tungstenite` + an HTTP-CONNECT proxy connector (read proxy from the same settings) — the protocol itself is small (see 03 §5.1). Without a proxy configured, use the crate's default connector.
- All request/response logging goes through `tracing` with a redaction layer: drop `Authorization`, `x-api-key`, `x-goog-api-key`, and any query param named `key`.

---

## 9. Security model

- Tauri 2 capabilities — `capabilities/default.json` grants only what the webview actually calls (canonical file in `07 §4`): **`core:default` + `core:window:allow-start-dragging`** (ADR-034). Opener / dialog / clipboard / log / window-state are invoked from Rust, which needs no permission; `dialog:allow-ask` is added in P3 for "Clear all clips".
  No `shell`, no `fs` plugin from JS, no `http` plugin from JS. Reveal / open-folder go through Rust commands that validate the path is inside `clips_dir`.
- **CSP** in `tauri.conf.json` → `app.security.csp`:
  `default-src 'self'; img-src 'self' asset: http://asset.localhost data:; media-src 'self' asset: http://asset.localhost blob:; style-src 'self' 'unsafe-inline'; connect-src 'self' ipc: http://ipc.localhost; font-src 'self' data:`
  (Tailwind/compiled CSS needs no remote; no remote fonts.)
- **Asset protocol**: enabled (`app.security.assetProtocol.enable = true`) with scope `["$APPDATA/clips/**"]` only — the `<audio src>` uses `convertFileSrc(path)`; nothing else in the data dir is reachable from the webview.
- No remote content in the webview (no iframes, no remote scripts).
- The webview never performs network calls to providers; `invoke` is the only bridge.
- Devtools: enabled in debug builds only (`tauri.conf.json` `app.withGlobalTauri:false`; `devtools: true` only in debug via cfg).
- Logs: `logs/gotts.log`, rotation 5 MB × 3, level `info` release / `debug` dev; never log keys or full request bodies (text previews ≤ 80 chars).
- Inputs: all text treated as data — the Edge/SSML path must XML-escape text; titles rendered as text (no `{@html}`).

---

## 10. App identifiers & window config

`src-tauri/tauri.conf.json` (sketch):

```jsonc
{
  "productName": "GoTTS",
  "identifier": "com.activebook.gotts",
  "build": { "beforeDevCommand": "pnpm dev", "devUrl": "http://localhost:1420",
             "beforeBuildCommand": "pnpm build", "frontendDist": "../dist" },
  "app": {
    "windows": [{
      "label": "main", "title": "GoTTS",
      "width": 1100, "height": 720, "minWidth": 960, "minHeight": 640,
      "titleBarStyle": "Overlay", "hiddenTitle": true,   // macOS; ignored on Linux/Windows
      "trafficLightPosition": { "x": 18, "y": 30.5 },     // centre 28 = header midline (docs/01 §2)
      "resizable": true, "center": true,
      "create": false             // built in lib.rs::create_main_window() with the platform init script
    }],
    "security": { "csp": "…", "assetProtocol": { "enable": true, "scope": ["$APPDATA/clips/**"] } }
  },
  "bundle": {
    "active": true,
    "targets": ["app", "dmg"],
    "icon": ["icons/32x32.png", "icons/128x128.png", "icons/128x128@2x.png", "icons/icon.icns", "icons/icon.ico"],
    "category": "Productivity",
    "macOS": { "minimumSystemVersion": "11.0" }
  }
}
```

- `identifier` **com.activebook.gotts** is fixed. It determines `app_data_dir()` (`~/Library/Application Support/com.activebook.gotts`) and the keychain service name. Changing it silently orphans everyone's data → ADR-013.
- **Main window is created in Rust, not by config** (`"create": false`): `lib.rs::create_main_window()` runs in `setup()` after `app.manage(state)` and `mount_events` and builds the window with `WebviewWindowBuilder::from_config(...).initialization_script("window.__GOTTS_PLATFORM__ = '<os>';")` — Tauri has no config key for init scripts, and this one must run before the page scripts so `data-platform` is on `<html>` before first paint (no flash). `tauri-plugin-window-state` still restores geometry: its `on_window_ready` hook also fires for windows built in setup. The `single_instance`, zoom and `data-tauri-drag-region` behaviours are unaffected (lookup by label `main`).
- Version: single source is `src-tauri/Cargo.toml` `package.version`; `package.json` mirrors it (script `scripts/bump-version.sh`); `tauri.conf.json` omits `version` (Tauri reads Cargo).
- macOS app menu: standard Edit menu wired (undo/redo/cut/copy/paste/select-all) — required for text fields to accept ⌘C/⌘V; Window menu default.

---

## 11. Performance budgets (measured in P1/P2, recorded in PRs)

| Metric | Budget |
|---|---|
| DMG size (universal) | ≤ 25 MB (v1 Electron: 109 MB) |
| Installed .app size | ≤ 60 MB |
| Cold start → interactive window | ≤ 1.5 s (M-series and this Intel Mac) |
| Idle RSS (app + WebView) | ≤ 120 MB |
| Idle CPU | ~0% |
| Time from `⌘↵` to first progress event | ≤ 100 ms |
| `list_clips` (500 rows) | ≤ 30 ms |
| DB size for 500 clips | < 1 MB |

If a budget is missed by >2×, note it in the PR and open a follow-up in `08-roadmap.md`.

---

## 12. What the architecture explicitly avoids

- **No Tauri commands that do real work inline** — all heavy work is `gotts-core` + spawned task; commands are thin.
- **No provider logic in TypeScript** — TS has only presentation & the chunk-count preview (mirrors `split_chunks`; guarded by a shared fixture test).
- **No global mutable singletons** outside `AppService`/Tauri `State`.
- **No `unwrap()` on external data** (JSON, filesystem, user text).
- **No dynamic plugin loading / sidecars / Node runtime.**
- **No write access to the webview beyond `invoke`** (no `fs` plugin exposed).
- **No streaming playback via MSE in v2** (ADR-015): a job finishes → file → `<audio>`. Word-boundary events are emitted but unused by UI for now.
