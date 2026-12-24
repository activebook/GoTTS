<script lang="ts">
  import { en } from '../../i18n/en';
  import { app } from '../../state/app.svelte';

  const cfg = $derived(app.settings?.providers.openaiCompat ?? null);

  let baseUrl = $state('');
  let model = $state('');
  let voice = $state('');
  let format = $state('pcm');
  let sendSpeed = $state(false);
  let dirty = $state(false);
  let saving = $state(false);
  let lastSynced = $state('');

  // Pull settings into the local form until the user starts editing. After a save the
  // effect fires once more with the server copy, which clears `dirty` on its own.
  $effect(() => {
    if (!cfg) return;
    const stamp = JSON.stringify(cfg);
    if (stamp === lastSynced || dirty) return;
    lastSynced = stamp;
    baseUrl = cfg.baseUrl ?? '';
    model = cfg.model ?? '';
    voice = cfg.voice ?? '';
    format = cfg.format;
    sendSpeed = cfg.speed !== null;
  });

  const trimmedUrl = $derived(baseUrl.trim());
  const invalidUrl = $derived(trimmedUrl !== '' && !/^https?:\/\//.test(trimmedUrl));
  const endpoint = $derived.by(() => {
    const base = trimmedUrl.replace(/\/+$/, '');
    return base ? en.openaiCompat.endpointHint(base) : en.openaiCompat.endpointHintEmpty;
  });

  async function save(): Promise<void> {
    if (saving || !dirty || invalidUrl) return;
    saving = true;
    dirty = false;
    const ok = await app.saveOpenAiCompat({
      baseUrl: trimmedUrl === '' ? null : trimmedUrl,
      model: model.trim() === '' ? null : model.trim(),
      voice: voice.trim() === '' ? 'alloy' : voice.trim(),
      format,
      speed: sendSpeed ? 1.0 : null,
    });
    if (!ok) dirty = true;
    saving = false;
  }

  const inputClass =
    'h-8 rounded-8 border border-line bg-surface-2 px-2.5 text-12 text-text outline-none placeholder:text-text-faint focus:border-accent';
</script>

<div class="mt-3 rounded-10 border border-line bg-surface-2 p-3">
  <div class="grid grid-cols-2 gap-2">
    <label class="col-span-2 flex flex-col gap-1 text-11 text-text-dim">
      <span>{en.openaiCompat.baseUrl}</span>
      <input
        type="url"
        bind:value={baseUrl}
        placeholder={en.openaiCompat.baseUrlPlaceholder}
        autocomplete="off"
        spellcheck="false"
        class="{inputClass} font-mono"
        aria-invalid={invalidUrl}
        oninput={() => (dirty = true)}
        onkeydown={(event) => {
          if (event.key === 'Enter') {
            event.preventDefault();
            void save();
          }
        }}
      />
    </label>

    <label class="flex flex-col gap-1 text-11 text-text-dim">
      <span>{en.openaiCompat.model}</span>
      <input
        type="text"
        bind:value={model}
        placeholder={en.openaiCompat.modelPlaceholder}
        autocomplete="off"
        spellcheck="false"
        class="{inputClass} font-mono"
        oninput={() => (dirty = true)}
        onkeydown={(event) => {
          if (event.key === 'Enter') {
            event.preventDefault();
            void save();
          }
        }}
      />
    </label>

    <label class="flex flex-col gap-1 text-11 text-text-dim">
      <span>{en.openaiCompat.voice}</span>
      <input
        type="text"
        bind:value={voice}
        placeholder={en.openaiCompat.voicePlaceholder}
        autocomplete="off"
        spellcheck="false"
        class="{inputClass} font-mono"
        oninput={() => (dirty = true)}
        onkeydown={(event) => {
          if (event.key === 'Enter') {
            event.preventDefault();
            void save();
          }
        }}
      />
    </label>

    <label class="flex flex-col gap-1 text-11 text-text-dim">
      <span>{en.openaiCompat.format}</span>
      <select bind:value={format} class="{inputClass} font-mono" onchange={() => (dirty = true)}>
        <option value="pcm">{en.openaiCompat.formatPcm}</option>
        <option value="wav">{en.openaiCompat.formatWav}</option>
        <option value="mp3">{en.openaiCompat.formatMp3}</option>
      </select>
    </label>

    <label class="flex items-start gap-2 self-end pb-1.5 text-12 text-text">
      <input
        type="checkbox"
        class="mt-0.5 accent-accent"
        bind:checked={sendSpeed}
        onchange={() => (dirty = true)}
      />
      <span class="min-w-0">
        <span class="block leading-tight">{en.openaiCompat.sendSpeed}</span>
        <span class="block text-11 leading-tight text-text-faint">
          {en.openaiCompat.sendSpeedHint}
        </span>
      </span>
    </label>
  </div>

  {#if invalidUrl}
    <p class="mt-1.5 text-11 text-danger">{en.openaiCompat.invalidUrl}</p>
  {/if}

  <div class="mt-2.5 flex items-center justify-between gap-2">
    <span class="min-w-0 truncate text-11 text-text-faint" title={endpoint}>{endpoint}</span>
    <button
      type="button"
      class="h-7 shrink-0 rounded-8 bg-accent px-2.5 text-12 font-medium text-white transition-colors duration-100 hover:bg-accent-hover active:bg-accent-press disabled:opacity-40"
      disabled={!dirty || saving || invalidUrl}
      onclick={() => void save()}
    >
      {saving ? en.openaiCompat.saving : en.openaiCompat.save}
    </button>
  </div>
</div>
