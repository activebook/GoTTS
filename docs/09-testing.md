# 09 — Testing & QA

Testing follows the architecture: **pure logic in `gotts-core` is unit/fixture-tested without network or Tauri**; the Tauri shell is thin and verified manually; provider APIs are verified by *fixture* tests in CI and *live probe* scripts by a human before each provider phase.

No network in CI. No Tauri/Node needed for `cargo test -p gotts-core`.

---

## 1. Test layers

| Layer | Where | Runs in CI | Network |
|---|---|---|---|
| Unit (pure functions) | `crates/gotts-core/src/**` `#[cfg(test)]` | ✅ | no |
| Fixture/contract (parse recorded provider responses) | `crates/gotts-core/tests/*.rs` + `tests/fixtures/` | ✅ | no |
| Mock-transport integration (engine job over a fake `TtsProvider`) | `crates/gotts-core/tests/engine.rs` | ✅ | no |
| Store tests (temp dir SQLite) | `crates/gotts-core/tests/store.rs` (`tempfile`) | ✅ | no |
| Live probes | `#[ignore]` tests + `scripts/probe_*.sh` | ❌ (manual) | yes (real keys from env) |
| Frontend type check | `svelte-check` + `tsc --noEmit` | ✅ | — |
| Frontend unit (pure TS: voice sorting/search, formatting) | `vitest` optional — only for `lib/util/*` | ✅ (if added) | no |
| End-to-end (desktop) | manual checklist §6 | ❌ | yes |

---

## 2. Fixtures (`crates/gotts-core/tests/fixtures/<provider>/`)

Recorded once with the probe scripts, trimmed to a few KB, committed. They are **the contract** — when a provider changes its API, a fixture diff tells us before users do.

| Folder | Files | What is asserted |
|---|---|---|
| `edge/` | `voices_list.json` (trimmed 10 voices), `ws_frames.bin` (recorded text+binary frames of one short synth incl. `audio.metadata` + `turn.end`), `ssml_request.expected.txt` | frame parser emits Msg(Meta/Audio×n/Boundary×n/End); SSML builder escapes `&<>'"` and maps speed/pitch |
| `gemini/` | `interactions_stream.sse` (3–4 `step.delta` audio events + final `model_output` with full audio), `interactions_unary.json`, `voices.json` (the 30), `error_429.json` | stream parser yields exactly the delta audio (final block ignored); unary fallback yields last audio block; response_format body matches `03 §5.2`; base64 decodes to PCM |
| `openrouter/` | `models_speech_sample.json` (8–12 models: 5 free, 3 paid, 1 free-no-voices, 1 zero-but-string), `speech_pcm.headers` + `speech_pcm.bin`, `error_402.json` | `is_free`, rank/top-5, pinned states; `Content-Type: audio/pcm;rate=24000;channels=1` → Pcm16 24k/1; `audio/mpeg` → Mp3; wav stripping |
| `deepgram/` | `speak.bin` (16-bit 24k), `models.json` | `Pcm16 24k/1`, voice mapping |
| `elevenlabs/` | `voices.json`, `tts_pcm.bin` | voice mapping from labels; pcm_24000 |
| `cartesia/` | `voices.json`, `tts_raw.bin` | request body `output_format` raw/pcm_s16le/24000 |
| `fish/` | `models.json`, `tts.bin` | voice mapping |
| `legacy/` | `settings.yaml` (sanitized), `250901-221133_deficit_populism_doom_loop.wav` (tiny fake wav), `250901-221133_foo.wav` | parser + filename regex + import mapping |

Fixture test style: `#[test]` calls the *same* parser function the adapter uses (`parse_models(&bytes)`, `parse_sse(&str)`, `parse_ws_frame(&[u8])`) — no duplicated parsing logic in tests. HTTP adapters take a `reqwest::Client` so a `wiremock`/`httpmock` server can serve fixtures in a mock-transport test for status-code mapping (401/402/429/500).

---

## 3. Core unit-test matrix (see `05 §16` for the list of functions)

