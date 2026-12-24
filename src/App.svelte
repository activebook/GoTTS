<script lang="ts">
  import { onMount } from 'svelte';
  import { en } from './lib/i18n/en';
  import { app } from './lib/state/app.svelte';
  import { applyTheme } from './lib/theme';
  import MainView from './views/MainView.svelte';

  onMount(() => {
    void app.boot();
    return () => app.destroy();
  });

  // Re-applies whenever `settings.theme` changes; cleans up the OS listener on change.
  $effect(() => {
    const theme = app.settings?.theme;
    if (!theme) return;
    return applyTheme(theme);
  });
</script>

{#if app.bootError}
  <main class="grid h-full place-items-center bg-bg px-8">
    <p class="text-13 text-danger">{en.boot.failed(app.bootError)}</p>
  </main>
{:else}
  <div class="h-full bg-bg text-text">
    <MainView />

    {#if app.toast}
      <div
        class="pointer-events-none fixed bottom-6 left-1/2 -translate-x-1/2 rounded-full border border-line bg-surface-3 px-3 py-1.5 text-12 text-text shadow-lg"
        role="status"
      >
        {app.toast}
      </div>
    {/if}
  </div>
{/if}
