/**
 * The one place the UI keeps state (`docs/01-product-ux.md` §4).
 *
 * Rules:
 * - Components render and dispatch; nothing here knows how a provider works.
 * - Progress comes from `job://progress` only — never recomputed in the view.
 * - Every failure lands in `error` as the Rust-side `AppError`, already mapped to copy.
 */

import type { UnlistenFn } from '@tauri-apps/api/event';
import {
  api,
  ApiError,
  type AppErrorPayload,
  type AppInfo,
  type Clip,
  type ProviderStatus,
  type Settings,
  type VoiceList,
} from '../api/client';
import { events, type JobProgress } from '../api/events';

export type Voice = VoiceList['voices'][number];
export type JobState = { id: string; progress: JobProgress };

const IDLE_PROGRESS = (jobId: string): JobProgress => ({
  jobId,
  phase: 'preparing',
  charsDone: 0,
  charsTotal: 0,
  chunkIndex: 0,
  chunkTotal: 0,
  percent: 0,
});

class AppStore {
  info = $state<AppInfo | null>(null);
  settings = $state<Settings | null>(null);
  providers = $state<ProviderStatus[]>([]);
  clips = $state<Clip[]>([]);
  total = $state(0);
  selectedId = $state<string | null>(null);
  /** Voice catalogs by provider id, as returned by `list_voices`. */
  voices = $state<Record<string, Voice[]>>({});
  voicesStale = $state<Record<string, boolean>>({});
  job = $state<JobState | null>(null);
  error = $state<AppErrorPayload | null>(null);
  toast = $state<string | null>(null);
  bootError = $state<string | null>(null);
  ready = $state(false);
  /** Bumped to ask the player to start playing the selected clip. */
  playRequest = $state(0);
  /** Jobs that finished successfully — views use this to clear their inputs. */
  completed = $state(0);

  private unlisteners: UnlistenFn[] = [];
  private toastTimer: ReturnType<typeof setTimeout> | null = null;

  get busy(): boolean {
    return this.job !== null;
  }

  get selected(): Clip | null {
    return this.clips.find((clip) => clip.id === this.selectedId) ?? null;
  }

  get activeProvider(): ProviderStatus | null {
    const id = this.settings?.activeVoice.provider;
    return this.providers.find((provider) => provider.id === id) ?? null;
  }

  /** The active voice as a catalog entry, when its provider's list is loaded. */
  get activeVoice(): Voice | null {
    const active = this.settings?.activeVoice;
    if (!active) return null;
    return (this.voices[active.provider] ?? []).find((v) => v.id === active.voiceId) ?? null;
  }

  // ── lifecycle ─────────────────────────────────────────────────────────────

  async boot(): Promise<void> {
    try {
      const [info, settings, providers] = await Promise.all([
        api.appInfo(),
        api.getSettings(),
        api.listProviders(),
      ]);
      this.info = info;
      this.settings = settings;
      this.providers = providers;
      await Promise.all([this.refreshClips(), this.loadVoices(settings.activeVoice.provider)]);
      this.subscribe();
      this.ready = true;
    } catch (err) {
      this.bootError = err instanceof Error ? err.message : String(err);
    }
  }

  destroy(): void {
    for (const unlisten of this.unlisteners) unlisten();
    this.unlisteners = [];
  }

  private subscribe(): void {
    void Promise.all([
      events.onJobProgress((payload) => {
        // A job can report before `synthesize` resolves — adopt whatever arrives first.
        if (this.job === null || this.job.id === payload.jobId) {
          this.job = { id: payload.jobId, progress: payload };
        }
      }),
      events.onJobDone(async (payload) => {
        if (this.job !== null && this.job.id !== payload.jobId) return;
        this.job = null;
        this.error = null;
        this.completed += 1;
        await this.refreshClips();
        this.select(payload.clip.id);
        if (this.settings?.autoPlay) this.playRequest += 1;
      }),
      events.onJobError((payload) => {
        if (this.job !== null && this.job.id !== payload.jobId) return;
        this.job = null;
        this.error = payload.error;
      }),
      events.onJobCancelled((payload) => {
        if (this.job !== null && this.job.id !== payload.jobId) return;
        this.job = null;
        this.showToast('Generation cancelled');
      }),
      events.onProvidersChanged((cards) => {
        this.providers = cards;
      }),
      events.onLibraryChanged(() => {
        void this.refreshClips();
      }),
    ]).then((unlisteners) => {
      this.unlisteners = unlisteners;
    });
  }

  // ── data ──────────────────────────────────────────────────────────────────

