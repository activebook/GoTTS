/**
 * All user-facing strings live here (`docs/01-product-ux.md` §9).
 * Single language in v2; P3 fills in the remaining screens.
 */

export const en = {
  app: {
    name: 'GoTTS',
    tagline: 'GoTTS — text to speech, without the setup.',
  },
  rail: {
    emptyTitle: 'No clips yet',
    emptyBody: 'Type something and hit ⌘↵ — Edge TTS works without a key.',
    openFolder: 'Open folder',
    version: (version: string, schema: number) => `v${version} · db schema ${schema}`,
  },
  composer: {
    placeholder: 'Paste or type text to synthesize…',
    counter: (chars: number) => `${chars} chars`,
    voiceFree: 'FREE · no key',
    voiceKeySaved: 'Key saved',
    voiceNeedsKey: 'Add key to use',
    voiceNeedsAttention: 'Needs attention — open Providers',
  },
  player: {
    empty: 'Nothing playing',
  },
  boot: {
    failed: (message: string) => `GoTTS couldn't start: ${message}`,
  },
} as const;
