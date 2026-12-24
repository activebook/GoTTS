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