| Area | Must-have cases |
|---|---|
| `normalize_for_tts` | markdown table (code fence, inline code, link, heading, quote, list, `**bold**`, `_em_`, `---`); `snake_case` untouched; `<sigh>` preserved; `clean_markdown=false` leaves markdown; empty → `E_EMPTY_TEXT`; 50 001 chars → `E_TEXT_TOO_LONG`; `\r\n` |
| `split_chunks` | text ≤ limit → 1 chunk; exactly limit; 2-sentence pack; sentence > limit hard split at whitespace; CJK no-space hard split at char boundary; 3+ paragraph breaks; invariants (≤ limit, non-empty, ordered, covers text); `count_chunks` matches `split_chunks().len()` |
| `derive_title` / `slugify` / `build_filename` | English sentence; CJK; 200-char text; punctuation-only → `Untitled`/`clip`; collision → `-2`; local time formatting; 40-char slug cut on char boundary |
| WAV writer | 0.1 s and 1 s sine PCM: header fields exact (RIFF size, byte rate, block align), `data_len` even, duration ms; zero-length data → error |
| `compute_peaks` | 96 values always; silence → all zeros; loudest bucket == 100; PCM vs MP3 fixture similar shape; short clip (< 96 frames) → bucket_size 1, remaining buckets 0 |
| mp3 duration | fixture → expected ms ± 1 frame; corrupt file → fallback estimate |
| `retry` | table: retryable kinds × attempts; backoff values 400/800; `Retry-After: 2` honored; `> 60 s` no sleep; cancel during sleep → `Cancelled` |
| `pacer` | interval 0 passes immediately; 1000 ms waits ≥ 1000 between starts; per-provider isolation |
| `is_free`/rank/pin (`05 §8`) | fixture sample; pinned ∈ free / ∉ free (no-longer-free) / fetch failed (unknown); fewer than 5; zero free → empty |
| search builder | `<3` chars LIKE with `%_\` escaped; FTS multi-term quoted; `a"b` doubled; CJK 3 chars matches via trigram; provider filter |
| error mapping | `ProviderError` → `AppError` table (`03 §1`), incl. HTTP 402→Quota, 429→RateLimit w/ retry_after, 5xx→Upstream retryable |
| legacy filename | regex match `250901-221133_foo_bar.wav` → 2025-09-01 22:11:33 local; non-match → mtime fallback |

---

## 4. Mock-transport engine test (`tests/engine.rs`)

A `FakeProvider` (in `tests/support/`) implements `TtsProvider` with scripted behaviour; the engine + assembler + store run for real against a `tempfile::tempdir()`:

1. **Happy path PCM**: 3 chunks → WAV exists, `clips` row correct (provider, model, chars, duration, peaks 96 bytes, rel_path pattern `YYYY/MM/…wav`), events sequence `preparing → progress* → assembling → finalizing → done`, `charsDone == charsTotal`.
2. **Happy path MP3**: assembler writes mp3; extension `.mp3`; duration via symphonia.
3. **Mixed encoding**: chunk 2 reports Mp3 after Pcm16 → `E_UPSTREAM`, tmp removed, no row.
4. **Cancel mid-chunk**: token cancelled after progress #1 → `job://cancelled`, tmp removed, no row, `JobManager` free for a new job.
5. **Busy**: second `synthesize` while running → `E_BUSY`.
6. **Retry**: provider fails `Network` twice then succeeds → 3 calls, done; fails `Auth` → 1 call, error propagated.
7. **Inconsistent chunk**: provider returns empty audio on chunk 2 → error, no row.
8. **Atomic rename**: existing filename → `-2` suffix, no overwrite.
9. **Startup cleanup**: stale `.part` in `cache/tmp` older than 24 h removed.
10. **Limits**: text > 50 000 → `E_TEXT_TOO_LONG`; empty → `E_EMPTY_TEXT`.

