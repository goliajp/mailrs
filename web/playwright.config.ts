/**
 * Playwright config — v2.7.3 §Phase 12 §12.8 webapp perf baseline.
 *
 * Two tiers:
 *   1. Unauthenticated tier (CI-safe): `vite preview` serves the
 *      production build locally; specs measure login-page LCP / CLS
 *      against fixed budgets. Fully deterministic — no network, no
 *      credentials, no live instance needed.
 *   2. Authenticated tier (opt-in): when `MAILRS_E2E_BASE` +
 *      `MAILRS_E2E_USER` + `MAILRS_E2E_PASS` are set, the full
 *      3-flow suite (dashboard load / open thread / compose reply)
 *      runs against that live instance. CI leaves these unset so
 *      the tier self-skips; run locally against a live instance for
 *      the complete picture.
 *
 * Run: `bun run test:perf` (builds first via the script chain).
 */

import { defineConfig } from '@playwright/test'

const useExternal = !!process.env.MAILRS_E2E_BASE

export default defineConfig({
  expect: { timeout: 10_000 },
  fullyParallel: false,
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
  // Two projects, two servers. The layout tier renders real components
  // through vite's *dev* server — it needs TS/JSX transformed on the fly,
  // which `vite preview` (a static dist) cannot do, and putting a test
  // fixture into the production build to work around that would ship it
  // to users.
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
    // The app tier runs against the built bundle, like `perf`. Not a
    // preference: React StrictMode double-invokes effects in dev, so
    // "this fires exactly once" is unanswerable there — the mark-read
    // assertion read 2 against a dev server and 1 against this one.
    // On this project's own preview port: on 4173 it tested whatever other
    // project's server happened to be answering there.
    {
      name: 'mobile',
      testMatch: /mobile-layout\.spec\.ts/,
      use: { baseURL: 'http://localhost:6038' },
    },
    // Its own preview port (registry row web-preview-e2e): 4173 is the
    // vite default and another project's server answering there would be
    // reused and tested instead of this app.
    {
      name: 'live',
      testMatch: /(live-list|api-reference)\.spec\.ts/,
      use: { baseURL: 'http://localhost:6038' },
    },
    // axe-core over the built bundle, on the same preview server
    {
      name: 'a11y',
      testMatch: /(accessibility|keyboard)\.spec\.ts/,
      use: { baseURL: 'http://localhost:6038' },
    },
    // layout of the built app in a narrow window, on this project's own
    // preview port rather than 4173, which another project may hold
    {
      name: 'narrow',
      testMatch: /reading-header-narrow\.spec\.ts/,
      use: { baseURL: 'http://localhost:6038' },
    },
    // the batch toolbar's one row, at a phone's width and in the desktop pane
    {
      name: 'batch-bar',
      testMatch: /batch-bar\.spec\.ts/,
      use: { baseURL: 'http://localhost:6038' },
    },
    // the desktop shell's rail and panes, light and dark
    {
      name: 'shell',
      testMatch: /shell-layout\.spec\.ts/,
      use: { baseURL: 'http://localhost:6038' },
    },
  ],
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
