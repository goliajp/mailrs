import type { Page } from '@playwright/test'

import { expect, test } from '@playwright/test'

/**
 * Where a list is scrolled to right after another list is opened: on the
 * conversation that was open when the new list has it, at the top when it
 * does not.
 *
 * Driven through the real app with the API stubbed. Inbox and
 * Notifications and promotions hold sixty conversations each, enough to
 * scroll; All mail holds both, interleaved by date.
 */

const NOW = Math.floor(Date.now() / 1000)
const PER_LIST = 60

const pad = (k: number) => String(k).padStart(2, '0')

function row(threadId: string, subject: string, at: number, category: string) {
  return {
    category,
    importance_level: 'normal',
    last_date: at,
    message_count: 1,
    participants: [`${threadId}@x.jp`],
    received_count: 1,
    snippet: subject,
    subject,
    thread_id: threadId,
    unread_count: 1,
  }
}

async function stub(page: Page, opts: { slowFolder?: string } = {}) {
  const lists: Record<string, ReturnType<typeof row>[]> = { Inbox: [], NP: [] }
  for (let k = 0; k < PER_LIST; k += 1) {
    lists.Inbox.push(row(`i-${pad(k)}`, `inbox mail ${pad(k)}`, NOW - k * 7200, 'inbox'))
    lists.NP.push(row(`n-${pad(k)}`, `notice ${pad(k)}`, NOW - k * 7200 - 3600, 'notification'))
  }
  await page.routeWebSocket('**/api/events**', () => {})
  await page.route('**/api/**', async (route) => {
    const url = new URL(route.request().url())
    const path = url.pathname
    let json: unknown = {}
    if (/categories/.test(path)) json = []
    else if (/\/conversations$/.test(path)) {
      const folder = url.searchParams.get('folder') ?? 'Inbox'
      if (folder === opts.slowFolder) await new Promise((r) => setTimeout(r, 1000))
      const unread = url.searchParams.get('unread') === 'true'
      const both = folder === 'NonJunk' || folder === 'all'
      let items = both ? [...lists.Inbox, ...lists.NP] : (lists[folder] ?? [])
      if (unread) items = items.filter((i) => i.unread_count > 0)
      items = [...items].sort((a, b) => b.last_date - a.last_date)
      json = { has_more: false, items, next_cursor: null }
    } else if (/\/conversations\/[^/]+$/.test(path)) json = []
    await route.fulfill({ json, status: 200 })
  })
  await page.addInitScript(() => {
    localStorage.setItem(
      'mailrs_auth',
      JSON.stringify({
        accessible_domains: ['golia.jp'],
        address: 'a@golia.jp',
        display_name: 'A',
        permissions: [],
        token: 'stub',
      })
    )
  })
}

const rows = (page: Page) => page.locator('[role="listitem"]')
/** The row's button carries `aria-current`, not the list item. */
const isOpen = (row: ReturnType<typeof rows>) =>
  expect(row.locator('[aria-current="true"]')).toHaveCount(1)
const list = (page: Page) => page.locator('div[role="list"].overflow-y-auto')

async function openTab(page: Page, label: string) {
  await page.getByRole('tab', { exact: true, name: label }).filter({ visible: true }).click()
}

async function scrollListTo(page: Page, top: number) {
  await list(page).evaluate((el, y) => {
    el.scrollTop = y
  }, top)
  // past the scroll saver's pause
  await page.waitForTimeout(300)
}

/** Open a conversation far down the Inbox, so the list is scrolled away from its top. */
async function openDeepInboxMail(page: Page) {
  await expect(rows(page).first()).toBeVisible()
  await scrollListTo(page, 2600)
  const deep = rows(page).filter({ hasText: 'inbox mail 40' })
  await deep.click()
  await isOpen(deep)
}

async function expectAtTop(page: Page, firstSubject: string) {
  await expect.poll(() => list(page).evaluate((el) => el.scrollTop)).toBe(0)
  await expect(rows(page).filter({ hasText: firstSubject })).toBeInViewport()
}

test.use({ viewport: { height: 900, width: 1400 } })

test('a list opened after scrolling another one starts at its top', async ({ page }) => {
  await stub(page)
  await page.goto('/mail')
  await expect(rows(page).first()).toBeVisible()
  await scrollListTo(page, 100_000)
  await openTab(page, 'Notifications and promotions')
  await expectAtTop(page, 'notice 00')
})

test('the open conversation stays in view when the new list has it', async ({ page }) => {
  await stub(page)
  await page.goto('/mail')
  await openDeepInboxMail(page)
  await openTab(page, 'All mail')
  await expect(rows(page).filter({ hasText: 'notice' }).first()).toBeVisible()
  const open = rows(page).filter({ hasText: 'inbox mail 40' })
  await isOpen(open)
  await expect(open).toBeInViewport({ ratio: 1 })
})

test('the list starts at its top when it does not have the open conversation', async ({ page }) => {
  await stub(page)
  await page.goto('/mail')
  await openDeepInboxMail(page)
  await openTab(page, 'Notifications and promotions')
  await expectAtTop(page, 'notice 00')
})

test('a list that loads slowly starts at its top once its rows arrive', async ({ page }) => {
  await stub(page, { slowFolder: 'NP' })
  await page.goto('/mail')
  await expect(rows(page).first()).toBeVisible()
  await scrollListTo(page, 100_000)
  await openTab(page, 'Notifications and promotions')
  await expectAtTop(page, 'notice 00')
  await expect(rows(page).first()).toBeInViewport()
})
