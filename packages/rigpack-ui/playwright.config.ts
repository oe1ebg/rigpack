import { dirname, resolve } from 'node:path';
import { fileURLToPath } from 'node:url';
import { defineConfig, devices } from '@playwright/test';
import { e2ePort, PORT_VARIABLE } from './tests/e2e/port.js';

// Browser end-to-end tier of the UI shell (SPEC R15): the harness page of tests/e2e/harness, served from source by Vite, in
// headless Chromium. There is no global setup and no app build; rigpack-js comes from `pnpm -r build`. The server starts on
// the port of RIGPACK_UI_E2E_PORT or a free local port, and is never reused. Everything is resolved relative to this file.
// There are two ways to get a browser: a local Chromium (`just browser-tier` installs it), or a Playwright server named by
// PW_TEST_CONNECT_WS_ENDPOINT (`just browser-server` starts one in a container). With the variable set, the test connects
// to that server, and `exposeNetwork` lets it reach the harness page on 127.0.0.1.
const here = dirname(fileURLToPath(import.meta.url));
// Playwright loads this file again in every worker: the port chosen once goes into the environment, so all of them agree.
const port = e2ePort();
process.env[PORT_VARIABLE] = String(port);

const wsEndpoint = process.env.PW_TEST_CONNECT_WS_ENDPOINT;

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
  projects: [
    {
      name: 'chromium',
      use: {
        ...devices['Desktop Chrome'],
        headless: true,
        ...(wsEndpoint ? { connectOptions: { wsEndpoint, exposeNetwork: '<loopback>' } } : {}),
      },
    },
  ],
});
