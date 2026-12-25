/**
 * Focus that bounces back.
 *
 * A popover (command palette, voice picker) autofocuses its own field, so whatever had the
 * caret loses it. When the popover closes, the caret must go back there — otherwise Esc in
 * the composer leaves focus on <body> and the next keystroke goes nowhere.
 *
 * `inside` reports the popover's root element; focus is restored only when nothing else
 * claimed it (activeElement is <body> or still inside the popover), so a command such as
 * "Focus composer" that deliberately moved focus wins over the restore.
 *
 * Usage: `$effect(() => restoreFocusOnClose(() => panelEl))`.
 */
export function restoreFocusOnClose(inside: () => Element | null = () => null): () => void {
  const opener = document.activeElement instanceof HTMLElement ? document.activeElement : null;

  return () => {
    if (!opener || !document.contains(opener)) return;
    const now = document.activeElement;
    const strayed = now === null || now === document.body;
    const stillInPopover = now instanceof Element && inside()?.contains(now) === true;
    if (strayed || stillInPopover) opener.focus();
  };
}
