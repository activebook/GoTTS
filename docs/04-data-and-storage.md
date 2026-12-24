# 04 — Data & Storage

Everything GoTTS keeps is on the local disk. There is no account, no sync, no telemetry.
Secrets are the one exception: they live in the OS keychain, never in files.

---

## 1. Paths

`AppPaths` is built once at startup from `app.path().app_data_dir()` (Tauri derives it from `identifier = com.activebook.gotts`).

| OS | `app_data_dir` |
|---|---|
| macOS | `~/Library/Application Support/com.activebook.gotts/` |
| Windows | `%APPDATA%\com.activebook.gotts\` |

Development override: env `GOTTS_DATA_DIR` → use that directory instead (handy for tests / a throwaway profile).

```
app_data_dir/
├── gotts.db                  # SQLite (WAL: gotts.db-wal, gotts.db-shm)
├── settings.json             # non-secret settings (atomic write)
├── clips/
│   └── 2026/12/20261224-071530_building_better_habits.wav
├── cache/
│   ├── voices/edge.json      # voice catalogs (per provider)
│   ├── voices/elevenlabs.json
│   ├── openrouter_free.json  # top-5-free discovery snapshot
│   └── tmp/<job_id>.part     # in-progress job output (same volume as clips/ for atomic rename)
└── logs/gotts.log            # rotated 5 MB × 3
```

- `clips/` path is fixed (not configurable in v2). Reveal-in-Finder opens it.
- File name: `YYYYMMDD-HHMMSS_<slug>.<ext>` in **local time** at completion; `slug` from `text::slugify` (`05-algorithms.md` §11), truncated 40 chars, `[a-z0-9_-]` + unicode letters retained; on collision append `-2`, `-3`. Extension `wav` for PCM-based providers, `mp3` for Edge.
- Clip is written to `cache/tmp/<job_id>.part`, then **`fs::rename`** into `clips/YYYY/MM/` (same filesystem → atomic).

---

## 2. SQLite

- Opened at startup; `PRAGMA journal_mode = WAL; PRAGMA synchronous = NORMAL; PRAGMA foreign_keys = ON;`.
- One connection behind `Mutex<Connection>`; all calls from async code via `spawn_blocking`.
- Schema version = `PRAGMA user_version`. Migration steps = `const MIGRATIONS: &[&str]` applied in a transaction: for `v` in `user_version..MIGRATIONS.len()` execute `MIGRATIONS[v]`, set `user_version = v+1`. Before migrating an existing DB (user_version > 0 and < target), copy `gotts.db` → `gotts.db.bak-v<old>`.
- FTS5 is compiled in via `rusqlite` feature **`bundled`** — verified in P1 (`rusqlite 0.44` / `libsqlite3-sys 0.41`): the `trigram` tokenizer works for Latin substrings and 3-char CJK substrings. `bundled-full` is not needed.

### Schema v1 (initial)

```sql
CREATE TABLE clips (
  id          TEXT PRIMARY KEY,            -- ULID (26 chars), time-sortable
  title       TEXT NOT NULL,               -- display title (derived, user-renamable)
  text        TEXT NOT NULL,               -- the exact text that was spoken (post-normalization)
  provider    TEXT NOT NULL,               -- 'edge' | 'gemini' | 'openrouter' | 'openai_compat' | …
  model       TEXT,                        -- NULL for edge
  voice_id    TEXT NOT NULL,
  voice_name  TEXT,                        -- denormalized for display ('Aria', 'Kore', …)
  style       TEXT,                        -- style prompt used, if any
  speed       REAL,                        -- NULL = default
  format      TEXT NOT NULL,               -- 'wav' | 'mp3'
  rel_path    TEXT NOT NULL,               -- relative to clips_dir
  bytes       INTEGER NOT NULL,
  duration_ms INTEGER,
  sample_rate INTEGER,
  channels    INTEGER,
  peaks       BLOB,                        -- 96 bytes, 0..=100 (see 05 §5); NULL until computed
  chars       INTEGER NOT NULL,            -- text.chars().count() of `text`
  created_at  INTEGER NOT NULL,            -- unix ms (completion time)
  updated_at  INTEGER NOT NULL,
  source      TEXT NOT NULL DEFAULT 'synth'  -- 'synth' | 'import_v1'
);
CREATE INDEX idx_clips_created  ON clips(created_at DESC);
CREATE INDEX idx_clips_provider ON clips(provider);