Store tests: insert/list pagination (60 rows, limit 50 → 50 + nextOffset), FTS search (English word, CJK 3 chars, substring), rename updates FTS, delete removes row + FTS, presets CRUD + seed-on-schema-create (never re-seeded on reopen), migrations idempotent (open twice → user_version unchanged), v1-import idempotency (run twice → same count, `legacy_import` rows).

---

## 5. Live probes (manual, before implementing/updating an adapter)

Each `scripts/probe_<id>.sh` prints a short summary (status, content-type, bytes, first bytes hex, voices count). Keys from env, never from keychain.

| Provider | Probe checks |
|---|---|
| edge | voices/list HTTP 200 & count; a 1-sentence synth via `cargo test -p gotts-core live_edge -- --ignored`; timing; `Sec-MS-GEC` acceptance |
| gemini | `interactions` with `stream:true` → count `step.delta` audio events, total bytes ≈ expected; `stream:false` JSON path; 400 on bogus voice |
| openrouter | `/models?output_modalities=speech` free count & top 5 ids; `/audio/speech` headers (`content-type`, `x-generation-id`) with `response_format: pcm`; 402/429 shapes |
| deepgram | `/v1/speak` linear16 bytes; `/v1/models` aura-2 entries |
| elevenlabs | `/v1/voices` count; `/text-to-speech/{id}?output_format=pcm_24000` bytes |
| cartesia | `/tts/bytes` raw pcm; `/voices` page |
| fish | `/v1/tts` with `format: pcm`; `/model?type=tts` items |

Rules: a probe run that differs from the docs → update `03-providers.md` + fixtures in the same PR as the adapter change.

---

## 6. Manual QA checklist (run on the real app before each release)

Use `GOTTS_DATA_DIR=/tmp/gotts-qa` for a clean profile.

**First launch (macOS, Intel)**
- [ ] Window 1100×720, overlay title bar, drag region works.
- [ ] **Real window only (the browser mock draws no traffic lights):** traffic lights (x 18–84) must not touch app chrome — library rail brand glyph starts at x = 96 (12 px gap), Settings back chevron at x ≥ 96 (icon only, no text); the `Settings` title is visually centred over the window; nothing else in the top 56 px left of x = 96. **Vertically the traffic-light box centre must sit on the 56 px header midline (y = 28, ±1 px)** — brand row, back chevron and title share it (lights y 22–34). Measure on a **screen-region** capture: read the window's AX position, then `screencapture -x -R "x,y,1018,717" out.png` and scan pixels — do not eyeball, and do **not** use `screencapture -l <windowId>` for geometry (it draws the lights ~9 px off: x 9–68 / y 9–22 → false readings).
- [ ] **Platform labels (macOS):** Generate shows `⌘↵`; the composer's palette button shows `⌘⇧K` (the command palette's real chord — `⌘K` opens the voice picker); rail search shows `⌘F`; footer link and clip menu say `Reveal in Finder`. In devtools `document.documentElement.dataset.platform === 'macos'`.
- [ ] **Linux real window (the browser mock has no OS chrome):** build and run the real Linux app on the VM (`pnpm tauri build --debug --no-bundle`, run under the X display with `GOTTS_DATA_DIR` set to a temp profile, `WEBKIT_DISABLE_COMPOSITING_MODE=1 WEBKIT_DISABLE_SANDBOX_THIS_IS_DANGEROUS=1`). Capture `import -window root`, crop to the window frame (`xwininfo -id <client> -tree` → parent frame abs x/y/w/h). Expect: native WM title bar with title `GoTTS` above the 56 px header; theme follows the system (light on the VM display); `<html data-platform="linux">` → rail brand glyph starts at x ≈ 12 (aligned with the search box left edge), Settings back chevron ink at x ≈ 16 — **no 96 px hole**; every shortcut label is `Ctrl…` (`Ctrl+F`, `Ctrl+Shift+K`, `Ctrl+Enter`, `Ctrl+Backspace`, `Ctrl+,`) and stays on one line in the chips — the Shortcuts table's widest row, `Ctrl+F / Ctrl+2`, must not wrap inside its pill; footer reads `Open Folder`, clip menu `Show in Folder`. `Ctrl+,` opens Settings (handler is `metaKey || ctrlKey`). System proxy: `cargo test -p gotts-core` covers the GNOME/KDE parsers (`gnome_gsettings_output_is_parsed`, `kioslaverc_is_parsed`); on a desktop with a manual GNOME proxy, `Proxy: System` must route HTTP provider calls through it (log line or `ss -tnp` to the proxy port), and Edge's WS path uses the same URL.
- [ ] Empty library shows empty state; default voice pill = `Aria — Edge TTS · FREE · no key` (voices fetched or cached).
- [ ] Cold start (log line) ≤ 1.5 s; idle RSS ≤ 120 MB.

