/**
 * Webapp perf baseline — v2.7.3 §Phase 12 §12.8.
 *
 * Budgets (Google CWV "good" thresholds):
 *   LCP < 2500 ms   CLS < 0.1   INP < 200 ms
 *
 * Tier 1 (always runs, CI-safe): login page against the local
 * `vite preview` production build. Deterministic — no auth, no
 * network beyond localhost.
 *
 * Tier 2 (opt-in): full flows against a live instance. Enabled by
 *   MAILRS_E2E_BASE=https://mail.example.com \
 *   MAILRS_E2E_USER=... MAILRS_E2E_PASS=... bun run test:perf
 * CI leaves the env unset → tier self-skips.
 *
 * The thread test opens the mailbox in a fresh document and measures
 * one click. With one interaction, its longest event duration is INP.
 */

import type { Page } from '@playwright/test'

import { expect, test } from '@playwright/test'

import fs from 'node:fs'
import path from 'node:path'
import { fileURLToPath } from 'node:url'

const __dirname = path.dirname(fileURLToPath(import.meta.url))

const BUDGET = { cls: 0.1, inp: 200, lcp: 2500 }

const VITALS_IIFE = fs.readFileSync(
  path.join(__dirname, '../node_modules/web-vitals/dist/web-vitals.iife.js'),
  'utf-8'
)

type Vitals = { cls?: number; inp?: number; lcp?: number }

async function armVitals(page: Page) {
  await page.addInitScript(`
    ${VITALS_IIFE}
    window.__vitals = {};
    webVitals.onLCP((m) => { window.__vitals.lcp = m.value; }, { reportAllChanges: true });
    webVitals.onCLS((m) => { window.__vitals.cls = m.value; }, { reportAllChanges: true });
    const interaction = new PerformanceObserver((list) => {
      for (const entry of list.getEntries()) {
        if (entry.interactionId || entry.entryType === 'first-input') {
          window.__vitals.inp = Math.max(window.__vitals.inp ?? 0, entry.duration);
        }
      }
    });
    interaction.observe({ type: 'event', buffered: true, durationThreshold: 16 });
    interaction.observe({ type: 'first-input', buffered: true });
  `)
}

async function readVitals(page: Page): Promise<Vitals> {
  // Give LCP/CLS observers a settle window after network idle.
  await page.waitForTimeout(1000)
  return page.evaluate(() => (window as unknown as { __vitals: Vitals }).__vitals)
}

function record(flow: string, vitals: Vitals) {
  const dir = path.join(__dirname, '../perf-results')
  fs.mkdirSync(dir, { recursive: true })
  const file = path.join(dir, 'vitals.json')
  const existing = fs.existsSync(file) ? JSON.parse(fs.readFileSync(file, 'utf-8')) : {}
  existing[flow] = { ...vitals, at: new Date().toISOString() }
  fs.writeFileSync(file, JSON.stringify(existing, null, 2))
}

// ── Tier 1: unauthenticated (CI-safe) ─────────────────────────────

test('login page: LCP + CLS within budget', async ({ page }) => {
  await armVitals(page)
  await page.goto('/', { waitUntil: 'networkidle' })
  await expect(page.locator('#login-email')).toBeVisible()
  await expect(page.locator('#login-password')).toBeVisible()
  const vitals = await readVitals(page)
  record('login', vitals)
  expect(vitals.lcp, `LCP ${vitals.lcp}ms exceeds ${BUDGET.lcp}ms`).toBeLessThan(BUDGET.lcp)
  expect(vitals.cls, `CLS ${vitals.cls} exceeds ${BUDGET.cls}`).toBeLessThan(BUDGET.cls)
})

// ── Tier 2: authenticated flows (opt-in via env) ──────────────────

const E2E_USER = process.env.MAILRS_E2E_USER ?? process.env.LATENCY_USER
const E2E_PASS = process.env.MAILRS_E2E_PASS ?? process.env.LATENCY_PASS
const authed = !!((process.env.MAILRS_E2E_BASE ?? process.env.LATENCY_BASE) && E2E_USER && E2E_PASS)

test.describe('authenticated flows', () => {
  test.skip(!authed, 'MAILRS_E2E_BASE/USER/PASS unset — authed perf tier skipped')

  async function login(page: Page) {
    await page.goto('/', { waitUntil: 'networkidle' })
    await page.locator('#login-email').fill(E2E_USER!)
    await page.locator('#login-password').fill(E2E_PASS!)
    await page
      .locator('form')
      .filter({ has: page.locator('#login-email') })
      .locator('[type="submit"]')
      .click()
    await page.waitForURL((url) => url.pathname === '/', { timeout: 15_000 })
    await expect(page.getByRole('search')).toBeVisible()
  }

  test('dashboard load: LCP + CLS within budget', async ({ page }) => {
    await armVitals(page)
    await login(page)
    await page.reload()
    await expect(page.getByRole('search')).toBeVisible()
    const vitals = await readVitals(page)
    record('dashboard', vitals)
    expect(vitals.lcp, `LCP ${vitals.lcp}ms`).toBeLessThan(BUDGET.lcp)
    expect(vitals.cls, `CLS ${vitals.cls}`).toBeLessThan(BUDGET.cls)
  })

  test('open thread: INP within budget', async ({ page }) => {
    await armVitals(page)
    await login(page)
    await page.goto('/mail', { waitUntil: 'networkidle' })
    // Click the first conversation row; INP samples the interaction.
    const row = page.getByRole('listitem').first().locator('button[aria-current]').first()
    await row.click({ position: { x: 60, y: 24 } })
    await expect(row).toHaveAttribute('aria-current', 'true')
    await page.waitForTimeout(1500)
    const vitals = await readVitals(page)
    record('open-thread', vitals)
    expect(vitals.inp, `INP ${vitals.inp}ms`).toBeLessThan(BUDGET.inp)
    expect(vitals.cls, `CLS ${vitals.cls}`).toBeLessThan(BUDGET.cls)
  })
})
