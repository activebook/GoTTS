/**
 * Typed IPC wrappers over the generated bindings (`src/lib/api/bindings.ts`).
 *
 * Every command resolves to `{ status: "ok", data }` or `{ status: "error", error }`
 * (tauri-specta `ErrorHandlingMode::Result`). Callers of this module never see that
 * envelope: they get the data or an {@link ApiError} carrying the Rust-side `AppError`
 * (already mapped to user-facing copy — see `crates/gotts-core/src/error.rs`).
 *
 * Nothing here knows how a provider works, where files live or how text is chunked: the
 * Rust side owns all of it.
 */

import { commands } from './bindings';
import type {
  AppError_Serialize,
  AppInfo,
  Caps,
  ChunkCount,
  ClipDto_Serialize,
  ClipPageDto_Serialize,
  ClipQuery_Deserialize,
  FreeModel,
  FreeModelsResult_Serialize as FreeModelsResult,
  JobStarted,
  LibraryStats,
  ModelOption,
  PinnedInfo,
  PinnedState,
  PresetInput_Deserialize,
  Preset_Serialize,
  ProviderCount,
  ProxySettings_Serialize,
  ProviderStatus_Serialize,
  Settings_Serialize,
  SettingsPatch_Deserialize,
  SynthArgs_Deserialize,
  TestResult_Serialize,
  VoiceList_Serialize,
  VoicePreview,
} from './bindings';

/** `get_settings` result. */
export type Settings = Settings_Serialize;
/** `update_settings` argument. */
export type SettingsPatch = SettingsPatch_Deserialize;
/** Error payload as it arrives from Rust. */
export type AppErrorPayload = AppError_Serialize;
/** One provider card (descriptor + live state). */
export type ProviderStatus = ProviderStatus_Serialize;
/** Voice catalog with cache metadata. */
export type VoiceList = VoiceList_Serialize;
/** `test_provider` result. */
export type TestResult = TestResult_Serialize;
/** A library clip. Carries an `assetUrl`, never a filesystem path. */
export type Clip = ClipDto_Serialize;
export type ClipPage = ClipPageDto_Serialize;
export type ClipQuery = ClipQuery_Deserialize;
/** `synthesize` argument. */
export type SynthArgs = SynthArgs_Deserialize;
/** One saved preset (style/speed, optionally provider + voice). */
export type Preset = Preset_Serialize;
/** `save_preset` argument; `id: null` creates. */
export type PresetInput = PresetInput_Deserialize;
/** `system` | `manual` | `off`. */
export type ProxyMode = ProxySettings_Serialize['mode'];
/** OpenRouter free-model discovery (`openrouter_free_models`). */
export type {
  FreeModel,
  FreeModelsResult,
  PinnedInfo,
  /** `'free' | 'no-longer-free' | 'unknown'`. */
  PinnedState,
};
/** Preview audio returned by `preview_voice` — base64 in memory, never a file. */
export type {
  AppInfo,
  Caps,
  ChunkCount,
  JobStarted,
  LibraryStats,
  ModelOption,
  ProviderCount,
  VoicePreview,
};

type IpcResult<T> = { status: 'ok'; data: T } | { status: 'error'; error: AppErrorPayload };

/**
 * A command failed with a mapped `AppError`.
 *
 * Note: failures that never reach a command body (unknown command, denied capability,
 * serialization error) surface as a plain `Error` instead — handle both.
 */
export class ApiError extends Error {
  readonly payload: AppErrorPayload;

  constructor(payload: AppErrorPayload) {
    super(payload.message);
    this.name = 'ApiError';
    this.payload = payload;
  }

  get code(): AppErrorPayload['code'] {
    return this.payload.code;
  }

  /** What the UI should offer next to the message (`docs/01-product-ux.md` §3.4). */
  get action(): AppErrorPayload['action'] {
    return this.payload.action;
  }

  get retryable(): boolean {
    return this.payload.retryable;
  }

  get detail(): string | undefined {
    return this.payload.detail;
  }
}

async function unwrap<T>(call: Promise<IpcResult<T>>): Promise<T> {
  const result = await call;
  if (result.status === 'ok') {
    return result.data;
  }
  throw new ApiError(result.error);
}

