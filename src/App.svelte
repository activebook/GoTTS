<script lang="ts">
  import { onMount } from 'svelte';
  import CommandPalette from './lib/components/CommandPalette.svelte';
  import { en } from './lib/i18n/en';
  import { app } from './lib/state/app.svelte';
  import { applyTheme } from './lib/theme';
  import MainView from './views/MainView.svelte';

  // The player bar (84 px) is on screen on the main view and wherever a clip is loaded;
  // the toast has to sit above it instead of on top of its text.
  const playerVisible = $derived(app.view === 'main' || app.selected !== null);

  function isEditable(target: EventTarget | null): boolean {
    if (!(target instanceof Element)) return false;
    return target.closest('input, textarea, select, [contenteditable="true"]') !== null;
  }

  function isInteractive(target: EventTarget | null): boolean {
    if (!(target instanceof Element)) return false;
    return (
      target.closest(
        'button, a, [role="slider"], [role="switch"], [role="tab"], [role="option"], [role="menuitem"], [role="combobox"]',
      ) !== null
    );
  }

  /** Global keyboard map — `docs/01-product-ux.md` §7. */
  function onKeydown(event: KeyboardEvent): void {
    if (event.defaultPrevented) return;
    const mod = event.metaKey || event.ctrlKey;
    const key = event.key.toLowerCase();
    const target = event.target;

    if (event.key === 'Escape') {
      if (app.paletteOpen) {
        event.preventDefault();
        app.closePalette();
      } else if (app.voicePickerOpen) {
        event.preventDefault();
        app.closeVoicePicker();
      } else if (app.presetEditor) {
        event.preventDefault();
        app.closePresetEditor();
      } else if (app.busy) {
        event.preventDefault();
        void app.stop();
      } else if (app.view === 'settings') {
        event.preventDefault();
        app.closeSettings();
      }
      return;
    }

    if (mod && event.shiftKey && key === 'k') {
      event.preventDefault();
      app.openPalette();
      return;
    }
    if (mod && !event.shiftKey && key === 'k') {
      event.preventDefault();
      if (app.view !== 'main') app.openVoicePicker();
      else app.toggleVoicePicker();
      return;
    }
    if (mod && !event.shiftKey && key === 'f') {
      event.preventDefault();
      app.focusSearch();
      return;
    }
    if (mod && !event.shiftKey && event.key === ',') {
      event.preventDefault();
      if (app.view === 'settings') app.closeSettings();
      else app.openSettings('general');
      return;
    }
    if (mod && !event.shiftKey && key === 'o') {
      event.preventDefault();
      void app.revealClipsDir();
      return;
    }
    if (mod && !event.shiftKey && event.key === '1') {
      event.preventDefault();
      app.focusComposer();
      return;
    }
    if (mod && !event.shiftKey && event.key === '2') {
      event.preventDefault();
      app.focusSearch();
      return;
    }
    if (event.key === ' ' && !mod && !isEditable(target) && !isInteractive(target)) {
      if (app.view !== 'main') return;
      event.preventDefault();
      app.togglePlay();
    }
  }

  onMount(() => {
    void app.boot();
    window.addEventListener('keydown', onKeydown);
    return () => {
      window.removeEventListener('keydown', onKeydown);
      app.destroy();
    };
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
    {#if app.ready}
      <MainView />
    {/if}

    {#if app.paletteOpen}
      <CommandPalette />
    {/if}

    {#if app.toast}
      <div
        class="pointer-events-none fixed inset-x-0 z-[80] flex justify-center pl-[260px] {playerVisible
          ? 'bottom-[100px]'
          : 'bottom-6'}"
      >
        <div
          class="popover-in pointer-events-auto flex items-center gap-3 rounded-full border border-line bg-surface-3 px-3.5 py-1.5 text-12 text-text shadow-popover"
          role="status"
          aria-live="polite"
        >
          <span>{app.toast.message}</span>
          {#if app.toast.action}
            <button
              type="button"
              class="font-medium text-accent transition-colors duration-100 hover:text-accent-hover"
              onclick={() => app.runToastAction()}
            >
              {app.toast.action.label}
            </button>
          {/if}
        </div>
      </div>
    {/if}
  </div>
{/if}
