/**
 * The one place the UI keeps state (`docs/01-product-ux.md` §3–§7).
 *
 * Rules:
 * - Components render and dispatch; nothing here knows how a provider works.
 * - Progress comes from `job://progress` only — never recomputed in the view.
 * - Every failure lands in `error` as the Rust-side `AppError`, already mapped to copy.
 */

import type { UnlistenFn } from '@tauri-apps/api/event';
import { untrack } from 'svelte';
import { en } from '../i18n/en';
import {
  api,
  ApiError,
  type AppErrorPayload,
  type AppInfo,
  type Clip,
  type FreeModelsResult,
  type LibraryStats,
  type Preset,
  type PresetInput,
  type ProviderStatus,
  type Settings,
  type SettingsPatch,
  type SynthArgs,
  type TestResult,
  type VoiceList,
} from '../api/client';
import { events, type JobProgress } from '../api/events';

export type Voice = VoiceList['voices'][number];
export type JobState = { id: string; progress: JobProgress };
export type View = 'main' | 'settings';
export type SettingsTab = 'general' | 'providers' | 'shortcuts' | 'about';
export type Toast = { id: number; message: string; action?: { label: string; run: () => void } };
/** The composer's inline error banner: the mapped Rust error plus what failed. */
export type ComposerError = { payload: AppErrorPayload; args: SynthArgs | null };
/** `null` = closed; `presetId: null` = creating a new preset. */
export type PresetEditorState = { presetId: string | null } | null;

