<script lang="ts">
  import { tick } from 'svelte';
  import { api, type ChunkCount } from '../api/client';
  import { en } from '../i18n/en';
  import {
    formatSpeed,
    providerAvatarBackground,
    providerAvatarText,
    providerName,
  } from '../format';
  import { app, LONG_TEXT_CHARS, MAX_TEXT_CHARS, type JobState } from '../state/app.svelte';
  import { isMac, shortcut } from '../platform';
  import ErrorBanner from './ErrorBanner.svelte';
  import Icon from './Icon.svelte';
  import PresetEditor from './PresetEditor.svelte';
  import VoicePicker from './VoicePicker.svelte';

  const SPEEDS = [0.75, 1, 1.25, 1.5, 1.75, 2] as const;

  let pillEl: HTMLButtonElement | undefined = $state();
  let textareaEl: HTMLTextAreaElement | undefined = $state();
  let counts = $state<ChunkCount | null>(null);
  let dropActive = $state(false);
  let countTimer: ReturnType<typeof setTimeout> | null = null;
  let countSeq = 0;

  const providerId = $derived(app.settings?.activeVoice.provider ?? null);
  const card = $derived(app.activeProvider);

  // `count_chunks` (debounced 200 ms) — the same splitter the engine uses.
  $effect(() => {
    const text = app.draft;
    const provider = providerId;
    if (countTimer) clearTimeout(countTimer);
    if (!provider || text.trim() === '') {
      counts = null;
      return;
    }
    const seq = ++countSeq;
    countTimer = setTimeout(async () => {
      countTimer = null;
      try {
        const result = await api.countChunks(text, provider);
        if (seq === countSeq) counts = result;
      } catch {
        if (seq === countSeq) counts = null;
      }
    }, 200);
    return () => {
      if (countTimer) clearTimeout(countTimer);
    };
  });

  // ⌘1 / after Re-generate / after voice picker: focus the textarea.
  $effect(() => {
    void app.focusComposerTick;
    if (app.focusComposerTick === 0) return;
    void tick().then(() => {
      textareaEl?.focus();
      const end = textareaEl?.value.length ?? 0;
      textareaEl?.setSelectionRange(end, end);
    });
  });

  const chars = $derived(counts?.chars ?? app.draft.length);
  const requests = $derived(counts?.chunks ?? (app.draft.trim() === '' ? 0 : 1));
  const tooLong = $derived(chars > MAX_TEXT_CHARS || app.draft.length > MAX_TEXT_CHARS);
  const isLong = $derived(!tooLong && chars > LONG_TEXT_CHARS);

  const needsAttention = $derived(app.activeNeedsAttention);
  const canGenerate = $derived(!app.busy && app.draft.trim() !== '' && !tooLong && !needsAttention);
  const disabledReason = $derived(
    needsAttention
      ? en.composer.voiceNeedsAttention
      : tooLong
        ? en.composer.tooLong(MAX_TEXT_CHARS)
        : undefined,
  );

  const voiceName = $derived(
    app.settings?.activeVoice.voiceName ??
      app.activeVoice?.name ??
      app.settings?.activeVoice.voiceId ??
      '—',
  );
  const pillTitle = $derived(`${voiceName} — ${card ? providerName(card.id) : ''}`);
  const pillSub = $derived.by((): { text: string; tone: 'success' | 'warn' | 'dim' } => {
    if (!card) return { text: '', tone: 'dim' };
    if (card.needsKey && !card.hasKey) {
      return { text: en.composer.voiceNeedsAttention, tone: 'warn' };
    }
    if (card.tier === 'keyless') return { text: en.composer.voiceFree, tone: 'success' };
    return { text: en.composer.voiceKeySaved, tone: 'dim' };
  });

  function chipLabel(preset: { name: string; speed?: number | null }): string {
    if (preset.speed != null && preset.speed !== 1 && !preset.name.includes('×')) {
      return `${preset.name} · ${formatSpeed(preset.speed)}`;
    }
    return preset.name;
  }

  function progressLabel(job: JobState): string {
    const p = job.progress;
    switch (p.phase) {
      case 'preparing':
        return en.composer.progress.preparing;
      case 'synthesizing':
        return en.composer.progress.synthesizing(
          Math.max(1, p.chunkIndex),
          Math.max(1, p.chunkTotal),
          p.percent,
        );
      case 'assembling':
        return en.composer.progress.assembling;
      case 'finalizing':
        return en.composer.progress.finalizing;
    }
  }

  const percent = $derived(app.job?.progress.percent ?? 0);

  async function closePicker(): Promise<void> {
    app.closeVoicePicker();
    await tick();
    pillEl?.focus();
  }

  function onPillClick(): void {
    if (needsAttention) {
      app.openSettings('providers');
      return;
    }
    if (app.voicePickerOpen) void closePicker();
    else app.openVoicePicker();
  }

  function onTextareaKeydown(event: KeyboardEvent): void {
    if ((event.metaKey || event.ctrlKey) && event.key === 'Enter') {
      event.preventDefault();
      void app.generate();
    } else if ((event.metaKey || event.ctrlKey) && event.key === 'Backspace') {
      event.preventDefault();
      app.clearDraft();
    }
  }

  function hasFiles(event: DragEvent): boolean {
    const types = event.dataTransfer?.types;
    return types ? Array.from(types).includes('Files') : false;
  }

  function onDragOver(event: DragEvent): void {
    if (!hasFiles(event)) return;
    event.preventDefault();
    dropActive = true;
  }

  function onDragLeave(): void {
    dropActive = false;
  }

  async function onDrop(event: DragEvent): Promise<void> {
    if (!hasFiles(event)) return;
    event.preventDefault();
    dropActive = false;
    const files = Array.from(event.dataTransfer?.files ?? []);
    const file = files.find(
      (entry) => /\.(txt|md|markdown)$/i.test(entry.name) || entry.type.startsWith('text/'),
    );
    if (!file) return;
    try {
      const text = await file.text();
      app.draft = text;
      app.showToast(en.toast.loadedFile(file.name));
      await tick();
      textareaEl?.focus();
    } catch (err) {
      app.report(err);
    }
  }
