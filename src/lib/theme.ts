/** Theme application (`docs/01-product-ux.md` §8.1–8.2). */

export type Theme = 'system' | 'light' | 'dark';

/**
 * Apply `theme` to `<html data-theme>` and keep following the OS while `theme` is
 * `system`. Returns a cleanup function (pass it to `$effect` or call it yourself).
 */
export function applyTheme(theme: Theme): () => void {
  const root = document.documentElement;
  const media = window.matchMedia('(prefers-color-scheme: light)');

  const resolve = (): void => {
    root.dataset.theme = theme === 'system' ? (media.matches ? 'light' : 'dark') : theme;
  };

  resolve();
  if (theme !== 'system') {
    return () => {};
  }

  media.addEventListener('change', resolve);
  return () => media.removeEventListener('change', resolve);
}
