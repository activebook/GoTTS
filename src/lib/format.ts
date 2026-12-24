/** Display helpers shared by the views (`docs/01-product-ux.md` §8.5, §9). */

const PROVIDER_NAMES: Record<string, string> = {
  edge: 'Edge TTS',
  gemini: 'Gemini',
  openrouter: 'OpenRouter',
  openai_compat: 'OpenAI-compatible',
  deepgram: 'Deepgram',
  elevenlabs: 'ElevenLabs',
  cartesia: 'Cartesia',
  fish: 'Fish Audio',
};

const PROVIDER_SHORT: Record<string, string> = {
  edge: 'Edge',
  gemini: 'Gemini',
  openrouter: 'OpenRouter',
  openai_compat: 'Custom',
  deepgram: 'Deepgram',
  elevenlabs: 'ElevenLabs',
  cartesia: 'Cartesia',
  fish: 'Fish',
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

/** Tier tag on the Providers card (`docs/01-product-ux.md` §5). */
const PROVIDER_TAGS: Record<string, string> = {
  gemini: 'KEY · FREE TIER',
  openrouter: 'KEY · FREE MODELS',
  openai_compat: 'KEY OPTIONAL',
  deepgram: 'KEY · FREE CREDIT',
  elevenlabs: 'KEY · FREE TIER',
  cartesia: 'KEY · FREE TIER',
  fish: 'KEY · FREE TIER',
};

/** Human-readable provider name; unknown ids are shown as-is. */
export function providerName(id: string): string {
  return PROVIDER_NAMES[id] ?? id;
}

/** Short provider name for chips and section headers. */
export function providerShortName(id: string): string {
  return PROVIDER_SHORT[id] ?? id;
}

/** Provider identity color used for avatars and dots. */
export function providerColor(id: string): string {
  return PROVIDER_COLORS[id] ?? '#4b5563';
}

/** 1–2 letters drawn inside a provider avatar (§8.5). */
export function providerAvatarText(id: string): string {
  switch (id) {
    case 'edge':
      return 'E';
    case 'gemini':
      return 'G';
    case 'openrouter':
      return 'OR';
    case 'openai_compat':
      return 'C';
    case 'deepgram':
      return 'D';
    case 'elevenlabs':
      return '11';
    case 'cartesia':
      return 'C';
    case 'fish':
      return 'F';
    default:
      return initials(providerName(id)).slice(0, 2);
  }
}

/** CSS `background` for a provider avatar: flat tint, gradient for Gemini. */
export function providerAvatarBackground(id: string): string {
  if (id === 'gemini') return 'linear-gradient(135deg, #4285f4, #9b72cb)';
  return providerColor(id);
}

/** Providers that work without an API key. */
export function isKeyless(id: string): boolean {
  return id === 'edge';
}

/** Badge text for a clip row / player tag (§8.5). */
export function providerBadge(id: string, model?: string | null): string {
  switch (id) {
    case 'edge':
      return 'EDGE · FREE';
    case 'gemini':
      return 'GEMINI';
    case 'openrouter':
      return model?.endsWith(':free') ? 'OPENROUTER · FREE' : 'OPENROUTER';
    case 'openai_compat':
      return 'CUSTOM';
    default:
      return providerShortName(id).toUpperCase();
  }
}

/** Tier tag shown on a provider card (§5). */
export function providerTierTag(id: string, tier: 'keyless' | 'byok'): string {
  if (tier === 'keyless') return 'FREE · NO KEY';
  return PROVIDER_TAGS[id] ?? 'KEY';
}

/** Section header inside the voice picker (§4). */
export function providerSectionLabel(id: string, tier: 'keyless' | 'byok'): string {
  // OpenRouter's voices belong to whichever free model is pinned, so the section
  // names the discovery list rather than a static catalog.
  if (id === 'openrouter') return 'OPENROUTER · TOP 5 FREE';
  if (id === 'openai_compat') return 'CUSTOM';
  const short = providerShortName(id).toUpperCase();
  return tier === 'keyless' ? `${short} · FREE` : short;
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

/** `1.5×`, `1.0×` — speed labels. */
export function formatSpeed(speed: number): string {
  const text = speed % 1 === 0 ? speed.toFixed(1) : speed.toFixed(2).replace(/0$/, '');
  return `${text}×`;
}

/** `20,000` — grouped integer for counters. */
export function formatNumber(n: number): string {
  return n.toLocaleString('en-US');
}

/** `just now` / `2 min ago` / `3 h ago` / `2 d ago`. */
export function relativeTime(unixMs: number, now = Date.now()): string {
  const diff = Math.max(0, now - unixMs);
  const minutes = Math.floor(diff / 60_000);
  if (minutes < 1) return 'just now';
  if (minutes < 60) return `${minutes} min ago`;
  const hours = Math.floor(minutes / 60);
  if (hours < 24) return `${hours} h ago`;
  return `${Math.floor(hours / 24)} d ago`;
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

/**
 * Date group header for the clip list (`docs/01-product-ux.md` §3.1):
 * `Today`, `Yesterday`, `Previous 7 days`, then `December 2026`.
 */
export function dateGroup(unixMs: number, now = new Date()): string {
  const date = new Date(unixMs);
  const startOfToday = new Date(now.getFullYear(), now.getMonth(), now.getDate()).getTime();
  const day = 86_400_000;
  if (unixMs >= startOfToday) return 'Today';
  if (unixMs >= startOfToday - day) return 'Yesterday';
  if (unixMs >= startOfToday - 7 * day) return 'Previous 7 days';
  return date.toLocaleDateString('en-US', { month: 'long', year: 'numeric' });
}
