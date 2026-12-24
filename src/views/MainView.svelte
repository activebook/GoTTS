<script lang="ts">
  import Composer from '../lib/components/Composer.svelte';
  import LibraryRail from '../lib/components/LibraryRail.svelte';
  import PlayerBar from '../lib/components/PlayerBar.svelte';
  import { app } from '../lib/state/app.svelte';
  import SettingsView from './SettingsView.svelte';
</script>

<div class="flex h-full min-h-0">
  <LibraryRail />
  <main class="flex min-w-0 flex-1 flex-col">
    {#if app.view === 'main'}
      <Composer />
    {:else}
      <SettingsView />
    {/if}
    <!-- Settings has no player of its own: only keep the bar there when a clip is loaded,
         otherwise it is an 80 px "Nothing playing" strip under every settings page. -->
    {#if app.view === 'main' || app.selected}
      <PlayerBar />
    {/if}
  </main>
</div>
