# GoTTS

A lightweight desktop text-to-speech app — **Tauri 2 + Rust + Svelte 5**.

- **Microsoft Edge TTS works out of the box**: no account, no API key, no card.
- Bring your own key for **Google Gemini TTS**, **OpenRouter** (auto-discovers the current top 5 free TTS models), Deepgram, ElevenLabs, Cartesia, Fish Audio, or any OpenAI-compatible `/audio/speech` endpoint.
- Every clip is saved with its text, voice and provider, searchable and playable in the app.

> **Status: v2 is under construction.** The rewrite lives on the `v2` branch; the frozen Electron v1 (GVoice) is preserved on the `v1` branch and in the `v1.0.9` release.
> Design, architecture, algorithms and decisions are documented in [`docs/`](docs/00-overview.md); the rules for contributors and agents are in [`AGENTS.md`](AGENTS.md).

## Documentation

| Doc | Contents |
|---|---|
| [`docs/00-overview.md`](docs/00-overview.md) | Product scope, provider matrix, glossary, doc map |
| [`docs/01-product-ux.md`](docs/01-product-ux.md) | UI/UX spec, design tokens, keyboard map |
| [`docs/02-architecture.md`](docs/02-architecture.md) | Modules, IPC contract, job state machine, security |
| [`docs/03-providers.md`](docs/03-providers.md) | Capability model + per-provider API specs |
| [`docs/04-data-and-storage.md`](docs/04-data-and-storage.md) | Paths, SQLite schema, settings, keychain, v1 migration |
| [`docs/05-algorithms.md`](docs/05-algorithms.md) | Chunking, audio assembly, peaks, retry, top-5 discovery |
| [`docs/06-decisions.md`](docs/06-decisions.md) | ADRs — what we do, what we don't, and why |
| [`docs/07-build-release.md`](docs/07-build-release.md) | Toolchain, CI, release, troubleshooting |
| [`docs/08-roadmap.md`](docs/08-roadmap.md) | Phases P1–P6 with exit criteria |
| [`docs/09-testing.md`](docs/09-testing.md) | Fixtures, unit matrix, manual QA checklist |

UI targets: [`docs/design/`](docs/design/) (main window, providers, voice picker).

## Development

```bash
pnpm install
pnpm tauri dev          # run the app
pnpm check              # svelte-check + tsc
cargo test -p gotts-core
pnpm tauri build --target universal-apple-darwin
```

Full setup and release instructions: [`docs/07-build-release.md`](docs/07-build-release.md).

## License

Apache License 2.0 — see [LICENSE](LICENSE).
