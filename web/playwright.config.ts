import { defineConfig, devices } from '@playwright/test';

export default defineConfig({
  testDir: './e2e',
  // Each job uses every processor.
  workers: 1,
  timeout: 120_000,
  expect: { timeout: 60_000 },
  forbidOnly: !!process.env['CI'],
  // On CI, failures are also annotations, which anyone can read without the log.
  reporter: process.env['CI'] ? [['list'], ['github']] : [['list']],
  projects: [{ name: 'chromium', use: { ...devices['Desktop Chrome'] } }],
});