CREATE VIRTUAL TABLE clips_fts USING fts5(
  title, text,
  content='clips', content_rowid='rowid',
  tokenize='trigram'                        -- substring search works for CJK + Latin
);

CREATE TRIGGER clips_ai AFTER INSERT ON clips BEGIN
  INSERT INTO clips_fts(rowid, title, text) VALUES (new.rowid, new.title, new.text);
END;
CREATE TRIGGER clips_ad AFTER DELETE ON clips BEGIN
  INSERT INTO clips_fts(clips_fts, rowid, title, text) VALUES('delete', old.rowid, old.title, old.text);
END;
CREATE TRIGGER clips_au AFTER UPDATE OF title, text ON clips BEGIN
  INSERT INTO clips_fts(clips_fts, rowid, title, text) VALUES('delete', old.rowid, old.title, old.text);
  INSERT INTO clips_fts(rowid, title, text) VALUES (new.rowid, new.title, new.text);
END;

CREATE TABLE presets (
  id         TEXT PRIMARY KEY,             -- ULID
  name       TEXT NOT NULL,
  provider   TEXT,                         -- NULL = preset does not switch provider/voice
  model      TEXT,
  voice_id   TEXT,
  voice_name TEXT,
  style      TEXT,
  speed      REAL,
  is_builtin INTEGER NOT NULL DEFAULT 0,   -- 1 = seeded, still deletable
  sort_order INTEGER NOT NULL DEFAULT 100,
  created_at INTEGER NOT NULL,
  updated_at INTEGER NOT NULL
);
```

Notes:
- **FTS tokenizer = `trigram`**: works for CJK and substring queries (min 3 chars for trigram match). Queries shorter than 3 chars → fallback `title LIKE '%' || ?1 || '%'` (bounded), documented in `05` §12.
- `clips_au` uses `UPDATE OF title, text` so renaming only touches FTS when text-relevant fields change.
- Deleting a clip: `DELETE FROM clips WHERE id=?` (FTS cleaned by trigger) + remove file. "Clear all": delete rows, then remove files under `clips/` (best-effort; orphan files swept).
- `presets.is_builtin` rows are seeded **only when the schema is created** (the 0 → 1 migration): `News host · 1.5×`, `Calm narrator`, `Podcast` (copy in `01-product-ux.md` §3.2). Never re-seeded on open — a user who deletes every preset keeps them deleted.
- Missing-file resilience: `list_clips` returns `missing: bool` computed via `fs::metadata(rel_path).is_err()`; UI shows a dim `file missing` chip and Disable play. Never auto-delete the row.

### `ClipQuery` → SQL

```
search:  query.text non-empty  →  <3 chars: title LIKE;  ≥3:  id IN (SELECT rowid FROM clips_fts WHERE clips_fts MATCH ?)
         (escape user input: wrap in double quotes, double internal quotes)
