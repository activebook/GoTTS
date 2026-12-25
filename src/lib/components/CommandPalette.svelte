<script lang="ts">
  import { tick } from 'svelte';
  import { en } from '../i18n/en';
  import { providerName } from '../format';
  import { restoreFocusOnClose } from '../focus';
  import { shortcut } from '../platform';
  import { app } from '../state/app.svelte';
  import Icon from './Icon.svelte';

  type Command = {
    id: string;
    label: string;
    group: 'navigate' | 'provider' | 'actions';
    hint?: string;
    icon?:
      | 'search'
      | 'settings'
      | 'lock'
      | 'folder'
      | 'keyboard'
      | 'refresh'
      | 'x'
      | 'waveform'
      | 'info';
    run: () => void;
  };

  let inputEl: HTMLInputElement | undefined = $state();
  let query = $state('');
  let cursor = $state(0);

  const GROUP_LABELS: Record<Command['group'], string> = {
    navigate: en.palette.groups.navigate,
    provider: en.palette.groups.provider,
    actions: en.palette.groups.actions,
  };

  const all = $derived.by((): Command[] => {
    const activeProvider = app.settings?.activeVoice.provider ?? null;
    const providers: Command[] = app.providers
      .filter((card) => card.id !== activeProvider && (!card.needsKey || card.hasKey))
      .map((card) => ({
        id: `provider-${card.id}`,
        label: en.palette.switchProvider(providerName(card.id)),
        group: 'provider' as const,
        icon: 'waveform' as const,
        run: () => void app.setProvider(card.id),
      }));
    return [
      {
        id: 'voice',
        label: en.palette.voice,
        group: 'navigate',
        hint: shortcut('⌘K'),
        icon: 'waveform',
        run: () => app.openVoicePicker(),
      },
      {
        id: 'settings',
        label: en.palette.settings,
        group: 'navigate',
        hint: shortcut('⌘,'),
        icon: 'settings',
        run: () => app.openSettings('general'),
      },
      {
        id: 'providers',
        label: en.palette.providers,
        group: 'navigate',
        icon: 'lock',
        run: () => app.openSettings('providers'),
      },
      {
        id: 'shortcuts',
        label: en.palette.shortcuts,
        group: 'navigate',
        icon: 'keyboard',
        run: () => app.openSettings('shortcuts'),
      },
      ...providers,
      {
        id: 'reveal',
        label: en.palette.reveal,
        group: 'actions',
        hint: shortcut('⌘O'),
        icon: 'folder',
        run: () => void app.revealClipsDir(),
      },
      {
        id: 'data',
        label: en.palette.dataFolder,
        group: 'actions',
        icon: 'folder',
        run: () => void app.revealDataDir(),
      },
      {
        id: 'theme',
        label: en.palette.theme,
        group: 'actions',
        icon: 'info',
        run: () => void app.toggleTheme(),
      },
      {
        id: 'clear',
        label: en.palette.clearText,
        group: 'actions',
        icon: 'x',
        run: () => app.clearDraft(),
      },
    ];
  });

  const results = $derived.by((): Command[] => {
    const tokens = query.toLowerCase().split(/\s+/).filter(Boolean);
    if (tokens.length === 0) return all;
    return all.filter((command) => {
      const hay = command.label.toLowerCase();
      return tokens.every((token) => hay.includes(token));
    });
  });

  $effect(() => {
    void tick().then(() => inputEl?.focus());
  });

  // Esc in the composer must leave the caret in the composer, not on <body>.
  $effect(() => restoreFocusOnClose());

  $effect(() => {
    void query;
    cursor = 0;
  });

  $effect(() => {
    if (cursor >= results.length) cursor = Math.max(0, results.length - 1);
  });

  function close(): void {
    app.closePalette();
  }

  function runCommand(command: Command): void {
    app.closePalette();
    command.run();
  }

  async function onKeydown(event: KeyboardEvent): Promise<void> {
    if (event.key === 'Escape') {
      event.preventDefault();
      event.stopPropagation();
      close();
    } else if (event.key === 'ArrowDown') {
      event.preventDefault();
      if (results.length === 0) return;
      cursor = (cursor + 1) % results.length;
      await tick();
      document.getElementById(`palette-opt-${cursor}`)?.scrollIntoView({ block: 'nearest' });
    } else if (event.key === 'ArrowUp') {
      event.preventDefault();
      if (results.length === 0) return;
      cursor = (cursor - 1 + results.length) % results.length;
      await tick();
      document.getElementById(`palette-opt-${cursor}`)?.scrollIntoView({ block: 'nearest' });
    } else if (event.key === 'Enter') {
      event.preventDefault();
      const command = results[cursor];
      if (command) runCommand(command);
    }
  }

  /** Group header label when this row starts a new group, else null. */
  function groupHeaderAt(index: number): string | null {
    const command = results[index];
    if (!command) return null;
    if (index > 0 && results[index - 1]?.group === command.group) return null;
    return GROUP_LABELS[command.group];
  }
