# 03 — Providers: capability model & adapter specs

Everything a provider can do is described by a **descriptor + capability flags**, never by `if provider == "gemini"`.
The UI reads capabilities; the engine reads `max_chars`, `min_interval` and `ChunkEncoding`; the adapter owns all provider-specific knowledge.

> Facts in this document were checked on **2026-12-24**. Provider APIs drift — every adapter has a probe script under `scripts/probe_<id>.sh`; run it before implementing and update this doc when something moved.

---

## 1. The capability model (Rust, `crates/gotts-core/src/providers/mod.rs`)

```rust
pub type Secret = /* newtype String, redacting Debug/Display — never logged or serialized */;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Tier { Keyless, Byok }

#[derive(Clone, Copy, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Caps {
    pub streaming: bool,      // audio bytes arrive incrementally while generating
    pub style_prompt: bool,   // free-form delivery instructions (Gemini speech_metadata.style; OpenAI instructions)
    pub speed: bool,          // playback-rate control at synthesis time
    pub pitch: bool,          // pitch control (Edge prosody only)
    pub word_timings: bool,   // emits Boundary events (word/sentence)
    pub multi_speaker: bool,  // dialogue with multiple voices — reserved, no UI in v2
    pub voice_clone: bool,    // reserved, no UI in v2
    pub max_chars: usize,     // per-request text limit used by split_chunks
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ProviderDescriptor {
    pub id: String,            // "edge" | "gemini" | "openrouter" | "openai_compat" | "deepgram" | "elevenlabs" | "cartesia" | "fish"
    pub name: String,          // "Microsoft Edge TTS"
    pub tier: Tier,
    pub needs_key: bool,       // false for edge (+ openai_compat when the server needs none)
    pub caps: Caps,
    pub note: String,          // one-liner shown on the Providers card
    pub docs_url: Option<String>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Voice {
    pub id: String,                // provider voice id (Edge: "en-US-AriaNeural"; Gemini: "Kore"; OpenRouter: from supported_voices)
    pub name: String,              // display name ("Aria", "Kore", "en_paul_neutral")
    pub lang: Option<String>,      // BCP-47 ("en-US", "zh-CN") or None ("multi")
    pub gender: Option<String>,    // "Female" | "Male" | None
    pub tags: Vec<String>,         // ["News"] / ["Firm"] / ["Conversational"] …
}

pub struct ChunkRequest<'a> {
    pub text: &'a str,             // one chunk, already normalized
    pub voice_id: &'a str,
    pub style: Option<&'a str>,    // only used when caps.style_prompt
    pub speed: Option<f32>,        // 0.75..=2.0 (UI range); adapters clamp to their own range
    pub pitch_hz: Option<i32>,     // only used when caps.pitch (Edge)
}

#[derive(Clone, Debug)]
pub enum SynthEvent {
    Audio { bytes: Bytes },                                        // raw bytes in the encoding announced by Meta
    Meta { encoding: ChunkEncoding },                              // first event — tells the assembler what's coming
    Boundary { text: String, offset_ms: u64, duration_ms: u64, kind: BoundaryKind }, // Word | Sentence
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ChunkEncoding {
    Pcm16 { sample_rate: u32, channels: u16 },  // headerless s16le
    Mp3,                                        // MP3 frames (no ID3)
}

pub trait ChunkSink: Send + Sync {
    fn emit(&self, ev: SynthEvent);
}

#[async_trait::async_trait]
pub trait TtsProvider: Send + Sync {
    fn descriptor(&self) -> ProviderDescriptor;
    /// Voice catalog. May hit network (Edge, OpenRouter) or return a static manifest (Gemini).
    async fn voices(&self, ctx: &ProviderContext) -> Result<Vec<Voice>, ProviderError>;
    /// Synthesize ONE chunk. Emits Meta (once), then Audio chunks (+ optional Boundaries), returns the encoding.
    async fn synthesize(
        &self,
        ctx: &ProviderContext,
        req: ChunkRequest<'_>,
        sink: &dyn ChunkSink,
    ) -> Result<ChunkEncoding, ProviderError>;
}

pub struct ProviderContext {
    pub http: reqwest::Client,          // shared, proxy-configured
    pub api_key: Option<Secret>,        // None when not configured
    pub provider_cfg: ProviderConfig,   // resolved from settings: model, base_url, pinned model, format…
    pub proxy_url: Option<String>,      // for websocket adapters (Edge) — see 02 §8
}
```

### Rules

- An adapter **must** emit `Meta { encoding }` before any `Audio`. The engine builds the assembler from it.
- An adapter **must not** know about jobs, clips, SQLite, files, or Tauri. It only transforms `(ctx, req) → bytes+events` or a typed `ProviderError`.
- The engine (not the adapter) does chunk splitting, pacing, retry, concatenation and final WAV writing.
- `max_chars` is authoritative for `split_chunks`. The UI's `N requests` hint comes from the `count_chunks` command, which calls the same function — never a TS re-implementation.
- Capability honesty > capability optimism: a flag is `true` only if the adapter implements and tests it.

