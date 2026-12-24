/**
 * Typed IPC wrappers over the generated bindings (`src/lib/api/bindings.ts`).
 *
 * Every command resolves to `{ status: "ok", data }` or `{ status: "error", error }`
 * (tauri-specta `ErrorHandlingMode::Result`). Callers of this module never see that
 * envelope: they get the data or an {@link ApiError} carrying the Rust-side `AppError`
 * (already mapped to user-facing copy — see `crates/gotts-core/src/error.rs`).
 */

import { commands } from './bindings';
import type {
  AppError_Serialize,
  AppInfo,
  Settings_Serialize,
  SettingsPatch_Deserialize,
} from './bindings';

/** `get_settings` result. */
export type Settings = Settings_Serialize;
/** `update_settings` argument. */
export type SettingsPatch = SettingsPatch_Deserialize;
/** Error payload as it arrives from Rust. */
export type AppErrorPayload = AppError_Serialize;
export type { AppInfo };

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
  /** Version, platform and resolved data directories. */
  appInfo: (): Promise<AppInfo> => unwrap(commands.appInfo()),
  /** Current non-secret settings. */
  getSettings: (): Promise<Settings> => unwrap(commands.getSettings()),
  /** Merge a patch, validate and persist. Resolves with the new settings. */
  updateSettings: (patch: SettingsPatch): Promise<Settings> =>
    unwrap(commands.updateSettings(patch)),
  /** Open the clips folder in the system file manager. */
  revealClipsDir: (): Promise<null> => unwrap(commands.revealClipsDir()),
};
