<script lang="ts">
  import { api } from '../api/client';
  import { formatBytes, formatDuration, formatWhen, providerColor, providerName } from '../format';
  import { en } from '../i18n/en';
  import { app } from '../state/app.svelte';

  // Until `app_info` answers, fall back to the user agent so the traffic-light inset
  // doesn't jump on macOS.
  const isMac = $derived(
    (app.info?.platform ?? (/mac/i.test(navigator.platform) ? 'macos' : '')) === 'macos',
  );

  async function openFolder(): Promise<void> {
    try {
      await api.revealClipsDir();
    } catch (err) {
      app.report(err);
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
    {#if app.total > 0}
      <span class="ml-auto text-11 text-text-faint">{en.rail.count(app.total)}</span>
    {/if}
  </header>

  {#if app.clips.length === 0}
    <div class="flex min-h-0 flex-1 flex-col items-center justify-center gap-1 px-6 text-center">
      <p class="text-13 text-text-dim">{en.rail.emptyTitle}</p>
      <p class="text-12 text-text-faint">{en.rail.emptyBody}</p>
    </div>
  {:else}
    <ul class="min-h-0 flex-1 overflow-y-auto px-2 py-1">
      {#each app.clips as clip (clip.id)}
        <li>
          <div
            class="group flex items-start gap-2 rounded-8 px-2 py-2 transition-colors {app.selectedId ===
            clip.id
              ? 'bg-surface-2'
              : 'hover:bg-surface-2/60'}"
          >
            <button
              type="button"
              class="flex min-w-0 flex-1 flex-col gap-0.5 text-left"
              onclick={() => app.select(clip.id)}
            >
              <span class="truncate text-13 {clip.missing ? 'text-text-faint line-through' : ''}">
                {clip.title}
              </span>
              <span class="flex items-center gap-1.5 text-11 text-text-faint">
                <span
                  class="size-1.5 shrink-0 rounded-full"
                  style="background: {providerColor(clip.provider)}"
                ></span>
                {providerName(clip.provider)}
                · {formatDuration(clip.durationMs)}
                · {formatBytes(clip.bytes)}
                · {formatWhen(clip.createdAt)}
              </span>
              {#if clip.missing}
                <span class="text-11 text-warn">{en.rail.missing}</span>
              {/if}
            </button>
            <button
              type="button"
              class="shrink-0 rounded-6 px-1.5 py-1 text-11 text-text-faint opacity-0 transition-opacity group-hover:opacity-100 hover:bg-surface-3 hover:text-danger"
              title={en.rail.delete}
              aria-label={en.rail.delete}
              onclick={() => void app.remove(clip.id)}
            >
              ✕
            </button>
          </div>
        </li>
      {/each}
    </ul>
  {/if}

  <footer class="flex shrink-0 flex-col gap-1 border-t border-line px-3 py-2">
    <div class="flex items-center justify-between gap-2">
      <span
        class="truncate text-11 text-text-faint"
        title={app.info ? `${app.info.dataDir}\n${app.info.clipsDir}` : undefined}
      >
        {app.info ? en.rail.version(app.info.version, app.info.dbSchema) : '…'}
      </span>
      <button
        type="button"
        class="shrink-0 rounded-6 px-1.5 py-1 text-11 text-text-dim transition-colors hover:bg-surface-2 hover:text-text"
        onclick={openFolder}
      >
        {en.rail.openFolder}
      </button>
    </div>
  </footer>
</aside>
