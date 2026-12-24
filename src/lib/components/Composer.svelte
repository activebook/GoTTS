<script lang="ts">
  import type { Settings } from '../api/client';
  import { initials, isKeyless, providerColor, providerName } from '../format';
  import { en } from '../i18n/en';

  let { settings = null }: { settings: Settings | null } = $props();

  let text = $state('');

  const voice = $derived(settings?.activeVoice ?? null);
  const voiceLabel = $derived(
    voice ? `${voice.voiceName ?? voice.voiceId} — ${providerName(voice.provider)}` : '…',
  );
  const voiceSub = $derived(
    voice ? (isKeyless(voice.provider) ? en.composer.voiceFree : en.composer.voiceNeedsKey) : '',
  );
</script>

<section class="flex min-h-0 flex-1 flex-col">
  <header class="flex h-14 shrink-0 items-center px-4" data-tauri-drag-region>
    <!-- Static until the voice picker lands (P3): shows the voice `get_settings` returned. -->
    <div class="flex h-9 items-center gap-2 rounded-full bg-surface-2 pr-3 pl-1.5">
      <span
        class="grid size-6 shrink-0 place-items-center rounded-full text-11 font-semibold"
        style="background: color-mix(in srgb, {providerColor(
          voice?.provider ?? 'edge',
        )} 25%, transparent)"
      >
        {voice ? initials(voice.voiceName ?? voice.voiceId) : '…'}
      </span>
      <span class="flex min-w-0 flex-col leading-tight">
        <span class="truncate text-13 font-semibold">{voiceLabel}</span>
        <span class="truncate text-11 text-success">{voiceSub}</span>
      </span>
    </div>
  </header>

  <div class="flex min-h-0 flex-1 flex-col px-5 pb-4">
    <div
      class="relative flex max-h-[320px] min-h-[120px] flex-1 flex-col rounded-12 border border-line bg-surface transition-colors focus-within:border-accent"
    >
      <textarea
        class="h-full w-full resize-none bg-transparent px-3 pt-3 pb-6 text-13 outline-none placeholder:text-text-faint"
        placeholder={en.composer.placeholder}
        spellcheck="false"
        bind:value={text}></textarea>
      <span
        class="pointer-events-none absolute right-3 bottom-2 font-mono text-11 text-text-faint"
        data-selectable
      >
        {en.composer.counter(text.length)}
      </span>
    </div>
  </div>
</section>
