import path from 'node:path';
import { fileURLToPath } from 'node:url';
import { svelte } from '@sveltejs/vite-plugin-svelte';
import { defineConfig } from 'vite';

const here = path.dirname(fileURLToPath(import.meta.url));

// The Vite server of the end-to-end test: it serves the harness page from source (no app build). rigpack-js is the workspace
// package (built by `pnpm -r build`), so the server may read the repository root. The port is fixed (playwright.config.ts).
export default defineConfig({
  root: here,
  plugins: [svelte()],
  resolve: { conditions: ['browser'] },
  optimizeDeps: { exclude: ['rigpack-js'] },
  build: { target: 'esnext' },
  server: {
    host: '127.0.0.1',
    port: 5199,
    strictPort: true,
    fs: { allow: [path.resolve(here, '../../../../..')] },
  },
});
