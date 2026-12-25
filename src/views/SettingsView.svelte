<script lang="ts">
  import Icon from '../lib/components/Icon.svelte';
  import AboutPanel from '../lib/components/settings/AboutPanel.svelte';
  import GeneralPanel from '../lib/components/settings/GeneralPanel.svelte';
  import ProvidersPanel from '../lib/components/settings/ProvidersPanel.svelte';
  import ShortcutsPanel from '../lib/components/settings/ShortcutsPanel.svelte';
  import { en } from '../lib/i18n/en';
  import { app, type SettingsTab } from '../lib/state/app.svelte';

  const TABS = [
    { id: 'general', label: en.settings.nav.general, icon: 'sliders' },
    { id: 'providers', label: en.settings.nav.providers, icon: 'lock' },
    { id: 'shortcuts', label: en.settings.nav.shortcuts, icon: 'keyboard' },
    { id: 'about', label: en.settings.nav.about, icon: 'info' },
  ] as const satisfies readonly { id: SettingsTab; label: string; icon: string }[];
</script>

<section class="flex min-h-0 flex-1 flex-col" aria-label={en.settings.title}>
  <!-- Header (56 px). 88 px left inset + the 32 px icon button's centring puts the chevron ink
       at x ≈ 101 — clear of the macOS traffic lights (x 18–84 under the overlay title bar) and
       aligned with the library rail's logo glyph. A plain `pl-3` put `Back` under the traffic
       lights: the browser mock never draws them, only the real window does.
       Back is an icon-only bold chevron (the word was visual noise next to the lights); the
       title is centred over the whole window and is the page's top-level heading.
       Linux (native title bar): no traffic lights → the 16 px inset is all the header needs. -->
  <header
    class="relative flex h-14 shrink-0 items-center border-b border-line pl-4 pr-4 mac:pl-[88px]"
    data-tauri-drag-region
  >
    <button
      type="button"
      aria-label={en.settings.back}
      title={en.settings.back}
      class="flex h-8 w-8 items-center justify-center rounded-8 text-text-dim transition-colors duration-100 hover:bg-surface-2 hover:text-text"
      onclick={() => app.closeSettings()}
    >
      <Icon name="chevron-left" size={20} strokeWidth={2.4} />
    </button>
    <!-- pointer-events-none: the label must not block the header's drag region. -->
    <span
      class="pointer-events-none absolute left-1/2 top-1/2 -translate-x-1/2 -translate-y-1/2 text-16 font-semibold tracking-tight text-text"
    >
      {en.settings.title}
    </span>
  </header>

  <!-- Left-aligned like VS Code's settings, not centred like a dialog: the nav then sits
       under the Back button, on the same inset as the library rail, so the window keeps one
       grammar. The old centred shell also made the block look off-centre (150 px nav + a
       560-640 px panel inside a 1040 px shell leaves the dead space on the right only). -->
  <div class="flex w-full min-h-0 flex-1 gap-5 px-6 pb-3">
    <div
      class="w-[172px] shrink-0 pt-1"
      role="tablist"
      aria-orientation="vertical"
      aria-label={en.settings.title}
    >
      {#each TABS as tab (tab.id)}
        <button
          type="button"
          role="tab"
          aria-selected={app.settingsTab === tab.id}
          class="mb-0.5 flex h-8 w-full items-center gap-2 rounded-8 px-2.5 text-13 transition-colors duration-100 {app.settingsTab ===
          tab.id
            ? 'bg-accent-soft font-medium text-accent'
            : 'text-text-dim hover:bg-surface-2 hover:text-text'}"
          onclick={() => (app.settingsTab = tab.id)}
        >
          <Icon name={tab.icon} size={14} class="shrink-0 opacity-80" />
          {tab.label}
        </button>
      {/each}
    </div>

    <div class="min-h-0 min-w-0 flex-1 overflow-y-auto pr-2 pt-1" role="tabpanel">
      <!-- One measure for every tab (660 px): the panel used to cap itself at 560 (General,
           About) or 640 (Providers, Shortcuts) inside an 880 px column, so the page width
           jumped whenever you switched tabs. -->
      <div class="w-full max-w-[660px]">
        {#if app.settingsTab === 'general'}
          <GeneralPanel />
        {:else if app.settingsTab === 'providers'}
          <ProvidersPanel />
        {:else if app.settingsTab === 'shortcuts'}
          <ShortcutsPanel />
        {:else}
          <AboutPanel />
        {/if}
      </div>
    </div>
  </div>
</section>