### `ProviderError` → `AppError` mapping (single place: `error.rs`)

| `ProviderError` | `AppError.code` | retryable | action |
|---|---|---|---|
| `MissingKey` | `E_MISSING_KEY` | no | `open_providers` |
| `Auth` | `E_AUTH` | no | `open_providers` |
| `RateLimited { retry_after_ms }` | `E_RATE_LIMIT` | yes (after delay) | `retry` |
| `Quota` | `E_QUOTA` | no | `open_providers` |
| `InvalidVoice(_)` | `E_INVALID_VOICE` | no | `pick_voice` |
| `Network(_)` | `E_NETWORK` | yes | `retry` |
| `Timeout` | `E_TIMEOUT` | yes | `retry` |
| `Upstream { status, body }` | `E_UPSTREAM` (401/403→`E_AUTH`, 429→`E_RATE_LIMIT`, 402→`E_QUOTA`) | 5xx only | `retry` |
| `Cancelled` | `E_CANCELLED` | no | — |
| `Unsupported(_)` | `E_UNSUPPORTED` | no | — |

User-facing messages are produced here too (see `01-product-ux.md` §3.4); the UI shows `error.message` verbatim.

---

## 2. Provider summary matrix (implemented caps)

| Provider | id | Tier | needs key | streaming | style | speed | pitch | word timings | max_chars (chunk) | ChunkEncoding | final ext | min_interval_ms | Phase |
|---|---|---|---|---|---|---|---|---|---|---|---|---|---|
| Microsoft Edge TTS | `edge` | keyless | no | ✅ (ws stream) | ❌ | ✅ (prosody) | ✅ (prosody) | ✅ | 3000 | Mp3 | **.mp3** | 0 | P2 |
| Google Gemini TTS | `gemini` | byok | yes | ✅ (step.delta) | ✅ | ❌ | ❌ | ❌ | 4000 | Pcm16 24k/1ch | **.wav** | 0 | P2 |
| OpenRouter | `openrouter` | byok | yes | ❌ (per-chunk response) | ❌ | ⚠️ best-effort | ❌ | ❌ | 4000 | Pcm16 (see §5.3) | **.wav** | 1000 | P4 |
| OpenAI-compatible | `openai_compat` | byok / none | optional | ❌ | ❌ | ✅ | ❌ | ❌ | 4000 | Pcm16 / Mp3 (per response) | **.wav**/.mp3 | 0 | P4 |
| Deepgram Aura-2 | `deepgram` | byok | yes | ❌ | ❌ | ❌ | ❌ | ❌ | 2000 | Pcm16 24k/1ch | **.wav** | 0 | P5 |
| ElevenLabs | `elevenlabs` | byok | yes | ❌ | ❌ | ✅ (`voice_settings.speed`) | ❌ | ❌ | 4000 | Pcm16 24k/1ch | **.wav** | 250 | P5 |
| Cartesia | `cartesia` | byok | yes | ❌ | ❌ | ✅ | ❌ | ⚠️ optional | ❌ | 4000 | Pcm16 24k/1ch | **.wav** | 200 | P5 |
| Fish Audio | `fish` | byok | yes | ❌ | ❌ | ❌ | ❌ | ❌ | 4000 | Pcm16 / Mp3 | **.wav**/.mp3 | 250 | P5 |

"final ext" is decided by `ChunkEncoding`: Pcm16 → engine wraps into `.wav`; Mp3 → engine concatenates into `.mp3`.
`min_interval_ms` is consumed by the engine pacer (`05-algorithms.md` §10).

---

## 3. Provider registry & lifecycle

```rust
pub struct ProviderRegistry { providers: Vec<Arc<dyn TtsProvider>> }
impl ProviderRegistry {
    pub fn new() -> Self;                      // builds all adapters (cheap — no network)
    pub fn all(&self) -> &[Arc<dyn TtsProvider>];
    pub fn get(&self, id: &str) -> Option<Arc<dyn TtsProvider>>;
}
```

- Adapters are stateless structs; everything per-call arrives in `ProviderContext` (key read from keychain just-in-time per request, so removing a key takes effect immediately).
- `ProviderStatus` (sent to UI, no secrets) = `descriptor` + `{ hasKey, testedOk: Option<bool>, lastTestedAt: Option<i64>, selectedModel: Option<String>, voicesCached: bool }`.
- `test_provider(id)` = synthesize `"Hello from GoTTS."` with the provider's default voice (Edge: `en-US-AriaNeural`; Gemini: `Kore`; OpenRouter: pinned model's first voice; others: first voice). Not saved; 30 s timeout. Returns `{ ok, elapsedMs, detail: "mp3 24 kHz" | err.message }`.

### Adding a new provider — checklist