</script>

<!-- Scrim: clicking outside closes the palette. -->
<div
  class="fixed inset-0 z-[65] flex items-start justify-center bg-black/45 pt-[16vh]"
  role="presentation"
  onpointerdown={(event) => {
    if (event.target === event.currentTarget) close();
  }}
>
  <div
    class="modal-in no-drag flex w-[520px] max-w-[90vw] flex-col overflow-hidden rounded-14 border border-line bg-surface-2 shadow-popover"
    role="dialog"
    aria-label={en.palette.label}
  >
    <div class="flex h-12 shrink-0 items-center gap-2.5 border-b border-line px-3.5">
      <Icon name="search" size={14} class="shrink-0 text-text-faint" />
      <input
        bind:this={inputEl}
        type="text"
        bind:value={query}
        placeholder={en.palette.placeholder}
        aria-label={en.palette.label}
        role="combobox"
        aria-expanded="true"
        aria-controls="palette-listbox"
        aria-activedescendant={results.length > 0 ? `palette-opt-${cursor}` : undefined}
        autocomplete="off"
        spellcheck="false"
        class="min-w-0 flex-1 bg-transparent text-14 text-text outline-none placeholder:text-text-faint"
        onkeydown={onKeydown}
      />
    </div>

    <!-- 420 px fits the whole default list (3 headers × 27 + 11 rows × 30 = 411) so the
         resting state has no half-visible row; shorter windows still scroll. -->
    <div
      id="palette-listbox"
      role="listbox"
      aria-label={en.palette.label}
      class="max-h-[min(420px,calc(100vh-220px))] min-h-0 overflow-y-auto py-1"
    >
      {#each results as command, index (command.id)}
        {#if groupHeaderAt(index) !== null}
          <div
            class="px-3.5 pb-1 pt-2 text-11 font-semibold uppercase tracking-[0.04em] text-text-faint"
          >
            {groupHeaderAt(index)}
          </div>
        {/if}
        <div
          id={`palette-opt-${index}`}
          role="option"
          tabindex="-1"
          aria-selected={index === cursor}
          class="mx-1.5 flex cursor-default items-center gap-2.5 rounded-8 px-2.5 py-1.5 text-13 transition-colors duration-100 {index ===
          cursor
            ? 'bg-surface-3 text-text'
            : 'text-text-dim hover:bg-surface-3 hover:text-text'}"
          onclick={() => runCommand(command)}
          onkeydown={() => {}}
          onmouseenter={() => (cursor = index)}
        >
          {#if command.icon}
            <Icon name={command.icon} size={14} class="shrink-0 opacity-80" />
          {/if}
          <span class="min-w-0 flex-1 truncate">{command.label}</span>
          {#if command.hint}
            <span class="kbd shrink-0">{command.hint}</span>
          {/if}
        </div>
      {/each}

      {#if results.length === 0}
        <div class="px-3.5 py-8 text-center text-12 text-text-faint">{en.palette.empty}</div>
      {/if}
    </div>

    <div class="shrink-0 border-t border-line px-3.5 py-2 text-11 text-text-faint">
      {en.palette.hint}
    </div>
  </div>
</div>
