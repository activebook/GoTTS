<script lang="ts">
  import { api } from '../api/client';
  import { initials, isKeyless, providerColor, providerName } from '../format';
  import { en } from '../i18n/en';
  import { app } from '../state/app.svelte';

  /** Playback rates offered when the provider supports speed (0.75–2.0). */
  const SPEEDS = [0.75, 0.9, 1, 1.1, 1.25, 1.5, 2];

  let text = $state('');
  let speed = $state(1);
  let style = $state('');
  let keyDraft = $state('');
  let testing = $state(false);
  let counts = $state<{ chars: number; chunks: number } | null>(null);
  let cleared = 0;

  const active = $derived(app.settings?.activeVoice ?? null);
  const provider = $derived(app.activeProvider);
  const catalog = $derived(active ? (app.voices[active.provider] ?? []) : []);
  const needsKey = $derived(Boolean(provider?.needsKey) && !provider?.hasKey);
  const canGenerate = $derived(text.trim() !== '' && !app.busy && !needsKey);
  const status = $derived(
    !provider
      ? ''
      : !provider.needsKey
        ? en.composer.voiceFree
        : provider.hasKey
          ? en.composer.voiceKeySaved
          : en.composer.voiceNeedsKey,
  );

  // Debounced counter — the backend runs the very same split, so the hint cannot lie.
  $effect(() => {
    const providerId = active?.provider ?? 'edge';
    const current = text;
    if (current.trim() === '') {
      counts = null;
      return;
    }
    const timer = setTimeout(() => {
      void api
        .countChunks(current, providerId)
        .then((result) => {
          counts = { chars: result.chars, chunks: result.chunks };
        })
        .catch(() => {
          counts = null;
        });
    }, 250);
    return () => clearTimeout(timer);
  });

  // A finished job clears the composer: the clip is in the library now.
  $effect(() => {
    if (app.completed > cleared) {
      cleared = app.completed;
      text = '';
    }
  });

  async function generate(): Promise<void> {
    if (!canGenerate) return;
    await app.generate(text, provider?.caps.speed ? speed : null, style);
  }

  async function onKeydown(event: KeyboardEvent): Promise<void> {
    if ((event.metaKey || event.ctrlKey) && event.key === 'Enter') {
      event.preventDefault();
      await generate();
    }
  }

  function onProviderChange(event: Event): Promise<void> {
    return app.setProvider((event.currentTarget as HTMLSelectElement).value);
  }

  function onVoiceChange(event: Event): void {
    const id = (event.currentTarget as HTMLSelectElement).value;
    const voice = catalog.find((entry) => entry.id === id);
    if (active && voice) void app.setActiveVoice(active.provider, voice);
  }

  async function saveKey(): Promise<void> {
    if (!provider || keyDraft.trim() === '') return;
    if (await app.saveKey(provider.id, keyDraft)) keyDraft = '';
  }

  async function test(): Promise<void> {
    if (!provider) return;
    testing = true;
    await app.testProvider(provider.id);
    testing = false;
  }
</script>