filter:  query.provider → AND provider = ?
order:   ORDER BY created_at DESC, id DESC
paging:  LIMIT ? LIMIT+1 OFFSET ?   → nextOffset if hasMore
total:   COUNT(*) with same WHERE (no limit)
```

### Clip list pagination

`ClipPage { clips: Vec<Clip>, total: i64, next_offset: Option<i64> }`. Default `limit = 50`, max 200.

### Clip DTO (wire, camelCase)

```ts
type Clip = {
  id: string; title: string; text: string;
  provider: string; model: string | null; voiceId: string; voiceName: string | null;
  style: string | null; speed: number | null;
  format: 'wav' | 'mp3'; bytes: number; durationMs: number | null;
  sampleRate: number | null; channels: number | null;
  peaks: number[] | null;         // 96 values 0..100 (decoded from BLOB)
  chars: number; createdAt: number; updatedAt: number;
  source: 'synth' | 'import_v1'; missing: boolean;
  // path is NOT sent to the webview — use `assetUrl` built by the command:
  assetUrl: string;               // convertFileSrc(absolute path) — ready for <audio src>
};
```
`export_path`/absolute paths are not sent (privacy/consistency); `reveal_clip` takes the id. `assetUrl` is produced by the shell command layer (it knows `AppPaths`).

---

## 3. `settings.json` (non-secret)

Single JSON object, pretty-printed, written atomically (temp + rename). Updated via `update_settings(patch)` with a typed patch (only known fields merged).

```jsonc
{
  "schema": 2,
  "theme": "system",                 // "system" | "light" | "dark"
  "autoPlay": true,
  "cleanMarkdown": true,             // strip markdown before speaking (05 §1)
  "activeVoice": { "provider": "edge", "model": null, "voiceId": "en-US-AriaNeural", "voiceName": "Aria" },
  "activePresetId": null,
  "style": "",                       // composer style text (when no preset)
  "proxy": { "mode": "system", "url": null },          // "system" | "manual" | "off"
  "providers": {
    "gemini": { "model": "gemini-3.8-flash-tts" },
    "openrouter": { "pinnedModel": null, "pinnedModelName": null, "pinnedAt": null },
    "openaiCompat": { "baseUrl": null, "model": null, "voice": "alloy", "format": "pcm", "speed": null },
    "elevenlabs": { "model": "eleven_multilingual_v2" },
    "cartesia": { "model": "sonic-2" }
  },
  "migration": { "v1DoneAt": null }
}
```

Rules:
- Unknown fields: serde with `#[serde(default)]` and `deny_unknown_fields` **off** → unknown keys are dropped. Schema bumps go through `schema` + `from_older()`.
- `activeVoice.provider`/`voiceId` are validated on startup against the registry: if the provider doesn't exist (e.g. removed) or voice is unknown (Edge catalog not yet loaded → defer), fall back to `edge` + the default Edge voice, or to a `voiceName` match if the catalog has it.
- **Window geometry is not in `settings.json`** — `tauri-plugin-window-state` owns size/position in its own file (ADR-029). Single owner, no duplicates.
- Defaults exactly as shown; a missing `settings.json` = defaults (first run).

---

## 4. Secrets (keychain)

- `keyring` crate, service name **`com.activebook.gotts`**, account names = provider ids:
  `gemini`, `openrouter`, `openai_compat`, `deepgram`, `elevenlabs`, `cartesia`, `fish`.
- API: `SecretStore::{get,set,delete,has}` — all sync (keyring is blocking; call from `spawn_blocking` in async paths), ≤ 100 ms.
- IPC exposes only `hasKey: bool` and `set_provider_key(key)` in (write-only). No command returns a key.
- Never log key values; `Secret` newtype hides `Debug`/`Display`/`Serialize`.
- macOS unsigned dev builds: Keychain may prompt per rebuilt binary (code signature changes). That's expected; use "Always Allow" or an ad-hoc signed dev build. (Note in `09-testing.md`.)
- If keychain errors (locked, denied) → `has_key=false`; Providers card shows `Keychain unavailable — key not saved` warning; generation → `E_MISSING_KEY`.

---

## 5. Voice & discovery caches

| File | Contents | TTL |
|---|---|---|
| `cache/voices/<provider>.json` | `{ "fetchedAt": ms, "voices": [ {id,name,lang,gender,tags} ] }` | edge 7 d · elevenlabs 7 d · deepgram 7 d · cartesia 7 d · fish 24 h |
| `cache/openrouter_free.json` | `{ "fetchedAt": ms, "free": [FreeModel…], "top5": [id…] }` — see `05` §8 | 24 h |

- Cache is read lazily; corruption → treat as missing (log warn, refetch).
- `refresh=true` bypasses TTL but still writes the cache on success.
- Writes are atomic (temp + rename), same shape as settings.

---

## 6. Legacy migration (v1 → v2), one-time

Source (read-only; never modified or deleted):

| OS | v1 dir |
|---|---|
| macOS | `~/Library/Application Support/GVoice/` |
| Windows | `%APPDATA%/GVoice/` |

Contents we care about: `settings.yaml` and `gvoice-output/*.wav` (ignore `gvoice-output2/`, caches, `blob_storage`, etc.).

### Trigger

At startup, after DB open: if `settings.migration.v1DoneAt == null` and the v1 dir exists → run migration in a background task (non-blocking; report via `library://changed`), then set `v1DoneAt`. Also manually re-runnable via `import_v1_legacy` (Settings → General → `Import v1 data…`) — idempotent.

