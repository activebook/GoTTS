<script lang="ts">
  import { en } from '../i18n/en';
</script>

<footer class="shrink-0 px-5 pb-5">
  <div class="flex h-16 items-center gap-3 rounded-12 border border-line bg-surface px-4">
    <span
      class="grid size-9 shrink-0 place-items-center rounded-full bg-surface-2"
      aria-hidden="true"
    >
      <svg width="12" height="14" viewBox="0 0 12 14" fill="none">
        <path d="M1 1.5v11l10-5.5-10-5.5z" fill="var(--text-faint)" />
      </svg>
    </span>
    <span class="text-12 text-text-faint">{en.player.empty}</span>
  </div>
</footer>