**Keyless Edge flow**
- [ ] Paste 1 paragraph → `Generate ⌘↵` → progress begins ≤ 100 ms → done → auto-plays; clip appears at top of rail with `EDGE · FREE` badge; file `clips/YYYY/MM/…mp3`.
- [ ] Long text (~9 000 chars, 3 chunks) → 3 progress updates; single `.mp3` result; duration sane; waveform drawn.
- [ ] Stop (button/Esc) during synthesis → `cancelled` toast; no clip row; no `.part` left after next start.
- [ ] Speed 1.5× → SSML rate `+50%` (check logs) and playback speed control independent.
- [ ] `cleanMarkdown` on → markdown symbols not spoken; off → spoken.
- [ ] Airplane mode / proxy off: Edge fails with `E_NETWORK` banner + Retry; app stays responsive.

**Gemini**
- [ ] No key → selecting Gemini voice shows Missing-key state → banner action opens Providers.
- [ ] Bad key in Providers → Save & test → `E_AUTH` inline error; Clear removes keychain entry.
- [ ] Good key → Test ok; generate → `.wav`, 24 kHz, duration matches, style prompt applied when non-empty.
- [ ] Model switch (flash ↔ flash-lite) reflected in pill & clip row.
- [ ] 429 → banner "Rate limited…" with Retry; does not retry forever.

**OpenRouter (P4)**
- [ ] Providers page shows Top 5 panel: loading → rows with `Use`; `Refresh` updates timestamp; disable network before Refresh → stale banner + list still visible.
- [ ] `Use` a model → pill shows it; voice picker lists its `supported_voices`; generate works (`.wav`).
- [ ] Pin a model then simulate it vanishing (edit cache or use a paid slug) → `no longer free` warn, pin kept, `Pick another`.
- [ ] No key → panel shows "Add your key" state, not an error.

**Library & player**
- [ ] Search filters by title/text (English + Chinese); clear search restores; provider chips filter with counts.
- [ ] Rename (context menu, double-click?) → rail + player update, persists after restart, search finds new title.
- [ ] Delete → toast, file gone from disk, selection moves sensibly (next clip or empty).
- [ ] Reveal → Finder selects the file; Open folder → `clips/`.
- [ ] Player: play/pause, click waveform seeks, speed cycles, Space/←/→ keys, switching clips stops previous audio.
- [ ] `⌘⌫` removes composer text; draft survives window resize.

**Voice picker (two-level: provider → voice)**
- [ ] Opens from pill; search focused; Esc closes; outside click closes; focus returns to pill.
- [ ] Left column lists all four providers with counts (lock glyph instead of a count for a key-required provider without a key); Edge preselected when the active voice is Edge's (accent dot on the holder).
- [ ] Click a provider tab → right pane switches, header shows name + tier tag + `N voices`, search placeholder becomes `Search <Provider> voices…`, caret is in the search field.
- [ ] Search narrows the active provider's rows and swaps its tab count for hits; typing `kore` from Edge jumps to Gemini (1 match); a no-match query shows `No voices match that search` and every tab shows a dim `0`.
- [ ] Keyboard: ↑↓ moves voices; Tab reaches the active provider tab; ↑↓/Home/End switch provider; Enter (or →) returns to search; ↵ selects; preview ▶ appears on hover/cursor only and plays ~1 s.
- [ ] OpenRouter detail: pinned model's voices first, `OTHER FREE MODELS` rows pin in place (count and rows update, popover stays open), `Refresh` reloads, `updated <rel>` is on the sub-line; locked pane shows `Open Providers`.
- [ ] Empty/loading/error panes: skeletons while loading with no rows, `Couldn’t load voices` + `Retry` on error, `No voices available yet.` when a catalog is truly empty.
- [ ] 960 px window: 600 px panel fits on screen (276–876 at 960), provider names not clipped.
- [ ] Offline: Edge shows cached voices or `Couldn’t load voices` + `Retry`.

