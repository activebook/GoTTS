# 05 — Algorithms

Concrete, testable definitions for everything the engine computes. Every algorithm here gets fixture tests in `crates/gotts-core/tests/`.
Items are written as **spec + pseudocode + edge cases**; the Rust implementation should follow them literally unless an ADR says otherwise.

---

## 1. Text normalization — `text::normalize_for_tts(input, clean_markdown) -> Result<String, AppError>`

Order matters:

1. `\r\n` → `\n`, `\r` → `\n`.
2. If `clean_markdown == true` (default), apply these rules **in this order** (line-based where possible):
   | # | Rule | Example |
   |---|---|---|
   | 1 | fenced code blocks: drop the ``` / ~~~ fence lines, keep the inner text | ```` ```rust\nlet x=1;\n``` ```` → `let x=1;` |
   | 2 | inline code: `x` → `x` | `` `foo` `` → `foo` |
   | 3 | images: `![alt](url)` → `alt` | `![pic](http…)` → `pic` |
   | 4 | links: `[text](url)` → `text` | `[site](https://…)` → `site` |
   | 5 | headings: leading `#{1,6}\s+` removed | `## Title` → `Title` |
   | 6 | blockquotes: leading `>\s?` removed (repeat for `>>`) | `> quoted` → `quoted` |
   | 7 | list markers: leading `[-*+]\s+` or `\d+\.\s+` removed | `- item` → `item` |
   | 8 | emphasis markers: `**text**` → `text`; `*text*` → `text`; `__text__` → `text`; `_text_` → `text` **only** when both markers are adjacent to whitespace/punctuation/string-edge (never `snake_case`) | `**bold**` → `bold`; `_em_` → `em`; `foo_bar` stays |
   | 9 | horizontal rules: lines matching `^\s*[-*_]{3,}\s*$` → removed | `---` → `` |
3. **Never touch `<...>` angle-bracket tokens** (Gemini inline tags like `<sigh>`, `<short pause>` pass through verbatim).
4. Collapse runs of 3+ `\n` to `\n\n`; strip trailing spaces on each line; collapse runs of spaces/tabs within a line to one space.
5. `trim()`.
6. Validate: if empty → `AppError::empty_text()` (`E_EMPTY_TEXT`); if `chars().count() > 50_000` → `E_TEXT_TOO_LONG`.

Notes:
- Normalization applies to **every** provider (Gemini text is verbatim transcript — markdown symbols would otherwise be read aloud).
- The normalized text is what gets stored in `clips.text` and spoken.
- The composer's `cleanMarkdown` switch (Settings → General) controls step 2.

---

## 2. Chunk splitting — `text::split_chunks(text, max_chars) -> Vec<Chunk>`

```rust
pub struct Chunk { pub index: usize, pub text: String, pub char_start: usize, pub char_end: usize }
// char_start/char_end are char offsets into `text`
```

`max_chars` comes from `caps.max_chars` (Edge 3000, Gemini 4000, OpenRouter 4000, Deepgram 2000, default 4000). Clamp to `>= 500`.

**Algorithm**

1. `n = text.chars().count()`. If `n <= max_chars` → single chunk `[0, n)`.
2. **Sentence boundaries** — scan chars, emit a boundary after index `i` when:
   - `text[i]` ∈ `{'.', '!', '?', '。', '！', '？', '；', ';', '…'}` **and** the next non-`" ' ” ’ ) ] } 」 』 】` char is whitespace or end-of-string; **or**
   - `text[i]` is `\n` (boundary at the newline; a `\n\n` paragraph break counts as a **strong** boundary and is preferred when deciding a cut).
   Produces non-overlapping spans covering the whole text.
3. **Greedy pack** (strong boundaries preferred):
   ```
   out = []
   cur = None
   for span in spans:
       if span.chars > max_chars:                 // single sentence longer than the limit
           flush(cur); cur = None
           for piece in split_long(span, max_chars): out.push(piece)
           continue
       if cur is None: cur = span
       elif cur.start..span.end ≤ max_chars: cur.end = span.end
       else: out.push(cur); cur = span
   flush(cur)
   ```
   Paragraph breaks (strong boundaries) only affect *where* `span` ends — the packer may still cross a single `\n`.
4. **`split_long(span, max_chars)`** — hard split an oversized sentence:
   - find the last whitespace (`' '`, `'\t'`, `'\n'`) within `[start, start+max_chars]`; if found at position `p > start + max_chars/3` → cut after it;
   - else cut at char offset `start + max_chars` (never inside a UTF-8 code point — char offsets are safe by construction);
   - repeat on the remainder; the final piece may be short.
5. Trim each chunk's text (`text.trim()`), keep `char_start/char_end` pointing at the trimmed slice.
6. Invariants (assert in tests):
   - concatenating chunks' `text` with single spaces approximately reproduces the input (whitespace may collapse at seams);
   - every chunk `.chars().count() <= max_chars`;
   - chunks non-empty; `char_end > char_start`;
   - `chunks.len() == 1` iff `n <= max_chars`.

`chars_total` for progress = `sum(chunk.text.chars().count())` (or `n` — use `n_trimmed = sum`, consistent across progress events).

**Worked example**: normalized text 7,410 chars; `max_chars = 3000` → sentences packed: chunk1 2,960 chars, chunk2 2,985, chunk3 1,465 → 3 requests.

**IPC**: `count_chunks(text, provider) -> { chunks: usize, chars: number, limit: number }` — the composer's `312 chars · 1 request` hint calls this (debounced 200 ms), so TS never re-implements the algorithm.

---

## 3. Job state machine (`engine::job`)

```
PREPARING  (0–2%)
  validate text (already normalized by caller), resolve provider & voice, read caps
  chunks = split_chunks(text, caps.max_chars)
  chars_total = Σ chunk.text.chars()
SYNTHESIZING  (2–92%, proportional to chars)
  for (i, chunk) in chunks:
      cancel check
      pacer.wait(provider, min_interval_ms)
      retry::run(provider.synthesize(ctx, ChunkRequest{…}, sink))
        sink.on Audio(bytes)     -> assembler.push(bytes)
        sink.on Meta(encoding)   -> assembler.set_encoding(enc)  // first chunk wins; mismatch = E_UPSTREAM
        sink.on Boundary(b)      -> boundaries.push(b)            // kept in memory only (v2)
      chars_done += chunk.text.chars().count()
      emit Progress { phase: synthesizing, charsDone, charsTotal, chunkIndex: i+1, chunkTotal, percent: 2 + 90*charsDone/charsTotal }
ASSEMBLING  (92–96%)
  assembler.finalize(tmp.part)          // WAV header or MP3 finalize — §4
FINALIZING  (96–100%)
  probe sample_rate/channels/duration   // §4
  peaks = compute_peaks(...)            // §5
  title = derive_title(text); filename = build_filename(...)   // §11
  rename tmp.part -> clips/YYYY/MM/<filename>
  insert clips row (ULID id)
  emit job://done { clip }
DONE

Any step Err  -> delete tmp.part -> emit job://error { error }
Any cancel     -> delete tmp.part -> emit job://cancelled { }
```

Rules:
- Cancellation is checked at every await boundary (chunk loop, pacer sleep, retry backoff, around provider await by dropping the request future).
- The provider/voice/model/style/speed are **snapshotted** into the job at start.
- A failed chunk is retried alone (previous chunks are not re-synthesized).
- `percent` is computed only in the engine (single source of truth).
- One active job at a time; `synthesize` returns `E_BUSY` if occupied.

---

## 4. Audio assembly & containers (`engine::assemble`, `audio::wav`)

`ChunkEncoding` (from `Meta`) decides the assembler:

### 4.1 `Pcm16 { sample_rate, channels }` → `.wav`

- On first `Audio` event: open `cache/tmp/<job>.part`, write **44 zero bytes** (placeholder header), remember `data_len = 0`.
- For each `Audio` chunk: append bytes; `data_len += len`.
- `finalize()`: seek 0; write canonical RIFF header:

  | offset | size | field | value |
  |---|---|---|---|
  | 0 | 4 | ChunkID | `RIFF` |
  | 4 | 4 | ChunkSize | `36 + data_len` (u32 LE) |
  | 8 | 4 | Format | `WAVE` |
  | 12 | 4 | Subchunk1ID | `fmt ` |
  | 16 | 4 | Subchunk1Size | `16` |
  | 20 | 2 | AudioFormat | `1` (PCM) |
  | 22 | 2 | NumChannels | `channels` |
  | 24 | 4 | SampleRate | `sample_rate` |
  | 28 | 4 | ByteRate | `sample_rate * channels * 2` |
  | 32 | 2 | BlockAlign | `channels * 2` |
  | 34 | 2 | BitsPerSample | `16` |
  | 36 | 4 | Subchunk2ID | `data` |
  | 40 | 4 | Subchunk2Size | `data_len` (u32 LE; if `data_len > 4 GiB` → error — never happens) |
  | 44 | … | data | (already written) |

- `data_len == 0` → `E_UPSTREAM("empty audio")`.
- Duration: `data_len * 1000 / (sample_rate * channels * 2)` ms.

### 4.2 `Mp3` → `.mp3`

- Start file at first `Audio`; append all subsequent bytes verbatim.
- Defensive: if chunk N>1 starts with an `ID3` header (`49 44 33`), skip that ID3 tag (parse its 10-byte synchsafe size) before appending — Edge never sends ID3; other mp3 providers might. Concatenated MPEG frames without ID3 play fine in WKWebView/WebView2 and symphonia.
- `finalize()`: just close. `data_len == 0` → error.
- Duration: **symphonia** probe → `n_frames * 1000 / sample_rate`; on probe failure fallback `data_len * 8 / bitrate_bps * 1000` (Edge `audio-24khz-48kbitrate-mono-mp3` → 48 000 bps) and flag `durationEstimated` (log only).
- `sample_rate` from the mp3 stream (24000), channels 1.

### 4.3 Mixed chunk encodings

If chunk 2 reports a different encoding than chunk 1 → abort `E_UPSTREAM("inconsistent audio format from provider")`. Never silently mix.

### 4.4 Why not re-encode

Pass-through preserves provider quality and avoids shipping an encoder. The only "format work" we do is prepending a 44-byte WAV header to raw PCM and (defensively) skipping duplicate ID3 tags. No MP3 encoding, no loudness normalization, no ffmpeg.

---

## 5. Waveform peaks (`audio::peaks`) — 96 bytes

Stored in `clips.peaks` as a 96-byte BLOB (values 0–100), rendered by the player as 96 bars.

```
B = 96
for PCM s16le:  frames = data_len / (2 * channels)
for MP3:        decode to f32 mono via symphonia (streaming), N = total frames
bucket_size = max(1, N / B)
rms[b] = sqrt( mean over frames in bucket b of (sample_f32)^2 )    // mono mix: avg channels
max_rms = max(rms); if max_rms == 0 -> peaks = [0; 96]
peaks[b] = round(100 * rms[b] / max_rms) as u8
```

- PCM path reads the file back in `spawn_blocking` (simple, bounded memory: one bucket at a time).
- MP3 path streams decoded frames; accumulator per bucket; do not buffer the whole PCM.
- Deterministic; a test fixture asserts exact buckets for a synthetic sine wave.
- Failure to decode (corrupt mp3): peaks = NULL; UI draws a flat placeholder.

---

## 6. Boundary timings (Edge only, P2 emits / P4 consumes)

- Edge `audio.metadata` frames → `SynthEvent::Boundary { text, offset_ms: Offset/10_000, duration_ms: Duration/10_000, kind }`.
- The engine collects them per job but **does not persist** them in v2. Reserved for read-along highlighting later.
- Do not let boundary processing slow the audio path: parse metadata frames after pushing audio bytes.

---

## 7. Per-provider text transforms

| Provider | Transform before sending |
|---|---|
| Edge | XML-escape `& < > " '` → `&amp; &lt; &gt; &quot; &apos;` inside the SSML `<prosody>` text |
| Gemini | none (verbatim; `<sigh>` tags must survive) |
| OpenRouter / OpenAI-compat / Deepgram / ElevenLabs / Cartesia / Fish | none (JSON string via serde) |

---

## 8. OpenRouter "top 5 free TTS models right now" (`providers::openrouter::free_models`)

```ts
type FreeModel = { id: string; name: string; created: number; voices: string[] }
type FreeModelsResult = {
  models: FreeModel[];           // ≤ 5, newest first
  freeTotal: number;             // how many free speech models exist in total
  fetchedAt: number;             // unix ms of the snapshot
  stale: boolean;                // served from cache after a failed refresh, or cache older than 24h
  pinned: { id: string; name: string; state: 'free' | 'no-longer-free' | 'unknown' } | null;
  error?: string;
}
```

### 8.1 Fetch

```
GET https://openrouter.ai/api/v1/models?output_modalities=speech
Authorization: Bearer <key>   (if a key is set; endpoint is public)
timeout: 15 s
```

Response item fields used: `id`, `name`, `created` (unix seconds), `pricing` (object of string/number), `supported_voices` (string[]).

### 8.2 `is_free(m)`

```
pricing exists && is an object &&
    for every value v in pricing.values():
        v is null  -> ignore
        parse v as f64 == 0.0   (must hold for ALL convertible values)
&& supported_voices is a non-empty array
&& id is non-empty
```
(So a model priced 0 for prompt/completion but nonzero for anything else is **not** free.)

> **As built (P4):** the implementation is **stricter** than the formula above — a pricing value that is present but *not* numeric (e.g. `"unknown"`) also makes the model **not free** (it is not "ignored"). Rationale: a model whose price we cannot parse must not be advertised as free. Covered by `acme/weird-pricing` in the fixture.

### 8.3 Rank & take 5

```
pricing is a non-empty object (a missing/empty pricing object is not free)
free = data.filter(is_free)
dedupe by id (first wins)
free.sort(by created DESC, then id ASC)
top5 = free.take(5)
```
> **Never hardcode model ids anywhere.** The list is the source of truth; the UI only displays what the API returned.

### 8.4 Cache & freshness

- File `cache/openrouter_free.json`:
  ```json
  { "fetchedAt": 1766…, "free": [FreeModel…], "top5": ["id", …] }
  ```
- TTL **24 h**. `openrouter_free_models(forceRefresh)`:
  1. load cache;
  2. if `!forceRefresh && cache fresh` → return from cache (`stale:false`);
  3. else fetch:
     - success → write cache, return (`stale:false`);
     - failure → if cache exists → return cache with `stale:true, error:<mapped message>`; else return `Err(AppError)` (UI: `Couldn't load free models: …` + `Retry`).
- Errors: 401/403 → `E_AUTH`; timeout/network → `E_NETWORK`; 5xx → `E_UPSTREAM`.

### 8.5 Pinned model

- State lives in `settings.json` → `providers.openrouter.pinnedModel` (+ `pinnedModelName`, `pinnedAt`).
- On every result:
  - no pin → `pinned = null`;
  - pin ∈ `free` → `state: 'free'`;
  - pin ∉ `free` (and fetch succeeded) → `state: 'no-longer-free'` (name from settings);
  - fetch failed (stale cache) and pin ∉ cache.free → `state: 'unknown'`.
- The UI keeps showing the pinned row at the top (with a warn dot for `no-longer-free`, button `Pick another`). **Never auto-delete the user's pin.**
- `openrouter_pin_model(modelId)`: writes settings (`pinnedModel`, `pinnedModelName` from the cached top5/`free` list, `pinnedAt=now`) → returns fresh `FreeModelsResult`.

> **As built (P4):** the command (a) first calls `openrouter_free_models(false)` so a snapshot exists, (b) rejects an id that is not in `cache.free` with `Unsupported` **without touching the existing pin**, (c) also writes `activeVoice = { provider: "openrouter", model: id, voiceId/voiceName: first supported voice }` and clears the `openrouter` voice cache — the UI does not need a second settings call. `FreeModelsResult.freeTotal` = number of **all** free models (not just the 5 returned in `models`); the panel prints `Showing 5 of N free models` when `N > 5`. Live data on 2026-12-24 had only **1** free speech model, so every view must tolerate 0/1/5 rows.

### 8.6 Synthesis with a pinned model

- `SynthArgs.model` = the pinned id (or the one the user clicked `Use` on). The adapter sends it as `model` in `/audio/speech`.
- Voice: first `supported_voices` entry of that model unless user picked another voice from its list (voices are per-model!).
- If a synthesis returns 400 `"Model … does not exist"` → surface `E_INVALID_VOICE`/`E_UPSTREAM` with detail; suggest refreshing the list (banner message includes "the free model list may have changed — Refresh in Providers").

### 8.7 Fixture tests (no network in CI)

- `tests/fixtures/openrouter/models_speech_sample.json` — trimmed real payload with: 5 free + 3 paid + 1 free-without-voices + 1 all-zero-but-non-numeric.
- Assert: filtered count, ordering (created desc/id asc), top5 ids, pinned states for each case, stale-on-error behavior (inject a mock transport failure).

---

## 9. Retry & backoff (`engine::retry`)

```
attempt = 1
loop {
    match call().await {
        Ok(v) => return Ok(v),
        Err(e) if retryable(&e) && attempt < 3 => {
            let backoff = min(8_000 ms, 400 ms * 2^(attempt-1)) + jitter(0..200 ms);
            let delay = match e { RateLimited{retry_after_ms: Some(r)} => max(backoff, r), _ => backoff };
            sleep_cancel_aware(delay, token)?
            attempt += 1;
        }
        Err(e) => return Err(e),
    }
}
```

`retryable(e)`: `Network`, `Timeout`, `Upstream{status≥500}`, `RateLimited`, Edge abnormal-close.
**Not** retryable: `Auth`, `Quota`, `MissingKey`, `InvalidVoice`, `Unsupported`, `Cancelled`, HTTP 400/404/422.
- Max 3 attempts per chunk; jitter avoids thundering herd.
- If the final error is `RateLimited` and `retry_after_ms` is large (> 60 s) → do not sleep; return immediately (UI shows "try again in n s").
- Sleeps are cancel-aware (`tokio::select!` with the job token).

---

## 10. Per-provider pacer (`engine::pacer`)

| provider | min_interval_ms |
|---|---|
| edge | 0 |
| gemini | 0 |
| openrouter | 1000 |
| openai_compat | 0 |
| deepgram | 0 |
| elevenlabs | 250 |
| cartesia | 200 |
| fish | 250 |

```
wait(provider):
  if interval == 0: mark now; return
  let earliest = last[provider] + interval
  if now < earliest: sleep_cancel_aware(earliest - now)
  last[provider] = Instant::now()     // set when the request is about to start
```
Trade-off: quick free-tier 429s may still happen → retry handles them; the pacer keeps us polite by default.

---

## 11. Title, slug, filename (`text::title`)

### `derive_title(text) -> String`
1. Collapse whitespace to single spaces, trim.
2. Cut at the first sentence end (`[.!?。！？…]`) if that leaves ≥ 10 chars; else keep going.
3. Limit: 60 chars (CJK: 24 chars) — cut at a word boundary (Latin) / char boundary (CJK) and append `…` if truncated.
4. Strip trailing punctuation `.,;:!?，。；：！？` and whitespace.
5. Empty → `Untitled`.

Example: `"Building better habits takes time. Here's how…"` → `Building better habits takes time`.

### `slugify(text) -> String`
1. Lowercase (Unicode-aware).
2. Every char that is not `Alphabetic | Number` → `-`; collapse `-` runs; trim `-`.
3. Truncate to 40 chars at a char boundary; trim trailing `-`.
4. Empty → `clip`.

### `build_filename(text_or_title, created_local, ext) -> String`
```
{YYYYMMDD}-{HHMMSS}_{slug}.{ext}
if exists: try {slug}-2, -3, …
```
- `created_local` = completion time in the local timezone.
- Path: `clips/{YYYY}/{MM}/{filename}` (`rel_path` stored in DB).

---

## 12. Library search query building (`store::db::query_clips`)

```
q = query.trim()
if q.is_empty(): WHERE 1=1
elif q.chars().count() < 3:
    WHERE title LIKE '%' || escape_like(q) || '%' ESCAPE '\'        -- escape \, %, _
else:
    terms = q.split_whitespace().map(|t| format!("\"{}\"", t.replace('"', "\"\"")))
    WHERE id IN (SELECT rowid FROM clips_fts WHERE clips_fts MATCH ?)  -- terms joined by space (implicit AND)
```
- Trigram tokenizer: substring match works for Latin and CJK (≥ 3 code points).
- Provider filter: `AND provider = ?` combined with AND.
- Order: `created_at DESC, id DESC`. Pagination `LIMIT ? OFFSET ?` with limit+1 probe for `nextOffset`.
- Total: same WHERE with `COUNT(*)` (cheap for ≤ tens of thousands of rows).
- Escaping: `%`, `_`, `\` in LIKE fallback; FTS: double `"` only.

---

## 13. Voice picker ordering & search (frontend, `VoicePicker.svelte`)

The picker is two-level: level 1 is the provider column, level 2 is the selected provider's voices (`docs/01` §4 is the UX contract). Matching algorithm as built:

- **Providers**: every entry in `app.providers`, store order (`edge` → `gemini` → `openrouter` → `openai_compat`). Search never hides a provider — the tab keeps its position and swaps its count for the hit count (dim `0` on no hits). A locked provider (`needsKey && !hasKey`) shows a lock instead of a count and contributes 0 rows.
- **Tokens**: `query.toLowerCase().split(/\s+/).filter(Boolean)`; a voice matches when **every** token is a substring of its haystack: `name + id + lang + gender + tags + provider name` (lowercased).
- **Rank** (only while searching; stable sort, ties keep catalog order):
  ```
  score = 0  name or id starts with the first token
        = 1  any word of name starts with the first token
        = 2  otherwise (substring hit somewhere in the haystack)
  ```
- **Cap**: the detail pane renders at most `DETAIL_CAP = 60` voice rows. Counts in the tab and the pane header are uncapped matches; a truncated list ends with `Showing 60 of N — keep typing to narrow`.
- **Search is global in effect**: when the query is non-empty and the active provider has 0 hits (voices + OpenRouter model rows) while another provider has ≥ 1, `activeId` follows the first provider with hits. Clearing the query keeps the provider the search landed on.
- **Cursor**: reset to 0 when the provider or query changes; clamped to the last row when results shrink; seeded once (first load) to the row whose voice is the active voice.
- No diacritics folding, no locale-based ordering (previous spec claimed both — the code never did them; don't document what doesn't exist).

---

## 14. Voice preview (`preview_voice`)

- Text: `format!("Hi, this is {}.", voice.name)` (fallback `Hi, this is your voice.` if name empty).
- Runs the same engine path **without** DB/tmp-file persistence: bytes collected in memory, returned as base64 `{ audioBase64, format }` (≈ 20–80 KB).
- 12 s timeout, no retry beyond 1, single chunk, not counted as a job (separate `preview_lock` per voice; clicking again cancels).
- Frontend caches per `provider:model:voice` in memory for the session; plays via `new Audio(URL.createObjectURL(blob))`; stops when another preview starts.
- Failure → row shows `Preview unavailable` tooltip with mapped message; never a global banner.

---

## 15. Startup maintenance

- `cache/tmp/*` older than 24 h → delete at startup.
- `clips/` orphan files (not referenced by any row): not deleted automatically (safety); logged at info.
- `clips` rows with `missing` file → flagged in DTO, UI shows disabled row.
- DB migration backup: when `user_version > 0` and < target, copy `gotts.db` → `gotts.db.bak-v{old}` first.

---

## 16. Pure functions that MUST have unit tests

| Function | Tests |
|---|---|
| `normalize_for_tts` | markdown table rows, `snake_case` untouched, `<sigh>` preserved, empty → error, >50k → error |
| `split_chunks` | 1 chunk; exact-limit boundary; sentence packing; oversized sentence hard split; CJK no-space text; char-boundary safety; invariants |
| `derive_title` / `slugify` / `build_filename` | English, CJK, punctuation-only, very long, collision suffix |
| WAV header writer | byte-for-byte against a known-good 1 s sine wav; duration math |
| `compute_peaks` | synthetic sine (exact buckets), silence → zeros, mp3 fixture vs pcm fixture lengths |
| `is_free` + `rank_top5` + pinned states | fixture JSON (8.7) |
| `retryable` mapping + backoff schedule | table test incl. `Retry-After` |
| search query builder | <3 chars, quotes in query, CJK, provider filter |
| v1 filename parser | `250901-221133_foo_bar.wav`, no-match fallback |