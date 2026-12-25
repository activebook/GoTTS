/**
 * Which OS the webview is running on — the single switch for the handful of
 * platform-dependent visuals (`docs/01-product-ux.md` §2):
 *
 * - macOS: overlay title bar → the 96 / 88 px traffic-light insets, `⌘` chords
 * - Linux: native title bar → normal insets, `Ctrl+` chords, "Show in Folder"
 *
 * Rust injects `window.__GOTTS_PLATFORM__` with an initialization script before any
 * page script runs (`src-tauri/src/lib.rs`), so detection is synchronous and correct
 * even if the build host differs from the target OS. The user-agent fallback only
 * covers `pnpm dev` in a plain browser.
 */

export type Platform = 'macos' | 'windows' | 'linux';

declare global {
  interface Window {
    __GOTTS_PLATFORM__?: string;
  }
}

function detectPlatform(): Platform {
  const injected = window.__GOTTS_PLATFORM__;
  if (injected === 'macos' || injected === 'windows' || injected === 'linux') return injected;
  if (/Mac/i.test(navigator.userAgent)) return 'macos';
  if (/Linux/i.test(navigator.userAgent)) return 'linux';
  return 'windows';
}

export const platform: Platform = detectPlatform();
export const isMac = platform === 'macos';

/**
 * Resolve a macOS-style shortcut chord for the current platform:
 * `⌘⇧K` → `Ctrl+Shift+K`, `⌘↵` → `Ctrl+Enter`, `⌘⌫` → `Ctrl+Backspace`.
 * Only chords go through this — arrow / Enter tokens in prose stay as they are.
 */
export function shortcut(mac: string): string {
  if (isMac) return mac;
  return mac
    .replaceAll('⌘', 'Ctrl+')
    .replaceAll('⇧', 'Shift+')
    .replaceAll('⌥', 'Alt+')
    .replaceAll('⌃', 'Ctrl+')
    .replaceAll('⌫', 'Backspace')
    .replaceAll('↵', 'Enter');
}

/** Set `<html data-platform>` — call once before mounting (the CSS `mac:` variant reads it). */
export function applyPlatform(): void {
  document.documentElement.dataset.platform = platform;
}
