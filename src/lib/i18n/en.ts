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
    count: (n: number) => `${n} clip${n === 1 ? '' : 's'}`,
    delete: 'Delete clip',
    missing: 'Audio file missing',
  },
  composer: {
    placeholder: 'Paste or type text to synthesize…',
    counter: (chars: number, requests: number) =>
      `${chars} chars · ${requests} request${requests === 1 ? '' : 's'}`,
    voiceFree: 'FREE · no key',
    voiceKeySaved: 'Key saved',
    voiceNeedsKey: 'Add a key to use this provider',
    voiceNeedsAttention: 'Needs attention',
    provider: 'Provider',
    voice: 'Voice',
    speed: 'Speed',
    style: 'Delivery',
    stylePlaceholder: 'e.g. calm, newsreader',
    keyPlaceholder: 'Paste your API key',
    saveKey: 'Save key',
    clearKey: 'Remove key',
    test: 'Test',
    testing: 'Testing…',
    generate: 'Generate',
    stop: 'Stop',
    hint: '⌘↵',
    phases: {
      preparing: 'Preparing',
      synthesizing: 'Synthesizing',
      assembling: 'Assembling',
      finalizing: 'Saving',
    },
  },
  player: {
    empty: 'Nothing playing',
    play: 'Play',
    pause: 'Pause',
    copy: 'Copy text',
    reveal: 'Show in Finder',
    missing: 'The audio file is gone — delete this clip to clean up.',
  },
  toast: {
    copied: 'Text copied',
  },
  boot: {
    failed: (message: string) => `GoTTS couldn't start: ${message}`,
  },
} as const;
