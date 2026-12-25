<script lang="ts">
  import { tick, untrack } from 'svelte';
  import Icon from './Icon.svelte';

  export type MenuItem = {
    label: string;
    icon?: 'play' | 'refresh' | 'copy' | 'reveal' | 'trash' | 'folder' | 'plus' | 'x';
    danger?: boolean;
    disabled?: boolean;
    dividerBefore?: boolean;
    onSelect: () => void;
  };

  let {
    x,
    y,
    items,
    onclose,
    align = 'left',
    placement = 'bottom',
    anchor = null,
  }: {
    /** Anchor point in viewport pixels. `align: 'right'` = menu's right edge at x. */
    x: number;
    y: number;
    items: MenuItem[];
    onclose: () => void;
    align?: 'left' | 'right';
    /** `top`: the menu's bottom edge sits at `y` (opens upward). */
    placement?: 'bottom' | 'top';
    /** The element that opened the menu — its pointerdown must not close it (it toggles). */
    anchor?: Element | null;
  } = $props();

  let el: HTMLDivElement | undefined = $state();
  let left = $state(untrack(() => x));
  let top = $state(untrack(() => y));
  let active = $state(-1);

  const enabled = $derived(
    items.map((item, index) => ({ item, index })).filter((e) => !e.item.disabled),
  );

  $effect(() => {
    // Re-clamp whenever the anchor changes (right-click twice in a row).
    void tick().then(() => {
      if (!el) return;
      const rect = el.getBoundingClientRect();
      const rawLeft = align === 'right' ? x - rect.width : x;
      const rawTop = placement === 'top' ? y - rect.height : y;
      left = Math.max(8, Math.min(rawLeft, window.innerWidth - rect.width - 8));
      top = Math.max(8, Math.min(rawTop, window.innerHeight - rect.height - 8));
    });
  });

  $effect(() => {
    const onPointer = (event: PointerEvent) => {
      const target = event.target;
      if (!(target instanceof Node)) return;
      if (el && el.contains(target)) return;
      if (anchor && anchor.contains(target)) return;
      onclose();
    };
    const onKey = (event: KeyboardEvent) => {
      if (event.key === 'Escape') {
        event.preventDefault();
        event.stopPropagation();
        onclose();
        return;
      }
      if (event.key === 'ArrowDown' || event.key === 'ArrowUp') {
        event.preventDefault();
        event.stopPropagation();
        if (enabled.length === 0) return;
        const pos = enabled.findIndex((entry) => entry.index === active);
        const nextPos =
          event.key === 'ArrowDown'
            ? (pos + 1 + enabled.length) % enabled.length
            : (pos - 1 + enabled.length) % enabled.length;
        active = enabled[nextPos]!.index;
        return;
      }
      if (event.key === 'Enter' && active >= 0) {
        event.preventDefault();
        event.stopPropagation();
        const item = items[active];
        if (item && !item.disabled) {
          onclose();
          item.onSelect();
        }
      }
    };
    window.addEventListener('pointerdown', onPointer, true);
    window.addEventListener('keydown', onKey, true);
    return () => {
      window.removeEventListener('pointerdown', onPointer, true);
      window.removeEventListener('keydown', onKey, true);
    };
  });

  function pick(item: MenuItem): void {
    if (item.disabled) return;
    onclose();
    item.onSelect();
  }
</script>

<div
  bind:this={el}
  role="menu"
  tabindex="-1"
  class="popover-in fixed z-[70] min-w-[184px] rounded-10 border border-line bg-surface-2 py-1 shadow-popover"
  style="left: {left}px; top: {top}px"
  oncontextmenu={(event) => event.preventDefault()}
>
  {#each items as item, index (item.label)}
    {#if item.dividerBefore}
      <div class="my-1 h-px bg-line" role="separator"></div>
    {/if}
    <button
      type="button"
      role="menuitem"
      class="flex w-full items-center gap-2 px-2.5 py-1.5 text-left text-12 transition-colors duration-100 hover:bg-surface-3 focus-visible:bg-surface-3 focus-visible:outline-none {item.danger
        ? 'text-danger'
        : 'text-text'} {active === index ? 'bg-surface-3' : ''} {item.disabled
        ? 'pointer-events-none opacity-40'
        : ''}"
      onmouseenter={() => (active = index)}
      onclick={() => pick(item)}
    >
      {#if item.icon}
        <Icon name={item.icon} size={13} class="shrink-0 opacity-80" />
      {:else}
        <span class="w-[13px] shrink-0"></span>
      {/if}
      <span class="truncate">{item.label}</span>
    </button>
  {/each}
</div>
