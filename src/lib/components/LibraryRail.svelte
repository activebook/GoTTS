<script lang="ts">
  import { tick } from 'svelte';
  import type { Clip } from '../api/client';
  import { en } from '../i18n/en';
  import {
    dateGroup,
    formatBytes,
    formatDuration,
    providerBadge,
    providerShortName,
  } from '../format';
  import { app } from '../state/app.svelte';
  import { shortcut } from '../platform';
  import Icon from './Icon.svelte';
  import Menu, { type MenuItem } from './Menu.svelte';

  let searchEl: HTMLInputElement | undefined = $state();
  let renameEl: HTMLInputElement | undefined = $state();
  let renamingId = $state<string | null>(null);
  let renameValue = $state('');
  let menu = $state<{ x: number; y: number; clip: Clip; anchor: Element } | null>(null);

  // ⌘F / ⌘2 focus the search box.
  $effect(() => {
    void app.focusSearchTick;
    if (app.focusSearchTick === 0) return;
    void tick().then(() => {
      searchEl?.focus();
      searchEl?.select();
    });
  });

  // Focus the rename field when it appears.
  $effect(() => {
    if (renamingId === null) return;
    void tick().then(() => {
      renameEl?.focus();
      renameEl?.select();
    });
  });

  const chips = $derived.by((): { id: string | null; label: string; count: number }[] => {
    const out: { id: string | null; label: string; count: number }[] = [
      { id: null, label: en.rail.filterAll, count: app.stats?.total ?? 0 },
    ];
    for (const entry of app.stats?.byProvider ?? []) {
      out.push({
        id: entry.provider,
        label: providerShortName(entry.provider),
        count: entry.count,
      });
    }
    return out;
  });

  const groups = $derived.by((): { label: string; items: Clip[] }[] => {
    const out: { label: string; items: Clip[] }[] = [];
    const now = new Date();
    for (const clip of app.clips) {
      const label = dateGroup(clip.createdAt, now);
      const last = out[out.length - 1];
      if (last && last.label === label) last.items.push(clip);
      else out.push({ label, items: [clip] });
    }
    return out;
  });

  const filtered = $derived(app.queryText.trim() !== '' || app.queryProvider !== null);
  const newestId = $derived(
    app.queryText.trim() === '' && app.queryProvider === null ? (app.clips[0]?.id ?? null) : null,
  );

  function clearSearch(): void {
    app.setSearch('');
    void tick().then(() => searchEl?.focus());
  }

  function openMenu(event: MouseEvent, clip: Clip): void {
    event.stopPropagation();
    if (menu?.clip.id === clip.id) {
      menu = null;
      return;
    }
    const anchor = event.currentTarget as HTMLElement;
    const rect = anchor.getBoundingClientRect();
    menu = { x: rect.right, y: rect.bottom + 4, clip, anchor };
  }

  function startRename(clip: Clip): void {
    renamingId = clip.id;
    renameValue = clip.title;
  }

  function cancelRename(): void {
    renamingId = null;
  }

  function commitRename(clip: Clip): void {
    if (renamingId !== clip.id) return;
    const value = renameValue.trim();
    renamingId = null;
    if (value !== '' && value !== clip.title) void app.renameClip(clip.id, value);
  }

  function menuItems(clip: Clip): MenuItem[] {
    return [
      { label: en.rail.menu.play, icon: 'play', onSelect: () => app.select(clip.id) },
      {
        label: en.rail.menu.regenerate,
        icon: 'refresh',
        onSelect: () => void app.prefillFromClip(clip),
      },
      {
        label: en.rail.menu.copyText,
        icon: 'copy',
        onSelect: () => void app.copyClipText(clip.text),
      },
      {
        label: en.rail.menu.copyPath,
        icon: 'copy',
        onSelect: () => void app.copyClipPath(clip.id),
      },
      { label: en.rail.menu.reveal, icon: 'reveal', onSelect: () => void app.revealClip(clip.id) },
      { label: en.rail.menu.rename, onSelect: () => startRename(clip) },
      {
        label: en.rail.menu.delete,
        icon: 'trash',
        danger: true,
        dividerBefore: true,
        onSelect: () => void app.removeClip(clip.id),
      },
    ];
  }
</script>

<aside
  class="flex h-full w-[260px] shrink-0 flex-col border-r border-line bg-surface"
  aria-label="Library"
