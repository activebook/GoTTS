<script lang="ts">
  import { tick } from 'svelte';
  import { api, type ProviderStatus, type SynthArgs, type VoicePreview } from '../api/client';
  import { en } from '../i18n/en';
  import {
    initials,
    providerColor,
    providerName,
    providerSectionLabel,
    relativeTime,
  } from '../format';
  import { app, type Voice } from '../state/app.svelte';
  import { restoreFocusOnClose } from '../focus';
  import Icon from './Icon.svelte';

  let { onclose }: { onclose: () => void } = $props();

  type Row = {
    key: string;
    card: ProviderStatus;
    voice: Voice;
    locked: boolean;
    selected: boolean;
  };
  /** A free OpenRouter model other than the pinned one (pin to load its voices). */
  type ModelRow = {
    key: string;
    id: string;
    name: string;
    sub: string;
    free: boolean;
  };
  type Section = {
    id: string;
    label: string;
    locked: boolean;
    hasKey: boolean;
    loading: boolean;
    error: string | null;
    rows: Row[];
    modelRows: ModelRow[];
    openrouter: boolean;
    updatedNote: string | null;
  };

  /** Preview blobs are cached for the session, keyed `provider:voice` (`docs/01` §4). */
  const previewCache = new Map<string, VoicePreview>();
  const MAX_PREVIEW_CACHE = 24;
  const PREVIEW_HOVER_MS = 300;

  let panel: HTMLDivElement | undefined = $state();
  let searchEl: HTMLInputElement | undefined = $state();
  let query = $state('');
  let cursor = $state(0);
  let previewKey = $state<string | null>(null);
  let previewPlaying = $state(false);
  let previewErrorKey = $state<string | null>(null);
  let audio: HTMLAudioElement | null = null;
  let previewByHover = false;
  let hoverTimer: ReturnType<typeof setTimeout> | null = null;

  // Keeps "updated N min ago" fresh while the popover stays open.
  let tickNow = $state(Date.now());
  $effect(() => {
    const timer = setInterval(() => (tickNow = Date.now()), 30_000);
    return () => clearInterval(timer);
  });

  function haystack(card: ProviderStatus, voice: Voice): string {
    return [voice.name, voice.id, voice.lang ?? '', voice.gender ?? '', ...voice.tags, card.name]
      .join(' ')
      .toLowerCase();
  }

  function matches(hay: string, tokens: string[]): boolean {
    return tokens.every((token) => hay.includes(token));
  }

  function rank(voice: Voice, tokens: string[]): number {
    if (tokens.length === 0) return 0;
    const first = tokens[0]!;
    const name = voice.name.toLowerCase();
    const id = voice.id.toLowerCase();
    if (name.startsWith(first) || id.startsWith(first)) return 0;
    if (name.split(/\s+/).some((word) => word.startsWith(first))) return 1;
    return 2;
  }

  function openrouterModelRows(card: ProviderStatus, tokens: string[]): ModelRow[] {
    const result = app.openrouterResult;
    if (!result || (card.needsKey && !card.hasKey)) return [];
    const pinnedId = app.settings?.providers.openrouter.pinnedModel ?? null;
    const out: ModelRow[] = [];

    // A pin that vanished from the free list (or couldn't be checked offline) stays
    // visible at the top; clicking it leads to Providers where it can be replaced.
    const pinned = result.pinned;
    if (pinned && pinned.state !== 'free' && !result.models.some((m) => m.id === pinned.id)) {
      const hay = `${pinned.name} ${pinned.id} openrouter ${pinned.state}`.toLowerCase();
      if (matches(hay, tokens)) {
        const note =
          pinned.state === 'no-longer-free' ? en.openrouter.noLongerFree : en.openrouter.unknownPin;
        out.push({
          key: `or-model:${pinned.id}`,
          id: pinned.id,
          name: pinned.name,
          sub: `${pinned.id} · ${note}`,
          free: false,
        });
      }
    }

    for (const model of result.models) {
      if (model.id === pinnedId) continue; // pinned model's voices are real voice rows
      const hay = `${model.name} ${model.id} openrouter`.toLowerCase();
      if (!matches(hay, tokens)) continue;
      out.push({
        key: `or-model:${model.id}`,
        id: model.id,
        name: model.name,
        sub: en.openrouter.modelSub(model.id, model.voices.length),
        free: true,
      });
    }
    return out;
  }

  const sections = $derived.by((): Section[] => {
    const tokens = query.toLowerCase().split(/\s+/).filter(Boolean);
    const out: Section[] = [];
    for (const card of app.providers) {
      const locked = card.needsKey && !card.hasKey;
      const loading = app.voicesLoading[card.id] === true;
      const error = app.voiceErrors[card.id] ?? null;
      const catalog = app.voices[card.id] ?? [];
      const active = app.settings?.activeVoice;
      const rows: Row[] = locked
        ? []
        : catalog
            .filter((voice) => matches(haystack(card, voice), tokens))
            .map((voice, index) => ({ voice, index, score: rank(voice, tokens) }))
            .sort((a, b) => a.score - b.score || a.index - b.index)
            .map(({ voice }) => ({
              key: `${card.id}:${voice.id}`,
              card,
              voice,
              locked: false,
              selected: active?.provider === card.id && active.voiceId === voice.id,
            }));
      const openrouter = card.id === 'openrouter';
      const modelRows = openrouter && !locked ? openrouterModelRows(card, tokens) : [];
      const updatedNote =
        openrouter && !locked && app.openrouterResult
          ? en.openrouter.updated(relativeTime(app.openrouterResult.fetchedAt, tickNow))
          : null;
      const visible = locked
        ? tokens.length === 0 || matches(card.name.toLowerCase(), tokens)
        : rows.length > 0 || modelRows.length > 0 || (openrouter && tokens.length === 0);
      if (!visible && !loading && !error) continue;
      out.push({
        id: card.id,
        label: providerSectionLabel(card.id, card.tier),
        locked,
        hasKey: card.hasKey,
        loading: openrouter ? loading || app.openrouterLoading : loading,
        error,
        rows,
        modelRows,
        openrouter,
        updatedNote,
      });
    }
    return out;
  });

  /** Flattened rows for keyboard navigation + the 60-row cap (`docs/01` §4). */
  const flat = $derived(sections.flatMap((section) => section.rows).slice(0, 60));

  // Ensure every provider's catalog is requested once the picker opens; OpenRouter
  // also needs its free-model list for the "other free models" rows.
  $effect(() => {
    for (const card of app.providers) app.ensureVoices(card.id);
    app.ensureOpenRouterModels();
  });

  // Focus the search field on mount; stop any preview when the popover unmounts, and hand
  // the caret back to the voice chip (⌘K then Esc should leave you where you were).
  $effect(() => {
    void tick().then(() => searchEl?.focus());
    const handBack = restoreFocusOnClose(() => panel ?? null);
    return () => {
      if (hoverTimer) clearTimeout(hoverTimer);
      stopPreview();
      handBack();
    };
  });

  // Keep the cursor on a valid row when the result set changes.
  $effect(() => {
    if (cursor >= flat.length) cursor = Math.max(0, flat.length - 1);
  });

  // Close on a click outside the panel (clicks on the pill are the pill's own toggle).
  $effect(() => {
    const onPointer = (event: PointerEvent) => {
      const target = event.target;
      if (!(target instanceof Element)) return;
      if (panel?.contains(target)) return;
      if (target.closest('[data-voice-pill]')) return;
      onclose();
    };
    window.addEventListener('pointerdown', onPointer, true);
    return () => window.removeEventListener('pointerdown', onPointer, true);
  });

  /**
   * Row subtitle. Tag entries that are model ids (`inworld/inworld-tts-2:free`) repeat on
   * every row of the same section, so they stay in the row `title` instead of the visible
   * two-line label — 24 rows of the same slug was pure noise.
   */
  function isModelTag(tag: string): boolean {
    return tag.includes('/') || tag.includes(':free');
  }

  function voiceSub(card: ProviderStatus, voice: Voice): string {
    const parts: string[] = [];
    if (voice.lang) parts.push(voice.lang);
    if (voice.gender) parts.push(voice.gender);
    parts.push(...voice.tags.filter((tag) => !isModelTag(tag)).slice(0, 2));
    let text = parts.join(' · ');
    if (card.needsKey && card.hasKey === false) text += ` · ${en.voicePicker.keyRequired}`;
    return text;
  }

  async function choose(row: Row): Promise<void> {
    if (row.locked) {
      app.closeVoicePicker();
      app.openSettings('providers');
      return;
    }
    stopPreview();
    await app.setActiveVoice(row.card.id, row.voice, null);
    onclose();
  }

  /**
   * Pin a free model from the picker. The backend also makes its first voice active and
   * the store reloads the derived voice list, so the newly pinned voices appear here
   * without closing the popover (`docs/01` §4.3).
   */
  async function chooseModel(model: ModelRow): Promise<void> {
    if (!model.free) {
      app.closeVoicePicker();
      app.openSettings('providers');
      return;
    }
    stopPreview();
    const ok = await app.pinOpenRouterModel(model.id);
    if (!ok) return;
    query = '';
    cursor = 0;
  }

  function stopPreview(): void {
    if (audio) {
      audio.pause();
      audio.onended = null;
      audio.onerror = null;
      audio = null;
    }
    previewKey = null;
    previewPlaying = false;
    previewByHover = false;
  }

  function avatarBg(card: ProviderStatus): string {
    if (card.id === 'gemini') return 'linear-gradient(135deg, #4285f4, #9b72cb)';
    return providerColor(card.id);
  }

  async function startPreview(card: ProviderStatus, voice: Voice, byHover: boolean): Promise<void> {
    const key = `${card.id}:${voice.id}`;
    if (previewKey === key) {
      // Clicking the row's preview button while it plays stops it.
      if (!byHover) stopPreview();
      return;
    }
    if (card.needsKey && !card.hasKey) return;
    stopPreview();
    previewErrorKey = null;
    previewKey = key;
    previewByHover = byHover;
    try {
      let data = previewCache.get(key);
      if (!data) {
        const args: SynthArgs = {
          provider: card.id,
          model: card.selectedModel,
          voiceId: voice.id,
          voiceName: voice.name,
          text: `Hi, this is ${voice.name}.`,
        };
        data = await api.previewVoice(args);
        previewCache.set(key, data);
        if (previewCache.size > MAX_PREVIEW_CACHE) {
          const oldest = previewCache.keys().next().value;
          if (oldest !== undefined) previewCache.delete(oldest);
        }
      }
      if (previewKey !== key) return;
      const mime = data.format === 'wav' ? 'audio/wav' : 'audio/mpeg';
      const el = new Audio(`data:${mime};base64,${data.audioBase64}`);
      audio = el;
      el.onended = () => {
        if (previewKey === key) stopPreview();
      };
      el.onerror = () => {
        if (previewKey === key) {
          stopPreview();
          previewErrorKey = key;
        }
      };
      await el.play();
      if (previewKey === key) previewPlaying = true;
    } catch {
      if (previewKey === key) {
        stopPreview();
        previewErrorKey = key;
      }
    }
  }

  function rowHoverStart(row: Row): void {
    if (row.locked || row.selected) return;
    const key = row.key;
    if (previewKey === key) return;
    if (hoverTimer) clearTimeout(hoverTimer);
    hoverTimer = setTimeout(() => {
      hoverTimer = null;
      void startPreview(row.card, row.voice, true);
    }, PREVIEW_HOVER_MS);
  }

  function rowHoverEnd(): void {
    if (hoverTimer) {
      clearTimeout(hoverTimer);
      hoverTimer = null;
    }
    if (previewByHover) stopPreview();
  }

  async function moveCursor(delta: number): Promise<void> {
    if (flat.length === 0) return;
    cursor = (cursor + delta + flat.length) % flat.length;
    await tick();
    document.getElementById(`voice-opt-${cursor}`)?.scrollIntoView({ block: 'nearest' });
  }

  async function onKeydown(event: KeyboardEvent): Promise<void> {
    if (event.key === 'ArrowDown') {
      event.preventDefault();
      await moveCursor(1);
    } else if (event.key === 'ArrowUp') {
      event.preventDefault();
      await moveCursor(-1);
    } else if (event.key === 'Enter') {
      event.preventDefault();
      const row = flat[cursor];
      if (row) await choose(row);
    } else if (event.key === 'Escape') {
      event.preventDefault();
      event.stopPropagation();
      onclose();
    }
  }

  /** `loading` while the preview request is in flight, then `stop` while it plays. */
  function previewState(key: string): 'play' | 'stop' | 'loading' {
    if (previewKey === key) return previewPlaying ? 'stop' : 'loading';
    return 'play';
  }
