<script lang="ts">
  let {
    checked,
    label,
    onchange,
  }: { checked: boolean; label: string; onchange: (next: boolean) => void } = $props();
</script>

<button
  type="button"
  role="switch"
  aria-checked={checked}
  aria-label={label}
  class="relative h-5 w-9 shrink-0 rounded-full transition-colors duration-100 {checked
    ? 'bg-accent'
    : 'bg-surface-3'}"
  onclick={() => onchange(!checked)}
>
  <span
    class="absolute top-0.5 h-4 w-4 rounded-full bg-white shadow-sm transition-transform duration-100 {checked
      ? 'translate-x-[18px]'
      : 'translate-x-0.5'}"
  ></span>
</button>
