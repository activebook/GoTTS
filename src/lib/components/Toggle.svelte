<script lang="ts">
  let {
    checked,
    label,
    onchange,
  }: { checked: boolean; label: string; onchange: (next: boolean) => void } = $props();
</script>

<!-- A 44 × 26 switch with a 20 px knob and a 3 px rim on every side. The knob is anchored to
     the track (`left-[3px]`) and slides 18 px to the right edge, so it stays clearly inside
     the pill in both states. The first fix only re-anchored a 36 × 20 track / 16 px knob;
     its 2 px rim read at 1× as a white ball stuck on the end of a red pill. Off is
     `line-strong`, not `surface-3`, so the track is visible on both themes. -->
<button
  type="button"
  role="switch"
  aria-checked={checked}
  aria-label={label}
  class="relative h-[26px] w-11 shrink-0 cursor-pointer rounded-full transition-colors duration-150 {checked
    ? 'bg-accent'
    : 'bg-line-strong'}"
  onclick={() => onchange(!checked)}
>
  <span
    aria-hidden="true"
    class="absolute left-[3px] top-[3px] h-5 w-5 rounded-full bg-white shadow-[0_1px_3px_rgb(0_0_0/0.45),0_0_0_0.5px_rgb(0_0_0/0.08)] transition-transform duration-150 {checked
      ? 'translate-x-[18px]'
      : 'translate-x-0'}"
  ></span>
</button>
