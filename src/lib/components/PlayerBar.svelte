<script lang="ts">
  import { en } from '../i18n/en';
  import { formatDuration, formatSpeed, providerBadge } from '../format';
  import { app } from '../state/app.svelte';
  import Icon from './Icon.svelte';
  import Menu, { type MenuItem } from './Menu.svelte';

  /** Playback-rate cycle (`docs/01-product-ux.md` §3.2). */
  const RATES = [1, 1.25, 1.5, 1.75, 2, 0.75] as const;
  const SEEK_STEP_MS = 5000;

  let audio: HTMLAudioElement | undefined = $state();
  let waveEl: HTMLDivElement | undefined = $state();
  let playing = $state(false);
  let currentMs = $state(0);
  let durationMs = $state(0);
  let rate = $state(1);
  let loadError = $state(false);
  let loading = $state(false);
  let hoverRatio = $state<number | null>(null);
  let dragging = false;
  let menuAnchor = $state<{ x: number; y: number; anchor: Element } | null>(null);
  let lastClipId: string | null = null;
  let lastPlayTick = 0;
  let lastToggleTick = 0;

  const clip = $derived(app.selected);
  const peaks = $derived(clip?.peaks ?? []);
  const totalMs = $derived(durationMs > 0 ? durationMs : (clip?.durationMs ?? 0));
  const ratio = $derived(totalMs > 0 ? Math.min(1, Math.max(0, currentMs / totalMs)) : 0);
  const unusable = $derived(loadError || clip?.missing === true);

  // A different clip was selected: reset the clock and states.
  $effect(() => {
    const id = clip?.id ?? null;
    if (id === lastClipId) return;
    lastClipId = id;
    currentMs = 0;
    durationMs = clip?.durationMs ?? 0;
    loadError = false;
    loading = false;
    playing = false;
    hoverRatio = null;
    dragging = false;
  });

  // Auto-play / click-a-row: start the selected clip.
  $effect(() => {
    const tickValue = app.playTick;
    if (tickValue === lastPlayTick) return;
    lastPlayTick = tickValue;
    void startPlayback();
  });

  // Click the selected row again / Space: pause ⇄ play.
  $effect(() => {
    const tickValue = app.toggleTick;
    if (tickValue === lastToggleTick) return;
    lastToggleTick = tickValue;
    if (!audio || !clip) return;
    if (audio.paused) void startPlayback();
    else audio.pause();
  });

  async function startPlayback(): Promise<void> {
    if (!audio || !clip || clip.missing) return;
    try {
      loadError = false;
      loading = true;
      audio.playbackRate = rate;
      await audio.play();
    } catch {
      loading = false;
    }
  }

  function toggle(): void {
    if (!clip || clip.missing) return;
    app.togglePlay();
  }

  function onLoadedMetadata(): void {
    if (!audio) return;
    const seconds = audio.duration;
    durationMs = Number.isFinite(seconds) && seconds > 0 ? seconds * 1000 : (clip?.durationMs ?? 0);
    loadError = false;
    audio.playbackRate = rate;
  }

  function onTimeUpdate(): void {
    if (!audio || dragging) return;
    currentMs = audio.currentTime * 1000;
  }

  function onDurationChange(): void {
    if (!audio) return;
    const seconds = audio.duration;
    if (Number.isFinite(seconds) && seconds > 0) durationMs = seconds * 1000;
  }

  function cycleRate(): void {
    const index = RATES.indexOf(rate as (typeof RATES)[number]);
    rate = RATES[(index + 1) % RATES.length]!;
    if (audio) audio.playbackRate = rate;
  }

  function seekToMs(ms: number): void {
    const clamped = Math.max(0, Math.min(ms, totalMs));
    currentMs = clamped;
    if (audio) {
      const max =
        Number.isFinite(audio.duration) && audio.duration > 0 ? audio.duration : totalMs / 1000;
      audio.currentTime = Math.max(0, Math.min(clamped / 1000, max));
    }
  }

  function ratioFromEvent(event: PointerEvent): number {
    if (!waveEl) return 0;
    const rect = waveEl.getBoundingClientRect();
    if (rect.width <= 0) return 0;
    return Math.max(0, Math.min(1, (event.clientX - rect.left) / rect.width));
  }

  function onWaveDown(event: PointerEvent): void {
    if (!clip || clip.missing) return;
    const el = event.currentTarget as HTMLElement;
    try {
      el.setPointerCapture(event.pointerId);
    } catch {
      /* capture is best-effort */
    }
    dragging = true;
    const r = ratioFromEvent(event);
    hoverRatio = r;
    seekToMs(r * totalMs);
    el.focus();
  }

  function onWaveMove(event: PointerEvent): void {
    const r = ratioFromEvent(event);
    hoverRatio = r;
    if (dragging) seekToMs(r * totalMs);
  }

  function onWaveUp(event: PointerEvent): void {
    if (!dragging) return;
    dragging = false;
    try {
      (event.currentTarget as HTMLElement).releasePointerCapture(event.pointerId);
    } catch {
      /* already released */
    }
  }

  function onWaveKeydown(event: KeyboardEvent): void {
    if (event.key === 'ArrowLeft') {
      event.preventDefault();
      event.stopPropagation();
      seekToMs(currentMs - SEEK_STEP_MS);
    } else if (event.key === 'ArrowRight') {
      event.preventDefault();
      event.stopPropagation();
      seekToMs(currentMs + SEEK_STEP_MS);
    } else if (event.key === 'Home') {
      event.preventDefault();
      seekToMs(0);
    } else if (event.key === 'End') {
      event.preventDefault();
      seekToMs(totalMs);
    }
  }

  function barClass(index: number): string {
    const played = peaks.length > 0 && index / peaks.length <= ratio && ratio > 0;
    if (played) return 'bg-accent';
    return loadError ? 'bg-line' : 'bg-line-strong';
  }

  function openMenu(event: MouseEvent): void {
    if (!clip) return;
    if (menuAnchor) {
      menuAnchor = null;
      return;
    }
    const anchor = event.currentTarget as HTMLElement;
    const rect = anchor.getBoundingClientRect();
    menuAnchor = { x: rect.right, y: rect.top - 4, anchor };
  }

  const menuItems = $derived.by((): MenuItem[] => {
    const current = clip;
    if (!current) return [];
    return [
      {
        label: en.player.menu.regenerate,
        icon: 'refresh',
        onSelect: () => void app.prefillFromClip(current),
      },
      {
        label: en.player.menu.copyText,
        icon: 'copy',
        onSelect: () => void app.copyClipText(current.text),
      },
      {
        label: en.player.menu.copyPath,
        icon: 'copy',
        onSelect: () => void app.copyClipPath(current.id),
      },
      {
        label: en.rail.menu.reveal,
        icon: 'reveal',
        onSelect: () => void app.revealClip(current.id),
      },
      {
        label: en.player.menu.delete,
        icon: 'trash',
        danger: true,
        dividerBefore: true,
        onSelect: () => void app.removeClip(current.id),
      },
    ];
  });