<section class="flex min-h-0 flex-1 flex-col">
  <header class="flex h-14 shrink-0 items-center gap-2 px-4" data-tauri-drag-region>
    <span
      class="grid size-6 shrink-0 place-items-center rounded-full text-11 font-semibold"
      style="background: color-mix(in srgb, {providerColor(
        active?.provider ?? 'edge',
      )} 25%, transparent)"
    >
      {active ? initials(active.voiceName ?? active.voiceId) : '…'}
    </span>

    <select
      class="h-8 max-w-[170px] rounded-8 border border-line bg-surface-2 px-2 text-13 outline-none focus:border-accent"
      aria-label={en.composer.provider}
      value={active?.provider ?? ''}
      onchange={onProviderChange}
    >
      {#each app.providers as card (card.id)}
        <option value={card.id}>
          {providerName(card.id)}{card.needsKey && !card.hasKey ? ' · key needed' : ''}
        </option>
      {/each}
    </select>

    <select
      class="h-8 min-w-0 flex-1 rounded-8 border border-line bg-surface-2 px-2 text-13 outline-none focus:border-accent"
      aria-label={en.composer.voice}
      value={active?.voiceId ?? ''}
      onchange={onVoiceChange}
    >
      {#each catalog as voice (voice.id)}
        <option value={voice.id}>{voice.name}{voice.lang ? ` · ${voice.lang}` : ''}</option>
      {/each}
    </select>

    {#if provider?.caps.speed}
      <select
        class="h-8 rounded-8 border border-line bg-surface-2 px-2 text-13 outline-none focus:border-accent"
        aria-label={en.composer.speed}
        bind:value={speed}
      >
        {#each SPEEDS as value (value)}
          <option {value}>{value}×</option>
        {/each}
      </select>
    {/if}

    {#if provider?.caps.stylePrompt}
      <input
        class="h-8 w-40 rounded-8 border border-line bg-surface-2 px-2 text-13 outline-none placeholder:text-text-faint focus:border-accent"
        aria-label={en.composer.style}
        placeholder={en.composer.stylePlaceholder}
        bind:value={style}
      />
    {/if}

    <span
      class="shrink-0 text-11 {needsKey
        ? 'text-warn'
        : isKeyless(active?.provider ?? '')
          ? 'text-success'
          : 'text-text-dim'}"
    >
      {status}
    </span>
  </header>

  {#if provider?.needsKey}
    <div class="flex shrink-0 items-center gap-2 px-5 pb-2">
      {#if provider.hasKey}
        <span class="text-11 text-text-dim">{en.composer.voiceKeySaved}</span>
        <button
          type="button"
          class="rounded-6 border border-line px-2 py-1 text-11 text-text-dim transition-colors hover:bg-surface-2 hover:text-text"
          disabled={testing}
          onclick={() => void test()}
        >
          {testing ? en.composer.testing : en.composer.test}
        </button>
        <button
          type="button"
          class="rounded-6 px-2 py-1 text-11 text-text-faint transition-colors hover:bg-surface-2 hover:text-danger"
          onclick={() => void app.clearKey(provider.id)}
        >
          {en.composer.clearKey}
        </button>
      {:else}
        <input
          class="h-8 min-w-0 flex-1 rounded-8 border border-line bg-surface-2 px-2 text-13 outline-none placeholder:text-text-faint focus:border-accent"
          type="password"
          aria-label={en.composer.keyPlaceholder}
          placeholder={en.composer.keyPlaceholder}
          bind:value={keyDraft}
          onkeydown={(event) => event.key === 'Enter' && void saveKey()}
        />
        <button
          type="button"
          class="h-8 shrink-0 rounded-8 bg-accent px-3 text-12 font-medium text-white transition-colors hover:bg-accent-hover disabled:opacity-40"
          disabled={keyDraft.trim() === ''}
          onclick={() => void saveKey()}
        >
          {en.composer.saveKey}
        </button>
      {/if}
    </div>
  {/if}

  <div class="flex min-h-0 flex-1 flex-col px-5 pb-3">
    <div
      class="relative flex max-h-[320px] min-h-[120px] flex-1 flex-col rounded-12 border border-line bg-surface transition-colors focus-within:border-accent"
    >
      <textarea
        class="h-full w-full resize-none bg-transparent px-3 pt-3 pb-6 text-13 outline-none placeholder:text-text-faint"
        placeholder={en.composer.placeholder}
        spellcheck="false"
        bind:value={text}
        onkeydown={onKeydown}></textarea>
      <span
        class="pointer-events-none absolute right-3 bottom-2 font-mono text-11 text-text-faint"
        data-selectable
      >
        {counts
          ? en.composer.counter(counts.chars, counts.chunks)
          : en.composer.counter(text.length, 1)}
      </span>
    </div>
  </div>

  {#if app.error}
    <div
      class="mx-5 mb-3 flex items-start gap-2 rounded-8 border border-danger/40 bg-danger-bg px-3 py-2"
      role="alert"
    >
      <div class="flex min-w-0 flex-1 flex-col gap-0.5">
        <p class="text-12 text-danger">{app.error.message}</p>
        {#if app.error.detail}
          <p class="truncate text-11 text-text-faint" title={app.error.detail}>
            {app.error.detail}
          </p>
        {/if}
      </div>
      <button
        type="button"
        class="shrink-0 rounded-6 px-1.5 py-0.5 text-11 text-text-dim hover:bg-surface-2 hover:text-text"
        aria-label="Dismiss"
        onclick={() => app.dismissError()}
      >
        ✕
      </button>
    </div>
  {/if}

  <div class="flex shrink-0 items-center gap-3 px-5 pb-3">
    {#if app.job}
      <div class="flex min-w-0 flex-1 flex-col gap-1">
        <div class="flex items-center justify-between text-11 text-text-dim">
          <span>{en.composer.phases[app.job.progress.phase]}</span>
          <span class="font-mono">{app.job.progress.percent}%</span>
        </div>
        <div class="h-1.5 overflow-hidden rounded-full bg-surface-3">
          <div
            class="h-full bg-accent transition-[width] duration-200"
            style="width: {app.job.progress.percent}%"
          ></div>
        </div>
      </div>
      <button
        type="button"
        class="h-9 shrink-0 rounded-8 border border-line px-4 text-13 transition-colors hover:bg-surface-2"
        onclick={() => void app.stop()}
      >
        {en.composer.stop}
      </button>
    {:else}
      <span class="min-w-0 flex-1 truncate text-11 text-text-faint">{en.composer.hint}</span>
      <button
        type="button"
        class="h-9 shrink-0 rounded-8 bg-accent px-4 text-13 font-medium text-white transition-colors hover:bg-accent-hover disabled:opacity-40"
        disabled={!canGenerate}
        onclick={() => void generate()}
      >
        {en.composer.generate}
      </button>
    {/if}
  </div>
</section>
