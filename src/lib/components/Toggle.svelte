<script lang="ts">
  let {
    checked,
    label,
    onchange,
  }: { checked: boolean; label: string; onchange: (next: boolean) => void } = $props();
</script>

<!-- A standard 36 × 20 switch: the knob is anchored to the track (`left-0.5`) and slides
     16 px to the right edge, so it stays 2 px inside the pill in both states. It used to
     have no `left` anchor at all, so its static position put the knob *outside* the track
     (a red pill with a white ball beside it). Off is `line-strong`, not `surface-3`, so
     the track is visible on both themes. -->
<button
  type="button"
  role="switch"
  aria-checked={checked}
  aria-label={label}
  class="relative h-5 w-9 shrink-0 rounded-full transition-colors duration-150 {checked
    ? 'bg-accent'
    : 'bg-line-strong'}"
  onclick={() => onchange(!checked)}
>
  <span
    aria-hidden="true"
    class="absolute left-0.5 top-0.5 h-4 w-4 rounded-full bg-white shadow-[0_1px_2px_rgb(0_0_0/0.3)] transition-transform duration-150 {checked
      ? 'translate-x-4'
      : 'translate-x-0'}"
  ></span>
</button>