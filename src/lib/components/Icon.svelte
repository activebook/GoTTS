<script lang="ts">
  /** Inline stroke icons — one place, no icon dependency (`docs/01` §8.5). */
  type IconName =
    | 'search'
    | 'settings'
    | 'chevron-down'
    | 'chevron-left'
    | 'chevron-right'
    | 'play'
    | 'pause'
    | 'stop'
    | 'more'
    | 'plus'
    | 'x'
    | 'check'
    | 'refresh'
    | 'trash'
    | 'copy'
    | 'folder'
    | 'reveal'
    | 'lock'
    | 'waveform'
    | 'command'
    | 'arrow-right'
    | 'palette'
    | 'keyboard'
    | 'info'
    | 'sliders';

  let {
    name,
    size = 16,
    strokeWidth = 1.7,
    class: className = '',
  }: { name: IconName; size?: number; strokeWidth?: number; class?: string } = $props();

  const STROKE: Partial<Record<IconName, string>> = {
    search: 'M11 4a7 7 0 1 0 0 14 7 7 0 0 0 0-14zM16.2 16.2 21 21',
    settings:
      'M12 15a3 3 0 1 0 0-6 3 3 0 0 0 0 6zM19.4 15a1.65 1.65 0 0 0 .33 1.82l.06.06a2 2 0 1 1-2.83 2.83l-.06-.06a1.65 1.65 0 0 0-1.82-.33 1.65 1.65 0 0 0-1 1.51V21a2 2 0 1 1-4 0v-.09a1.65 1.65 0 0 0-1-1.51 1.65 1.65 0 0 0-1.82.33l-.06.06a2 2 0 1 1-2.83-2.83l.06-.06a1.65 1.65 0 0 0 .33-1.82 1.65 1.65 0 0 0-1.51-1H3a2 2 0 1 1 0-4h.09a1.65 1.65 0 0 0 1.51-1 1.65 1.65 0 0 0-.33-1.82l-.06-.06a2 2 0 1 1 2.83-2.83l.06.06a1.65 1.65 0 0 0 1.82.33H9a1.65 1.65 0 0 0 1-1.51V3a2 2 0 1 1 4 0v.09a1.65 1.65 0 0 0 1 1.51 1.65 1.65 0 0 0 1.82-.33l.06-.06a2 2 0 1 1 2.83 2.83l-.06.06a1.65 1.65 0 0 0-.33 1.82V9a1.65 1.65 0 0 0 1.51 1H21a2 2 0 1 1 0 4h-.09a1.65 1.65 0 0 0-1.51 1z',
    'chevron-down': 'm6 9 6 6 6-6',
    'chevron-left': 'm15 18-6-6 6-6',
    'chevron-right': 'm9 18 6-6-6-6',
    more: 'M12 5.5v.01M12 12v.01M12 18.5v.01',
    plus: 'M12 5v14M5 12h14',
    x: 'M6 6l12 12M18 6 6 18',
    check: 'm5 12.5 4.5 4.5L19 7.5',
    refresh: 'M21 12a9 9 0 1 1-2.64-6.36L21 8M21 3v5h-5',
    trash: 'M4 7h16M9 7V4h6v3M6 7l1 13h10l1-13M10 11v6M14 11v6',
    copy: 'M9 9h11v11H9zM5 15H4V4h11v1',
    folder: 'M3 7a2 2 0 0 1 2-2h4l2 2h8a2 2 0 0 1 2 2v8a2 2 0 0 1-2 2H5a2 2 0 0 1-2-2z',
    reveal: 'M14 4h6v6M20 4l-9 9M18 14v5a1 1 0 0 1-1 1H5a1 1 0 0 1-1-1V7a1 1 0 0 1 1-1h5',
    lock: 'M6 11h12v9H6zM9 11V8a3 3 0 0 1 6 0v3',
    waveform: 'M4 10v4M8 6v12M12 3v18M16 7v10M20 10v4',
    command:
      'M18 3a3 3 0 0 0-3 3v12a3 3 0 0 0 3 3 3 3 0 0 0 3-3 3 3 0 0 0-3-3H6a3 3 0 0 0-3 3 3 3 0 0 0 3 3 3 3 0 0 0 3-3V6a3 3 0 0 0-3-3 3 3 0 0 0-3 3 3 3 0 0 0 3 3h12a3 3 0 0 0 3-3 3 3 0 0 0-3-3z',
    'arrow-right': 'M5 12h14M13 6l6 6-6 6',
    keyboard: 'M3 6h18v12H3zM7 10h.01M11 10h.01M15 10h.01M7 14h10',
    info: 'M12 3a9 9 0 1 0 0 18 9 9 0 0 0 0-18zM12 11v5M12 8h.01',
    sliders: 'M4 6h10M18 6h2M4 12h4M12 12h8M4 18h12M20 18h0M14 4v4M8 10v4M16 16v4',
  };

  const FILL: Partial<Record<IconName, string>> = {
    play: 'M8 5.2v13.6a.6.6 0 0 0 .92.5l10.5-6.8a.6.6 0 0 0 0-1l-10.5-6.8a.6.6 0 0 0-.92.5z',
    pause: 'M8 5h3v14H8zM13 5h3v14h-3z',
    stop: 'M7 7h10v10H7z',
  };
</script>

<svg
  width={size}
  height={size}
  viewBox="0 0 24 24"
  fill="none"
  class={className}
  aria-hidden="true"
  focusable="false"
>
  {#if FILL[name]}
    <path d={FILL[name]} fill="currentColor" />
  {:else if STROKE[name]}
    <path
      d={STROKE[name]}
      stroke="currentColor"
      stroke-width={strokeWidth}
      stroke-linecap="round"
      stroke-linejoin="round"
    />
  {/if}
</svg>
