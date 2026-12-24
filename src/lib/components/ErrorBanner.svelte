<script lang="ts">
  import { en } from '../i18n/en';
  import { app } from '../state/app.svelte';
  import Icon from './Icon.svelte';

  /** Codes that mean "the synthesis itself failed" — where Try with Edge TTS makes sense. */
  const SYNTH_FAILURES = new Set([
    'E_AUTH',
    'E_RATE_LIMIT',
    'E_QUOTA',
    'E_NETWORK',
    'E_TIMEOUT',
    'E_UPSTREAM',
    'E_INVALID_VOICE',
    'E_MISSING_KEY',
  ]);

  let remaining = $state(0);

  const payload = $derived(app.error?.payload ?? null);
  const args = $derived(app.error?.args ?? null);

  // Countdown for rate limits (`Retry` stays disabled until the provider says so).
  $effect(() => {
    const ms = payload?.retryAfterMs ?? 0;
    if (payload?.code !== 'E_RATE_LIMIT' || ms <= 0) {
      remaining = 0;
      return;
    }
    remaining = Math.ceil(ms / 1000);
    const interval = setInterval(() => {
      remaining = Math.max(0, remaining - 1);
      if (remaining === 0) clearInterval(interval);
    }, 1000);
    return () => clearInterval(interval);
  });

  const primaryLabel = $derived(
    payload?.code === 'E_MISSING_KEY' ? en.errors.addKey : en.errors.openProviders,
  );
  const canTryEdge = $derived(
    args !== null &&
      args.provider !== 'edge' &&
      payload !== null &&
      SYNTH_FAILURES.has(payload.code) &&
      app.getProvider('edge') !== null,
  );
</script>

{#if payload}
  <div
    class="mb-2 flex items-start gap-2 rounded-10 border-l-2 border-danger bg-danger-bg px-3 py-2"
    role="alert"
  >
    <div class="min-w-0 flex-1 pt-0.5">
      <div class="text-13 leading-snug text-text">{payload.message}</div>
      {#if payload.detail}
        <div class="mt-0.5 truncate font-mono text-11 text-text-dim" title={payload.detail}>
          {payload.detail}
        </div>
      {/if}
    </div>

    <div class="flex shrink-0 items-center gap-1.5 pt-0.5">
      {#if payload.action === 'open_providers'}
        <button
          type="button"
          class="h-7 rounded-8 border border-line bg-surface px-2.5 text-12 text-text transition-colors duration-100 hover:bg-surface-3"
          onclick={() => {
            app.dismissError();
            app.openSettings('providers');
          }}
        >
          {primaryLabel}
        </button>
      {:else if payload.action === 'retry'}
        <button
          type="button"
          class="h-7 rounded-8 border border-line bg-surface px-2.5 text-12 text-text transition-colors duration-100 hover:bg-surface-3 disabled:pointer-events-none disabled:opacity-50"
          disabled={remaining > 0 || app.busy}
          onclick={() => void app.retry()}
        >
          {remaining > 0 ? en.errors.retryIn(remaining) : en.errors.retry}
        </button>
      {:else if payload.action === 'pick_voice'}
        <button
          type="button"
          class="h-7 rounded-8 border border-line bg-surface px-2.5 text-12 text-text transition-colors duration-100 hover:bg-surface-3"
          onclick={() => app.openVoicePicker()}
        >
          {en.errors.pickVoice}
        </button>
      {:else if payload.action === 'reveal_data'}
        <button
          type="button"
          class="h-7 rounded-8 border border-line bg-surface px-2.5 text-12 text-text transition-colors duration-100 hover:bg-surface-3"
          onclick={() => void app.revealDataDir()}
        >
          {en.errors.revealData}
        </button>
      {/if}

      {#if canTryEdge}
        <button
          type="button"
          class="h-7 rounded-8 border border-line bg-surface px-2.5 text-12 text-text transition-colors duration-100 hover:bg-surface-3 disabled:pointer-events-none disabled:opacity-50"
          disabled={app.busy}
          onclick={() => void app.tryWithEdge()}
        >
          {en.errors.tryEdge}
        </button>
      {/if}

      <button
        type="button"
        class="grid h-7 w-7 place-items-center rounded-8 text-text-dim transition-colors duration-100 hover:bg-surface-3 hover:text-text"
        aria-label={en.errors.dismiss}
        title={en.errors.dismiss}
        onclick={() => app.dismissError()}
      >
        <Icon name="x" size={13} />
      </button>
    </div>
  </div>
{/if}