### `settings.yaml` → settings + keychain

v1 file is flat `key: value` (parsed with `serde_yaml`-style parser or a 10-line line parser — tolerate missing file):

| v1 key | v2 destination | mapping |
|---|---|---|
| `apiKey` | keychain account `gemini` | only if keychain has no `gemini` entry and value non-empty and not `your_google_ai_api_key_here` |
| `speechStyle` | `settings.style` | if `settings.style` empty |
| `ttsEngine` | `settings.providers.gemini.model` | `gemini-2.5-flash-preview-tts` → `gemini-3.8-flash-lite-tts`; `gemini-3.1-flash-tts-preview` → `gemini-3.8-flash-lite-tts`; `gemini-2.5-pro-preview-tts` → `gemini-3.8-flash-tts`; unknown → `gemini-3.8-flash-tts` |
| `defaultVoice` | `settings.activeVoice` | `{ provider: "gemini", model: <mapped model>, voiceId: <voice>, voiceName: <voice> }` if voice non-empty and it's in the Gemini manifest; otherwise leave default Edge voice |

### `gvoice-output/*.wav` → `clips`

For each `*.wav` (sorted by name): if `legacy_import` already has a row for `'gvoice-output/<filename>'` → skip (idempotent). Dedup key lives in a small table added to schema v1:

```sql
CREATE TABLE legacy_import (
  source_name TEXT PRIMARY KEY,   -- 'gvoice-output/250901-221133_foo.wav'
  clip_id     TEXT NOT NULL,
  imported_at INTEGER NOT NULL
);
```

Steps per file:
1. `filename` regex `^(\d{6})-(\d{6})_(.+)\.wav$` → `YYMMDD`, `HHMMSS`, slug. Convert to local `created_at` ms (2-digit year → 2000+YY). If no match: `created_at = mtime`, slug = file stem.
2. `title` = slug: `_` → space, sentence case (`DeriveTitle` fallback), trim to 80 chars.
3. `text` = "" (v1 didn't store the text) — `chars` = 0, `source='import_v1'`, `provider='gemini'`, `model='legacy-v1'`, `voice_id=''`, `voice_name=null`.
4. Probe the WAV: `duration_ms`, `sample_rate`, `channels` (symphonia or a tiny WAV header parse), compute `peaks`. If the file is not parseable → skip + record in `ImportReport.errors`.
5. Copy file to `clips/<YYYY>/<MM>/<same name>` (v1 files are 24 kHz 16-bit mono WAV), `INSERT clips`, `INSERT legacy_import`.

After loop: `settings.migration.v1DoneAt = now`; save settings; emit `library://changed`.

`ImportReport { imported, skipped, errors: Vec<String> }` returned by the manual command; startup run logs it.

### Notes

- Old directory is left untouched. README/FAQ tells users they can delete `GVoice` folder after confirming the import.
- `data_dir` change means all paths differ — this is why the identifier is `com.activebook.gotts` (ADR-013).

---

## 7. Startup order (shell)

1. Resolve `AppPaths` (+ `GOTTS_DATA_DIR` override).
2. Init logging (`logs/gotts.log`).
3. Open DB → open/create files → `migrate()` → backup if needed.
4. Load `settings.json` (defaults if absent) → validate `activeVoice` best-effort.
5. Build `reqwest::Client` from `settings.proxy`.
6. Build `ProviderRegistry`, `VoicesCache`, `JobManager` → `AppService`.
7. Clean `cache/tmp/*` older than 24 h.
8. Spawn v1 migration if needed; spawn stale-voice preload for Edge (so first launch is instant).
9. Register commands/events, show window.

---

## 8. What we deliberately don't store

- ❌ API keys in settings/DB/logs (keychain only).
- ❌ The **output path** of files outside `app_data_dir` — clips always live under `clips/` (no user-chosen output dir in v2).
- ❌ Per-job history / failed-job records (only successful clips are rows).
- ❌ Job queue, play counts, "recently played" (P5+ maybe).
- ❌ Window geometry in `settings.json` (owned solely by `tauri-plugin-window-state`, ADR-029).
- ❌ Anything about the user (telemetry, device id, account).