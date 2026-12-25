<script lang="ts">
  import Composer from '../lib/components/Composer.svelte';
  import LibraryRail from '../lib/components/LibraryRail.svelte';
  import PlayerBar from '../lib/components/PlayerBar.svelte';
  import { app } from '../lib/state/app.svelte';
  import SettingsView from './SettingsView.svelte';
</script>

<div class="flex h-full min-h-0">
  <!-- The rail is the library: search, filters and clips. Settings has its own nav,
       so keeping the rail there mixed two contexts and stole 260 px from the forms. -->
  {#if app.view === 'main'}
    <LibraryRail />
  {/if}
  <main class="flex min-w-0 flex-1 flex-col">
    {#if app.view === 'main'}
      <Composer />
    {:else}
      <SettingsView />
    {/if}
    <!-- The bar only earns its 84 px when there is a clip to control. An idle
         "Nothing playing" strip under every view read as dead weight. -->
    {#if app.selected}
      <PlayerBar />
    {/if}
  </main>
</div>
