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
  <!-- Header (56 px) -->
  <header class="flex h-14 shrink-0 items-center gap-2 border-b border-line pl-2 pr-4" data-tauri-drag-region>
    <button
      type="button"
      class="flex h-7 items-center gap-1 rounded-8 px-2 text-12 text-text-dim transition-colors duration-100 hover:bg-surface-2 hover:text-text"
      onclick={() => app.closeSettings()}
    >
      <Icon name="chevron-left" size={14} />
      {en.settings.back}
    </button>
    <span class="text-13 font-semibold text-text">{en.settings.title}</span>
  </header>

  <!-- Capped and centred like a preference pane: at 1280 a full-bleed row put a label and
       its toggle ~600 px apart, and a left-aligned cap left a dead gutter on the right only. -->
  <div class="mx-auto flex w-full max-w-[1040px] min-h-0 flex-1 gap-4 px-4 pb-2">
    <div
      class="w-[150px] shrink-0 pt-1"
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
      <!-- 760 px keeps a label and its control on one comfortable scan line; full-bleed
           rows put them ~600 px apart on a 1280 window. -->
      <div class="max-w-[880px]">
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