1. `providers/<id>/mod.rs` implements `TtsProvider`; register in `ProviderRegistry::new`.
2. Descriptor: honest `caps`, `max_chars`, `tier`, `needs_key`, `note`, `docs_url`.
3. Keychain account name if `needs_key` (add to `SecretStore::ACCOUNTS`).
4. Voice source: static manifest (JSON in `manifests/`) or discovery function with cache TTL.
5. `ProviderError` mapping for every failure mode you can observe (never return raw strings).
6. Fixture tests: happy-path parse + error-body parse, from recorded JSON/bytes in `tests/fixtures/<id>/`. No network in CI.
7. Pacer row: `min_interval_ms` in `pacer.rs`.
8. `Test` button works through `test_provider`.
9. Update the matrix in this file (§2) and `00-overview.md`.

---

## 4. Shared conventions for all adapters

- **Auth headers**: never log them. Build a request via helper `authed(req, key)` that marks the header as secret for redaction.
- **User-Agent**: `GoTTS/<version> (<os>; tauri)` — except Edge, which must imitate the Edge browser UA (see §5.1).
- **Timeouts**: connect 10 s; whole request 120 s.
- **Error body parsing**: read at most 4 KB of error body, strip control chars, truncate to 300 chars for `detail`.
- **Status mapping helper** (shared):
  - 401/403 → `Auth`; 402 → `Quota`; 404 → `InvalidVoice` (or `Upstream` if not voice-related); 408 → `Timeout`; 429 → `RateLimited{ retry_after_ms: parse Retry-After }`; 5xx → `Upstream{retryable}`; network errors → `Network`; timeouts → `Timeout`.
- **Cancellation**: adapters take `ProviderContext` + the engine passes a `CancellationToken` implicitly by dropping the future on cancel — adapters must not spawn detached tasks that keep writing to the sink.

---

## 5. Adapter specs

### 5.1 `edge` — Microsoft Edge TTS (keyless, P2)

**Tier** keyless · **needs_key** false · **caps** streaming ✅, style ❌, speed ✅, pitch ✅, word_timings ✅, max_chars 3000 · **encoding** Mp3 (24 kHz, 48 kbps mono) · **final ext** `.mp3`

GoTTS implements Microsoft Edge's "Read Aloud" WebSocket protocol directly (NOT via the `openai-edge-tts` Docker shim — that's a server for other apps, pointless inside a desktop app).

**Endpoint**

```
wss://speech.platform.bing.com/consumer/speech/synthesize/readaloud/edge/v1
    ?TrustedClientToken=6A5AA1D4EAFF4E9FB37E23D68491D6F4
    &Sec-MS-GEC=<token>
    &Sec-MS-GEC-Version=2-<chromium-major.minor.build.patch>
    &ConnectionId=<uuid v4>
```

**Sec-MS-GEC token — v2 (as built, verified live 2026-12-24)**

Microsoft replaced the v1 single-digest token; the v1 form now fails the WS handshake with **403**. What the service accepts today:

```
ticks  = ((unix_seconds + 11644473600) - ((unix_seconds + 11644473600) % 300)) * 10_000_000
data   = ascii(format!("{ticks}{TRUSTED_CLIENT_TOKEN}"))
cs64   = UPPER_HEX( first 8 bytes of the custom digest )          // 16 hex chars
digest = UPPER_HEX( custom SHA256 variant of `data` )             // 64 hex chars
token  = "{cs64}-{digest}"
```

- The digest is **not** plain SHA-256: it is a variant with a modified initial state, ported byte-for-byte from `edge-tts` 7.4.2 `src/edge_tts/drm.py`. `crates/gotts-core/src/providers/edge/token.rs` carries known-answer vectors (input ticks → token, plus component-level `data`/`digest`/`cs64`/init-state vectors) — run them before and after touching it.
- `Sec-MS-GEC-Version = "2-143.0.3650.75"` (one const; bump when Microsoft requires — the `2-` prefix is what the service checks today).
- Clock skew breaks the handshake: the adapter re-derives the token from the server's `Date` header when the first attempt is rejected.
- `voices/list` accepts any of these combinations (only the WS handshake is strict).

**Connection handshake**: HTTP headers — `Origin: chrome-extension://jdiccldimpdaibmpdkjnbmckianbfold`, `User-Agent: Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/143.0.0.0 Safari/537.36 Edg/143.0.0.0`, `Accept-Language: en-US,en;q=0.9`, `Accept-Encoding: gzip, deflate, br, zstd`, `Pragma: no-cache`, `Cache-Control: no-cache`, **`Cookie: muid=<32 hex upper>;`** (required by the v2 handshake).

**Messages** (WebSocket frames):

1. Text frame — speech config:
   ```
   X-Timestamp:<ts>\r\nContent-Type:application/json; charset=utf-8\r\nPath:speech.config\r\n\r\n
   {"context":{"synthesis":{"audio":{"metadataoptions":{"sentenceBoundaryEnabled":"true","wordBoundaryEnabled":"true"},"outputFormat":"audio-24khz-48kbitrate-mono-mp3"}}}}
   ```
