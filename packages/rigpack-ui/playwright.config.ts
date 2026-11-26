import { dirname, resolve } from 'node:path';
import { fileURLToPath } from 'node:url';
import { defineConfig, devices } from '@playwright/test';

// Browser end-to-end tier of the UI shell (SPEC R15): the harness page of tests/e2e/harness, served from source by Vite, in
// headless Chromium. There is no global setup and no app build; rigpack-js comes from `pnpm -r build`. The server starts on
// a fixed local port and is never reused. Everything is resolved relative to this file.
const here = dirname(fileURLToPath(import.meta.url));
const port = 5199;

export default defineConfig({
  testDir: resolve(here, 'tests/e2e'),
  testMatch: '**/*.spec.ts',
  outputDir: resolve(here, 'test-results'),
  reporter: [['list'], ['html', { open: 'never', outputFolder: resolve(here, 'playwright-report') }]],
  retries: 0,
  use: { baseURL: `http://127.0.0.1:${port}` },
  webServer: {
    command: `pnpm exec vite --config tests/e2e/harness/vite.config.ts --host 127.0.0.1 --port ${port} --strictPort`,
    cwd: here,
    url: `http://127.0.0.1:${port}/`,
    reuseExistingServer: false,
    timeout: 120_000,
  },
  projects: [{ name: 'chromium', use: { ...devices['Desktop Chrome'], headless: true } }],
});
