<script lang="ts">
  import { tick } from 'svelte';
  import type { PresetInput } from '../api/client';
  import { en } from '../i18n/en';
  import { formatSpeed } from '../format';
  import { app } from '../state/app.svelte';

  const SPEEDS = [0.75, 1, 1.25, 1.5, 1.75, 2] as const;

  let panel: HTMLDivElement | undefined = $state();
  let nameEl: HTMLInputElement | undefined = $state();

  const editing = $derived(
    app.presetEditor?.presetId
      ? (app.presets.find((p) => p.id === app.presetEditor?.presetId) ?? null)
      : null,
  );

  let name = $state('');
  let style = $state('');
  let speed = $state(1);
  let saving = $state(false);
  let touched = $state(false);

  // Initialise the form whenever the editor opens (or switches target).
  $effect(() => {
    const target = app.presetEditor;
    if (!target) return;
    touched = false;
    const preset = target.presetId ? app.presets.find((p) => p.id === target.presetId) : null;
    name = preset?.name ?? '';
    style = preset?.style ?? '';
    speed = preset?.speed ?? app.effectiveSpeed ?? 1;
    void tick().then(() => nameEl?.focus());
  });

  $effect(() => {
    const onPointer = (event: PointerEvent) => {
      const target = event.target;
      if (!(target instanceof Element)) return;
      if (panel?.contains(target)) return;
      if (target.closest('[data-preset-chip]') || target.closest('[data-preset-add]')) return;
      app.closePresetEditor();
    };
    const onKey = (event: KeyboardEvent) => {
      if (event.key === 'Escape') {
        event.preventDefault();
        event.stopPropagation();
        app.closePresetEditor();
      }
    };
    window.addEventListener('pointerdown', onPointer, true);
    window.addEventListener('keydown', onKey, true);
    return () => {
      window.removeEventListener('pointerdown', onPointer, true);
      window.removeEventListener('keydown', onKey, true);
    };
  });

  const valid = $derived(name.trim().length > 0 && name.trim().length <= 60);

  async function save(): Promise<void> {
    if (!valid || saving) return;
    saving = true;
    try {
      const active = app.settings?.activeVoice;
      const input: PresetInput = {
        id: editing?.id ?? null,
        name: name.trim(),
        style: style.trim() === '' ? null : style.trim(),
        speed,
        sortOrder: editing?.sortOrder ?? null,
        provider: editing ? editing.provider : (active?.provider ?? null),
        model: editing ? editing.model : (active?.model ?? null),
        voiceId: editing ? editing.voiceId : (active?.voiceId ?? null),
        voiceName: editing ? editing.voiceName : (active?.voiceName ?? null),
      };
      const saved = await app.savePreset(input);
      if (!saved) return;
      app.closePresetEditor();
      if (!editing) await app.applyPreset(saved);
    } finally {
      saving = false;
    }
  }

  async function remove(): Promise<void> {
    if (!editing || saving) return;
    saving = true;
    try {
      await app.deletePreset(editing.id);
      app.closePresetEditor();
    } finally {
      saving = false;
    }
  }
</script>

<div
  bind:this={panel}
  class="popover-in no-drag absolute left-4 top-[36px] z-50 w-[320px] rounded-14 border border-line bg-surface-2 p-3 shadow-popover"
  role="dialog"
  aria-label={editing ? en.composer.presetEditTitle : en.composer.presetNewTitle}
>
  <div class="mb-2 text-12 font-semibold text-text">
    {editing ? en.composer.presetEditTitle : en.composer.presetNewTitle}
  </div>

  <label class="block">
    <span class="mb-1 block text-11 uppercase tracking-[0.04em] text-text-faint">
      {en.composer.presetName}
    </span>
    <input
      bind:this={nameEl}
      type="text"
      bind:value={name}
      maxlength="60"
      placeholder={en.composer.presetNamePlaceholder}
      class="h-8 w-full rounded-8 border border-line bg-surface px-2.5 text-12 text-text outline-none placeholder:text-text-faint focus:border-accent"
      oninput={() => (touched = true)}
      onkeydown={(event) => {
        if (event.key === 'Enter') {
          event.preventDefault();
          void save();
        }
      }}
    />
  </label>

  <label class="mt-2 block">
    <span class="mb-1 block text-11 uppercase tracking-[0.04em] text-text-faint">
      {en.composer.presetStyle}
    </span>
    <input
      type="text"
      bind:value={style}
      maxlength="240"
      placeholder={en.composer.presetStylePlaceholder}
      class="h-8 w-full rounded-8 border border-line bg-surface px-2.5 text-12 text-text outline-none placeholder:text-text-faint focus:border-accent"
      onkeydown={(event) => {
        if (event.key === 'Enter') {
          event.preventDefault();
          void save();
        }
      }}
    />
  </label>

  <div class="mt-2 flex items-end gap-2">
    <label class="block w-[110px]">
      <span class="mb-1 block text-11 uppercase tracking-[0.04em] text-text-faint">
        {en.composer.presetSpeed}
      </span>
      <select
        bind:value={speed}
        class="h-8 w-full rounded-8 border border-line bg-surface px-2 text-12 text-text outline-none focus:border-accent"
      >
        {#each SPEEDS as option (option)}
          <option value={option}>{formatSpeed(option)}</option>
        {/each}
        {#if !SPEEDS.includes(speed as (typeof SPEEDS)[number])}
          <option value={speed}>{formatSpeed(speed)}</option>
        {/if}
      </select>
    </label>
    <div class="ml-auto flex items-center gap-1.5">
      {#if editing}
        <button
          type="button"
          class="h-8 rounded-8 px-2.5 text-12 text-danger transition-colors duration-100 hover:bg-danger-bg disabled:opacity-40"
          disabled={saving}
          onclick={() => void remove()}
        >
          {en.composer.presetDelete}
        </button>
      {/if}
      <button
        type="button"
        class="h-8 rounded-8 bg-accent px-3 text-12 font-medium text-white transition-colors duration-100 hover:bg-accent-hover active:bg-accent-press disabled:opacity-40"
        disabled={!valid || saving}
        title={!valid && touched ? 'Name is required' : undefined}
        onclick={() => void save()}
      >
        {en.composer.presetSave}
      </button>
    </div>
  </div>
</div>