export const api = {
  // ── app & settings ────────────────────────────────────────────────────────
  /** Version, platform and resolved data directories. */
  appInfo: (): Promise<AppInfo> => unwrap(commands.appInfo()),
  /** Current non-secret settings. */
  getSettings: (): Promise<Settings> => unwrap(commands.getSettings()),
  /** Merge a patch, validate and persist. Resolves with the new settings. */
  updateSettings: (patch: SettingsPatch): Promise<Settings> =>
    unwrap(commands.updateSettings(patch)),

  // ── providers ─────────────────────────────────────────────────────────────
  /** Every provider card, in registry order. */
  listProviders: (): Promise<ProviderStatus[]> => unwrap(commands.listProviders()),
  /** Store a key in the OS keychain. No network call — `testProvider` verifies it. */
  setProviderKey: (provider: string, key: string): Promise<ProviderStatus> =>
    unwrap(commands.setProviderKey(provider, key)),
  clearProviderKey: (provider: string): Promise<ProviderStatus> =>
    unwrap(commands.clearProviderKey(provider)),
  /** Speak a short sentence once and throw the audio away. */
  testProvider: (provider: string): Promise<TestResult> => unwrap(commands.testProvider(provider)),
  /** Pick the model a provider synthesizes with (Providers card's select). */
  setProviderModel: (provider: string, model: string): Promise<ProviderStatus> =>
    unwrap(commands.setProviderModel(provider, model)),
  /** Voice catalog; `refresh` bypasses a fresh cache. */
  listVoices: (provider: string, refresh = false): Promise<VoiceList> =>
    unwrap(commands.listVoices(provider, refresh)),
  /**
   * Top free OpenRouter speech models. A fresh cache (< 24 h) answers without the
   * network unless `forceRefresh`; a failed refresh returns the cached list as stale.
   */
  openrouterFreeModels: (forceRefresh = false): Promise<FreeModelsResult> =>
    unwrap(commands.openrouterFreeModels(forceRefresh)),
  /** Pin a free model; resolves with the discovery result reflecting the new pin. */
  openrouterPinModel: (modelId: string): Promise<FreeModelsResult> =>
    unwrap(commands.openrouterPinModel(modelId)),

  // ── presets ───────────────────────────────────────────────────────────────
  listPresets: (): Promise<Preset[]> => unwrap(commands.listPresets()),
  /** Create (`id: null`) or update (`id` set) a preset. */
  savePreset: (preset: PresetInput): Promise<Preset> => unwrap(commands.savePreset(preset)),
  deletePreset: (id: string): Promise<null> => unwrap(commands.deletePreset(id)),

  // ── generation ────────────────────────────────────────────────────────────
  /** Start a job. Progress and the outcome arrive as `job://*` events. */
  synthesize: (args: SynthArgs): Promise<JobStarted> => unwrap(commands.synthesize(args)),
  /** Idempotent. */
  cancelJob: (jobId: string): Promise<null> => unwrap(commands.cancelJob(jobId)),
  /** How a text would be chunked for a provider — the composer's live counter. */
  countChunks: (text: string, provider: string): Promise<ChunkCount> =>
    unwrap(commands.countChunks(text, provider)),
  /** Speak one sentence in a voice without saving anything (voice picker preview). */
  previewVoice: (args: SynthArgs): Promise<VoicePreview> => unwrap(commands.previewVoice(args)),

  // ── library ───────────────────────────────────────────────────────────────
  listClips: (query: ClipQuery = {}): Promise<ClipPage> => unwrap(commands.listClips(query)),
  getClip: (id: string): Promise<Clip> => unwrap(commands.getClip(id)),
  /** Removes the row and the audio file. */
  deleteClip: (id: string): Promise<null> => unwrap(commands.deleteClip(id)),
  /** Title only — the filename on disk never changes. */
  renameClip: (id: string, title: string): Promise<Clip> => unwrap(commands.renameClip(id, title)),
  /** Select the clip's file in the system file manager. */
  revealClip: (id: string): Promise<null> => unwrap(commands.revealClip(id)),
  /** Open the clips folder in the system file manager. */
  revealClipsDir: (): Promise<null> => unwrap(commands.revealClipsDir()),
  /** Copy text (a clip's transcript) to the system clipboard. */
  copyText: (text: string): Promise<null> => unwrap(commands.copyText(text)),
  /** Copy a clip's absolute audio path to the clipboard (the webview never sees it). */
  copyClipPath: (id: string): Promise<null> => unwrap(commands.copyClipPath(id)),
  /** Library-wide totals for the rail footer and filter chips. */
  libraryStats: (): Promise<LibraryStats> => unwrap(commands.libraryStats()),
  /** Delete every clip and its audio file. Resolves with how many rows were removed. */
  clearClips: (): Promise<number> => unwrap(commands.clearClips()),
  /** Reveal the data folder (not just clips/) in the system file manager. */
  revealDataDir: (): Promise<null> => unwrap(commands.revealDataDir()),

  // ── misc ──────────────────────────────────────────────────────────────────
  /** Open an `https://` link in the default browser. */
  openUrl: (url: string): Promise<null> => unwrap(commands.openUrl(url)),
};
