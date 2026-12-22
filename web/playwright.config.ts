import { defineConfig, devices } from '@playwright/test';

const PORT = 4175;
const BASE_URL = `http://127.0.0.1:${PORT}`;

const isFullstackOnly = process.argv.some(
  (arg, idx) =>
    arg === '--project=fullstack' ||
    (arg === '--project' && process.argv[idx + 1] === 'fullstack')
);

const chromiumLaunchOptions = {
  args: ['--no-sandbox'],
  ...(process.env.PLAYWRIGHT_CHROMIUM_EXECUTABLE_PATH
    ? { executablePath: process.env.PLAYWRIGHT_CHROMIUM_EXECUTABLE_PATH }
    : {}),
};

export default defineConfig({
  testDir: './e2e',
  fullyParallel: true,
  forbidOnly: Boolean(process.env.CI),
  retries: process.env.CI ? 2 : 0,
  workers: process.env.CI ? 2 : undefined,
  reporter: process.env.CI ? [['list'], ['html', { open: 'never' }]] : 'list',
  use: {
    baseURL: BASE_URL,
    viewport: { width: 1440, height: 900 },
    trace: 'on-first-retry',
    screenshot: 'only-on-failure',
  },
  projects: [
    {
      name: 'mocked',
      testIgnore: ['**/fullstack/**'],
      use: {
        ...devices['Desktop Chrome'],
        launchOptions: chromiumLaunchOptions,
      },
    },
    {
      name: 'fullstack',
      testMatch: ['**/fullstack/**/*.spec.ts'],
      timeout: 60_000,
      retries: process.env.CI ? 1 : 0,
      use: {
        ...devices['Desktop Chrome'],
        launchOptions: chromiumLaunchOptions,
      },
    },
  ],
  ...(isFullstackOnly
    ? {}
    : {
        webServer: {
          command: `node node_modules/vite/bin/vite.js preview --port ${PORT} --host 127.0.0.1 --strictPort`,
          url: BASE_URL,
          reuseExistingServer: !process.env.CI,
          timeout: 30_000,
        },
      }),
});