2. Text frame — SSML (`X-RequestId` = uuid hex without dashes):
   ```
   X-RequestId:<id>\r\nContent-Type:application/ssml+xml\r\nX-Timestamp:<ts>Z\r\nPath:ssml\r\n\r\n
   <speak version='1.0' xmlns='http://www.w3.org/2001/10/synthesis' xml:lang='en-US'>
     <voice name='en-US-AriaNeural'>
       <prosody pitch='+0Hz' rate='+0%' volume='+0%'>XML-ESCAPED TEXT</prosody>
     </voice>
   </speak>
   ```
   - `xml:lang` = voice locale (derive from voice id prefix `en-US-…`).
   - `rate`: percent string, e.g. `+50%` / `-20%`; map `speed` (0.75–2.0) → `round((speed-1)*100)`.
   - `pitch`: Hz offset string `+0Hz` / `-10Hz` from `pitch_hz`.
   - **Text MUST be XML-escaped** (`& < > " '`).
3. Binary frame — audio: first 2 bytes = big-endian header length `H`; next `H` bytes = ASCII headers (`X-RequestId:…\r\nPath:audio\r\nContent-Type:audio/mpeg\r\n`); remaining bytes = MP3 payload → `sink.emit(Audio)`.
4. Text frame with `Path:audio.metadata`: JSON body `{"Metadata":[{"Type":"WordBoundary"|"SentenceBoundary","Data":{"Offset":<100ns ticks>,"Duration":<100ns ticks>,"text":{"Text":"…","Length":n,"BoundaryType":"WordBoundary"}}}]}` → `offset_ms = Offset/10_000`, `duration_ms = Duration/10_000` → `sink.emit(Boundary)`.
5. `Path:turn.end` → synthesis for this request finished → close WS → return `Ok(ChunkEncoding::Mp3)`.

**Voices**

- Fetch: `GET https://speech.platform.bing.com/consumer/speech/synthesize/readaloud/voices/list?trustedclienttoken=6A5AA1D4EAFF4E9FB37E23D68491D6F4&Sec-MS-GEC=<token>&Sec-MS-GEC-Version=1-<ver>` with the same UA/Origin headers.
- Response: JSON array of `{ Name, ShortName, Gender, Locale, FriendlyName, Status, VoiceTag: { ContentCategories: [...], VoicePersonalities: [...] } }`.
- Map → `Voice { id: ShortName, name: FriendlyName minus locale suffix (or ShortName-derived "Aria"), lang: Locale, gender: Gender, tags: VoiceTag.ContentCategories + VoicePersonalities (dedup, max 4) }`.
- Cache: `cache/voices/edge.json` TTL 7 days. If fetch fails & cache exists → return stale cache. If neither → `Network` error (UI shows retry).
- Voice count ≈ 400+ / 140+ locales.

**As-built notes (verified live 2026-12-24)**

