<script lang="ts">
  import type { ProxyMode } from '../../api/client';
  import { en } from '../../i18n/en';
  import { app } from '../../state/app.svelte';
  import Toggle from '../Toggle.svelte';

  const THEMES: { id: 'system' | 'light' | 'dark'; label: string }[] = [
    { id: 'system', label: en.settings.general.themeSystem },
    { id: 'light', label: en.settings.general.themeLight },
    { id: 'dark', label: en.settings.general.themeDark },
  ];
  const PROXY_MODES: { id: ProxyMode; label: string }[] = [
    { id: 'system', label: en.settings.general.proxySystem },
    { id: 'off', label: en.settings.general.proxyOff },
    { id: 'manual', label: en.settings.general.proxyManual },
  ];

  let proxyUrl = $state('');
  let proxySeeded = false;
  let proxyError = $state<string | null>(null);
  /** Local "Manual" selection before a valid URL is persisted. */
  let modeOverride = $state<ProxyMode | null>(null);

  const settings = $derived(app.settings);
  const proxyMode = $derived(modeOverride ?? settings?.proxy.mode ?? 'system');

  $effect(() => {
    if (proxySeeded || !settings) return;
    proxyUrl = settings.proxy.url ?? '';
    proxySeeded = true;
  });

  async function setTheme(theme: 'system' | 'light' | 'dark'): Promise<void> {
    if (settings?.theme === theme) return;
    await app.patch({ theme });
  }

  async function setProxyMode(mode: ProxyMode): Promise<void> {
    proxyError = null;
    if (mode === 'manual') {
      if (!proxySeeded) {
        proxyUrl = settings?.proxy.url ?? '';
        proxySeeded = true;
      }
      // Show the URL field right away; the mode is persisted once a URL is applied.
      modeOverride = 'manual';
      if (proxyUrl.trim() !== '') await applyProxyUrl();
      return;
    }
    modeOverride = null;
    await app.patch({ proxy: { mode, url: settings?.proxy.url ?? null } });
  }

  async function applyProxyUrl(): Promise<void> {
    proxyError = null;
    const url = proxyUrl.trim();
    if (!/^[a-z][a-z0-9+.-]*:\/\/\S+$/i.test(url)) {
      proxyError = 'Enter a proxy URL like http://127.0.0.1:7890';
      return;
    }
    const next = await app.patch({ proxy: { mode: 'manual', url } });
    if (next) modeOverride = null;
    else proxyError = 'Could not apply that proxy';
  }
</script>

