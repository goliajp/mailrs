/**
 * Run `bunx playwright install chromium webkit` before `bun run test:perf`.
 * On Linux, add `--with-deps` to install browser system libraries.
 *
 * Both browsers exercise the built webmail UI. Chromium also runs the
 * component layout fixture and Web Vitals checks. Authenticated performance
 * checks use MAILRS_E2E_BASE, MAILRS_E2E_USER and MAILRS_E2E_PASS.
 */

import { defineConfig } from '@playwright/test'

const useExternal = !!process.env.MAILRS_E2E_BASE

// These suites use the production bundle and exercise browser-specific UI behavior.
const bundleSuites = [
  ['mobile', /mobile-layout\.spec\.ts/],
  ['live', /(live-list|list-switch-scroll|api-reference|public-routes)\.spec\.ts/],
  ['a11y', /(accessibility|keyboard)\.spec\.ts/],
  ['narrow', /reading-header-narrow\.spec\.ts/],
  ['batch-bar', /batch-bar\.spec\.ts/],
  ['admin-directory', /admin-directory-layout\.spec\.ts/],
  ['shell', /shell-layout\.spec\.ts/],
] as const

export default defineConfig({
  expect: { timeout: 10_000 },
  fullyParallel: false,
  projects: [
    { name: 'perf', testMatch: /perf-.*\.spec\.ts/ },
    // The fixture tier renders components vite *dev* transforms on the
    // fly; a static dist cannot serve a .tsx fixture, and adding one to
    // the production build would ship it to users.
    {
      name: 'layout',
      testMatch: /fit-to-width\.spec\.ts/,
      use: { baseURL: 'http://localhost:6037' },
    },
    ...bundleSuites.flatMap(([name, testMatch]) =>
      (['chromium', 'webkit'] as const).map((browserName) => ({
        name: browserName === 'chromium' ? name : `${name}-webkit`,
        testMatch,
        use: { baseURL: 'http://localhost:6038', browserName },
      }))
    ),
  ],
  reporter: [['list'], ['json', { outputFile: 'perf-results/report.json' }]],
  retries: 0,
  testDir: './tests',
  timeout: 60_000,
  use: {
    // `localhost` not 127.0.0.1 — vite preview binds the IPv6
    // loopback on macOS and the IPv4 literal never connects.
    baseURL: process.env.MAILRS_E2E_BASE ?? 'http://localhost:4173',
    trace: 'off',
    video: 'off',
  },
  webServer: [
    // Port from the shared port registry (this project's row).
    {
      command: 'bunx vite --port 6037 --strictPort',
      reuseExistingServer: true,
      timeout: 30_000,
      url: 'http://localhost:6037',
    },
    {
      command: 'bunx vite preview --port 6038 --strictPort',
      reuseExistingServer: true,
      timeout: 30_000,
      url: 'http://localhost:6038',
    },
    ...(useExternal
      ? []
      : [
          {
            command: 'bunx vite preview --port 4173 --strictPort',
            reuseExistingServer: true,
            timeout: 30_000,
            url: 'http://localhost:4173',
          },
        ]),
  ],
  workers: 1,
})
