import { mount } from 'svelte';
import './app.css';
import { applyPlatform } from './lib/platform';
import App from './App.svelte';

// Before anything renders: sets <html data-platform> so the first paint already has the
// right title-bar inset and shortcut glyphs (no flash of mac layout on Linux).
applyPlatform();

const target = document.getElementById('app');
if (!target) throw new Error('GoTTS: #app container is missing in index.html');

const app = mount(App, { target });

export default app;