</script>

<section class="flex min-h-0 flex-1 flex-col" aria-label="Composer">
  <!-- Top bar (56 px) -->
  <header class="flex h-14 shrink-0 items-center gap-2 pl-4 pr-3" data-tauri-drag-region>
    <div class="relative">
      <button
        bind:this={pillEl}
        type="button"
        data-voice-pill
        aria-haspopup="listbox"
        aria-expanded={app.voicePickerOpen}
        aria-label={`${en.composer.voiceLabel}: ${pillTitle}`}
        class="flex h-9 items-center gap-2 rounded-full border pl-1.5 pr-2.5 transition-colors duration-100 {needsAttention
          ? 'border-warn bg-surface-2'
          : 'border-transparent bg-surface-2 hover:bg-surface-3'}"
        onclick={onPillClick}
      >
        {#if card}
          <span
            class="grid h-6 w-6 shrink-0 place-items-center rounded-full text-10 font-semibold text-white"
            style="background: {providerAvatarBackground(card.id)}"
          >
            {providerAvatarText(card.id)}
          </span>
        {/if}
        <span class="flex min-w-0 flex-col items-start leading-tight">
          <span class="max-w-[240px] truncate text-13 font-semibold text-text">{pillTitle}</span>
          <span
            class="flex items-center gap-1 text-11 {pillSub.tone === 'success'
              ? 'text-success'
              : pillSub.tone === 'warn'
                ? 'text-warn'
                : 'text-text-dim'}"
          >
            {#if pillSub.tone === 'success'}
              <span class="h-1.5 w-1.5 rounded-full bg-success"></span>
            {/if}
            {pillSub.text}
          </span>
        </span>
        <Icon name="chevron-down" size={13} class="ml-1 shrink-0 text-text-faint" />
      </button>

      {#if app.voicePickerOpen}
        <VoicePicker onclose={() => void closePicker()} />
      {/if}
    </div>

    <div class="ml-auto flex items-center gap-1.5">
      <button
        type="button"
        class="flex h-7 items-center gap-1 rounded-8 bg-surface-2 px-2 text-text-dim transition-colors duration-100 hover:bg-surface-3 hover:text-text"
        title={`${en.composer.palette} (${shortcut('⌘⇧K')})`}
        aria-label={en.composer.palette}
        onclick={() => app.openPalette()}
      >
        {#if isMac}
          <Icon name="command" size={12} />
          <span class="font-mono text-11">⇧K</span>
        {:else}
          <span class="font-mono text-11">{shortcut('⌘⇧K')}</span>
        {/if}
      </button>
      <button
        type="button"
        class="grid h-7 w-7 place-items-center rounded-8 bg-surface-2 text-text-dim transition-colors duration-100 hover:bg-surface-3 hover:text-text"
        title={`${en.composer.settings} (${shortcut('⌘,')})`}
        aria-label={en.composer.settings}
        onclick={() => app.openSettings('general')}
      >
        <Icon name="settings" size={15} />
      </button>
    </div>
  </header>

  <!-- 3 px progress bar while a job runs (track always visible so the fill reads as progress) -->
  <div
    class="relative h-[3px] w-full shrink-0 overflow-hidden transition-colors duration-150 {app.busy
      ? 'bg-line-strong/50'
      : 'bg-transparent'}"
    aria-hidden="true"
  >
    {#if app.busy}
      {#if percent <= 0}
        <div class="h-full w-1/4 animate-pulse rounded-full bg-accent"></div>
      {:else}
        <div
          class="h-full rounded-full bg-accent transition-[width] duration-200 ease-out"
          style="width: {percent}%"
        ></div>
      {/if}
    {/if}
  </div>

  <!-- Preset chips (36 px) -->
  <div class="relative shrink-0 pb-2 pt-0.5">
    <div class="flex items-center gap-1.5 overflow-x-auto px-4">
      {#each app.presets as preset (preset.id)}
        <button
          type="button"
          data-preset-chip
          aria-pressed={app.activePresetId === preset.id}
          title={en.composer.presetHint}
          class="h-7 shrink-0 rounded-6 border px-2.5 text-12 transition-colors duration-100 {app.activePresetId ===
          preset.id
            ? 'border-accent bg-accent-soft text-accent'
            : 'border-line bg-surface-2 text-text-dim hover:bg-surface-3 hover:text-text'}"
          onclick={() => void app.applyPreset(preset)}
          oncontextmenu={(event) => {
            event.preventDefault();
            app.openPresetEditor(preset.id);
          }}
        >
          {chipLabel(preset)}
        </button>
      {/each}
      <button
        type="button"
        data-preset-add
        aria-pressed={app.presetEditor?.presetId === null}
        class="flex h-7 shrink-0 items-center gap-1 rounded-6 border border-dashed border-line-strong px-2.5 text-12 text-text-faint transition-colors duration-100 hover:bg-surface-2 hover:text-text"
        onclick={() => app.openPresetEditor(null)}
      >
        <Icon name="plus" size={11} />
        {en.composer.presetNew}
      </button>
    </div>

    {#if app.presetEditor}
      <PresetEditor />
    {/if}
  </div>

  <!-- Textarea + error banner -->
  <div class="flex min-h-0 flex-1 flex-col px-4 pb-2">
    <ErrorBanner />

    <div
      class="relative flex min-h-[120px] flex-1 flex-col rounded-12 border bg-surface transition-colors duration-100 {app.busy
        ? 'border-line-strong'
        : dropActive
          ? 'border-accent'
          : 'border-line focus-within:border-accent/35'}"
      role="group"
      aria-busy={app.busy}
      ondragover={onDragOver}
      ondragleave={onDragLeave}
      ondrop={(event) => void onDrop(event)}
    >
      <textarea
        bind:this={textareaEl}
        bind:value={app.draft}
        placeholder={en.composer.placeholder}
        aria-label={en.composer.placeholder}
        spellcheck="false"
        class="min-h-0 w-full flex-1 resize-none bg-transparent px-3.5 pb-8 pt-3 text-14 leading-relaxed text-text outline-none placeholder:text-text-faint focus-visible:outline-none"
        onkeydown={onTextareaKeydown}></textarea>

      <div
        class="pointer-events-none absolute bottom-2 right-3.5 flex items-center gap-2 text-12 {tooLong
          ? 'text-danger'
          : isLong
            ? 'text-warn'
            : 'text-text-faint'}"
        style="font-variant-numeric: tabular-nums"
      >
        {#if !app.busy && app.draft.trim() !== ''}
          <span title={counts ? en.composer.counterTooltip(requests, counts.limit) : undefined}>
            {tooLong
              ? en.composer.tooLong(MAX_TEXT_CHARS)
              : isLong
                ? en.composer.counterLong(chars)
                : en.composer.counter(chars, requests)}
          </span>
        {/if}
      </div>
    </div>
  </div>

  <!-- Style row + Generate -->
  <div class="flex shrink-0 items-center gap-2 px-4 pb-3 pt-1">
    {#if card?.caps.stylePrompt}
      <label
        class="flex h-9 min-w-0 flex-1 items-center gap-2 rounded-8 border border-line bg-surface px-2.5 transition-colors duration-100 focus-within:border-accent"
      >
        <span class="shrink-0 text-12 text-text-dim">{en.composer.styleLabel}</span>
        <input
          type="text"
          value={app.effectiveStyle}
          placeholder={en.composer.stylePlaceholder}
          aria-label={en.composer.styleAria}
          spellcheck="false"
          class="min-w-0 flex-1 bg-transparent text-12 text-text outline-none placeholder:text-text-faint focus-visible:outline-none"
          oninput={(event) => app.setStyle(event.currentTarget.value)}
        />
      </label>
    {/if}

    {#if card?.caps.speed}
      <select
        value={app.effectiveSpeed}
        aria-label={en.composer.speedAria}
        title={en.composer.speed}
        class="h-9 shrink-0 rounded-8 border border-line bg-surface px-2 text-12 text-text outline-none focus:border-accent"
        onchange={(event) => app.setSpeed(Number(event.currentTarget.value))}
      >
        {#each SPEEDS as option (option)}
          <option value={option}>{formatSpeed(option)}</option>
        {/each}
        {#if !SPEEDS.includes(app.effectiveSpeed as (typeof SPEEDS)[number])}
          <option value={app.effectiveSpeed}>{formatSpeed(app.effectiveSpeed)}</option>
        {/if}
      </select>
    {/if}

    <div class="ml-auto flex min-w-0 shrink items-center gap-3">
      {#if app.busy && app.job}
        <span class="flex min-w-0 items-center gap-1.5 text-12 text-text-dim" aria-live="polite">
          <span class="h-1.5 w-1.5 shrink-0 animate-pulse rounded-full bg-accent" aria-hidden="true"
          ></span>
          <span class="truncate">{progressLabel(app.job)}</span>
        </span>
      {/if}
      {#if app.busy}
        <button
          type="button"
          class="flex h-9 shrink-0 items-center gap-2 rounded-10 bg-surface-2 px-3.5 text-13 font-medium text-accent transition-colors duration-100 hover:bg-surface-3"
          onclick={() => void app.stop()}
        >
          <Icon name="stop" size={11} />
          {en.composer.stop}
          <span class="kbd border-accent/30 text-accent/80">Esc</span>
        </button>
      {:else}
        <button
          type="button"
          class="flex h-9 shrink-0 items-center gap-2 rounded-10 bg-accent px-3.5 text-13 font-medium text-white transition-colors duration-100 hover:bg-accent-hover active:bg-accent-press disabled:pointer-events-none disabled:opacity-40"
          disabled={!canGenerate}
          title={disabledReason}
          onclick={() => void app.generate()}
        >
          {en.composer.generate}
          <span class="kbd border-white/30 text-white/85">{shortcut('⌘↵')}</span>
        </button>
      {/if}
    </div>
  </div>
</section>
