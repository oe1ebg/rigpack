import path from 'node:path';
import { fileURLToPath } from 'node:url';
import { playwright } from '@vitest/browser-playwright';
import { defineConfig } from 'vitest/config';

const packageDir = path.dirname(fileURLToPath(import.meta.url));

// Two tiers (SPEC R16): `unit` is data-free and fast (`pnpm test`); `integration` replays the shared conformance corpus
// (`pnpm test:integration`) through the built package, imported by its name, and runs the JS pump over the fake radios of the
// test module (wasm-pkg-test/). Both run against the built WebAssembly modules (`pnpm build` first). The `browser` project
// (`pnpm test:browser`, headless Chromium through playwright) runs the same scenarios through shims of navigator.serial and
// navigator.usb; tools/ci.sh runs it only when Chromium is installed (`just browser-tier`).
// Coverage (v8, lcov of src/**/*.ts only, not src/generated) is measured only with `--coverage`; tools/ci.sh --coverage
// does that and tools/check_coverage.py --js enforces the floors of tools/coverage_floors.json.
export default defineConfig({
  test: {
    coverage: {
      provider: 'v8',
      include: ['src/**/*.ts'],
      exclude: ['src/generated/**'],
      reporter: ['lcov'],
      reportsDirectory: path.resolve(packageDir, '../../coverage/js'),
    },
    projects: [
      {
        test: {
          name: 'unit',
          include: ['tests/unit/**/*.test.ts'],
          environment: 'node',
        },
      },
      {
        test: {
          name: 'browser',
          include: ['tests/browser/**/*.test.ts'],
          testTimeout: 60_000,
          browser: {
            enabled: true,
            headless: true,
            provider: playwright(),
            instances: [{ browser: 'chromium' }],
          },
        },
      },
      {
        test: {
          name: 'integration',
          include: ['tests/integration/**/*.test.ts'],
          environment: 'node',
          testTimeout: 60_000,
          // binds the normal module through initRigpack before any test calls the package
          setupFiles: ['tests/support/setup-integration.ts'],
        },
      },
    ],
  },
});
