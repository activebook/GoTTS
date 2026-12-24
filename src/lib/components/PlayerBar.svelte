<script lang="ts">
  import { api } from '../api/client';
  import { formatDuration } from '../format';
  import { en } from '../i18n/en';
  import { app } from '../state/app.svelte';

  let audio = $state<HTMLAudioElement | null>(null);
  let playing = $state(false);
  let currentMs = $state(0);
  let durationMs = $state(0);

  const clip = $derived(app.selected);
  const peaks = $derived(clip?.peaks ?? []);
  const played = $derived(durationMs > 0 ? Math.min(1, currentMs / durationMs) : 0);

  // A finished job with autoPlay on asks the player to start.
  $effect(() => {
    if (app.playRequest > 0 && audio && clip && !clip.missing) {
      void audio.play().catch(() => {});
    }
  });

  // Another clip: reset the clock. `playing` is re-derived from the element's events.
  $effect(() => {
    const id = clip?.id;
    if (id === undefined) return;
    playing = false;
    currentMs = 0;
    durationMs = clip?.durationMs ?? 0;
  });

  async function toggle(): Promise<void> {
    if (!audio) return;
    if (audio.paused) {
      await audio.play();
    } else {
      audio.pause();
    }
  }

  async function copy(): Promise<void> {
    if (!clip) return;
    try {
      await api.copyText(clip.text);
      app.showToast(en.toast.copied);
    } catch (err) {
      app.report(err);
    }
  }

  async function reveal(): Promise<void> {
    if (!clip) return;
    try {
      await api.revealClip(clip.id);
    } catch (err) {
      app.report(err);
    }
  }
</script>

<footer class="shrink-0 px-5 pb-5">
  <div class="flex h-16 items-center gap-3 rounded-12 border border-line bg-surface px-4">
    {#if !clip}
      <span
        class="grid size-9 shrink-0 place-items-center rounded-full bg-surface-2"
        aria-hidden="true"
      >
        <svg width="12" height="14" viewBox="0 0 12 14" fill="none">
          <path d="M1 1.5v11l10-5.5-10-5.5z" fill="var(--text-faint)" />
        </svg>
      </span>
      <span class="text-12 text-text-faint">{en.player.empty}</span>
    {:else}
      <button
        type="button"
        class="grid size-9 shrink-0 place-items-center rounded-full bg-surface-2 transition-colors hover:bg-surface-3 disabled:opacity-40"
        aria-label={playing ? en.player.pause : en.player.play}
        disabled={clip.missing}
        onclick={() => void toggle()}
      >
        {#if playing}
          <svg width="10" height="12" viewBox="0 0 10 12" fill="none" aria-hidden="true">
            <rect x="1" y="1" width="3" height="10" rx="1" fill="var(--text)" />
            <rect x="6" y="1" width="3" height="10" rx="1" fill="var(--text)" />
          </svg>
        {:else}
          <svg width="12" height="14" viewBox="0 0 12 14" fill="none" aria-hidden="true">
            <path d="M1 1.5v11l10-5.5-10-5.5z" fill="var(--text)" />
          </svg>
        {/if}
      </button>

      <div class="flex min-w-0 flex-1 flex-col gap-1">
        <span class="truncate text-12">{clip.title}</span>
        {#if clip.missing}
          <span class="text-11 text-warn">{en.player.missing}</span>
        {:else if peaks.length > 0}
          <div class="flex h-6 items-end gap-[1px]" aria-hidden="true">
            {#each peaks as peak, index (index)}
              <span
                class="flex-1 rounded-full {index / peaks.length <= played
                  ? 'bg-accent'
                  : 'bg-surface-3'}"
                style="height: {Math.max(8, peak)}%"
              ></span>
            {/each}
          </div>
        {:else}
          <div class="h-1.5 overflow-hidden rounded-full bg-surface-3">
            <div class="h-full bg-accent" style="width: {played * 100}%"></div>
          </div>
        {/if}
      </div>

      <span class="shrink-0 font-mono text-11 text-text-dim">
        {formatDuration(currentMs)} / {formatDuration(durationMs || clip.durationMs)}
      </span>

      <button
        type="button"
        class="shrink-0 rounded-6 px-2 py-1 text-11 text-text-dim transition-colors hover:bg-surface-2 hover:text-text"
        onclick={() => void copy()}
      >
        {en.player.copy}
      </button>
      <button
        type="button"
        class="shrink-0 rounded-6 px-2 py-1 text-11 text-text-dim transition-colors hover:bg-surface-2 hover:text-text"
        onclick={() => void reveal()}
      >
        {en.player.reveal}
      </button>
      <button
        type="button"
        class="shrink-0 rounded-6 px-2 py-1 text-11 text-text-dim transition-colors hover:bg-surface-2 hover:text-danger"
        onclick={() => void app.remove(clip.id)}
      >
        ✕
      </button>

      {#if !clip.missing}
        <audio
          bind:this={audio}
          src={clip.assetUrl}
          preload="metadata"
          onplay={() => (playing = true)}
          onpause={() => (playing = false)}
          onended={() => (playing = false)}
          ontimeupdate={() => audio && (currentMs = audio.currentTime * 1000)}
          onloadedmetadata={() => audio && (durationMs = audio.duration * 1000)}
        ></audio>
      {/if}
    {/if}
  </div>
</footer>