<div class="w-full space-y-6">
  <h2 class="text-20 font-bold tracking-tight text-text">{en.settings.nav.general}</h2>

  <!-- Theme -->
  <div class="flex items-center justify-between gap-4">
    <div class="text-13 font-medium text-text">{en.settings.general.theme}</div>
    <div
      class="flex rounded-8 bg-surface-2 p-0.5"
      role="radiogroup"
      aria-label={en.settings.general.theme}
    >
      {#each THEMES as option (option.id)}
        <button
          type="button"
          role="radio"
          aria-checked={settings?.theme === option.id}
          class="h-6 rounded-6 px-2.5 text-12 transition-colors duration-100 {settings?.theme ===
          option.id
            ? 'bg-surface-3 font-medium text-text'
            : 'text-text-dim hover:text-text'}"
          onclick={() => void setTheme(option.id)}
        >
          {option.label}
        </button>
      {/each}
    </div>
  </div>

  <!-- Auto-play -->
  <div class="flex items-center justify-between gap-4">
    <div>
      <div class="text-13 font-medium text-text">{en.settings.general.autoPlay}</div>
      <div class="mt-0.5 text-12 text-text-dim">{en.settings.general.autoPlayHint}</div>
    </div>
    <Toggle
      checked={settings?.autoPlay ?? true}
      label={en.settings.general.autoPlay}
      onchange={(next) => void app.patch({ autoPlay: next })}
    />
  </div>

  <!-- Clean Markdown -->
  <div class="flex items-center justify-between gap-4">
    <div>
      <div class="text-13 font-medium text-text">{en.settings.general.cleanMarkdown}</div>
      <div class="mt-0.5 text-12 text-text-dim">{en.settings.general.cleanMarkdownHint}</div>
    </div>
    <Toggle
      checked={settings?.cleanMarkdown ?? true}
      label={en.settings.general.cleanMarkdown}
      onchange={(next) => void app.patch({ cleanMarkdown: next })}
    />
  </div>

  <!-- Proxy -->
  <div>
    <div class="mb-2 flex items-center justify-between gap-4">
      <div class="text-13 font-medium text-text">{en.settings.general.proxy}</div>
      <div
        class="flex rounded-8 bg-surface-2 p-0.5"
        role="radiogroup"
        aria-label={en.settings.general.proxy}
      >
        {#each PROXY_MODES as option (option.id)}
          <button
            type="button"
            role="radio"
            aria-checked={proxyMode === option.id}
            class="h-6 rounded-6 px-2.5 text-12 transition-colors duration-100 {proxyMode ===
            option.id
              ? 'bg-surface-3 font-medium text-text'
              : 'text-text-dim hover:text-text'}"
            onclick={() => void setProxyMode(option.id)}
          >
            {option.label}
          </button>
        {/each}
      </div>
    </div>
    {#if proxyMode === 'manual'}
      <div class="flex items-center gap-1.5">
        <input
          type="text"
          bind:value={proxyUrl}
          placeholder={en.settings.general.proxyUrlPlaceholder}
          aria-label={en.settings.general.proxyAria}
          spellcheck="false"
          class="h-8 min-w-0 flex-1 rounded-8 border border-line bg-surface-2 px-2.5 font-mono text-12 text-text outline-none placeholder:text-text-faint focus:border-accent"
          onkeydown={(event) => {
            if (event.key === 'Enter') {
              event.preventDefault();
              void applyProxyUrl();
            }
          }}
        />
        <button
          type="button"
          class="h-8 rounded-8 border border-line bg-surface-2 px-3 text-12 text-text transition-colors duration-100 hover:bg-surface-3"
          onclick={() => void applyProxyUrl()}
        >
          {en.settings.general.proxySave}
        </button>
      </div>
      {#if proxyError}
        <div class="mt-1 text-11 text-danger">{proxyError}</div>
      {/if}
    {:else if proxyMode === 'system'}
      <div class="text-11 text-text-faint">{en.settings.general.proxyHint}</div>
    {/if}
  </div>

  <!-- Default style text -->
  <div>
    <label class="mb-1.5 block text-13 font-medium text-text" for="default-style">
      {en.settings.general.defaultStyle}
    </label>
    <input
      id="default-style"
      type="text"
      value={app.styleText}
      placeholder={en.settings.general.defaultStylePlaceholder}
      spellcheck="false"
      class="h-8 w-full rounded-8 border border-line bg-surface-2 px-2.5 text-12 text-text outline-none placeholder:text-text-faint focus:border-accent"
      oninput={(event) => app.setStyle(event.currentTarget.value)}
    />
    <div class="mt-1 text-11 text-text-faint">{en.settings.general.defaultStyleHint}</div>
  </div>

  <!-- Data folder -->
  <div class="border-t border-line pt-4">
    <div class="mb-1.5 text-13 font-medium text-text">{en.settings.general.dataFolder}</div>
    <div class="mb-2 flex items-center gap-2">
      <code
        class="min-w-0 flex-1 truncate rounded-6 bg-surface-2 px-2 py-1 font-mono text-11 text-text-dim"
        data-selectable
        title={app.info?.dataDir ?? ''}
      >
        {app.info?.dataDir ?? '—'}
      </code>
      <button
        type="button"
        class="h-7 shrink-0 rounded-8 border border-line bg-surface-2 px-2.5 text-12 text-text transition-colors duration-100 hover:bg-surface-3"
        onclick={() => void app.revealDataDir()}
      >
        {en.settings.general.revealData}
      </button>
    </div>
  </div>
</div>
