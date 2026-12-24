/**
 * Typed listeners for the Rust → webview events (`docs/02-architecture.md` §6.2).
 *
 * Event names are part of the IPC contract; payloads reuse the command DTOs so a clip
 * looks the same whether it comes from `listClips` or from `job://done`.
 *
 * `JobProgress` is declared here rather than imported: it is an event-only payload, so
 * tauri-specta does not export it. Keep it in sync with `engine::JobProgress`
 * (`crates/gotts-core/src/engine/job.rs`).
 */

import { listen, type UnlistenFn } from '@tauri-apps/api/event';
import type { AppErrorPayload, Clip, ProviderStatus } from './client';

export const JOB_PROGRESS = 'job://progress';
export const JOB_DONE = 'job://done';
export const JOB_ERROR = 'job://error';
export const JOB_CANCELLED = 'job://cancelled';
export const PROVIDERS_CHANGED = 'providers://changed';
export const LIBRARY_CHANGED = 'library://changed';

export type JobPhase = 'preparing' | 'synthesizing' | 'assembling' | 'finalizing';

export type JobProgress = {
  jobId: string;
  phase: JobPhase;
  charsDone: number;
  charsTotal: number;
  chunkIndex: number;
  chunkTotal: number;
  /** 0–100. The only progress number the UI may render. */
  percent: number;
};

export type JobDone = { jobId: string; clip: Clip };
export type JobFailed = { jobId: string; error: AppErrorPayload };
export type JobStopped = { jobId: string };
export type LibraryChangeKind = 'added' | 'removed' | 'renamed';
export type LibraryChanged = { kind: LibraryChangeKind; id: string };

/** Every listener returns its `UnlistenFn`; call it on destroy. */
export const events = {
  onJobProgress: (handler: (payload: JobProgress) => void): Promise<UnlistenFn> =>
    listen<JobProgress>(JOB_PROGRESS, (event) => handler(event.payload)),
  onJobDone: (handler: (payload: JobDone) => void): Promise<UnlistenFn> =>
    listen<JobDone>(JOB_DONE, (event) => handler(event.payload)),
  onJobError: (handler: (payload: JobFailed) => void): Promise<UnlistenFn> =>
    listen<JobFailed>(JOB_ERROR, (event) => handler(event.payload)),
  onJobCancelled: (handler: (payload: JobStopped) => void): Promise<UnlistenFn> =>
    listen<JobStopped>(JOB_CANCELLED, (event) => handler(event.payload)),
  /** Emitted after a key change or a connection test. */
  onProvidersChanged: (handler: (cards: ProviderStatus[]) => void): Promise<UnlistenFn> =>
    listen<ProviderStatus[]>(PROVIDERS_CHANGED, (event) => handler(event.payload)),
  /** Emitted after any clip mutation made in Rust (generated, deleted, renamed). */
  onLibraryChanged: (handler: (payload: LibraryChanged) => void): Promise<UnlistenFn> =>
    listen<LibraryChanged>(LIBRARY_CHANGED, (event) => handler(event.payload)),
};
