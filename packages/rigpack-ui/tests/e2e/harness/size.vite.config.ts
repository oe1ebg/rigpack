// Measures the bundle size of one candidate of the comparison page (docs/UI-PROTOTYPE.md): a production build whose only entry
// is that candidate's component, so the output is the component, the Svelte runtime it needs and its library. Vite prints the
// gzip size. The candidate is the mode: `--mode Own`, `--mode Bits` or `--mode Melt`. The output folder is git-ignored.
import path from 'node:path';
import { fileURLToPath } from 'node:url';
import { svelte } from '@sveltejs/vite-plugin-svelte';
import { defineConfig } from 'vite';

const here = path.dirname(fileURLToPath(import.meta.url));

export default defineConfig(({ mode }) => ({
  root: here,
  plugins: [svelte()],
  resolve: { conditions: ['browser'] },
  build: {
    target: 'esnext',
    outDir: path.resolve(here, '../../../test-results/bundle', mode),
    emptyOutDir: true,
    rollupOptions: { input: path.resolve(here, `${mode}.svelte`), preserveEntrySignatures: 'strict' as const },
  },
}));