>
  <!-- Header (56 px). macOS: overlay title bar — the lights are ~66 px wide at x = 18, so
       anything left of x ≈ 90 sits under them; 96 px leaves a 12 px gap before the glyph.
       Linux (native title bar): the webview starts below the OS bar → plain 12 px inset,
       aligned with the search box. The row is the window's drag region either way. -->
  <div class="flex h-14 shrink-0 items-center gap-2 pl-3 pr-3 mac:pl-[96px]" data-tauri-drag-region>
    <Icon name="waveform" size={18} class="shrink-0 text-accent" />
    <span class="text-16 font-semibold tracking-tight text-text">{en.app.name}</span>
  </div>

  <!-- Search -->
  <div class="shrink-0 px-3 pb-2">
    <div
      class="flex h-8 items-center gap-1.5 rounded-8 border border-transparent bg-surface-2 px-2.5 transition-colors duration-100 focus-within:border-accent"
    >
      <Icon name="search" size={13} class="shrink-0 text-text-faint" />
      <input
        bind:this={searchEl}
        type="text"
        value={app.queryText}
        placeholder={en.rail.searchPlaceholder}
        aria-label={en.rail.searchLabel}
        autocomplete="off"
        spellcheck="false"
        class="min-w-0 flex-1 bg-transparent text-12 text-text outline-none placeholder:text-text-faint"
        oninput={(event) => app.setSearch(event.currentTarget.value)}
        onkeydown={(event) => {
          if (event.key === 'Escape' && app.queryText !== '') {
            event.preventDefault();
            event.stopPropagation();
            clearSearch();
          }
        }}
      />
      {#if app.queryText !== ''}
        <button
          type="button"
          class="grid h-5 w-5 shrink-0 place-items-center rounded-4 text-text-faint hover:text-text"
          aria-label="Clear search"
          onclick={clearSearch}
        >
          <Icon name="x" size={11} />
        </button>
      {:else}
        <span class="kbd shrink-0">{shortcut('⌘F')}</span>
      {/if}
    </div>
  </div>

  <!-- Filter chips: tight enough that the four providers share one row at 260 px
       (All 7 · Edge 4 · Gemini 2 · OpenRouter 1 = 232 px of 235 available); wrap stays
       as the fallback for a fifth provider rather than clipping like the old mask did. -->
  <div
    class="flex shrink-0 flex-wrap items-center gap-[3px] px-3 pb-2"
    role="tablist"
    aria-label="Filter by provider"
  >
    {#each chips as chip (chip.id ?? 'all')}
      <button
        type="button"
        role="tab"
        aria-selected={app.queryProvider === chip.id}
        class="flex h-6 shrink-0 items-center gap-1 rounded-6 border px-1.5 text-11 font-medium transition-colors duration-100 {app.queryProvider ===
        chip.id
          ? 'border-accent/50 bg-accent-soft text-accent'
          : 'border-transparent bg-surface-2 text-text-dim hover:bg-surface-3 hover:text-text'}"
        onclick={() => app.setProviderFilter(chip.id)}
      >
        <span>{chip.label}</span>
        {#if chip.count > 0}
          <span
            class="text-10 {app.queryProvider === chip.id ? 'text-accent/70' : 'text-text-faint'}"
          >
            {chip.count}
          </span>
        {/if}
      </button>
    {/each}
  </div>

  <!-- Clip list -->
  <div class="min-h-0 flex-1 overflow-y-auto px-2 pb-2" role="list" aria-label="Clips">
    {#if app.clips.length === 0 && app.loadingClips}
      <div class="px-3 py-6 text-center text-12 text-text-faint">{en.rail.loading}</div>
    {:else if app.clips.length === 0}
      <div class="flex flex-col items-center gap-1.5 px-4 py-10 text-center">
        {#if filtered}
          <p class="text-12 text-text-dim">
            {app.queryText.trim() !== ''
              ? en.rail.filteredEmpty(app.queryText.trim())
              : en.rail.providerEmpty(providerShortName(app.queryProvider ?? ''))}
          </p>
        {:else}
          <Icon name="waveform" size={20} class="text-text-faint" />
          <p class="mt-1 text-13 font-medium text-text-dim">{en.rail.emptyTitle}</p>
          <p class="text-12 leading-relaxed text-text-faint">{en.rail.emptyBody}</p>
        {/if}
      </div>
    {:else}
      {#each groups as group (group.label)}
        <div
          class="px-2.5 pb-1 pt-3 text-11 font-semibold uppercase tracking-[0.04em] text-text-faint"
        >
          {group.label}
        </div>
        {#each group.items as clip (clip.id)}
          <div
            class="group relative mt-0.5 rounded-10 {app.selectedId === clip.id
              ? 'bg-surface-2'
              : 'hover:bg-surface-2'}"
            role="listitem"
          >
            {#if app.selectedId === clip.id}
              <span class="absolute bottom-1.5 left-0 top-1.5 z-10 w-[2px] rounded bg-accent"
              ></span>
            {/if}

            {#if renamingId === clip.id}
              <div class="flex min-h-[56px] flex-col justify-center gap-1 px-2.5 py-1.5">
                <input
                  bind:this={renameEl}
                  type="text"
                  bind:value={renameValue}
                  aria-label={en.rail.renamePlaceholder}
                  maxlength="120"
                  class="h-6 w-full rounded-4 border border-accent bg-surface px-1.5 text-13 text-text outline-none"
                  onkeydown={(event) => {
                    if (event.key === 'Enter') {
                      event.preventDefault();
                      commitRename(clip);
                    } else if (event.key === 'Escape') {
                      event.preventDefault();
                      event.stopPropagation();
                      cancelRename();
                    }
                  }}
                  onblur={() => commitRename(clip)}
                />
                <span class="flex items-center gap-1.5 text-12 text-text-dim">
                  <span style="font-variant-numeric: tabular-nums">
                    {formatDuration(clip.durationMs)}
                  </span>
                  <span
                    class="rounded-4 bg-surface-3 px-1.5 py-0.5 text-10 font-semibold uppercase tracking-[0.04em] text-text-dim"
                  >
                    {providerBadge(clip.provider, clip.model)}
                  </span>
                </span>
              </div>
            {:else}
              <button
                type="button"
                class="flex min-h-[56px] w-full flex-col justify-center gap-1 rounded-10 px-2.5 py-1.5 pr-8 text-left transition-colors duration-100 focus-visible:outline-offset-[-2px]"
                aria-current={app.selectedId === clip.id ? 'true' : undefined}
                title={clip.missing ? en.rail.missing : clip.title}
                onclick={() => app.select(clip.id)}
              >
                <span class="flex items-center gap-1.5">
                  {#if app.selectedId === clip.id}
                    <span class="eq shrink-0" aria-hidden="true"><i></i><i></i><i></i></span>
                  {/if}
                  <span
                    class="min-w-0 truncate text-13 leading-snug {app.selectedId === clip.id
                      ? 'text-accent'
                      : clip.missing
                        ? 'text-text-faint line-through'
                        : 'text-text'}"
                  >
                    {clip.title}
                  </span>
                  {#if clip.id === newestId}
                    <span class="sr-only">{en.rail.newBadge}</span>
                  {/if}
                </span>
                <span class="flex min-w-0 items-center gap-1.5 text-12 text-text-dim">
                  <span class="shrink-0" style="font-variant-numeric: tabular-nums">
                    {formatDuration(clip.durationMs)}
                  </span>
                  <span
                    class="max-w-full truncate rounded-4 bg-surface-3 px-1.5 py-0.5 text-10 font-semibold uppercase tracking-[0.04em] text-text-dim"
                  >
                    {providerBadge(clip.provider, clip.model)}
                  </span>
                  {#if clip.missing}
                    <span class="truncate text-11 text-warn">{en.rail.missing}</span>
                  {/if}
                </span>
              </button>

              <button
                type="button"
                class="absolute right-1 top-2 z-10 grid h-6 w-6 place-items-center rounded-6 text-text-dim opacity-0 transition-opacity duration-100 hover:bg-surface-3 hover:text-text focus-visible:opacity-100 group-hover:opacity-100 {menu
                  ?.clip.id === clip.id
                  ? 'opacity-100'
                  : ''}"
                aria-label="Clip actions"
                aria-haspopup="menu"
                onclick={(event) => openMenu(event, clip)}
              >
                <Icon name="more" size={14} />
              </button>
            {/if}
          </div>
        {/each}
      {/each}

      {#if app.nextOffset !== null}
        <div class="flex justify-center px-2 py-3">
          <button
            type="button"
            class="flex h-7 items-center gap-2 rounded-8 border border-line bg-surface-2 px-3 text-12 text-text-dim transition-colors duration-100 hover:bg-surface-3 hover:text-text disabled:opacity-60"
            disabled={app.loadingMore}
            onclick={() => void app.loadMore()}
          >
            {#if app.loadingMore}<span class="spinner"></span>{/if}
            {en.rail.loadMore}
          </button>
        </div>
      {/if}
    {/if}
  </div>

  <!-- Footer -->
  <div class="flex shrink-0 items-center justify-between gap-2 border-t border-line px-3 py-2">
    <span class="truncate text-11 text-text-faint" style="font-variant-numeric: tabular-nums">
      {app.stats ? en.rail.footer(app.stats.total, formatBytes(app.stats.bytes)) : '…'}
    </span>
    <button
      type="button"
      class="flex shrink-0 items-center gap-1 rounded-6 px-1 py-0.5 text-11 text-text-dim transition-colors duration-100 hover:bg-surface-2 hover:text-text"
      onclick={() => void app.revealClipsDir()}
    >
      <Icon name="folder" size={12} />
      {en.rail.openFolder}
    </button>
  </div>
</aside>

{#if menu}
  <Menu
    x={menu.x}
    y={menu.y}
    align="right"
    anchor={menu.anchor}
    items={menuItems(menu.clip)}
    onclose={() => (menu = null)}
  />
{/if}
