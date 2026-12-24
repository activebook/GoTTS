<script lang="ts">
  import { onMount } from 'svelte';
  import { api, type AppInfo, type Settings } from './lib/api/client';
  import { en } from './lib/i18n/en';
  import { applyTheme } from './lib/theme';
  import MainView from './views/MainView.svelte';

  let info = $state<AppInfo | null>(null);
  let settings = $state<Settings | null>(null);
  let bootError = $state<string | null>(null);

  onMount(() => {
    void boot();
  });

  async function boot(): Promise<void> {
    try {
      const [loadedInfo, loadedSettings] = await Promise.all([api.appInfo(), api.getSettings()]);
      info = loadedInfo;
      settings = loadedSettings;
    } catch (err) {
      bootError = err instanceof Error ? err.message : String(err);
    }
  }

  // Re-applies whenever `settings.theme` changes; cleans up the OS listener on change.
  $effect(() => {
    const theme = settings?.theme;
    if (!theme) return;
    return applyTheme(theme);
  });
</script>

{#if bootError}
  <main class="grid h-full place-items-center bg-bg px-8">
    <p class="text-13 text-danger">{en.boot.failed(bootError)}</p>
  </main>
{:else}
  <div class="h-full bg-bg text-text">
    <MainView {info} {settings} />
  </div>
{/if}
