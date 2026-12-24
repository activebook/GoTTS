<script lang="ts">
  import type { AppInfo, Settings } from '../lib/api/client';
  import Composer from '../lib/components/Composer.svelte';
  import LibraryRail from '../lib/components/LibraryRail.svelte';
  import PlayerBar from '../lib/components/PlayerBar.svelte';

  let { info = null, settings = null }: { info: AppInfo | null; settings: Settings | null } =
    $props();
</script>

<div class="flex h-full min-h-0">
  <LibraryRail {info} />
  <main class="flex min-w-0 flex-1 flex-col">
    <Composer {settings} />
    <PlayerBar />
  </main>
</div>
