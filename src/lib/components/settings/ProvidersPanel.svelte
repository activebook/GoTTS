<script lang="ts">
  import { en } from '../../i18n/en';
  import { app } from '../../state/app.svelte';
  import ProviderCard from './ProviderCard.svelte';
</script>

<div class="max-w-[640px] pb-4">
  <h2 class="text-28 font-bold tracking-tight text-text">{en.settings.nav.providers}</h2>
  <p class="mb-5 mt-1 text-13 text-text-dim">{en.settings.providers.subtitle}</p>

  <div class="flex flex-col gap-3">
    {#each app.providers as card (card.id)}
      <ProviderCard {card} />
    {/each}
  </div>
</div>
