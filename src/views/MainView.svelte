<script lang="ts">
  import Composer from '../lib/components/Composer.svelte';
  import LibraryRail from '../lib/components/LibraryRail.svelte';
  import PlayerBar from '../lib/components/PlayerBar.svelte';
</script>

<div class="flex h-full min-h-0">
  <LibraryRail />
  <main class="flex min-w-0 flex-1 flex-col">
    <Composer />
    <PlayerBar />
  </main>
</div>