- `speech.config` body ends with `\r\n`; the `ssml` frame's `X-Timestamp` **does** carry the trailing `Z` (both work, we send `Z`).
- `Path:turn.start` and `Path:response` are informational — ignore them, do not treat them as errors.
- A closing binary frame may arrive with **no `Path`, no `Content-Type` and 0 bytes**; skip it instead of failing.
- An unknown voice is not an HTTP error: the server closes the socket with **WS Close 1007 `Unsupported voice <id>`** → `ProviderError::InvalidVoice`.
- A keyless 403 / non-101 upgrade must map to a **retryable `ProviderError::Network`**, never `Upstream{403}` (which `from_provider_err` would fold into `E_AUTH` and blame the user's key).
- Timeouts: read-idle **30 s**, per-request total **120 s** (`edge-tts` uses 60 s for both).
- The first 1–2 TLS handshakes are often EOF'd by a proxy/middlebox: `edge::connect` retries up to **3 times before the upgrade** (delays 250 ms / 750 ms). Nothing has been sent at that point, so a retry cannot double-synthesize.
- Proxy: `HTTPS_PROXY`/`ALL_PROXY` env first, then the desktop settings — macOS `scutil --proxy`, Linux GNOME `gsettings` / KDE `kioslaverc` (HTTPS preferred over HTTP; details and limits in `02 §8`). SOCKS is deliberately unsupported for the WS tunnel → `ProviderError::Unsupported`.

**Implementation options**

| Option | Verdict |
|---|---|
| Rust crate `edge-tts` (0.1.x) / `edge-tts-rust` (0.1.x) / `kothok-edge-tts` (0.2.x) | **Try first** in P2 spike: they implement Sec-MS-GEC + voices + stream + boundaries. Wrap behind our trait so we can swap. Check: license, whether it accepts a proxy/connector, and whether it exposes per-request voice/rate/pitch. |
| Own `protocol.rs` (tokio-tungstenite + rustls) | **Fallback** — the protocol above is ~300 lines. Also our best option for proxy support (custom CONNECT connector) if the crate can't do it. |
| `openai-edge-tts` (Node/Docker) / Python `edge-tts` | Rejected: sidecar processes, rejected in ADR-007. |

**Failure modes**: MS changes token/version → handshake 403/close; transient 503; voice removed (→ `InvalidVoice`); network / proxy. Retry once on abnormal close; then `Upstream`/`Network`.

**Probe** (`scripts/probe_edge.sh`): opens the WS with curl? (curl can't do WS frames) → use a tiny `cargo test -p gotts-core --test live_edge -- --ignored` or `websocat`. List probe: plain curl for voices/list.

---

### 5.2 `gemini` — Google Gemini TTS (BYOK, P2)

**Tier** byok · **needs_key** true · **caps** streaming ✅, style ✅, speed ❌, pitch ❌, word_timings ❌, max_chars 4000 · **encoding** Pcm16 24 kHz mono · **final ext** `.wav`

Gemini 3.8 TTS uses the **Interactions API** (not `generateContent`). The old 2.5/3.1 preview models used the old shape and are **not supported in v2** (deprecated/replaced — ADR-008).

**Models** (in `manifests/gemini_models.json`, editable list, no code change to add):
- `gemini-3.8-flash-tts` — default. 130 languages; best quality.
- `gemini-3.8-flash-lite-tts` — lower latency / higher volume.
(If Google publishes newer ids, add to the manifest; unknown id → pass-through as-is.)

**Endpoint**

```
POST https://generativelanguage.googleapis.com/v1beta/interactions
Headers: x-goog-api-key: <key>
         Content-Type: application/json
```

**Request body (single speaker, streaming)**

```json
{
  "model": "gemini-3.8-flash-tts",
  "input": [{
    "type": "user_input",
    "content": [{
      "type": "text",
      "text": "Have a wonderful day!",
      "annotations": [{ "type": "speech_metadata", "style": "cheerful and friendly" }]
    }]
  }],
  "response_format": { "type": "audio", "mime_type": "audio/l16", "sample_rate": 24000 },
  "generation_config": { "speech_config": [{ "voice": "Kore" }] },
  "stream": true
}
```

- `text` is a **verbatim transcript** — never put style instructions inside it. Style goes in `annotations[].speech_metadata.style`. Inline tags like `<sigh>`, `<short pause>`, `<cough>` stay in the text as written by the user (don't strip angle-bracket tags in normalization for this provider).
- Omit `annotations` entirely when `style` is None/empty (don't send `"style": ""`).
- `style` example values: `"cheerful and friendly"`, `"calm, slow, audiobook narrator"`.
- **Streaming response**: server-sent events where each event has `event_type` (e.g. `step.delta`); an audio delta has `delta.type == "audio"` and base64 `delta.data` → decode → `sink.emit(Audio)`.
  A final `model_output` step may also contain the complete audio block in `steps[].content[].data` — **if any `step.delta` audio was received, ignore the final block** (avoid double audio). If no deltas arrived (server sent unary-style response), use the last `model_output` audio block from `steps[].content[].data`. Both paths must be covered by fixtures.
- **Unary** alternative (`"stream": false` or absent): response JSON, audio base64 at `steps[] | select(.type=="model_output") | .content[] | select(.type=="audio") | .data` (use the last such block). Unary returns a complete WAV when `mime_type` is default; since we set `mime_type: "audio/l16"` we always get headerless PCM. Either way we treat bytes as `Pcm16 24k/1ch`.
- Response formats table (for reference): `audio/wav` (unary default), `audio/l16` (streaming default; 24 kHz mono s16le), `audio/mulaw`, `audio/alaw`. We always request `audio/l16` + `sample_rate: 24000`.
- **Multi-speaker** (reserved, not in v2 UI): `speech_config: { mode: "conversational", speakers: [{speaker, voice}, …] }` + one content part per turn with `speech_metadata.speaker`.

**Voices** — prebuilt manifest `manifests/gemini_voices.json` (30 voices from the old config, with a style tag; names are the `voice` ids):

| voice | tag | voice | tag | voice | tag |
|---|---|---|---|---|---|
| Zephyr | Bright | Kore | Firm | Algenib | Gravelly |
| Puck | Upbeat | Leda | Youthful | Rasalgethi | Informative |
| Charon | Informative | Orus | Firm | Laomedeia | Upbeat |
| Fenrir | Excitable | Aoede | Breezy | Achernar | Soft |
| Callirrhoe | Easy-going | Autonoe | Bright | Alnilam | Firm |
| Enceladus | Breathy | Iapetus | Clear | Schedar | Even |
| Umbriel | Easy-going | Algieba | Smooth | Gacrux | Mature |
| Despina | Smooth | Erinome | Clear | Pulcherrima | Forward |
| Achird | Friendly | Zubenelgenubi | Casual | Vindemiatrix | Gentle |
| Sadachbia | Lively | Sadaltager | Knowledgeable | Sulafat | Warm |

- (P5, optional) Extended Voice Library: `GET https://generativelanguage.googleapis.com/v1beta/voices` with the key → merge into the list. Custom voice design (`voice_...`) and replication ids: **reserved**, not exposed in v2 UI.
- Voice `lang`: `None` (multilingual) for all prebuilt voices.

**Key validation**: a 401/403 from the API → `Auth`. `test_provider` synth "Hello from GoTTS." with `Kore`, `gemini-3.8-flash-tts`.

**Limits**: free tier (AI Studio key) is rate-limited and its prompts/audio may be used by Google to improve products — mention this in the Providers card note (`note` string). `max_chars = 4000` per request (safe); `min_interval_ms = 0`; split long text per `05-algorithms.md` §2.

**Probe** (`scripts/probe_gemini.sh`): the curl from the docs with `stream:true` and with `stream:false`; confirm SSE framing and JSON paths on the day of implementation.

---

### 5.3 `openrouter` — OpenRouter (BYOK, free models available, P4)

**Tier** byok (free models list) · **needs_key** true · **caps** streaming ❌, style ❌, speed ⚠️ best-effort, pitch ❌, word_timings ❌, max_chars 4000 · **encoding** Pcm16 (rates parsed from response header; normally 24000/1ch) · **final ext** `.wav`

OpenRouter exposes an **OpenAI-compatible** `POST /api/v1/audio/speech`. The special part is **discovery**: which models are free right now (see `05-algorithms.md` §8).

**Synthesis**

```
POST https://openrouter.ai/api/v1/audio/speech
Headers: Authorization: Bearer <key>; Content-Type: application/json
Body: { "model": "<slug>", "input": "<chunk text>", "voice": "<voice id>",
        "response_format": "pcm", "speed": 1.0? }
```
- `response_format`: **set explicitly** (`pcm` — default is also pcm, but be explicit; see next bullets).
- Response body = raw audio bytes. Parse the `Content-Type` header:
  - `audio/pcm;rate=24000;channels=1` → `Pcm16 { rate, channels }` from the params (default 24000/1).
  - `audio/wav` / `audio/x-wav` → strip the RIFF header (find `data` chunk) → `Pcm16` (parse `fmt ` for rate/channels/bits=16).
  - `audio/mpeg` → treat as `Mp3` (only if a model refuses pcm).
- `X-Generation-Id` header → keep in debug logs (cost lookup), not persisted.
- `speed`: only honored by some models (OpenAI); send it if set, accept it being ignored. If provider returns 400 for an unsupported field → retry once without `speed` and remember per-model (`speed` disabled in UI after that).
- `voice`: must be one of the model's `supported_voices` (see discovery). Provider-namespaced (`alloy`, `en_paul_neutral`, `af_bella`…).
- No `instructions`/style in v2 (`style_prompt=false`). (P5 option: `provider.options.openai.instructions` for OpenAI-vendor models only.)

**Discovery**

```
GET https://openrouter.ai/api/v1/models?output_modalities=speech
Headers: Authorization: Bearer <key>   (public endpoint, but send if we have one)
Response: { "data": [ { "id": "inworld/inworld-tts-2:free", "name": "…", "created": 1765…,
                        "pricing": { … }, "supported_voices": ["…", …], … }, … ] }
```
- "Free" test: `pricing` object present and **every numeric value == 0** (nulls/missing ignored). This covers `:free` suffixed ids and zero-priced non-suffixed ones.
- Speech capability is already filtered by `output_modalities=speech`; additionally require `supported_voices` non-empty (otherwise it's not usable).
- **Top 5**: sort free models by `created` desc, tie-break `id` asc, take 5. Full algorithm + cache + pin handling: `05-algorithms.md` §8.
- Cache file `cache/openrouter_free.json` TTL 24 h; manual `Refresh` → `forceRefresh: true`.

**Voices for a model** = `supported_voices` mapped to `Voice { id, name: id, lang: guess-from-id (optional), gender: None, tags: ["free"] }`.
When the user pins a model, the active voice becomes that model's first voice.

**Errors**: 401/403 → `Auth`; 402 → `Quota` ("not enough credits"); 429 → `RateLimited` (Retry-After); 400 with `"Model X does not exist"` → `Unsupported`/`InvalidVoice` (detail); 400 ZodError → `Upstream` (detail).

**Pacing**: `min_interval_ms = 1000`.

**As built (P4):** `providers/speech.rs` is shared with `openai_compat`: `build_body` omits `speed` when `None`, clamps to `0.25..4.0` and rounds to 2 decimals; `decode_audio` reads `audio/pcm|audio/l16` (`rate=`/`channels=`, default 24000/1), `audio/wav|x-wav|wave|vnd.wave` (RIFF `fmt `/`data` chunks walked, PCM 16-bit only, `0xFFFFFFFF`/0 length and odd-byte padding handled) and `audio/mpeg|mp3`; anything else → `Upstream` `unexpected audio content type “…”`. `X-Generation-Id` is logged at debug, not stored. Speed rejection memo is process-wide per model id (`SPEED_REJECTED`): on a 400 whose body mentions "speed" while `speed` was sent, the request is retried once without it and later calls skip `speed`. Model-gone mapping: 400/404 with `voice` → `InvalidVoice`; 400/404 with `does not exist`/`not found`/`model`+`invalid` → `Unsupported("the free model list may have changed — Refresh in Providers.")`. Voice mapping: id = name = `supported_voices` entry, `lang` guessed only for `xx-YY…` ids, `tags: ["free", modelId]`. `preferred_voice(cfg)` = first voice of the pinned model (else `""`). Live discovery on 2026-12-24 found a single free speech model with voices — discovery code never assumes 5.

**Probe**: `scripts/probe_openrouter.sh` — list models (jq filter free), then one `POST /audio/speech` with a free model + `response_format: pcm` and inspect headers `content-type`, `x-generation-id`.

---

### 5.4 `openai_compat` — custom OpenAI-compatible endpoint (BYOK / keyless, P4)

Same speech client as OpenRouter, minus discovery. For users who want their own endpoint:
`POST {base_url}/audio/speech` with optional `Authorization: Bearer {key}`, body `{model, input, voice, response_format, speed?}`.

- Configured in Settings → Providers → `OpenAI-compatible`: **Base URL** (must end with `/v1` or any prefix; we append `/audio/speech`), **API key** (optional — leave empty for keyless local servers), **Model** (free-text, required), **Voice** (free-text; default `alloy`), **Format** (`pcm` default | `mp3` | `wav`), **Speed** (optional checkbox).
- Response parsing identical to §5.3 (content-type driven: pcm params, wav strip, mpeg).
- `max_chars 4000`, `min_interval 0`.
- Note in UI: `Any server that implements OpenAI's /audio/speech (Speaches, Kokoro-FastAPI, LM Studio gateways…). GoTTS does not install or manage local servers.`
- No discovery; voice list is whatever the user typed (`Voice { id: voice, name: voice }`) — the voice picker's OpenAI-compatible detail pane shows that single voice row.

**As built (P4):** `needs_key: false`, `accepts_key: true` (optional bearer); `ProviderStatus.acceptsKey` drives the key UI (`Add key (optional)` → password field → `Save & test`; `Key saved ✓` with Replace/Remove once set). Voice default `alloy`; `preferred_voice(cfg)` = configured voice or `alloy`. **Speed**: `settings.providers.openaiCompat.speed` is edited as a `Send speed` checkbox: `Some(1.0)` on, `None` off; the adapter only includes `speed` in the body when `cfg.speed` is `Some`, using `req.speed ?? cfg.speed`. Base URL: `trim_end_matches('/')` + `/audio/speech`; missing base URL → `Config("Set the Base URL in Providers first.")`; missing model → `Config("Set the Model in Providers first.")`; unknown format → `Config`; 400 mentioning `response_format` and `mp3` → `Config` hint to use `pcm`. `voices_are_bundled()` is true (no cache file). The UI form (`settings/OpenAiCompatForm.svelte`) saves via the whole-`providers` patch and shows `Requests go to <base>/audio/speech`.

---

### 5.5 `deepgram` — Deepgram Aura-2 (BYOK, P5)

> Verify with `scripts/probe_deepgram.sh` before implementing; endpoints confirmed against Deepgram docs at the time of writing.

- **Free tier**: $200 one-time credit, no expiry, commercial use allowed.
- **Speak**: `POST https://api.deepgram.com/v1/speak?model=aura-2-thalia-en&encoding=linear16&sample_rate=24000`
  headers `Authorization: Token <key>`, `Content-Type: application/json`; body `{"text": "<chunk>"}` → raw PCM s16le mono 24 kHz → `Pcm16 24k/1`.
  (If a model returns mp3 for another `encoding`, handle `audio/mpeg` → Mp3 as in §5.3.)
- **Voices**: `GET https://api.deepgram.com/v1/models` → filter TTS/aura-2 voices (id, name, language, gender); cache 7 days.
- `max_chars = 2000`, `min_interval = 0`, style ❌, speed ❌.
- Errors: 401 → `Auth`; 402/429 → `Quota`/`RateLimited`; 400 unknown model → `InvalidVoice`.

### 5.6 `elevenlabs` — ElevenLabs (BYOK, P5)

- **Free tier**: 10k credits/month (personal/non-commercial on free plan).
- **Speak**: `POST https://api.elevenlabs.io/v1/text-to-speech/{voice_id}?output_format=pcm_24000`
  headers `xi-api-key: <key>`, `Content-Type: application/json`;
  body `{"text": "<chunk>", "model_id": "eleven_multilingual_v2", "voice_settings": {"stability": 0.5, "similarity_boost": 0.75, "speed": 1.0}}` (`speed` omitted unless set; model may ignore).
  → raw PCM s16le 24 kHz mono → `Pcm16 24k/1`.
- **Voices**: `GET https://api.elevenlabs.io/v1/voices` → `voices[] {voice_id, name, labels:{language, gender, accent, description, use_case}}`; cache 7 days. Map `tags` from labels (max 4), `lang` from labels.language if BCP-47-like.
- Default model: user-selectable from a small manifest (`eleven_multilingual_v2`, `eleven_flash_v2_5`, `eleven_turbo_v2_5` — verify names at implementation).
- `max_chars = 4000`, `min_interval = 250`, style ❌, speed ✅.

### 5.7 `cartesia` — Cartesia Sonic (BYOK, P5)

- **Free tier**: 20k credits/month (personal).
- **Speak**: `POST https://api.cartesia.ai/tts/bytes`; headers `X-API-Key: <key>`, `Cartesia-Version: <YYYY-MM-DD>` (latest stable at implementation — pin in a const), `Content-Type: application/json`;
  body `{"model_id": "sonic-2", "transcript": "<chunk>", "voice": {"mode": "id", "id": "<voice_id>"}, "output_format": {"container": "raw", "encoding": "pcm_s16le", "sample_rate": 24000}}` → raw PCM.
- **Voices**: `GET https://api.cartesia.ai/voices` (same headers; pagination) → name, id, language, gender.
- Optional word timings exist via WebSocket — not in v2.
- `max_chars = 4000`, `min_interval = 200`, speed ✅ (model-dependent).

### 5.8 `fish` — Fish Audio (BYOK, P5)

- **Free tier**: 8k credits/month (personal).
- **Speak**: `POST https://api.fish.audio/v1/tts`; headers `Authorization: Bearer <key>`, `Content-Type: application/json`;
  body `{"text": "<chunk>", "reference_id": "<voice model id>", "format": "pcm"|"wav"|"mp3", "mp3_bitrate": 128}` → `Pcm16` or `Mp3` by response content-type.
- **Voices**: `GET https://api.fish.audio/model?type=tts` → `items[] {_id, title, languages, …}`; cache 24 h.
- `max_chars = 4000`, `min_interval = 250`, style ❌, speed ❌.

---

## 6. Voices: sources, caching, refresh

| Provider | Source | Cache file | TTL | Offline fallback |
|---|---|---|---|---|
| edge | `voices/list` HTTP GET | `cache/voices/edge.json` | 7 d | stale cache; else error row in picker with `Retry` |
| gemini | compile-time manifest `manifests/gemini_voices.json` (+ optional `/v1beta/voices` in P5) | — | — | always available |
| openrouter | discovery `models?output_modalities=speech` | `cache/openrouter_free.json` | 24 h | stale cache (marked stale) |
| openai_compat | user-typed voice in settings | — | — | always available |
| deepgram / elevenlabs / cartesia / fish | provider voices API | `cache/voices/<id>.json` | 7 d (fish 24 h) | stale cache |

Cache file shape: `{ "fetchedAt": 1766…, "voices": [Voice, …] }`.
`list_voices(provider, refresh=false)`:
1. if `refresh=false` and cache fresh → return `{ voices, stale: false, fetchedAt }`;
2. else fetch; on success write cache → return fresh;
3. on failure: if cache exists → `{ voices, stale: true, fetchedAt, error }`; else `Err(E_NETWORK)`.

Voice ordering in the picker: provider group order per `01-product-ux.md` §4; inside a group sort by (lang starts with app locale or "en") then name.

---

## 7. Cost & limits quick reference (as of 2026-12-24 — display only, never enforced)

| Provider | Free allowance | Paid? | Per-request limit we use | Notes |
|---|---|---|---|---|
| Edge TTS | unlimited (unofficial) | no | 3000 chars | no key, no account; unofficial service |
| Gemini 3.8 Flash TTS | AI Studio free tier (strict rate limits; free-tier data may train Google models) | yes (key billing) | 4000 chars | GA 2026-09-22; Flash-Lite cheaper/faster |
| OpenRouter free speech models | rate-limited $0 usage | yes for paid models | 4000 chars | list changes frequently → top-5 discovery |
| OpenAI-compatible | depends on server | — | 4000 chars | user-supplied |
| Deepgram Aura-2 | $200 one-time credit | yes | 2000 chars | ~6.6M chars; commercial allowed |
| ElevenLabs | 10k credits/mo | yes | 4000 chars | free plan: personal/non-commercial |
| Cartesia | 20k credits/mo | yes | 4000 chars | free plan: personal/non-commercial |
| Fish Audio | 8k credits/mo | yes | 4000 chars | free plan: personal/non-commercial |

- GoTTS never bills, never guesses prices into decisions. If a "~$ estimate" is shown (P5 nice-to-have), it is a static manifest number with a `≈` prefix and `estimate` label.

---

## 8. What we deliberately do NOT support

- ❌ **Local/offline models** (Kokoro-82M, Qwen3-TTS, Kyutai Pocket TTS, Chatterbox-Turbo as local inference, Piper, …) — ADR-004.
  (A user may still point `openai_compat` at their own local OpenAI-compatible server — that's configuration, not a feature we build or manage.)
- ❌ **Browser generator scraping** (freetts.org, ttsforfree.com, TTSMaker, Luvvoice, Speechma) — ADR-005.
- ❌ **Legacy Gemini `generateContent` TTS path** (2.5/3.1 preview models) — ADR-008.
- ❌ **OpenRouter hardcoded model ids** — discovery only — ADR-009.
- ❌ **`openai-edge-tts` Docker/Node shim** — call the Edge protocol directly — ADR-007.
- ❌ **Multi-speaker UI / voice cloning UI** — caps reserved, no UI in v2.
- ❌ **Per-provider proxy settings** — one proxy policy (system/manual/off) — ADR (02 §8).
- ❌ **Auto-fallback across providers inside a job** — user sees which provider failed; optional one-click "Try with Edge TTS" (UX §6.5).