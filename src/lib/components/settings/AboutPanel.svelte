<script lang="ts">
  import { ask } from '@tauri-apps/plugin-dialog';
  import { en } from '../../i18n/en';
  import { app } from '../../state/app.svelte';
  import Icon from '../Icon.svelte';

  const REPO_URL = 'https://github.com/activebook/GoTTS';
  const LICENSE_URL = 'https://github.com/activebook/GoTTS/blob/main/LICENSE';

  let clearing = $state(false);

  async function clearAll(): Promise<void> {
    if (clearing) return;
    const total = app.stats?.total ?? 0;
    clearing = true;
    try {
      const confirmed = await ask(en.settings.about.clearConfirmBody(total), {
        title: en.settings.about.clearConfirmTitle(total),
        kind: 'warning',
        okLabel: en.settings.about.clearTitle,
        cancelLabel: en.settings.providers.cancel,
      });
      if (confirmed) await app.clearClips();
    } catch (err) {
      app.report(err);
    } finally {
      clearing = false;
    }
  }
</script>

<div class="max-w-[560px] space-y-6 pb-4">
  <div>
    <h2 class="text-20 font-bold tracking-tight text-text">{en.app.name}</h2>
    <p class="mt-1 text-13 text-text-dim">{en.app.tagline}</p>
    <p class="mt-2 text-12 text-text-faint">
      {en.settings.about.version(app.info?.version ?? '—', app.info?.dbSchema ?? 0)}
      {#if app.info}· {en.settings.about.platform(app.info.platform)}{/if}
    </p>
  </div>

  <div>
    <h3 class="mb-2 text-11 font-semibold uppercase tracking-[0.04em] text-text-faint">
      {en.settings.about.links}
    </h3>
    <div class="flex flex-col gap-1">
      <button
        type="button"
        class="flex w-fit items-center gap-2 rounded-6 px-1 py-1 text-13 text-text transition-colors duration-100 hover:text-accent"
        onclick={() => void app.openUrl(REPO_URL)}
      >
        <Icon name="reveal" size={13} class="text-text-dim" />
        {en.settings.about.github}
      </button>
      <button
        type="button"
        class="flex w-fit items-center gap-2 rounded-6 px-1 py-1 text-13 text-text transition-colors duration-100 hover:text-accent"
        onclick={() => void app.openUrl(LICENSE_URL)}
      >
        <Icon name="reveal" size={13} class="text-text-dim" />
        {en.settings.about.license}
      </button>
    </div>
  </div>

  <div class="rounded-14 border border-line bg-surface p-4">
    <div class="text-13 font-medium text-text">{en.settings.about.clearTitle}</div>
    <p class="mt-0.5 text-12 text-text-dim">{en.settings.about.clearHint}</p>
    <div class="mt-3 flex items-center gap-3">
      <button
        type="button"
        class="h-8 rounded-8 border border-danger/40 bg-danger-bg px-3 text-12 font-medium text-danger transition-colors duration-100 hover:border-danger disabled:opacity-50"
        disabled={clearing || (app.stats?.total ?? 0) === 0}
        onclick={() => void clearAll()}
      >
        {en.settings.about.clearTitle}
      </button>
      {#if (app.stats?.total ?? 0) > 0}
        <span class="text-11 text-text-faint">
          {en.settings.about.clearConfirmBody(app.stats?.total ?? 0)}
        </span>
      {/if}
    </div>
  </div>
</div>
