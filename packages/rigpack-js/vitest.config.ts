import path from 'node:path';
import { fileURLToPath } from 'node:url';
import { defineConfig } from 'vitest/config';

const packageDir = path.dirname(fileURLToPath(import.meta.url));

// Two tiers (SPEC R16): `unit` is data-free and fast (`pnpm test`); `integration` replays the shared conformance corpus
// (`pnpm test:integration`) through the built package, imported by its name. Both run against the built WebAssembly module
// (`pnpm build` first). There is no browser project.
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
          name: 'integration',
          include: ['tests/integration/**/*.test.ts'],
          environment: 'node',
          testTimeout: 60_000,
        },
      },
    ],
  },
});