**Settings / Providers**
- [ ] Theme system/light/dark switch live; window geometry restored after restart (window-state).
- [ ] General: autoPlay, cleanMarkdown persist.
- [ ] Switch geometry (on & off, dark & light): 44 × 26 track, 20 px knob, ≥ 3 px rim on all four sides (no ball-on-the-edge look at 1×).
- [ ] About shows 2.0.0 and repo link opens in browser.
- [ ] Cmd palette `⌘K` lists commands; `⌘⇧K` lists clips; Escape closes.

**Migration (P6, on a copy)**
- [ ] Copy real `~/Library/Application Support/GVoice` to a temp location; point v1 dir resolver at it (test hook) → import report: 45 imported, 0 errors; titles derived from filenames; durations/peaks computed; settings `voice`/`style` mapped; Gemini key moved to keychain if absent.
- [ ] Run again → 0 new rows (idempotent); original folder untouched (checksums unchanged).

**Windows (when in scope)**
- [ ] Normal title bar, no overlay CSS breakage; WebView2 `<audio>` plays `asset:` URL (`http://asset.localhost`); keychain = Credential Manager; `%APPDATA%\com.activebook.gotts`; `\` path separators.

---

## 7. Verifying v1 migration safely

1. `cp -R ~/Library/Application\ Support/GVoice /tmp/GVoice-copy` (read-only exercise on the copy).
2. Make the v1 dir resolver honor `GOTTS_V1_DIR` env override **in debug builds only** (`legacy.rs`), point it at `/tmp/GVoice-copy`.
3. Launch with `GOTTS_DATA_DIR=/tmp/gotts-qa-mig`; wait for `library://changed`; compare: clip count, sizes, titles, spot-check 3 durations vs `afinfo`; `settings.yaml` fields present in `settings.json`/keychain.
4. `shasum` of all files in `/tmp/GVoice-copy` before/after → must be identical (we never write to the old dir).
5. Run again → `ImportReport.imported == 0`.

---

## 8. CI gates (must pass to merge to `v2` / release from `main`)

1. `pnpm check` (svelte-check + tsc) — 0 errors.
2. `cargo clippy --workspace --all-targets -- -D warnings`.
3. `cargo fmt --all -- --check`.
4. `cargo test -p gotts-core` (no network; must not be `#[ignore]`d).
5. `pnpm bindings && git diff --exit-code src/lib/api/bindings.ts`.
6. `pnpm tauri build --target universal-apple-darwin` succeeds; artifact uploaded.

No coverage threshold is enforced in 2.0 (not meaningful for the UI shell); the pure-logic modules should be near-total.

---

## 9. What we deliberately do not test

- ❌ Real provider APIs in CI (flaky, key-dependent, rate-limited) → fixtures + manual probes.
- ❌ Pixel-perfect screenshot diffs (font rendering differs Intel/ARM; visual check against `docs/design/*.png` is manual).
- ❌ E2E automation framework (Playwright/Webdriver for Tauri is heavy for a 10-view desktop app) — the manual checklist is the E2E.
- ❌ Load/stress tests (single-user desktop app; one job at a time).
- ❌ Fuzzers (add only if a parser bug is found).
- ❌ Testing Tauri plugin internals (dialog/opener/keychain) — test our wrappers' validation logic only.
- ❌ Windows runtime tests until Windows CI exists (P5+).