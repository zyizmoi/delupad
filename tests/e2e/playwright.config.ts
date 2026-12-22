import { defineConfig } from '@playwright/test';

// The web build to test: FAST=1 (features debug-api and dev-proxy). See README.md.
const port = Number(process.env.E2E_PORT ?? 8863);
const build = process.env.E2E_BUILD ?? '../../target/e2e-web';

export default defineConfig({
  testDir: './flows',
  outputDir: '../../target/e2e-results',
  // A flaky run must show: no retries in the trial.
  retries: 0,
  workers: 1,
  timeout: 60_000,
  expect: { timeout: 15_000 },

  reporter: [['list'], ['json', { outputFile: '../../target/e2e-results.json' }]],
  snapshotPathTemplate: '../../target/e2e-snapshots/{testFileName}/{arg}{ext}',
  use: {
    baseURL: `http://127.0.0.1:${port}`,
    // "chromium" is the new headless mode: it draws with the machine's GPU (WebGPU). The default
    // headless shell has no WebGPU adapter. https://playwright.dev/docs/browsers
    channel: 'chromium',
    viewport: { width: 1280, height: 800 },
    actionTimeout: 15_000,
    trace: 'retain-on-failure',
    screenshot: 'only-on-failure',
  },
  webServer: {
    command: `python3 ../../scripts/web-serve.py --directory ${build} --port ${port}`,
    url: `http://127.0.0.1:${port}/`,
    reuseExistingServer: false,
    stderr: 'ignore',
  },
});
