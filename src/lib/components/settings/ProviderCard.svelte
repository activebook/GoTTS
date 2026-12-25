<script lang="ts">
  import { ask } from '@tauri-apps/plugin-dialog';
  import { tick } from 'svelte';
  import type { ProviderStatus } from '../../api/client';
  import { en } from '../../i18n/en';
  import { providerTierTag } from '../../format';
  import { app } from '../../state/app.svelte';
  import OpenAiCompatForm from './OpenAiCompatForm.svelte';
  import OpenRouterPanel from './OpenRouterPanel.svelte';

  let { card }: { card: ProviderStatus } = $props();

  let keyOpen = $state(false);
  let keyValue = $state('');
  let keyEl: HTMLInputElement | undefined = $state();
  let confirmingRemove = $state(false);

  const saving = $derived(app.savingKey === card.id);
  const testing = $derived(app.testing === card.id);
  const test = $derived(app.tests[card.id] ?? null);
  const testBusy = $derived(app.testing !== null || app.busy);

  // `testedOk` is tri-state: null = saved but never tested. Green would claim health we
  // have not verified, so an untested key reads as amber (docs/01 §5.1).
  const dotClass = $derived.by((): string => {
    if (!card.needsKey) return compatConfigured ? 'bg-success' : 'bg-text-faint';
    if (!card.hasKey) return 'bg-text-faint';
    const lastOk = test ? test.ok : card.testedOk;
    if (lastOk === false) return 'bg-danger';
    if (lastOk !== true) return 'bg-warn';
    return 'bg-success';
  });
  const dotTitle = $derived.by((): string => {
    if (!card.needsKey) {
      return compatConfigured
        ? en.settings.providers.statusReady
        : en.settings.providers.statusNeedsUrl;
    }
    if (card.hasKey) {
      const lastOk = test ? test.ok : card.testedOk;
      if (lastOk === false) return en.settings.providers.statusFailed;
      if (lastOk !== true) return en.settings.providers.statusUntested;
      return en.settings.providers.statusReady;
    }
    return en.settings.providers.statusNeedsKey;
  });

  const selectedModel = $derived(card.selectedModel ?? card.models[0]?.id ?? '');
  const selectedModelNote = $derived(
    card.models.find((model) => model.id === selectedModel)?.note ?? '',
  );

  // Key fields appear whenever the provider accepts key storage — required keys and
  // optional keys (an OpenAI-compatible server with a bearer token).
  const showsKey = $derived(card.needsKey || card.acceptsKey);
  // OpenRouter cannot synthesize before a free model is pinned.
  const needsPin = $derived(card.id === 'openrouter' && !card.selectedModel);
  // `openai_compat` has no key requirement, so "no key" must not read as ready: it is
  // only usable once a base URL is configured (`docs/03` §8).
  const compatConfigured = $derived(
    card.id !== 'openai_compat' ||
      (app.settings?.providers.openaiCompat.baseUrl ?? '').trim() !== '',
  );
  const blockedReason = $derived(
    needsPin
      ? en.openrouter.pickModelFirst
      : !compatConfigured
        ? en.settings.providers.needsBaseUrl
        : undefined,
  );

  async function openKeyForm(): Promise<void> {
    keyOpen = true;
    keyValue = '';
    await tick();
    keyEl?.focus();
  }

  async function submitKey(): Promise<void> {
    const value = keyValue.trim();
    if (value === '' || saving) return;
    const ok = await app.saveKey(card.id, value);
    if (!ok) return;
    keyValue = '';
    keyOpen = false;
    // A saved key is auto-tested (`docs/01` §5.1).
    await app.testProvider(card.id);
  }

  async function removeKey(): Promise<void> {
    if (confirmingRemove) return;
    confirmingRemove = true;
    try {
      const confirmed = await ask(en.settings.providers.removeConfirmBody, {
        title: en.settings.providers.removeConfirmTitle(card.name),
        kind: 'warning',
        okLabel: en.settings.providers.remove,
        cancelLabel: en.settings.providers.cancel,
      });
      if (confirmed) {
        keyOpen = false;
        keyValue = '';
        await app.clearKey(card.id);
      }
    } catch (err) {
      app.report(err);
    } finally {
      confirmingRemove = false;
    }
  }

  function onKeyInput(event: KeyboardEvent): void {
    if (event.key === 'Enter') {
      event.preventDefault();
      void submitKey();
    } else if (event.key === 'Escape') {
      event.preventDefault();
      event.stopPropagation();
      keyOpen = false;
      keyValue = '';
    }
  }
