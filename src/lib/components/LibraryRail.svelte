<script lang="ts">
  import { api, ApiError, type AppInfo } from '../api/client';
  import { en } from '../i18n/en';

  let { info = null }: { info: AppInfo | null } = $props();

  let revealError = $state<string | null>(null);

  // Until `app_info` answers, fall back to the user agent so the traffic-light inset
  // doesn't jump on macOS.
  const isMac = $derived(
    (info?.platform ?? (/mac/i.test(navigator.platform) ? 'macos' : '')) === 'macos',
  );

  async function openFolder(): Promise<void> {
    revealError = null;
    try {
      await api.revealClipsDir();
    } catch (err) {
      revealError = err instanceof ApiError ? err.message : String(err);
    }
  }
</script>

<aside class="flex h-full w-[260px] shrink-0 flex-col border-r border-line bg-surface">
  <header
    class="flex h-14 shrink-0 items-center gap-2 pr-3 {isMac ? 'pl-[72px]' : 'pl-3'}"
    data-tauri-drag-region
  >
    <svg width="18" height="18" viewBox="0 0 18 18" fill="none" aria-hidden="true">
      <rect x="1" y="6" width="2.4" height="6" rx="1.2" fill="var(--accent)" />
      <rect x="4.6" y="4" width="2.4" height="10" rx="1.2" fill="var(--accent)" />
      <rect x="8.2" y="2" width="2.4" height="14" rx="1.2" fill="var(--accent)" />
      <rect x="11.8" y="4" width="2.4" height="10" rx="1.2" fill="var(--accent)" />
      <rect x="15.4" y="6" width="2.4" height="6" rx="1.2" fill="var(--accent)" />
    </svg>
    <span class="text-16 font-semibold">{en.app.name}</span>
  </header>

  <div class="flex min-h-0 flex-1 flex-col items-center justify-center gap-1 px-6 text-center">
    <p class="text-13 text-text-dim">{en.rail.emptyTitle}</p>
    <p class="text-12 text-text-faint">{en.rail.emptyBody}</p>
  </div>

  <footer class="flex shrink-0 flex-col gap-1 border-t border-line px-3 py-2">
    <div class="flex items-center justify-between gap-2">
      <span
        class="truncate text-11 text-text-faint"
        title={info ? `${info.dataDir}\n${info.clipsDir}` : undefined}
      >
        {info ? en.rail.version(info.version, info.dbSchema) : '…'}
      </span>
      <button
        type="button"
        class="shrink-0 rounded-6 px-1.5 py-1 text-11 text-text-dim transition-colors hover:bg-surface-2 hover:text-text"
        onclick={openFolder}
      >
        {en.rail.openFolder}
      </button>
    </div>
    {#if revealError}
      <p class="text-11 text-danger">{revealError}</p>
    {/if}
  </footer>
</aside>
