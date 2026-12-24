/** Display helpers shared by the views (`docs/01-product-ux.md` §8.5). */

const PROVIDER_NAMES: Record<string, string> = {
  edge: 'Edge TTS',
  gemini: 'Gemini',
  openrouter: 'OpenRouter',
  openai_compat: 'Custom endpoint',
  deepgram: 'Deepgram',
  elevenlabs: 'ElevenLabs',
  cartesia: 'Cartesia',
  fish: 'Fish Audio',
};

const PROVIDER_COLORS: Record<string, string> = {
  edge: '#4b5563',
  gemini: '#4285f4',
  openrouter: '#6366f1',
  openai_compat: '#0ea5e9',
  deepgram: '#13ef93',
  elevenlabs: '#111111',
  cartesia: '#f97316',
  fish: '#22c55e',
};

/** Human-readable provider name; unknown ids are shown as-is. */
export function providerName(id: string): string {
  return PROVIDER_NAMES[id] ?? id;
}

/** Provider identity color used for avatars and dots. */
export function providerColor(id: string): string {
  return PROVIDER_COLORS[id] ?? '#4b5563';
}

/** Providers that work without an API key. */
export function isKeyless(id: string): boolean {
  return id === 'edge';
}

/** One or two letters for a voice avatar. */
export function initials(name: string): string {
  const words = name.trim().split(/\s+/).filter(Boolean);
  if (words.length === 0) return '?';
  if (words.length === 1) return words[0]!.slice(0, 2).toUpperCase();
  return (words[0]![0]! + words[1]![0]!).toUpperCase();
}

/** `1:07` / `12:03` — the player's clock. */
export function formatDuration(ms: number | null): string {
  if (ms === null || !Number.isFinite(ms) || ms < 0) return '–:––';
  const total = Math.round(ms / 1000);
  const minutes = Math.floor(total / 60);
  const seconds = total % 60;
  return `${minutes}:${String(seconds).padStart(2, '0')}`;
}

/** `17 KB`, `1.4 MB` — one decimal for MB, none for KB. */
export function formatBytes(bytes: number): string {
  if (bytes < 1024) return `${bytes} B`;
  if (bytes < 1024 * 1024) return `${Math.round(bytes / 1024)} KB`;
  return `${(bytes / (1024 * 1024)).toFixed(1)} MB`;
}

/** Short local time for a clip row: `14:05` today, `12 Dec` otherwise. */
export function formatWhen(unixMs: number): string {
  const date = new Date(unixMs);
  const now = new Date();
  const sameDay =
    date.getFullYear() === now.getFullYear() &&
    date.getMonth() === now.getMonth() &&
    date.getDate() === now.getDate();
  return sameDay
    ? date.toLocaleTimeString(undefined, { hour: '2-digit', minute: '2-digit' })
    : date.toLocaleDateString(undefined, { day: 'numeric', month: 'short' });
}
