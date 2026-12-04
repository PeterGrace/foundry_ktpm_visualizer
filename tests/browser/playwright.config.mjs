import { defineConfig } from '@playwright/test';

const port = Number(process.env.PORT ?? 48714);

export default defineConfig({
  testDir: '.',
  testMatch: '*.spec.mjs',
  timeout: 30_000,
  forbidOnly: true,
  retries: 0,
  reporter: 'list',
  outputDir: '../../.agentic/logs/playwright',
  use: {
    baseURL: `http://127.0.0.1:${port}/`,
    // System Chrome by default, so no browser download; PW_CHANNEL=bundled uses Playwright's Chromium.
    ...(process.env.PW_CHANNEL === 'bundled' ? {} : { channel: process.env.PW_CHANNEL ?? 'chrome' }),
  },
  webServer: {
    command: `node serve.mjs ${port}`,
    url: `http://127.0.0.1:${port}/`,
    reuseExistingServer: false,
    timeout: 15_000,
  },
});