export const PAGE_SIZE = 50;
/** Above this many characters the counter turns warn (`docs/01-product-ux.md` §3.2). */
export const LONG_TEXT_CHARS = 20_000;
/** Hard ceiling — Generate disables above it. */
export const MAX_TEXT_CHARS = 50_000;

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
  presets = $state<Preset[]>([]);
  /** Session-only preset selection; `SettingsPatch` does not persist it. */
  activePresetId = $state<string | null>(null);

  // ── library ───────────────────────────────────────────────────────────────
  clips = $state<Clip[]>([]);
  total = $state(0);
  nextOffset = $state<number | null>(null);
  stats = $state<LibraryStats | null>(null);
  selectedId = $state<string | null>(null);
  /** Last known copy of the selected clip — survives a page reset that drops it from `clips`. */
  selectedCache = $state<Clip | null>(null);
  loadingClips = $state(false);
  loadingMore = $state(false);
  /** Rail search box text (debounced before it reaches `list_clips`). */
  queryText = $state('');
  queryProvider = $state<string | null>(null);
  private clipSeq = 0;
  private searchTimer: ReturnType<typeof setTimeout> | null = null;

  // ── composer ──────────────────────────────────────────────────────────────
  draft = $state('');
  /** Live value of the style field when no preset is selected. */
  styleText = $state('');
  /** Session-only manual speed (presets override it). */
  manualSpeed = $state(1);

  // ── voices ────────────────────────────────────────────────────────────────
  voices = $state<Record<string, Voice[]>>({});
  voicesLoading = $state<Record<string, boolean>>({});
  voiceErrors = $state<Record<string, string | null>>({});

  // ── openrouter discovery (`docs/05-algorithms.md` §8) ─────────────────────
  /** Top-5 free models + cache metadata. `null` until the first successful load. */
  openrouterResult = $state<FreeModelsResult | null>(null);
  openrouterLoading = $state(false);
  openrouterError = $state<string | null>(null);
  /** Id of the model currently being pinned, if any. */
  openrouterPinning = $state<string | null>(null);

  // ── generation ────────────────────────────────────────────────────────────
  job = $state<JobState | null>(null);
  error = $state<ComposerError | null>(null);
  lastArgs = $state<SynthArgs | null>(null);
  completed = $state(0);

  // ── player signals (PlayerBar owns the <audio> element) ───────────────────
  /** Bumped when a *new* selection should start playing. */
  playTick = $state(0);
  /** Bumped to toggle play/pause on the current clip. */
  toggleTick = $state(0);

  // ── provider page ─────────────────────────────────────────────────────────
  testing = $state<string | null>(null);
  tests = $state<Record<string, TestResult | null>>({});
  savingKey = $state<string | null>(null);

  // ── shell / overlays ──────────────────────────────────────────────────────
  view = $state<View>('main');
  settingsTab = $state<SettingsTab>('general');
  voicePickerOpen = $state(false);
  presetEditor = $state<PresetEditorState>(null);
  paletteOpen = $state(false);
  focusSearchTick = $state(0);
  focusComposerTick = $state(0);

  toast = $state<Toast | null>(null);
  bootError = $state<string | null>(null);
  ready = $state(false);

  private unlisteners: UnlistenFn[] = [];
  private toastTimer: ReturnType<typeof setTimeout> | null = null;
  private toastSeq = 0;
  private styleTimer: ReturnType<typeof setTimeout> | null = null;
  private refreshTimer: ReturnType<typeof setTimeout> | null = null;

  // ── getters ───────────────────────────────────────────────────────────────

  get busy(): boolean {
    return this.job !== null;
  }

  get selected(): Clip | null {
    const inPage = this.clips.find((clip) => clip.id === this.selectedId);
    if (inPage) return inPage;
    return this.selectedCache?.id === this.selectedId ? this.selectedCache : null;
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

  get activePreset(): Preset | null {
    return this.presets.find((preset) => preset.id === this.activePresetId) ?? null;
  }

  /** Style that will be sent: the selected preset's, else the field. */
  get effectiveStyle(): string {
    const preset = this.activePreset;
    return preset ? (preset.style ?? '') : this.styleText;
  }

  /** Speed shown on the chip / sent: the selected preset's, else the manual one. */
  get effectiveSpeed(): number {
    const preset = this.activePreset;
    return preset?.speed ?? this.manualSpeed;
  }

  /** True when the active provider is keyed and has no key stored. */
  get activeNeedsAttention(): boolean {
    const card = this.activeProvider;
    return card !== null && card.needsKey && !card.hasKey;
  }

  // ── lifecycle ─────────────────────────────────────────────────────────────

  async boot(): Promise<void> {
    try {
      const [info, settings, providers, presets] = await Promise.all([
        api.appInfo(),
        api.getSettings(),
        api.listProviders(),
        api.listPresets(),
      ]);
      this.info = info;
      this.settings = settings;
      this.providers = providers;
      this.presets = presets;
      this.styleText = settings.style;
      await Promise.all([this.refreshLibrary(), this.loadVoices(settings.activeVoice.provider)]);
      if (this.isUsable('openrouter')) void this.loadOpenRouterModels(false);
      this.subscribe();
      this.ready = true;
    } catch (err) {
      this.bootError = err instanceof Error ? err.message : String(err);
    }
  }

  destroy(): void {
    for (const unlisten of this.unlisteners) unlisten();
    this.unlisteners = [];
    if (this.searchTimer) clearTimeout(this.searchTimer);
    if (this.toastTimer) clearTimeout(this.toastTimer);
    if (this.styleTimer) clearTimeout(this.styleTimer);
    if (this.refreshTimer) clearTimeout(this.refreshTimer);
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
        this.showToast(en.toast.clipSaved);
        // The new clip is the newest row: drop filters so it is visible.
        if (this.queryText !== '' || this.queryProvider !== null) {
          this.queryText = '';
          this.queryProvider = null;
        }
        await this.refreshLibrary();
        const visible = this.clips.some((clip) => clip.id === payload.clip.id);
        this.select(payload.clip.id, visible && (this.settings?.autoPlay ?? true));
      }),
      events.onJobError((payload) => {
        if (this.job !== null && this.job.id !== payload.jobId) return;
        this.job = null;
        this.error = { payload: payload.error, args: this.lastArgs };
      }),
      events.onJobCancelled((payload) => {
        if (this.job !== null && this.job.id !== payload.jobId) return;
        this.job = null;
        this.showToast(en.toast.cancelled);
      }),
      events.onProvidersChanged((cards) => {
        this.providers = cards;
        // A freshly saved OpenRouter key unlocks discovery.
        if (this.isUsable('openrouter') && this.openrouterResult === null) {
          void this.loadOpenRouterModels(false);
        }
      }),
      events.onLibraryChanged(() => {
        this.scheduleLibraryRefresh();
      }),
    ]).then((unlisteners) => {
      this.unlisteners = unlisteners;
    });
  }

  // ── library ───────────────────────────────────────────────────────────────

  private async fetchClips(reset: boolean): Promise<void> {
    const seq = ++this.clipSeq;
    if (reset) this.loadingClips = true;
    else this.loadingMore = true;
    try {
      const page = await api.listClips({
        text: this.queryText.trim() === '' ? null : this.queryText.trim(),
        provider: this.queryProvider,
        limit: PAGE_SIZE,
        offset: reset ? 0 : this.clips.length,
      });
      if (seq !== this.clipSeq) return;
      this.clips = reset ? page.clips : [...this.clips, ...page.clips];
      this.total = page.total;
      this.nextOffset = page.nextOffset;
    } catch (err) {
      this.report(err);
    } finally {
      if (seq === this.clipSeq) {
        this.loadingClips = false;
        this.loadingMore = false;
      }
    }
  }

  async refreshLibrary(): Promise<void> {
    await Promise.all([this.fetchClips(true), this.refreshStats()]);
  }

  private async refreshStats(): Promise<void> {
    try {
      this.stats = await api.libraryStats();
    } catch (err) {
      this.report(err);
    }
  }

  /** Coalesce bursts of `library://changed` into one reload. */
  private scheduleLibraryRefresh(): void {
    if (this.refreshTimer) return;
    this.refreshTimer = setTimeout(() => {
      this.refreshTimer = null;
      void this.refreshLibrary();
    }, 60);
  }

  async loadMore(): Promise<void> {
    if (this.loadingMore || this.nextOffset === null) return;
    await this.fetchClips(false);
  }

  /** Rail search: debounced 150 ms (`docs/01-product-ux.md` §3.1). */
  setSearch(text: string): void {
    this.queryText = text;
    if (this.searchTimer) clearTimeout(this.searchTimer);
    this.searchTimer = setTimeout(() => {
      this.searchTimer = null;
      void this.fetchClips(true);
    }, 150);
  }

  setProviderFilter(provider: string | null): void {
    if (this.queryProvider === provider) return;
    this.queryProvider = provider;
    void this.fetchClips(true);
  }

  // ── voices & providers ────────────────────────────────────────────────────

  async loadVoices(provider: string, refresh = false): Promise<void> {
    this.voicesLoading = { ...this.voicesLoading, [provider]: true };
    this.voiceErrors = { ...this.voiceErrors, [provider]: null };
    try {
      const list = await api.listVoices(provider, refresh);
      this.voices = { ...this.voices, [provider]: list.voices };
    } catch (err) {
      this.voiceErrors = {
        ...this.voiceErrors,
        [provider]: err instanceof Error ? err.message : String(err),
      };
    } finally {
      this.voicesLoading = { ...this.voicesLoading, [provider]: false };
    }
  }

  /** Load a provider's catalog once (used when the picker opens). */
  ensureVoices(provider: string): void {
    if (this.voices[provider] === undefined && !this.voicesLoading[provider]) {
      void this.loadVoices(provider);
    }
  }

  getProvider(id: string): ProviderStatus | null {
    return this.providers.find((card) => card.id === id) ?? null;
  }

  // ── openrouter discovery ──────────────────────────────────────────────────

  /**
   * Load the Top-5 free OpenRouter models. Fresh cache (< 24 h) is answered by the
   * backend without the network; `force` re-runs discovery. A failed refresh comes back
   * as a stale result (never an exception) while a cache exists.
   */
  async loadOpenRouterModels(force = false): Promise<void> {
    const card = this.getProvider('openrouter');
    if (card && card.needsKey && !card.hasKey) {
      this.openrouterResult = null;
      this.openrouterError = null;
      return;
    }
    if (this.openrouterLoading) return;
    this.openrouterLoading = true;
    try {
      const result = await api.openrouterFreeModels(force);
      this.openrouterResult = result;
      this.openrouterError = null;
    } catch (err) {
      this.openrouterError = err instanceof Error ? err.message : String(err);
    } finally {
      this.openrouterLoading = false;
    }
  }

  /**
   * First load only — used by views that render the list (Providers, voice picker).
   *
   * Called from `$effect`s, so every read of reactive state is wrapped in `untrack`:
   * a tracked read of `openrouterLoading` would re-run the effect when the request
   * settles and fire a second fetch, which on a failing endpoint is an endless
   * fetch → rerender → fetch loop. A failed load therefore stays put until the user
   * hits Retry / re-saves the key (both call `loadOpenRouterModels` directly).
   */
  ensureOpenRouterModels(): void {
    const needed = untrack(
      () =>
        this.openrouterResult === null &&
        this.openrouterError === null &&
        !this.openrouterLoading &&
        this.isUsable('openrouter'),
    );
    if (!needed) return;
    untrack(() => void this.loadOpenRouterModels(false));
  }

  /**
   * Pin a free model. The backend writes the pin and makes the model's first voice the
   * active voice; here we pick up the new settings, drop the cached voice list (it is
   * derived from the pin) and reload it.
   */
  async pinOpenRouterModel(modelId: string): Promise<boolean> {
    if (this.openrouterPinning !== null) return false;
    this.openrouterPinning = modelId;
    try {
      const result = await api.openrouterPinModel(modelId);
      this.openrouterResult = result;
      this.openrouterError = null;
      this.settings = await api.getSettings();
      const nextVoices = { ...this.voices };
      delete nextVoices.openrouter;
      this.voices = nextVoices;
      await this.loadVoices('openrouter', true);
      this.reconcilePreset();
      this.showToast(en.toast.openrouterPinned);
      return true;
    } catch (err) {
      this.report(err);
      return false;
    } finally {
      this.openrouterPinning = null;
    }
  }

  /** Drop the active preset when its provider/voice no longer matches the active voice. */
  private reconcilePreset(): void {
    const preset = this.activePreset;
    const active = this.settings?.activeVoice;
    if (preset && active && !this.presetMatches(preset, active.provider, active.voiceId)) {
      this.activePresetId = null;
    }
  }

  // ── openai-compatible endpoint ────────────────────────────────────────────

  /** Persist the OpenAI-compatible endpoint fields (`docs/03` §5.4). */
  async saveOpenAiCompat(next: Partial<Settings['providers']['openaiCompat']>): Promise<boolean> {
    const current = this.settings?.providers;
    if (!current) return false;
    const providers = { ...current, openaiCompat: { ...current.openaiCompat, ...next } };
    const saved = await this.patch({ providers });
    if (!saved) return false;
    const voices = { ...this.voices };
    delete voices.openai_compat;
    this.voices = voices;
    if (this.isUsable('openai_compat')) void this.loadVoices('openai_compat', true);
    this.showToast(en.toast.endpointSaved);
    return true;
  }

  /** Whether a provider can synthesize right now (keyless, or has a key). */
  isUsable(id: string): boolean {
    const card = this.getProvider(id);
    return card !== null && (!card.needsKey || card.hasKey);
  }

  /**
   * Switch provider: load its catalog, select the voice the backend says always
   * exists (falling back to the first one). A keyed provider without a key opens
   * Providers instead.
   */
  async setProvider(provider: string): Promise<void> {
    const card = this.getProvider(provider);
    if (!card) return;
    if (card.needsKey && !card.hasKey) {
      this.openSettings('providers');
      return;
    }
    if (!this.voices[provider]) await this.loadVoices(provider);
    const catalog = this.voices[provider] ?? [];
    if (catalog.length === 0) {
      // OpenRouter with no pinned free model (or not pinned for this catalog) — the
      // pin lives on the Providers page.
      this.openSettings('providers');
      return;
    }
    const voice = catalog.find((entry) => entry.id === card.defaultVoice) ?? catalog[0];
    if (voice) await this.setActiveVoice(provider, voice, null);
  }

  async setActiveVoice(provider: string, voice: Voice, model: string | null = null): Promise<void> {
    // OpenRouter's voices belong to the pinned model; the caller never passes a model.
    if (provider === 'openrouter' && model === null) {
      model = this.settings?.providers.openrouter.pinnedModel ?? null;
    }
    const next = await this.patch({
      activeVoice: { provider, model, voiceId: voice.id, voiceName: voice.name },
    });
    if (!next) return;
    const preset = this.activePreset;
    if (preset && !this.presetMatches(preset, provider, voice.id)) {
      this.activePresetId = null;
    }
  }

  private presetMatches(preset: Preset, provider: string, voiceId: string): boolean {
    if (preset.provider && preset.provider !== provider) return false;
    if (preset.voiceId && preset.voiceId !== voiceId) return false;
    return true;
  }

  async setProviderModel(provider: string, model: string): Promise<void> {
    try {
      const updated = await api.setProviderModel(provider, model);
      this.providers = this.providers.map((card) => (card.id === updated.id ? updated : card));
    } catch (err) {
      this.report(err);
    }
  }

  async patch(patch: SettingsPatch): Promise<Settings | null> {
    try {
      const next = await api.updateSettings(patch);
      this.settings = next;
      return next;
    } catch (err) {
      this.report(err);
      return null;
    }
  }

  async toggleTheme(): Promise<void> {
    const resolved = document.documentElement.dataset.theme;
    await this.patch({ theme: resolved === 'light' ? 'dark' : 'light' });
  }

  // ── composer ──────────────────────────────────────────────────────────────

  /** Style field edits: deselect any preset (it no longer matches) and persist debounced. */
  setStyle(text: string): void {
    this.styleText = text;
    if (this.activePresetId !== null) this.activePresetId = null;
    if (this.styleTimer) clearTimeout(this.styleTimer);
    this.styleTimer = setTimeout(() => {
      this.styleTimer = null;
      void this.patch({ style: this.styleText });
    }, 400);
  }

  setSpeed(speed: number): void {
    this.manualSpeed = speed;
    if (this.activePresetId !== null) this.activePresetId = null;
  }

  clearDraft(): void {
    const previous = this.draft;
    if (previous === '') return;
    this.draft = '';
    this.showToast(en.toast.cleared, {
      label: en.toast.undo,
      run: () => {
        this.draft = previous;
      },
      duration: 5000,
    });
  }

  /** Re-generate a clip: prefill text, style, speed and (when usable) provider + voice. */
  async prefillFromClip(clip: Clip): Promise<void> {
    this.activePresetId = null;
    this.draft = clip.text;
    this.styleText = clip.style ?? '';
    this.manualSpeed = clip.speed ?? 1;
    this.error = null;
    this.view = 'main';
    if (this.isUsable(clip.provider)) {
      await this.patch({
        activeVoice: {
          provider: clip.provider,
          model: clip.model,
          voiceId: clip.voiceId,
          voiceName: clip.voiceName,
        },
      });
      this.ensureVoices(clip.provider);
    }
    this.focusComposer();
  }

  focusComposer(): void {
    if (this.view !== 'main') this.view = 'main';
    this.closeOverlays();
    this.focusComposerTick += 1;
  }

  focusSearch(): void {
    this.closeOverlays();
    this.focusSearchTick += 1;
  }

  // ── presets ───────────────────────────────────────────────────────────────

  async reloadPresets(): Promise<void> {
    try {
      this.presets = await api.listPresets();
      if (this.activePresetId && !this.presets.some((p) => p.id === this.activePresetId)) {
        this.activePresetId = null;
      }
    } catch (err) {
      this.report(err);
    }
  }

  /** Toggle: clicking the selected preset again returns to custom style/speed. */
  async applyPreset(preset: Preset): Promise<void> {
    this.presetEditor = null;
    if (this.activePresetId === preset.id) {
      this.activePresetId = null;
      return;
    }
    this.activePresetId = preset.id;
    if (preset.speed != null) this.manualSpeed = preset.speed;
    if (preset.provider && preset.voiceId && this.isUsable(preset.provider)) {
      this.ensureVoices(preset.provider);
      await this.patch({
        activeVoice: {
          provider: preset.provider,
          model: preset.model ?? null,
          voiceId: preset.voiceId,
          voiceName: preset.voiceName ?? null,
        },
      });
    }
  }

  async savePreset(input: PresetInput): Promise<Preset | null> {
    try {
      const saved = await api.savePreset(input);
      await this.reloadPresets();
      this.showToast(en.toast.presetSaved);
      return saved;
    } catch (err) {
      this.report(err);
      return null;
    }
  }

  async deletePreset(id: string): Promise<void> {
    try {
      await api.deletePreset(id);
      if (this.activePresetId === id) this.activePresetId = null;
      await this.reloadPresets();
      this.showToast(en.toast.presetDeleted);
    } catch (err) {
      this.report(err);
    }
  }

  // ── generation ────────────────────────────────────────────────────────────

  /** Build synthesis args from the current composer state (null if nothing is selected). */
  buildArgs(overrides: Partial<SynthArgs> = {}): SynthArgs | null {
    const active = this.settings?.activeVoice;
    if (!active) return null;
    const preset = this.activePreset;
    const style = preset
      ? (preset.style ?? null)
      : this.styleText.trim() === ''
        ? null
        : this.styleText.trim();
    const speed = preset
      ? (preset.speed ?? null)
      : this.manualSpeed === 1
        ? null
        : this.manualSpeed;
    return {
      provider: active.provider,
      model: active.model ?? null,
      voiceId: active.voiceId,
      voiceName: active.voiceName ?? null,
      text: this.draft,
      style,
      speed,
      presetId: preset?.id ?? null,
      ...overrides,
    };
  }

  async generate(): Promise<void> {
    if (this.busy) return;
    const args = this.buildArgs();
    if (!args || args.text.trim() === '') return;
    await this.run(args);
  }

  /** Retry the last failed generation (`lastArgs` carries the text that failed). */
  async retry(): Promise<void> {
    if (this.busy || !this.lastArgs) return;
    await this.run(this.lastArgs);
  }

  /** Fallback offered on the error banner: same text, Edge TTS, no key needed. */
  async tryWithEdge(): Promise<void> {
    if (this.busy) return;
    const card = this.getProvider('edge');
    const text = this.error?.args?.text ?? this.lastArgs?.text ?? this.draft;
    if (!card || text.trim() === '') return;
    if (!this.voices['edge']) await this.loadVoices('edge');
    const catalog = this.voices['edge'] ?? [];
    const voice = catalog.find((entry) => entry.id === card.defaultVoice) ?? catalog[0];
    await this.run({
      provider: 'edge',
      model: null,
      voiceId: voice?.id ?? card.defaultVoice,
      voiceName: voice?.name ?? null,
      text,
      style: null,
      speed: null,
      presetId: null,
    });
  }

  private async run(args: SynthArgs): Promise<void> {
    if (this.busy) return;
    this.error = null;
    this.lastArgs = args;
    try {
      const started = await api.synthesize(args);
      if (this.job === null) {
        this.job = { id: started.jobId, progress: IDLE_PROGRESS(started.jobId) };
      }
    } catch (err) {
      this.report(err, args);
    }
  }

  async stop(): Promise<void> {
    if (!this.job) return;
    try {
      await api.cancelJob(this.job.id);
    } catch (err) {
      this.report(err);
    }
  }

  // ── player ────────────────────────────────────────────────────────────────

  /**
   * Select a clip. A different clip starts playing when `play` is true; clicking the
   * already-selected clip toggles play/pause instead.
   */
  select(id: string, play = true): void {
    if (this.selectedId === id) {
      if (play) this.toggleTick += 1;
      return;
    }
    this.selectedId = id;
    this.selectedCache = this.clips.find((clip) => clip.id === id) ?? null;
    if (play) this.playTick += 1;
  }

  togglePlay(): void {
    if (this.selectedId === null) return;
    if (this.view !== 'main') return;
    this.toggleTick += 1;
  }

  // ── clip mutations ────────────────────────────────────────────────────────

  async removeClip(id: string): Promise<void> {
    try {
      await api.deleteClip(id);
      if (this.selectedId === id) {
        this.selectedId = null;
        this.selectedCache = null;
      }
      this.showToast(en.toast.deleted);
      this.scheduleLibraryRefresh();
    } catch (err) {
      this.report(err);
    }
  }

  async renameClip(id: string, title: string): Promise<void> {
    const trimmed = title.trim();
    if (trimmed === '') return;
    try {
      const clip = await api.renameClip(id, trimmed);
      this.clips = this.clips.map((existing) => (existing.id === clip.id ? clip : existing));
      this.showToast(en.toast.clipRenamed);
    } catch (err) {
      this.report(err);
    }
  }

  async copyClipText(text: string): Promise<void> {
    try {
      await api.copyText(text);
      this.showToast(en.toast.copied);
    } catch (err) {
      this.report(err);
    }
  }

  async copyClipPath(id: string): Promise<void> {
    try {
      await api.copyClipPath(id);
      this.showToast(en.toast.copied);
    } catch (err) {
      this.report(err);
    }
  }

  async revealClip(id: string): Promise<void> {
    try {
      await api.revealClip(id);
    } catch (err) {
      this.report(err);
    }
  }

  async revealClipsDir(): Promise<void> {
    try {
      await api.revealClipsDir();
    } catch (err) {
      this.report(err);
    }
  }

  async revealDataDir(): Promise<void> {
    try {
      await api.revealDataDir();
    } catch (err) {
      this.report(err);
    }
  }

  async openUrl(url: string): Promise<void> {
    try {
      await api.openUrl(url);
    } catch (err) {
      this.report(err);
    }
  }

  async clearClips(): Promise<void> {
    try {
      await api.clearClips();
      this.selectedId = null;
      this.selectedCache = null;
      this.showToast(en.settings.about.cleared);
      await this.refreshLibrary();
    } catch (err) {
      this.report(err);
    }
  }

  // ── keys & tests ──────────────────────────────────────────────────────────

  async saveKey(provider: string, key: string): Promise<boolean> {
    this.savingKey = provider;
    try {
      const status = await api.setProviderKey(provider, key);
      this.providers = this.providers.map((card) => (card.id === status.id ? status : card));
      this.tests = { ...this.tests, [provider]: null };
      this.showToast(en.toast.keySaved);
      if (provider === 'openrouter') void this.loadOpenRouterModels(false);
      if (provider === 'openai_compat') void this.loadVoices(provider, true);
      return true;
    } catch (err) {
      this.report(err);
      return false;
    } finally {
      this.savingKey = null;
    }
  }

  async clearKey(provider: string): Promise<void> {
    try {
      const status = await api.clearProviderKey(provider);
      this.providers = this.providers.map((card) => (card.id === status.id ? status : card));
      this.tests = { ...this.tests, [provider]: null };
      if (provider === 'openrouter') {
        this.openrouterResult = null;
        this.openrouterError = null;
        const voices = { ...this.voices };
        delete voices.openrouter;
        this.voices = voices;
      }
      if (provider === 'openai_compat') {
        const voices = { ...this.voices };
        delete voices.openai_compat;
        this.voices = voices;
      }
    } catch (err) {
      this.report(err);
    }
  }

  async testProvider(provider: string): Promise<TestResult | null> {
    if (this.testing !== null) return null;
    this.testing = provider;
    try {
      const result = await api.testProvider(provider);
      this.tests = { ...this.tests, [provider]: result };
      return result;
    } catch (err) {
      const payload: AppErrorPayload =
        err instanceof ApiError
          ? err.payload
          : {
              code: 'E_IO',
              message: err instanceof Error ? err.message : String(err),
              retryable: false,
            };
      const failed: TestResult = { ok: false, elapsedMs: 0, detail: '', error: payload };
      this.tests = { ...this.tests, [provider]: failed };
      return failed;
    } finally {
      this.testing = null;
    }
  }

  // ── overlays & feedback ───────────────────────────────────────────────────

  openSettings(tab: SettingsTab = 'general'): void {
    this.closeOverlays();
    this.view = 'settings';
    this.settingsTab = tab;
    if (tab === 'providers') this.ensureOpenRouterModels();
  }

  closeSettings(): void {
    if (this.view === 'settings') this.view = 'main';
  }

  private closeOverlays(): void {
    this.voicePickerOpen = false;
    this.presetEditor = null;
    this.paletteOpen = false;
  }

  openVoicePicker(): void {
    this.closeOverlays();
    this.view = 'main';
    this.voicePickerOpen = true;
  }

  toggleVoicePicker(): void {
    if (this.voicePickerOpen) this.voicePickerOpen = false;
    else this.openVoicePicker();
  }

  closeVoicePicker(): void {
    this.voicePickerOpen = false;
  }

  openPresetEditor(presetId: string | null): void {
    this.closeOverlays();
    this.presetEditor = { presetId };
  }

  closePresetEditor(): void {
    this.presetEditor = null;
  }

  openPalette(): void {
    this.closeOverlays();
    this.paletteOpen = true;
  }

  closePalette(): void {
    this.paletteOpen = false;
  }

  showToast(
    message: string,
    opts: { label?: string; run?: () => void; duration?: number } = {},
  ): void {
    this.toastSeq += 1;
    this.toast = {
      id: this.toastSeq,
      message,
      action: opts.label && opts.run ? { label: opts.label, run: opts.run } : undefined,
    };
    if (this.toastTimer) clearTimeout(this.toastTimer);
    this.toastTimer = setTimeout(() => {
      this.toast = null;
    }, opts.duration ?? 4000);
  }

  runToastAction(): void {
    const toast = this.toast;
    this.dismissToast();
    toast?.action?.run();
  }

  dismissToast(): void {
    if (this.toastTimer) clearTimeout(this.toastTimer);
    this.toastTimer = null;
    this.toast = null;
  }

  dismissError(): void {
    this.error = null;
  }

  /** Surface a failure raised in a component (an opener call, a clipboard write…). */
  report(err: unknown, args: SynthArgs | null = null): void {
    const payload: AppErrorPayload =
      err instanceof ApiError
        ? err.payload
        : {
            code: 'E_IO',
            message: err instanceof Error ? err.message : String(err),
            retryable: false,
          };
    // In Settings the composer banner is not on screen — surface it as a toast instead.
    if (this.view === 'settings') {
      this.showToast(payload.message);
      return;
    }
    this.error = { payload, args: args ?? this.lastArgs };
  }
}

export const app = new AppStore();