</script>

<audio
  bind:this={audio}
  src={clip?.assetUrl}
  preload="metadata"
  onloadedmetadata={onLoadedMetadata}
  ondurationchange={onDurationChange}
  ontimeupdate={onTimeUpdate}
  onplay={() => {
    playing = true;
    loading = false;
    loadError = false;
  }}
  onplaying={() => {
    playing = true;
    loading = false;
  }}
  onwaiting={() => {
    loading = true;
  }}
  onpause={() => {
    playing = false;
    loading = false;
  }}
  onended={() => {
    playing = false;
    loading = false;
  }}
  onerror={() => {
    loadError = true;
    loading = false;
    playing = false;
  }}
></audio>

<div class="shrink-0 px-4 pb-4 pt-1">
  <div
    class="flex h-16 items-center gap-3 rounded-12 border border-line bg-surface px-3"
    role="region"
    aria-label="Player"
  >
    <!-- Play / pause -->
    <button
      type="button"
      class="grid h-9 w-9 shrink-0 place-items-center rounded-full bg-accent text-white transition-colors duration-100 hover:bg-accent-hover active:bg-accent-press disabled:pointer-events-none disabled:opacity-40"
      disabled={!clip || clip.missing}
      aria-label={playing ? en.player.pause : en.player.play}
      title={playing ? `${en.player.pause} (Space)` : `${en.player.play} (Space)`}
      onclick={toggle}
    >
      {#if loading && !playing}
        <span class="spinner"></span>
      {:else}
        <Icon name={playing ? 'pause' : 'play'} size={15} />
      {/if}
    </button>

    {#if clip && !unusable}
      <!-- Waveform scrubber + clock -->
      <div class="flex min-w-0 flex-1 flex-col justify-center gap-1">
        <div
          bind:this={waveEl}
          role="slider"
          tabindex="0"
          aria-label="Seek"
          aria-valuemin="0"
          aria-valuemax={Math.round(totalMs / 1000)}
          aria-valuenow={Math.round(currentMs / 1000)}
          aria-valuetext={`${formatDuration(currentMs)} / ${formatDuration(totalMs)}`}
          class="relative flex h-7 cursor-pointer touch-none select-none items-center gap-px rounded-4 focus-visible:outline-offset-4"
          onpointerdown={onWaveDown}
          onpointermove={onWaveMove}
          onpointerup={onWaveUp}
          onpointercancel={onWaveUp}
          onpointerleave={() => {
            if (!dragging) hoverRatio = null;
          }}
          onkeydown={onWaveKeydown}
        >
          {#each peaks as peak, index (index)}
            <span
              class="min-w-px flex-1 rounded-[1px] transition-colors duration-100 {barClass(index)}"
              style="height: {Math.max(10, Math.min(100, peak))}%"
            ></span>
          {/each}
          {#if hoverRatio !== null}
            <span
              class="pointer-events-none absolute -top-5 z-10 -translate-x-1/2 rounded-4 border border-line bg-surface-3 px-1.5 py-0.5 text-10 text-text shadow-popover"
              style="left: {hoverRatio * 100}%"
            >
              {formatDuration(hoverRatio * totalMs)}
            </span>
          {/if}
        </div>
        <div
          class="flex items-center justify-between text-12 leading-none text-text-dim"
          style="font-variant-numeric: tabular-nums"
        >
          <span>{formatDuration(currentMs)} / {formatDuration(totalMs)}</span>
        </div>
      </div>

      <button
        type="button"
        class="h-7 min-w-[46px] shrink-0 rounded-8 border border-line bg-surface-2 px-2 text-12 text-text transition-colors duration-100 hover:bg-surface-3"
        aria-label={en.player.speedAria(formatSpeed(rate))}
        title={en.player.speedAria(formatSpeed(rate))}
        onclick={cycleRate}
      >
        {formatSpeed(rate)}
      </button>

      <span
        class="hidden shrink-0 rounded-4 bg-surface-3 px-1.5 py-0.5 text-10 font-semibold uppercase tracking-[0.04em] text-text-dim sm:inline-block"
      >
        {providerBadge(clip.provider, clip.model)}
      </span>

      <button
        type="button"
        class="flex h-7 shrink-0 items-center gap-1 rounded-8 border border-line bg-surface-2 px-2 text-11 text-text-dim transition-colors duration-100 hover:bg-surface-3 hover:text-text"
        aria-label={en.player.revealAria}
        title={en.player.revealAria}
        onclick={() => void app.revealClip(clip.id)}
      >
        <Icon name="reveal" size={12} />
        {en.player.reveal}
      </button>

      <button
        type="button"
        class="grid h-7 w-7 shrink-0 place-items-center rounded-8 text-text-dim transition-colors duration-100 hover:bg-surface-3 hover:text-text"
        aria-label={en.player.more}
        aria-haspopup="menu"
        onclick={openMenu}
      >
        <Icon name="more" size={15} />
      </button>
    {:else if clip && unusable}
      <div class="flex min-w-0 flex-1 items-center gap-2 text-13">
        <span class="h-2 w-2 shrink-0 rounded-full {clip.missing ? 'bg-warn' : 'bg-danger'}"></span>
        <span class="shrink-0 text-text">
          {clip.missing ? en.rail.missing : en.player.loadError}
        </span>
        <span class="truncate text-12 text-text-dim">{clip.title}</span>
      </div>

      <button
        type="button"
        class="flex h-7 shrink-0 items-center gap-1 rounded-8 border border-line bg-surface-2 px-2 text-11 text-text-dim transition-colors duration-100 hover:bg-surface-3 hover:text-text"
        aria-label={en.player.revealAria}
        title={en.player.revealAria}
        onclick={() => void app.revealClip(clip.id)}
      >
        <Icon name="reveal" size={12} />
        {en.player.reveal}
      </button>

      <button
        type="button"
        class="grid h-7 w-7 shrink-0 place-items-center rounded-8 text-text-dim transition-colors duration-100 hover:bg-surface-3 hover:text-text"
        aria-label={en.player.more}
        aria-haspopup="menu"
        onclick={openMenu}
      >
        <Icon name="more" size={15} />
      </button>
    {:else}
      <span class="text-13 text-text-faint">{en.player.empty}</span>
    {/if}
  </div>
</div>

{#if menuAnchor && clip}
  <Menu
    x={menuAnchor.x}
    y={menuAnchor.y}
    align="right"
    placement="top"
    anchor={menuAnchor.anchor}
    items={menuItems}
    onclose={() => (menuAnchor = null)}
  />
{/if}
