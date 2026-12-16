import path from 'node:path';
import { fileURLToPath } from 'node:url';
import { svelte } from '@sveltejs/vite-plugin-svelte';
import { svelteTesting } from '@testing-library/svelte/vite';
import { defineConfig } from 'vitest/config';

const packageDir = path.dirname(fileURLToPath(import.meta.url));

// Two tiers (SPEC R16), like every package: `unit` is data-free and fast (`pnpm test`); `integration` drives the UI over the
// built rigpack-js package and the conformance corpus (`pnpm test:integration`; `pnpm -r build` first).
// Component tests: both projects compile `.svelte` files (the Svelte plugin) and resolve the `browser` condition, so that Svelte 5
// mounts components instead of resolving its server build. Every test file runs in node, except the files named
// `*.component.test.ts`, which declare `// @vitest-environment jsdom` in their first line (@testing-library/svelte needs a DOM).
// Coverage (v8, lcov of src/**/*.ts only; v8 cannot remap .svelte files) is measured only with `--coverage` (tools/ci.sh
// --coverage) and written to coverage/ui/ at the repository root; tools/check_coverage.py --js enforces the floor.
export default defineConfig({
  plugins: [svelte(), svelteTesting({ autoCleanup: false })],
  resolve: { conditions: ['browser'] },
  test: {
    coverage: {
      provider: 'v8',
      include: ['src/**/*.ts'],
      reporter: ['lcov'],
      reportsDirectory: path.resolve(packageDir, '../../coverage/ui'),
    },
    projects: [
      { extends: true, test: { name: 'unit', include: ['tests/unit/**/*.test.ts'], environment: 'node', testTimeout: 30_000, setupFiles: ['tests/unit/jsdom-setup.ts'] } },
      {
        extends: true,
        test: {
          name: 'integration',
          include: ['tests/integration/**/*.test.ts'],
          environment: 'node',
          testTimeout: 120_000,
          setupFiles: ['tests/unit/jsdom-setup.ts'],
        },
      },
    ],
  },
});
