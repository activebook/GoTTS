import { defineConfig } from 'vite';
import { svelte } from '@sveltejs/vite-plugin-svelte';
import tailwindcss from '@tailwindcss/vite';

// Tauri convention: fixed dev port so `beforeDevCommand` and `devUrl` agree.
export default defineConfig({
  plugins: [tailwindcss(), svelte()],
  clearScreen: false,
  server: {
    port: 1420,
    strictPort: true,
    watch: {
      // Rust side is rebuilt by cargo; don't let vite watch it.
      ignored: ['**/src-tauri/**', '**/target/**', '**/crates/**'],
    },
  },
  envPrefix: ['VITE_', 'TAURI_ENV_'],
  build: {
    target: 'es2022',
    outDir: 'dist',
    emptyOutDir: true,
    sourcemap: false,
    // Vite 8 minifies with oxc; 'esbuild' would require a separate esbuild install.
    minify: 'oxc',
  },
});
