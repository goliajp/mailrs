import type { Page, WebSocketRoute } from '@playwright/test'

import { expect, test } from '@playwright/test'

/**
 * New mail shows up in the list that is open, and in the list you switch
 * to, without a reload.
 *
 * Driven through the real app with the API and the `/api/events` socket
 * stubbed: the stub server holds a list per tab and grows them when a
 * message "arrives", then announces it the way webapi does.
 */

const USER = 'a@golia.jp'
const NOW = Math.floor(Date.now() / 1000)

type Row = { participants: string[]; subject: string; thread_id: string }

function row(r: Row, at: number, category: string) {
  return {
    category,
    importance_level: r.thread_id === 'old-inbox' ? 'critical' : 'normal',
    last_date: at,
    message_count: 1,
    participants: r.participants,
    received_count: 1,
    snippet: r.subject,
    subject: r.subject,
    thread_id: r.thread_id,
    unread_count: 1,
  }
}

type Server = {
  announce: (r: Row) => void
  deliver: (folder: 'Inbox' | 'NP', r: Row) => void
}

async function stub(page: Page): Promise<Server> {
  const lists: Record<string, ReturnType<typeof row>[]> = {
    Inbox: [
      row(
        { participants: ['old@x.jp'], subject: 'older inbox mail', thread_id: 'old-inbox' },
        NOW - 3600,
        'inbox'
      ),
    ],
    NP: [
      row(
        { participants: ['old@np.jp'], subject: 'older notification', thread_id: 'old-np' },
        NOW - 3600,
        'notification'
      ),
    ],
  }
  let socket: null | WebSocketRoute = null
  await page.routeWebSocket('**/api/events**', (ws) => {
    socket = ws
  })
  await page.route('**/api/**', async (route) => {
    const url = new URL(route.request().url())
    const path = url.pathname
    let json: unknown = {}
    if (/categories/.test(path)) json = []
    else if (/\/conversations$/.test(path)) {
      const folder = url.searchParams.get('folder') ?? 'Inbox'
      const unread = url.searchParams.get('unread') === 'true'
      let items = folder === 'NonJunk' ? [...lists.Inbox, ...lists.NP] : (lists[folder] ?? [])
      if (unread) items = items.filter((i) => i.unread_count > 0)
      items = [...items].sort((a, b) => b.last_date - a.last_date)
      json = { has_more: false, items, next_cursor: null }
    } else if (/\/conversations\/[^/]+$/.test(path)) json = []
    await route.fulfill({ json, status: 200 })
  })
  await page.addInitScript((user) => {
    localStorage.setItem(
      'mailrs_auth',
      JSON.stringify({
        accessible_domains: ['golia.jp'],
        address: user,
        display_name: 'A',
        permissions: [],
        token: 'stub',
      })
    )
  }, USER)
  let tick = 0
  return {
    announce: (r) => {
      socket?.send(
        JSON.stringify({
          sender: r.participants[0],
          snippet: '',
          subject: r.subject,
          thread_id: r.thread_id,
          type: 'NewMessage',
          user: USER,
        })
      )
    },
    deliver: (folder, r) => {
      tick += 1
      lists[folder] = [
        row(r, NOW + tick, folder === 'NP' ? 'notification' : 'inbox'),
        ...lists[folder],
      ]
    },
  }
}

const rows = (page: Page) => page.locator('[role="listitem"]')

/** A mail list, by the tab that opens it: the folder column's at this width. */
async function openTab(page: Page, label: string) {
  await page.getByRole('tab', { exact: true, name: label }).filter({ visible: true }).click()
}

test.use({ viewport: { height: 900, width: 1400 } })

test('mail for the open tab appears in it', async ({ page }) => {
  const server = await stub(page)
  await page.goto('/mail')
  await expect(rows(page)).toHaveCount(1)
  const fresh = { participants: ['new@x.jp'], subject: 'fresh inbox mail', thread_id: 'new-inbox' }
  server.deliver('Inbox', fresh)
  server.announce(fresh)
  await expect(rows(page).filter({ hasText: fresh.subject })).toHaveCount(1)
})

test('mail for another tab is there when you switch to it', async ({ page }) => {
  const server = await stub(page)
  await page.goto('/mail')
  await expect(rows(page)).toHaveCount(1)
  // Notifications and promotions visited once, so it has a cached list of its own
  await openTab(page, 'Notifications and promotions')
  await expect(rows(page).filter({ hasText: 'older notification' })).toHaveCount(1)
  await openTab(page, 'Inbox')
  await expect(rows(page).filter({ hasText: 'older inbox mail' })).toHaveCount(1)

  const note = { participants: ['noreply@freee.work'], subject: 'card used', thread_id: 'new-np' }
  server.deliver('NP', note)
  server.announce(note)
  await page.waitForTimeout(500)
  await openTab(page, 'Unread')
  await expect(rows(page).filter({ hasText: note.subject })).toHaveCount(1)
  await openTab(page, 'Notifications and promotions')
  await expect(rows(page).filter({ hasText: note.subject })).toHaveCount(1)
})

test('mail for the open tab appears in it, for Notifications and promotions too', async ({ page }) => {
  const server = await stub(page)
  await page.goto('/mail')
  await openTab(page, 'Notifications and promotions')
  await expect(rows(page).filter({ hasText: 'older notification' })).toHaveCount(1)
  const note = {
    participants: ['noreply@freee.work'],
    subject: 'receipt report',
    thread_id: 'new-np-2',
  }
  server.deliver('NP', note)
  server.announce(note)
  await expect(rows(page).filter({ hasText: note.subject })).toHaveCount(1)
})