</script>

<article class="rounded-14 border border-line bg-surface p-4">
  <div class="flex items-start gap-3">
    <span
      class="mt-[5px] h-2 w-2 shrink-0 rounded-full {dotClass}"
      title={dotTitle}
      aria-label={dotTitle}
    ></span>

    <div class="min-w-0 flex-1">
      <div class="flex flex-wrap items-center gap-2">
        <h3 class="text-14 font-semibold text-text">{card.name}</h3>
        <span
          class="rounded-4 bg-surface-3 px-1.5 py-0.5 text-10 font-semibold uppercase tracking-[0.04em] text-text-dim"
        >
          {providerTierTag(card.id, card.tier)}
        </span>
      </div>
      <p class="mt-1 text-12 leading-relaxed text-text-dim">{card.note}</p>

      {#if card.models.length > 0}
        <div class="mt-2.5 flex flex-wrap items-center gap-2">
          <select
            value={selectedModel}
            aria-label={en.settings.providers.modelAria(card.name)}
            class="h-7 rounded-6 border border-line bg-surface-2 px-1.5 font-mono text-12 text-text outline-none focus:border-accent"
            onchange={(event) => void app.setProviderModel(card.id, event.currentTarget.value)}
          >
            {#each card.models as model (model.id)}
              <option value={model.id} title={model.note}>{model.name}</option>
            {/each}
          </select>
          {#if selectedModelNote}
            <span class="text-11 text-text-faint">{selectedModelNote}</span>
          {/if}
        </div>
      {/if}
    </div>

    <div class="flex shrink-0 items-center gap-1.5">
      {#if card.needsKey && !card.hasKey}
        <button
          type="button"
          class="h-7 rounded-8 border border-line bg-surface-2 px-2.5 text-12 text-text transition-colors duration-100 hover:bg-surface-3 disabled:opacity-50"
          disabled={saving}
          onclick={() => void openKeyForm()}
        >
          {en.settings.providers.addKey}
        </button>
      {:else}
        <button
          type="button"
          class="flex h-7 min-w-[58px] items-center justify-center gap-1.5 rounded-8 border border-line bg-surface-2 px-2.5 text-12 text-text transition-colors duration-100 hover:bg-surface-3 disabled:pointer-events-none disabled:opacity-50"
          disabled={testBusy || needsPin || !compatConfigured}
          title={blockedReason}
          onclick={() => void app.testProvider(card.id)}
        >
          {#if testing}
            <span class="spinner"></span>
            {en.settings.providers.testing}
          {:else}
            {en.settings.providers.test}
          {/if}
        </button>
      {/if}
    </div>
  </div>

  {#if card.id === 'openrouter'}
    <OpenRouterPanel {card} />
  {:else if card.id === 'openai_compat'}
    <OpenAiCompatForm />
  {/if}

  {#if showsKey}
    <div class="mt-3 border-t border-line pt-3">
      {#if keyOpen}
        <div class="flex flex-wrap items-center gap-1.5">
          <input
            bind:this={keyEl}
            type="password"
            bind:value={keyValue}
            placeholder={en.settings.providers.keyPlaceholder}
            aria-label={en.settings.providers.keyAria(card.name)}
            autocomplete="off"
            spellcheck="false"
            class="h-8 min-w-[180px] flex-1 rounded-8 border border-line bg-surface-2 px-2.5 font-mono text-12 text-text outline-none placeholder:text-text-faint focus:border-accent"
            onkeydown={onKeyInput}
          />
          <button
            type="button"
            class="h-8 rounded-8 bg-accent px-3 text-12 font-medium text-white transition-colors duration-100 hover:bg-accent-hover active:bg-accent-press disabled:opacity-40"
            disabled={keyValue.trim() === '' || saving}
            onclick={() => void submitKey()}
          >
            {saving ? en.settings.providers.testing : en.settings.providers.saveAndTest}
          </button>
          <button
            type="button"
            class="h-8 rounded-8 px-2.5 text-12 text-text-dim transition-colors duration-100 hover:bg-surface-2 hover:text-text"
            onclick={() => {
              keyOpen = false;
              keyValue = '';
            }}
          >
            {en.settings.providers.cancel}
          </button>
          {#if card.docsUrl}
            <button
              type="button"
              class="h-8 rounded-8 px-2 text-12 text-accent transition-colors duration-100 hover:bg-surface-2"
              onclick={() => void app.openUrl(card.docsUrl ?? '')}
            >
              {en.settings.providers.getKey}
            </button>
          {/if}
        </div>
      {:else if card.hasKey}
        <div class="flex items-center gap-2 text-12">
          <span class="text-success">{en.settings.providers.keySaved}</span>
          {#if test === null && !testing}
            <span class="text-text-faint">· {en.settings.providers.keyNotTested}</span>
          {/if}
          <div class="ml-auto flex items-center gap-1">
            <button
              type="button"
              class="h-7 rounded-8 px-2 text-12 text-text-dim transition-colors duration-100 hover:bg-surface-2 hover:text-text disabled:opacity-50"
              disabled={saving}
              onclick={() => void openKeyForm()}
            >
              {en.settings.providers.replace}
            </button>
            <button
              type="button"
              class="h-7 rounded-8 px-2 text-12 text-danger transition-colors duration-100 hover:bg-danger-bg disabled:opacity-50"
              disabled={saving || confirmingRemove}
              onclick={() => void removeKey()}
            >
              {en.settings.providers.remove}
            </button>
          </div>
        </div>
      {:else if card.needsKey}
        <div class="flex items-center justify-between gap-2 text-12 text-text-faint">
          <span>{en.settings.providers.statusNeedsKey}</span>
          {#if card.docsUrl}
            <button
              type="button"
              class="rounded-6 px-1.5 py-0.5 text-12 text-accent transition-colors duration-100 hover:bg-surface-2"
              onclick={() => void app.openUrl(card.docsUrl ?? '')}
            >
              {en.settings.providers.getKey}
            </button>
          {/if}
        </div>
      {:else}
        <div class="flex items-center justify-between gap-2 text-12 text-text-faint">
          <span>{en.settings.providers.keyOptional}</span>
          <button
            type="button"
            class="h-7 shrink-0 rounded-8 px-2 text-12 text-text-dim transition-colors duration-100 hover:bg-surface-2 hover:text-text disabled:opacity-50"
            disabled={saving}
            onclick={() => void openKeyForm()}
          >
            {en.settings.providers.addKeyOptional}
          </button>
        </div>
      {/if}
    </div>
  {/if}

  {#if test}
    <div class="mt-2 text-12" role="status">
      {#if test.ok}
        <span class="text-success">
          {en.settings.providers.testWorks(
            card.name,
            (test.elapsedMs / 1000).toFixed(1),
            test.detail,
          )}
        </span>
      {:else}
        <span class="text-danger" title={test.error?.detail ?? undefined}>
          {en.settings.providers.testFailed(test.error?.message ?? 'Test failed')}
        </span>
      {/if}
    </div>
  {/if}
</article>
