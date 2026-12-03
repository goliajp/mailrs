// The launcher supplies an isolated, seeded mailbox and the production frontend.
import { defineConfig } from '@playwright/test'

import latency from './playwright.latency.config'

export default defineConfig(latency, {
  testMatch: [/perf-baseline\.spec\.ts/, /shared-login-latency\.spec\.ts/],
})
