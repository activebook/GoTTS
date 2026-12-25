<script lang="ts">
  import { tick } from 'svelte';
  import { api, type ProviderStatus, type SynthArgs, type VoicePreview } from '../api/client';
  import { en } from '../i18n/en';
  import {
    initials,
    providerAvatarBackground,
    providerAvatarText,
    providerColor,
    providerName,
    providerTierTag,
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
  /** One provider in the left column + its (search-filtered) detail for the right pane. */
  type Panel = {
    id: string;
    card: ProviderStatus;
    name: string;
    /** The voice currently in use belongs to this provider. */
    holdsActive: boolean;
    locked: boolean;
    hasKey: boolean;
    loading: boolean;
    error: string | null;
    /** Whole catalog, before the search filter. */
    total: number;
    /** Voices surviving the search — uncapped; the pane slices `DETAIL_CAP`. */
    rows: Row[];
    modelRows: ModelRow[];
    openrouter: boolean;
    updatedNote: string | null;
  };

  /**
   * Detail rows rendered at once. Edge ships 300+ voices; a flat wall of them is what made
   * the old one-list picker unusable. The footer under a capped list says how to narrow it.
   */
  const DETAIL_CAP = 60;

  /** Preview blobs are cached for the session, keyed `provider:voice` (`docs/01` §4). */
  const previewCache = new Map<string, VoicePreview>();
  const MAX_PREVIEW_CACHE = 24;
  const PREVIEW_HOVER_MS = 300;

  let panel: HTMLDivElement | undefined = $state();
  let searchEl: HTMLInputElement | undefined = $state();
  let listEl: HTMLDivElement | undefined = $state();
  let query = $state('');
  /** Level 1 of the picker: the provider whose voices the right pane shows. */
  let activeId = $state(app.settings?.activeVoice.provider ?? app.providers[0]?.id ?? 'edge');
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

  const tokens = $derived(query.toLowerCase().split(/\s+/).filter(Boolean));

  /**
   * Every provider is always listed (that is the point of the picker's top level); the
   * search only narrows each provider's voices, and the left column shows the hit count.
   */
  const panels = $derived.by((): Panel[] => {
    const activeVoice = app.settings?.activeVoice;
    return app.providers.map((card) => {
      const id = card.id;
      const locked = card.needsKey && !card.hasKey;
      const catalog = app.voices[id] ?? [];
      const rows: Row[] = locked
        ? []
        : catalog
            .filter((voice) => matches(haystack(card, voice), tokens))
            .map((voice, index) => ({ voice, index, score: rank(voice, tokens) }))
            .sort((a, b) => a.score - b.score || a.index - b.index)
            .map(({ voice }) => ({
              key: `${id}:${voice.id}`,
              card,
              voice,
              locked: false,
              selected: activeVoice?.provider === id && activeVoice.voiceId === voice.id,
            }));
      const openrouter = id === 'openrouter';
      const modelRows = openrouter && !locked ? openrouterModelRows(card, tokens) : [];
      return {
        id,
        card,
        name: providerName(id),
        holdsActive: activeVoice?.provider === id,
        locked,
        hasKey: card.hasKey,
        loading: openrouter
          ? app.voicesLoading[id] === true || app.openrouterLoading
          : app.voicesLoading[id] === true,
        error: app.voiceErrors[id] ?? null,
        total: catalog.length,
        rows,
        modelRows,
        openrouter,
        updatedNote:
          openrouter && !locked && app.openrouterResult
            ? en.openrouter.updated(relativeTime(app.openrouterResult.fetchedAt, tickNow))
            : null,
      };
    });
  });

  const active = $derived(panels.find((p) => p.id === activeId) ?? panels[0] ?? null);

  /** Left-column rows with their selected state resolved (keeps `{@const}` out of markup). */
  const tabs = $derived.by(() => {
    const selectedId = active?.id ?? null;
    return panels.map((item) => ({ ...item, selected: item.id === selectedId }));
  });

  /** Level 2: the active provider's displayed rows — drives rendering and the cursor. */
  const flat = $derived(active ? active.rows.slice(0, DETAIL_CAP) : []);
  const capped = $derived(active !== null && active.rows.length > flat.length);
  const hits = (p: Panel): number => p.rows.length + p.modelRows.length;

  const detailSub = $derived.by(() => {
    const p = active;
    if (!p || p.locked) return '';
    const base =
      tokens.length > 0 ? en.voicePicker.matches(hits(p)) : en.voicePicker.voicesCount(p.total);
    // The OpenRouter freshness note lives on the sub-line: in the header's right corner it
    // squeezed the provider name ("Ope…") next to the tier chip.
    return p.updatedNote ? `${base} · ${p.updatedNote}` : base;
  });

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

  // Keep the selected provider valid if the card list changes under us.
  $effect(() => {
    if (panels.length > 0 && !panels.some((p) => p.id === activeId)) activeId = panels[0]!.id;
  });

  // Open on the voice already in use: put the cursor on it once its provider's list lands.
  let seeded = false;
  $effect(() => {
    if (seeded || flat.length === 0) return;
    seeded = true;
    const index = flat.findIndex((row) => row.selected);
    if (index > 0) {
      cursor = index;
      void tick().then(() =>
        document.getElementById(`voice-opt-${index}`)?.scrollIntoView({ block: 'nearest' }),
      );
    }
  });

  // Switching provider or typing starts over: first row, scrolled to the top.
  let listKey = '';
  $effect(() => {
    const key = `${activeId}\u0000${query}`;
    if (key === listKey) return;
    listKey = key;
    if (!seeded) return; // the seed effect above owns the very first cursor
    cursor = 0;
    void tick().then(() => listEl?.scrollTo({ top: 0 }));
  });

  // Keep the cursor on a valid row when the result set changes.
  $effect(() => {
    if (cursor >= flat.length) cursor = Math.max(0, flat.length - 1);
  });

  // Search stays global: if the active provider has no hit but another one does, follow
  // the hits (typing "kore" from the Edge tab lands on Gemini's Kore instead of a dead end).
  $effect(() => {
    if (tokens.length === 0) return;
    const current = panels.find((p) => p.id === activeId);
    if (current && hits(current) > 0) return;
    const hit = panels.find((p) => hits(p) > 0);
    if (hit && hit.id !== activeId) activeId = hit.id;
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
   * every row of the same provider, so they stay in the row `title` instead of the visible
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

  function openProviders(): void {
    app.closeVoicePicker();
    app.openSettings('providers');
  }

  function selectProvider(id: string, focusSearch: boolean): void {
    activeId = id;
    // Click (or Enter on the tab) goes on to the detail: the caret lands in the search
    // field so you can type a voice name straight away. Arrow browsing stays on the tabs.
    if (focusSearch) void tick().then(() => searchEl?.focus());
  }

  async function onProviderKeydown(event: KeyboardEvent, index: number): Promise<void> {
    const count = panels.length;
    if (count === 0) return;
    let next = -1;
    if (event.key === 'ArrowDown') next = index === count - 1 ? 0 : index + 1;
    else if (event.key === 'ArrowUp') next = index === 0 ? count - 1 : index - 1;
    else if (event.key === 'Home') next = 0;
    else if (event.key === 'End') next = count - 1;
    else if (event.key === 'ArrowRight') {
      event.preventDefault();
      searchEl?.focus();
      return;
    } else return;
    event.preventDefault();
    const target = panels[next]!;
    activeId = target.id;
    await tick();
    document.getElementById(`voice-source-${target.id}`)?.focus();
  }

  async function choose(row: Row): Promise<void> {
    if (row.locked) {
      openProviders();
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
      openProviders();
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

<!-- Two-level picker: level 1 is the provider column (Edge TTS, Gemini, OpenRouter,
     OpenAI-compatible); level 2 is that provider's voices. One flat list of every
     provider's voices was a long scroll where you could not tell where one ended and the
     next began. Width 600 = 196 provider column + 404 detail pane (what the old 420 popover
     had for a single list); height is fixed so the popover does not jump between providers. -->
<div
  bind:this={panel}
  class="popover-in no-drag absolute left-0 top-[42px] z-50 flex h-[460px] max-h-[calc(100vh-150px)] w-[600px] flex-col overflow-hidden rounded-14 border border-line bg-surface-2 shadow-popover"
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
        placeholder={en.voicePicker.searchIn(active?.name ?? '')}
        aria-label={en.voicePicker.searchLabel}
        role="combobox"
        aria-expanded="true"
        aria-controls={active && !active.locked ? 'voice-listbox' : undefined}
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

  <div class="flex min-h-0 flex-1">
    <!-- Level 1 — provider column -->
    <div
      class="flex w-[196px] shrink-0 flex-col gap-0.5 overflow-y-auto border-r border-line bg-surface p-1.5"
      role="tablist"
      aria-orientation="vertical"
      aria-label={en.voicePicker.providers}
    >
      {#each tabs as item, index (item.id)}
        <button
          type="button"
          role="tab"
          id={`voice-source-${item.id}`}
          aria-selected={item.selected}
          aria-controls="voice-panel"
          tabindex={item.selected ? 0 : -1}
          class="relative flex h-9 shrink-0 items-center gap-1.5 rounded-8 pl-2 pr-1.5 text-left text-12 transition-colors duration-100 focus-visible:outline-offset-[-2px] {item.selected
            ? 'bg-surface-2 font-semibold text-text'
            : 'text-text-dim hover:bg-surface-2 hover:text-text'}"
          onclick={() => selectProvider(item.id, true)}
          onkeydown={(event) => void onProviderKeydown(event, index)}
        >
          {#if item.selected}
            <span
              class="absolute left-0 top-2 bottom-2 w-[2px] rounded bg-accent"
              aria-hidden="true"
            ></span>
          {/if}
          <span
            class="grid h-[18px] w-[18px] shrink-0 place-items-center rounded-full text-[8px] font-semibold text-white"
            style="background:{providerAvatarBackground(item.id)}"
            aria-hidden="true"
          >
            {providerAvatarText(item.id)}
          </span>
          <span class="min-w-0 flex-1 truncate">{item.name}</span>
          {#if item.holdsActive}
            <span
              class="h-1.5 w-1.5 shrink-0 rounded-full bg-accent"
              title={en.voicePicker.currentVoice}
              aria-label={en.voicePicker.currentVoice}
              role="img"
            ></span>
          {/if}
          <span
            class="flex w-6 shrink-0 justify-end text-11 tabular-nums {item.selected
              ? 'text-text-dim'
              : 'text-text-faint'}"
          >
            {#if item.locked}
              <span title={en.voicePicker.keyRequired} aria-label={en.voicePicker.keyRequired}>
                <Icon name="lock" size={11} />
              </span>
            {:else if item.loading && item.total === 0}
              <span class="spinner" aria-label={en.voicePicker.loading}></span>
            {:else if tokens.length > 0}
              <span class={hits(item) === 0 ? 'text-text-faint' : 'text-text'}>{hits(item)}</span>
            {:else}
              <span>{item.total}</span>
            {/if}
          </span>
        </button>
      {/each}
    </div>

    <!-- Level 2 — the selected provider's voices -->
    <div
      id="voice-panel"
      role="tabpanel"
      aria-labelledby={active ? `voice-source-${active.id}` : undefined}
      class="flex min-h-0 min-w-0 flex-1 flex-col"
    >
      {#if active}
        <div class="flex shrink-0 items-start justify-between gap-2 px-3 pb-1.5 pt-2.5">
          <div class="min-w-0">
            <div class="flex min-w-0 items-center gap-1.5">
              <span class="truncate text-13 font-semibold text-text">{active.name}</span>
              <span
                class="shrink-0 rounded-4 bg-surface-3 px-1.5 py-0.5 text-9 font-semibold uppercase tracking-[0.04em] text-text-dim"
              >
                {providerTierTag(active.id, active.card.tier)}
              </span>
            </div>
            {#if detailSub !== ''}
              <div class="mt-0.5 truncate text-11 text-text-faint">{detailSub}</div>
            {/if}
          </div>
          {#if active.openrouter && active.hasKey}
            <div class="flex shrink-0 items-center gap-1.5 pt-0.5">
              {#if active.loading}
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
          {:else if active.loading}
            <span class="spinner mt-1 text-text-faint" aria-label={en.voicePicker.loading}></span>
          {/if}
        </div>

        {#if active.locked}
          <div
            class="flex min-h-0 flex-1 flex-col items-center justify-center gap-3 px-8 pb-6 text-center"
          >
            <span
              class="grid h-10 w-10 place-items-center rounded-full text-text-dim"
              style="background: color-mix(in srgb, {providerColor(active.id)} 25%, transparent)"
            >
              <Icon name="lock" size={16} />
            </span>
            <div class="max-w-[240px] text-12 leading-relaxed text-text-dim">
              {active.openrouter
                ? en.voicePicker.openrouterLocked
                : en.voicePicker.lockedRow(active.name)}
            </div>
            <button
              type="button"
              class="flex h-7 items-center gap-1 rounded-8 border border-line bg-surface px-2.5 text-12 text-text transition-colors duration-100 hover:bg-surface-3"
              onclick={openProviders}
            >
              {en.voicePicker.openProviders}
              <Icon name="arrow-right" size={11} />
            </button>
          </div>
        {:else}
          <div
            bind:this={listEl}
            id="voice-listbox"
            role="listbox"
            aria-label={en.voicePicker.voicesLabel(active.name)}
            class="min-h-0 flex-1 overflow-y-auto py-1"
          >
            {#if active.error && active.rows.length === 0}
              <div class="flex items-center justify-between gap-2 px-3 py-2 text-11 text-text-dim">
                <span class="truncate" title={active.error}>{en.voicePicker.loadError}</span>
                <button
                  type="button"
                  class="shrink-0 rounded-6 px-1.5 py-0.5 text-accent hover:bg-surface-3"
                  onclick={() => app.loadVoices(active.id, true)}
                >
                  {en.voicePicker.retry}
                </button>
              </div>
            {:else if active.loading && active.total === 0}
              <div class="flex flex-col gap-1 px-1.5" aria-hidden="true">
                {#each [0, 1, 2, 3, 4] as i (i)}
                  <div class="h-11 animate-pulse rounded-8 bg-surface-3"></div>
                {/each}
              </div>
            {:else if flat.length === 0 && active.modelRows.length === 0}
              <div class="px-4 py-8 text-center text-12 text-text-faint">
                {tokens.length > 0
                  ? en.voicePicker.empty
                  : active.openrouter && active.hasKey
                    ? en.voicePicker.openrouterNoModels
                    : en.voicePicker.emptyCatalog}
              </div>
            {:else}
              {#each flat as row, index (row.key)}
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
                    style="background: color-mix(in srgb, {providerAvatarBackground(
                      row.card.id,
                    )} 25%, transparent)"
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
              {/each}

              {#if capped}
                <div class="px-3 pb-1 pt-1.5 text-center text-11 text-text-faint">
                  {en.voicePicker.capped(flat.length, active.rows.length)}
                </div>
              {/if}

              {#if active.modelRows.length > 0}
                <div
                  class="px-3 pb-1 pt-2 text-10 font-semibold uppercase tracking-[0.04em] text-text-faint"
                >
                  {active.rows.length > 0
                    ? en.voicePicker.openrouterOtherModels
                    : en.voicePicker.openrouterPinHint}
                </div>
                {#each active.modelRows as model (model.key)}
                  <button
                    type="button"
                    data-model-row={model.id}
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
          </div>
        {/if}
      {/if}
    </div>
  </div>

  <div
    class="flex shrink-0 items-center justify-between gap-2 border-t border-line px-3 py-2 text-11 text-text-faint"
  >
    <span class="truncate">{en.voicePicker.hint}</span>
    <button
      type="button"
      class="flex shrink-0 items-center gap-1 rounded-6 px-1.5 py-0.5 text-text-dim transition-colors duration-100 hover:bg-surface-3 hover:text-text"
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
