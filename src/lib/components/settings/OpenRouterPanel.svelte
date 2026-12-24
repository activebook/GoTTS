<script lang="ts">
  import type { ProviderStatus } from '../../api/client';
  import { en } from '../../i18n/en';
  import { relativeTime } from '../../format';
  import { app } from '../../state/app.svelte';
  import Icon from '../Icon.svelte';

  let { card }: { card: ProviderStatus } = $props();

  // Relative timestamps ("updated 2 min ago") tick without a reload.
  let now = $state(Date.now());
  $effect(() => {
    const timer = setInterval(() => (now = Date.now()), 30_000);
    return () => clearInterval(timer);
  });

  // First view of the card loads the cached list (or re-runs discovery when stale).
  $effect(() => {
    if (card.hasKey) app.ensureOpenRouterModels();
  });

  const result = $derived(app.openrouterResult);
  const loading = $derived(app.openrouterLoading);
  const error = $derived(app.openrouterError);
  const pinning = $derived(app.openrouterPinning);
  const rows = $derived(result?.models ?? []);
  const pinned = $derived(result?.pinned ?? null);
  const pinnedListed = $derived(pinned !== null && rows.some((m) => m.id === pinned.id));
  // The pinned model vanished from the free list (or we couldn't check while offline):
  // keep it visible at the top — never auto-delete (`docs/01` §5.2).
  const pinnedLost = $derived(pinned !== null && pinned.state !== 'free' && !pinnedListed);
  const pinnedNote = $derived(
    pinned?.state === 'no-longer-free' ? en.openrouter.noLongerFree : en.openrouter.unknownPin,
  );
  const inUseId = $derived(pinned !== null && pinned.state === 'free' ? pinned.id : null);
  const freeTotalNote = $derived(
    result ? en.openrouter.freeTotal(rows.length, result.freeTotal) : '',
  );

  function isActive(modelId: string): boolean {
    return inUseId === modelId;
  }
</script>

<div class="mt-3 rounded-10 border border-line bg-surface-2 p-3">
  <div class="flex items-center justify-between gap-2">
    <span class="text-12 font-semibold text-text">{en.openrouter.panelTitle}</span>
    {#if card.hasKey && result !== null}
      <button
        type="button"
        class="flex h-6 items-center gap-1 rounded-6 px-1.5 text-11 text-text-dim transition-colors duration-100 hover:bg-surface-3 hover:text-text disabled:opacity-50"
        disabled={loading}
        onclick={() => void app.loadOpenRouterModels(true)}
      >
        {#if loading}
          <span class="spinner"></span>
        {:else}
          <Icon name="refresh" size={11} />
        {/if}
        {en.openrouter.refresh}
      </button>
    {/if}
  </div>

  {#if !card.hasKey}
    <p class="mt-2 text-12 text-text-faint">{en.openrouter.locked}</p>
  {:else if result === null && error === null}
    <div class="mt-2.5 flex flex-col gap-1.5" aria-hidden="true">
      {#each [0, 1, 2] as i (i)}
        <div class="h-9 animate-pulse rounded-8 bg-surface-3"></div>
      {/each}
    </div>
  {:else if result === null}
    <div class="mt-2 flex items-center justify-between gap-2 text-12 text-text-dim">
      <span class="min-w-0 truncate" title={error ?? undefined}>
        {en.openrouter.loadFailed(error ?? '')}
      </span>
      <button
        type="button"
        class="h-7 shrink-0 rounded-8 border border-line bg-surface-2 px-2.5 text-12 text-text transition-colors duration-100 hover:bg-surface-3 disabled:opacity-50"
        disabled={loading}
        onclick={() => void app.loadOpenRouterModels(true)}
      >
        {en.openrouter.retry}
      </button>
    </div>
  {:else}
    {#if result.stale}
      <div
        class="mt-2 flex items-start justify-between gap-2 rounded-8 bg-surface-3 px-2.5 py-1.5 text-11 leading-relaxed text-warn"
        role="status"
      >
        <span class="min-w-0" title={result.error ?? undefined}>
          {en.openrouter.staleNote}{#if result.error}<span class="text-text-dim">
              — {result.error}
            </span>{/if}
        </span>
        <button
          type="button"
          class="shrink-0 underline underline-offset-2 transition-colors duration-100 hover:text-text disabled:opacity-50"
          disabled={loading}
          onclick={() => void app.loadOpenRouterModels(true)}
        >
          {en.openrouter.retry}
        </button>
      </div>
    {/if}

    {#if pinnedLost && pinned}
      <div
        class="mt-2.5 flex items-center gap-2 rounded-8 border border-warn/30 bg-surface-3 px-2.5 py-2"
      >
        <span class="h-1.5 w-1.5 shrink-0 rounded-full bg-warn" aria-hidden="true"></span>
        <div class="min-w-0 flex-1">
          <div class="truncate text-12 font-medium text-text">{pinned.name}</div>
          <div class="truncate font-mono text-11 text-warn" title={pinned.id}>{pinnedNote}</div>
        </div>
        <button
          type="button"
          class="h-7 shrink-0 rounded-8 border border-line bg-surface-2 px-2.5 text-12 text-text transition-colors duration-100 hover:bg-surface-3 disabled:opacity-50"
          disabled={loading}
          onclick={() => void app.loadOpenRouterModels(true)}
        >
          {en.openrouter.pickAnother}
        </button>
      </div>
    {/if}

    {#if rows.length === 0}
      <p class="mt-2 text-12 text-text-faint">{en.openrouter.empty}</p>
    {:else}
      <ul class="mt-2.5 flex flex-col gap-1" aria-label={en.openrouter.panelTitle}>
        {#each rows as model, index (model.id)}
          <li
            class="flex items-center gap-2 rounded-8 px-2 py-1.5 transition-colors duration-100 {isActive(
              model.id,
            )
              ? 'bg-accent-soft'
              : 'hover:bg-surface-3'}"
          >
            <div class="min-w-0 flex-1">
              <div class="truncate text-12 font-medium text-text" title={model.id}>
                {model.name}
              </div>
              <div class="truncate text-11 text-text-faint">
                {en.openrouter.rowMeta(
                  index + 1,
                  relativeTime(model.created * 1000, now),
                  model.voices.length,
                )}
              </div>
            </div>
            {#if isActive(model.id)}
              <span class="shrink-0 rounded-8 px-2 text-12 font-medium text-accent">
                {en.openrouter.inUse}
              </span>
            {:else}
              <button
                type="button"
                class="flex h-7 min-w-[48px] shrink-0 items-center justify-center gap-1 rounded-8 border border-line bg-surface-2 px-2.5 text-12 text-text transition-colors duration-100 hover:bg-surface-3 disabled:opacity-50"
                disabled={pinning !== null}
                onclick={() => void app.pinOpenRouterModel(model.id)}
              >
                {#if pinning === model.id}
                  <span class="spinner"></span>
                {:else}
                  {en.openrouter.use}
                {/if}
              </button>
            {/if}
          </li>
        {/each}
      </ul>
    {/if}

    <div
      class="mt-2.5 flex items-center justify-between gap-2 border-t border-line pt-2 text-11 text-text-faint"
    >
      <span>{en.openrouter.autoRefresh(relativeTime(result.fetchedAt, now))}</span>
      {#if freeTotalNote}
        <span class="shrink-0">{freeTotalNote}</span>
      {/if}
    </div>
  {/if}
</div>