</script>

<div
  bind:this={panel}
  class="popover-in no-drag absolute left-0 top-[42px] z-50 flex max-h-[520px] w-[420px] flex-col overflow-hidden rounded-14 border border-line bg-surface-2 shadow-popover"
>
  <div class="shrink-0 border-b border-line p-2">
    <div
      class="flex h-8 items-center gap-2 rounded-8 border border-transparent bg-surface px-2.5 focus-within:border-accent"
    >
      <Icon name="search" size={13} class="shrink-0 text-text-faint" />
      <input
        bind:this={searchEl}
        type="text"
        bind:value={query}
        placeholder={en.voicePicker.searchPlaceholder}
        aria-label={en.voicePicker.searchLabel}
        role="combobox"
        aria-expanded="true"
        aria-controls="voice-listbox"
        aria-activedescendant={flat.length > 0 ? `voice-opt-${cursor}` : undefined}
        autocomplete="off"
        spellcheck="false"
        class="min-w-0 flex-1 bg-transparent text-12 text-text outline-none placeholder:text-text-faint"
        onkeydown={onKeydown}
        oninput={() => (cursor = 0)}
      />
      {#if query !== ''}
        <button
          type="button"
          class="grid h-5 w-5 place-items-center rounded-4 text-text-faint hover:text-text"
          aria-label="Clear search"
          onclick={() => {
            query = '';
            cursor = 0;
            searchEl?.focus();
          }}
        >
          <Icon name="x" size={11} />
        </button>
      {/if}
    </div>
  </div>

  <div
    id="voice-listbox"
    role="listbox"
    aria-label={en.voicePicker.searchLabel}
    class="min-h-0 flex-1 overflow-y-auto py-1"
  >
    {#each sections as section (section.id)}
      <div class="sticky top-0 z-10 flex items-center justify-between bg-surface-2 px-3 pb-1 pt-2">
        <span class="text-11 font-semibold uppercase tracking-[0.04em] text-text-faint">
          {section.label}
        </span>
        {#if section.openrouter && section.hasKey}
          <div class="flex items-center gap-1.5">
            {#if section.updatedNote}
              <span class="text-10 text-text-faint">{section.updatedNote}</span>
            {/if}
            {#if section.loading}
              <span class="spinner text-text-faint" aria-label={en.voicePicker.loading}></span>
            {:else}
              <button
                type="button"
                class="flex h-5 items-center gap-1 rounded-4 px-1 text-10 text-text-dim transition-colors duration-100 hover:bg-surface-3 hover:text-text"
                onclick={() => void app.loadOpenRouterModels(true)}
              >
                <Icon name="refresh" size={10} />
                {en.openrouter.refresh}
              </button>
            {/if}
          </div>
        {:else if section.loading}
          <span class="spinner text-text-faint" aria-label={en.voicePicker.loading}></span>
        {/if}
      </div>

      {#if section.locked}
        <button
          type="button"
          class="flex w-full items-center gap-2.5 px-3 py-2 text-left text-12 text-text-dim transition-colors duration-100 hover:bg-surface-3 hover:text-text"
          onclick={() => {
            app.closeVoicePicker();
            app.openSettings('providers');
          }}
        >
          <span
            class="grid h-7 w-7 shrink-0 place-items-center rounded-full text-text-dim"
            style="background: color-mix(in srgb, {providerColor(section.id)} 25%, transparent)"
          >
            <Icon name="lock" size={12} />
          </span>
          <span class="flex-1 truncate">
            {section.openrouter
              ? en.voicePicker.openrouterLocked
              : en.voicePicker.lockedRow(providerName(section.id))}
          </span>
          <span class="text-11 text-accent">{en.voicePicker.openProviders}</span>
        </button>
      {:else if section.error}
        <div class="flex items-center justify-between gap-2 px-3 py-2 text-11 text-text-dim">
          <span class="truncate" title={section.error}>{en.voicePicker.loadError}</span>
          <button
            type="button"
            class="shrink-0 rounded-6 px-1.5 py-0.5 text-accent hover:bg-surface-3"
            onclick={() => app.loadVoices(section.id, true)}
          >
            {en.voicePicker.retry}
          </button>
        </div>
      {:else if section.rows.length === 0 && section.modelRows.length === 0}
        {#if section.loading}
          <div class="px-3 py-2 text-11 text-text-faint">{en.voicePicker.loading}</div>
        {:else if section.openrouter && section.hasKey}
          <div class="px-3 py-2 text-11 text-text-faint">{en.voicePicker.openrouterNoModels}</div>
        {/if}
      {:else}
        {#each flat as row, index (row.key)}
          {#if row.card.id === section.id}
            <div
              id={`voice-opt-${index}`}
              role="option"
              tabindex="-1"
              aria-selected={index === cursor}
              data-cursor={index === cursor}
              class="group relative mx-1 flex cursor-default items-center gap-2.5 rounded-8 py-1.5 pl-2 pr-1.5 transition-colors duration-100 {row.selected
                ? 'bg-accent-soft'
                : index === cursor
                  ? 'bg-surface-3'
                  : 'hover:bg-surface-3'}"
              onclick={() => void choose(row)}
              onkeydown={() => {}}
              onmouseenter={() => {
                cursor = index;
                rowHoverStart(row);
              }}
              onmouseleave={rowHoverEnd}
            >
              {#if row.selected}
                <span class="absolute left-0 top-1 bottom-1 w-[2px] rounded bg-accent"></span>
              {/if}
              <span
                class="grid h-7 w-7 shrink-0 place-items-center rounded-full text-10 font-semibold text-text"
                style="background: color-mix(in srgb, {avatarBg(row.card)} 25%, transparent)"
              >
                {initials(row.voice.name)}
              </span>
              <div class="min-w-0 flex-1">
                <div
                  class="truncate text-13 font-medium leading-tight {row.selected
                    ? 'text-accent'
                    : 'text-text'}"
                >
                  {row.voice.name}
                </div>
                <div
                  class="mt-0.5 truncate text-11 leading-tight text-text-dim"
                  title={voiceSub(row.card, row.voice)}
                >
                  {voiceSub(row.card, row.voice)}
                  {#if previewErrorKey === row.key}
                    <span class="text-warn"> · {en.voicePicker.unavailable}</span>
                  {/if}
                </div>
              </div>
              {#if row.selected}
                <span class="grid h-7 w-7 shrink-0 place-items-center text-accent">
                  <Icon name="check" size={15} />
                </span>
              {:else}
                <!-- Reveal on hover / keyboard cursor only: an always-on 12 px triangle at the
                     end of every row read as a "drill in" chevron instead of a preview. -->
                <button
                  type="button"
                  class="grid h-7 w-7 shrink-0 place-items-center rounded-full text-text-faint transition-colors duration-100 group-hover:opacity-100 focus-visible:opacity-100 group-data-[cursor=true]:opacity-100 hover:bg-surface-2 hover:text-text {previewState(
                    row.key,
                  ) === 'play'
                    ? 'opacity-0'
                    : 'opacity-100'}"
                  aria-label={previewState(row.key) === 'stop'
                    ? en.voicePicker.previewStop
                    : en.voicePicker.preview(row.voice.name)}
                  title={previewState(row.key) === 'stop'
                    ? en.voicePicker.previewStop
                    : en.voicePicker.preview(row.voice.name)}
                  onclick={(event) => {
                    event.stopPropagation();
                    void startPreview(row.card, row.voice, false);
                  }}
                >
                  {#if previewState(row.key) === 'loading'}
                    <span class="spinner"></span>
                  {:else if previewState(row.key) === 'stop'}
                    <Icon name="stop" size={11} class="text-accent" />
                  {:else}
                    <Icon name="play" size={12} />
                  {/if}
                </button>
              {/if}
            </div>
          {/if}
        {/each}

        {#if section.modelRows.length > 0}
          <div
            class="px-3 pb-1 pt-2 text-10 font-semibold uppercase tracking-[0.04em] text-text-faint"
          >
            {section.rows.length > 0
              ? en.voicePicker.openrouterOtherModels
              : en.voicePicker.openrouterPinHint}
          </div>
          {#each section.modelRows as model (model.key)}
            <button
              type="button"
              class="mx-1 mb-0.5 flex w-[calc(100%-8px)] items-center gap-2.5 rounded-8 px-2 py-1.5 text-left transition-colors duration-100 disabled:opacity-60 {model.free
                ? 'hover:bg-surface-3'
                : 'bg-surface-3 hover:bg-surface-2'}"
              disabled={app.openrouterPinning !== null}
              onclick={() => void chooseModel(model)}
            >
              <span
                class="grid h-7 w-7 shrink-0 place-items-center rounded-full text-text-dim"
                style="background: color-mix(in srgb, {providerColor(
                  'openrouter',
                )} 25%, transparent)"
              >
                {#if model.free}
                  <Icon name="arrow-right" size={12} />
                {:else}
                  <Icon name="refresh" size={12} class="text-warn" />
                {/if}
              </span>
              <span class="min-w-0 flex-1">
                <span class="block truncate text-13 font-medium leading-tight text-text">
                  {model.name}
                </span>
                <span
                  class="mt-0.5 block truncate text-11 leading-tight {model.free
                    ? 'text-text-dim'
                    : 'text-warn'}"
                >
                  {model.sub}
                </span>
              </span>
              {#if app.openrouterPinning === model.id}
                <span class="spinner"></span>
              {:else if model.free}
                <span class="shrink-0 rounded-6 px-1.5 text-11 text-accent">
                  {en.openrouter.use}
                </span>
              {/if}
            </button>
          {/each}
        {/if}
      {/if}
    {/each}

    {#if flat.length === 0 && query !== '' && !sections.some((s) => s.loading)}
      <div class="px-3 py-6 text-center text-12 text-text-faint">{en.voicePicker.empty}</div>
    {/if}
  </div>

  <div
    class="flex shrink-0 items-center justify-between gap-2 border-t border-line px-3 py-2 text-11 text-text-faint"
  >
    <span>{en.voicePicker.hint}</span>
    <button
      type="button"
      class="flex items-center gap-1 rounded-6 px-1.5 py-0.5 text-text-dim transition-colors duration-100 hover:bg-surface-3 hover:text-text"
      title={en.voicePicker.refresh}
      aria-label={en.voicePicker.refresh}
      onclick={() => {
        for (const card of app.providers) void app.loadVoices(card.id, true);
        if (app.isUsable('openrouter')) void app.loadOpenRouterModels(true);
      }}
    >
      <Icon name="refresh" size={12} />
      {en.voicePicker.refresh}
    </button>
  </div>
</div>