for (const device of ['desktop', 'phone'] as const) {
  test(`the inbox can be reloaded after its page download is interrupted on a ${device}`, async ({
    page,
  }) => {
    if (device === 'phone') await page.setViewportSize({ height: 844, width: 320 })
    await stub(page)
    const chunk = '**/assets/chat-*.js'
    await page.route(chunk, (route) =>
      device === 'desktop'
        ? route.abort('internetdisconnected')
        : route.fulfill({ body: 'Service unavailable', status: 503 })
    )
    await page.goto('/mail')
    await expect(page.getByText('Check your connection, then reload this page.')).toBeVisible()
    await expect(page.locator('body')).not.toContainText('/assets/')
    if (device === 'phone') {
      for (const name of ['Reload', 'Home']) {
        const button = page.getByRole('button', { exact: true, name })
        await expect(button).toBeInViewport({ ratio: 1 })
        const bounds = await button.boundingBox()
        expect(bounds!.height).toBeGreaterThanOrEqual(44)
        expect(bounds!.width).toBeGreaterThanOrEqual(44)
      }
    }
    await page.unroute(chunk)
    await page.getByRole('button', { name: 'Reload' }).click()
    await expect(page).toHaveURL(/\/mail$/)
    await expect(rows(page).filter({ hasText: 'older inbox mail' })).toHaveCount(1)
  })
}

test('Home opens the named list after another folder has been visited', async ({ page }) => {
  const server = await stub(page)
  server.deliver('Inbox', {
    participants: ['home@x.jp'],
    subject: 'ordinary mail',
    thread_id: 'regular',
  })
  await page.goto('/mail')
  await openTab(page, 'Notifications and promotions')
  for (const [action, tab] of [
    ['Open inbox', 'Inbox'],
    [/^\d+ Unread$/, 'Unread'],
    [/^\d+ Starred$/, 'Starred'],
    ['1 Important', 'Unread'],
  ] as const) {
    await page.getByRole('link', { name: 'Home', exact: true }).filter({ visible: true }).click()
    const button = page.getByRole('button', { name: action, exact: true })
    if (action === '1 Important') {
      await expect(button).toBeVisible()
      await test
        .info()
        .attach('home-mail-lists', { body: await page.screenshot(), contentType: 'image/png' })
    }
    await button.click()
    await expect(page.getByRole('tab', { name: tab, exact: true, selected: true })).toBeVisible()
    if (action === '1 Important') {
      await expect(rows(page)).toHaveCount(1)
      await expect(rows(page)).toContainText('older inbox mail')
    }
  }
})

test('Home shows the unread and total counts of a custom folder', async ({ page }) => {
  await stub(page)
  await page.route('**/api/mail/folders', (route) =>
    route.fulfill({
      json: [
        { name: 'INBOX', total: 2, unseen: 1, uidnext: 4 },
        { name: 'Receipts', total: 1, unseen: 0, uidnext: 4 },
        { name: 'Trash', total: 0, unseen: 0, uidnext: 1 },
      ],
    })
  )
  await page.goto('/mail')
  await page.getByRole('link', { name: 'Home', exact: true }).filter({ visible: true }).click()
  const folders = page.getByRole('table', { name: 'Folders' })
  await expect(folders.getByRole('columnheader')).toHaveText(['Folder', 'Unread', 'Total'])
  await expect(folders.getByRole('row', { name: 'Receipts 0 1' })).toBeVisible()
  await expect(folders.getByRole('row', { name: 'INBOX 1 2' })).toBeVisible()
  await expect(folders).not.toContainText('Trash')
  await test
    .info()
    .attach('home-folders', { body: await page.screenshot(), contentType: 'image/png' })
})

test('older mail stays available when paging fails and a retry recovers', async ({ page }) => {
  await stub(page)
  const items = Array.from({ length: 51 }, (_, i) => ({
    ...row(
      { participants: ['sender@example.org'], subject: 'Message ' + i, thread_id: 'm' + i },
      NOW - i,
      'inbox'
    ),
    cursor: String(i),
  }))
  let restored = false
  let requests = 0
  await page.route(/\/api\/conversations(?:\?|$)/, async (route) => {
    if (new URL(route.request().url()).searchParams.has('cursor')) {
      requests++
      if (!restored)
        return route.fulfill({
          status: 503,
          headers: { 'Retry-After': '1' },
          json: { error: 'Unavailable' },
        })
      return route.fulfill({ json: { items: items.slice(50), has_more: false, next_cursor: null } })
    }
    return route.fulfill({ json: { items: items.slice(0, 50), has_more: true, next_cursor: '49' } })
  })
  await page.goto('/mail')
  await expect(rows(page).first()).toBeVisible()
  const list = page.locator('[role="list"][aria-label]')
  await list.evaluate((node) => node.scrollTo(0, node.scrollHeight))
  const retry = list.getByRole('button', { name: 'Retry' })
  await expect(retry).toBeVisible()
  await expect(rows(page).filter({ hasText: 'Message 49' })).toBeVisible()
  await test
    .info()
    .attach('paging-retry', { body: await page.screenshot(), contentType: 'image/png' })
  const failedRequests = requests
  restored = true
  await retry.click()
  await list.evaluate((node) => node.scrollTo(0, node.scrollHeight))
  await expect(rows(page).filter({ hasText: 'Message 50' })).toBeVisible()
  expect(requests).toBe(failedRequests + 1)
})