  async refreshClips(): Promise<void> {
    try {
      const page = await api.listClips({ limit: 200 });
      this.clips = page.clips;
      this.total = page.total;
      if (this.selectedId !== null && !page.clips.some((clip) => clip.id === this.selectedId)) {
        this.selectedId = null;
      }
    } catch (err) {
      this.fail(err);
    }
  }

  async loadVoices(provider: string, refresh = false): Promise<void> {
    try {
      const list = await api.listVoices(provider, refresh);
      this.voices = { ...this.voices, [provider]: list.voices };
      this.voicesStale = { ...this.voicesStale, [provider]: list.stale };
    } catch (err) {
      this.fail(err);
    }
  }

  /**
   * Switch provider: load its catalog, then select the voice the backend says always
   * exists (falling back to the first one). The model is left to the backend — it
   * resolves the provider's configured model itself.
   */
  async setProvider(provider: string): Promise<void> {
    if (!this.voices[provider]) await this.loadVoices(provider);
    const catalog = this.voices[provider] ?? [];
    const card = this.providers.find((entry) => entry.id === provider);
    const voice = catalog.find((entry) => entry.id === card?.defaultVoice) ?? catalog[0];
    if (voice) await this.setActiveVoice(provider, voice);
  }

  async setActiveVoice(provider: string, voice: Voice): Promise<void> {
    await this.patch({
      activeVoice: { provider, model: null, voiceId: voice.id, voiceName: voice.name },
    });
  }

  async patch(patch: Parameters<typeof api.updateSettings>[0]): Promise<Settings | null> {
    try {
      const next = await api.updateSettings(patch);
      this.settings = next;
      return next;
    } catch (err) {
      this.fail(err);
      return null;
    }
  }

  // ── generation ────────────────────────────────────────────────────────────

  async generate(text: string, speed: number | null, style: string): Promise<void> {
    const active = this.settings?.activeVoice;
    if (!active || this.busy) return;
    this.error = null;
    try {
      const started = await api.synthesize({
        provider: active.provider,
        model: active.model,
        voiceId: active.voiceId,
        voiceName: active.voiceName,
        text,
        style: style.trim() === '' ? null : style.trim(),
        speed,
      });
      if (this.job === null)
        this.job = { id: started.jobId, progress: IDLE_PROGRESS(started.jobId) };
    } catch (err) {
      this.fail(err);
    }
  }

  async stop(): Promise<void> {
    if (!this.job) return;
    try {
      await api.cancelJob(this.job.id);
    } catch (err) {
      this.fail(err);
    }
  }

  // ── library ───────────────────────────────────────────────────────────────

  select(id: string | null): void {
    this.selectedId = id;
  }

  async remove(id: string): Promise<void> {
    try {
      await api.deleteClip(id);
      if (this.selectedId === id) this.selectedId = null;
      await this.refreshClips();
      this.showToast('Clip deleted');
    } catch (err) {
      this.fail(err);
    }
  }

  async rename(id: string, title: string): Promise<void> {
    try {
      const clip = await api.renameClip(id, title);
      this.clips = this.clips.map((existing) => (existing.id === clip.id ? clip : existing));
    } catch (err) {
      this.fail(err);
    }
  }

  // ── keys ──────────────────────────────────────────────────────────────────

  async saveKey(provider: string, key: string): Promise<boolean> {
    try {
      await api.setProviderKey(provider, key);
      this.showToast('Key saved');
      return true;
    } catch (err) {
      this.fail(err);
      return false;
    }
  }

  async clearKey(provider: string): Promise<void> {
    try {
      await api.clearProviderKey(provider);
    } catch (err) {
      this.fail(err);
    }
  }

  async testProvider(provider: string): Promise<boolean> {
    try {
      const result = await api.testProvider(provider);
      if (result.ok) {
        this.error = null;
        this.showToast(`Works · ${result.detail}`);
      } else if (result.error) {
        this.error = result.error;
      }
      return result.ok;
    } catch (err) {
      this.fail(err);
      return false;
    }
  }

  // ── feedback ──────────────────────────────────────────────────────────────

  showToast(message: string): void {
    this.toast = message;
    if (this.toastTimer) clearTimeout(this.toastTimer);
    this.toastTimer = setTimeout(() => {
      this.toast = null;
    }, 2600);
  }

  dismissError(): void {
    this.error = null;
  }

  /** Surface a failure raised in a component (an opener call, a clipboard write…). */
  report(err: unknown): void {
    this.fail(err);
  }

  /** Anything that is not a mapped `AppError` still has to reach the user. */
  private fail(err: unknown): void {
    this.error =
      err instanceof ApiError
        ? err.payload
        : {
            code: 'E_IO',
            message: err instanceof Error ? err.message : String(err),
            retryable: false,
          };
  }
}

export const app = new AppStore();
