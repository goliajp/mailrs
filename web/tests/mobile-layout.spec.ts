import type { Page } from '@playwright/test'

import { expect, test } from '@playwright/test'

/**
 * Nothing on a phone may be wider than the phone.
 *
 * Driven through the real app — real router, real components, real
 * wire schemas — with the API stubbed and an auth blob seeded into
 * localStorage. The data is deliberately hostile: 300-character
 * subjects, a 120-character sender address, an unbroken 180-character
 * URL, CJK runs, an email authored at 760 px, and attachment filenames
 * long enough to be their own paragraph.
 *
 * Every check asserts the content is actually on screen before it
 * measures. Without that this suite passes at its brightest when the
 * stubs stop matching and every screen renders empty — a verification
 * that cannot come out zero.
 */

const PHONES = [
  { height: 812, name: 'iPhone 13 mini', width: 375 },
  { height: 932, name: 'iPhone 15 Pro Max', width: 430 },
]

const WIDE_EMAIL = `<table width="760" style="width:760px"><tr><td>
  <div style="width:760px;background:#eef;padding:8px"><h1>Newsletter</h1>
  <p>${'lorem ipsum dolor sit amet '.repeat(15)}</p></div></td></tr></table>`

const MESSAGES = [
  {
    attachments: [
      {
        filename: `${'Very_Long_Attachment_Filename_'.repeat(5)}final_v3.pdf`,
        index: 0,
        size: 123456,
      },
      { filename: '請求書_2026年8月分_株式会社ゴリア様_確定版.xlsx', index: 1, size: 4096 },
    ],
    html_body: WIDE_EMAIL,
    internal_date: 1754400000,
    recipients: Array.from({ length: 8 }, (_, i) => `recipient${i}@example.com`).join(', '),
    sender: 'verylongsender.with.dots@a-really-long-subdomain.example-company.co.jp',
    subject: `${'Q3 '.repeat(25)}report`,
    text_body: '',
    uid: 1,
  },
]

const THREADS = [
  {
    last_date: 1754400000,
    message_count: 1,
    participants: [MESSAGES[0].sender],
    received_count: 1,
    snippet: `https://example.com/${'a'.repeat(180)}`,
    subject: MESSAGES[0].subject,
    thread_id: 't1',
    unread_count: 1,
  },
  {
    last_date: 1754300000,
    message_count: 1,
    participants: ['a@b.jp', 'c@d.jp', 'e@f.jp'],
    received_count: 1,
    snippet: 'ご確認ください。'.repeat(20),
    subject: 'x'.repeat(300),
    thread_id: 't2',
    unread_count: 0,
  },
]

async function openFirstRow(page: Page) {
  await page.getByRole('listitem').first().tap()
}

/** Non-GET requests the app made, in order. */
function recordWrites(page: Page): string[] {
  const writes: string[] = []
  page.on('request', (r) => {
    if (r.method() !== 'GET' && r.url().includes('/api/')) writes.push(new URL(r.url()).pathname)
  })
  return writes
}

/**
 * A horizontal drag across a row, paced like a real one.
 *
 * The events have to be spaced: the commit threshold is read from React
 * state, so dispatching move and end in the same task leaves `handleTouchEnd`
 * looking at the offset from before the drag. That is a property of the
 * test harness, not of a finger.
 */
async function swipeRow(page: Page, index: number, dx: number) {
  const box = await page.locator('[role="listitem"]').nth(index).boundingBox()
  if (!box) throw new Error('no row to swipe')
  const x0 = box.x + 180
  const y0 = box.y + box.height / 2
  const fire = (type: string, x: number) =>
    page.evaluate(
      ([type, x, y, index]) => {
        const row = document.querySelectorAll('[role="listitem"]')[index as number]
        const target = row.parentElement as HTMLElement
        // Desktop WebKit exposes touch events but cannot construct a Touch.
        const touch = { clientX: x, clientY: y, identifier: 1, target }
        const active = type === 'touchend' ? [] : [touch]
        const event = new Event(type as string, { bubbles: true, cancelable: true })
        target.dispatchEvent(
          Object.assign(event, { changedTouches: [touch], targetTouches: active, touches: active })
        )
      },
      [type, x, y0, index] as const
    )
  await fire('touchstart', x0)
  for (let i = 1; i <= 6; i++) {
    await fire('touchmove', x0 + (dx * i) / 6)
    await page.waitForTimeout(30)
  }
  await fire('touchend', x0 + dx)
}

async function stubApi(page: Page, admin = false) {
  await page.route('**/api/**', async (route) => {
    const path = new URL(route.request().url()).pathname
    let json: unknown = {}
    if (admin && path === '/api/auth/me')
      json = {
        address: 'admin@example.test',
        display_name: 'Administrator',
        permissions: [],
        accessible_domains: [],
        is_admin: true,
        is_super: true,
        send_as: [],
      }
    else if (admin && path === '/api/management/session')
      json = { id: 'operator-id', csrf_token: 'fixture-proof', username: 'operator', scope: { kind: 'instance' } }
    else if (admin && path === '/api/admin/accounts')
      json = {
        items: [
          {
            address: 'reader@example.test',
            active: true,
            domain: 'example.test',
            display_name: 'Reader',
            created_at: 1,
            quota_bytes: 1024,
          },
        ],
      }
    else if (admin && path.endsWith('/quota')) json = { quota_bytes: 1024 }
    else if (/categories/.test(path)) json = []
    else if (/conversations\/t1$/.test(path)) json = MESSAGES
    else if (/conversations$/.test(path)) {
      json = { has_more: false, items: THREADS, next_cursor: null }
    }
    await route.fulfill({ json, status: 200 })
  })
  await page.addInitScript((isAdmin) => {
    localStorage.setItem(
      'mailrs_auth',
      JSON.stringify({
        accessible_domains: ['golia.jp'],
        address: isAdmin ? 'admin@example.test' : 'a@golia.jp',
        is_admin: isAdmin,
        is_super: isAdmin,
        display_name: 'A',
        permissions: [],
        token: 'stub',
      })
    )
  }, admin)
}

/**
 * Everything painting outside the viewport, ignoring anything inside a
 * horizontal scroller — a wide table in an `overflow-x: auto` box is
 * reachable, which is the whole point of putting it in one.
 */
async function offenders(page: Page): Promise<string[]> {
  return page.evaluate(() => {
    const vw = document.documentElement.clientWidth
    const out: string[] = []
    for (const el of document.querySelectorAll('*')) {
      const r = el.getBoundingClientRect()
      if (r.width === 0 || r.height === 0) continue
      let a = el.parentElement
      let scrollable = false
      while (a) {
        const o = getComputedStyle(a).overflowX
        if (o === 'auto' || o === 'scroll') {
          scrollable = true
          break
        }
        a = a.parentElement
      }
      if (!scrollable && (r.right > vw + 1 || r.left < -1)) {
        const cls = String((el as HTMLElement).className).slice(0, 48)
        out.push(
          `${el.tagName.toLowerCase()}[${cls}] ${Math.round(r.left)}..${Math.round(r.right)}`
        )
      }
    }
    return out
  })
}

test.describe('inbox calendar dates', () => {
  test.use({
    timezoneId: 'America/New_York',
    locale: 'en-US',
    viewport: { width: 375, height: 812 },
  })

  for (const [season, today, yesterday] of [
    ['spring', '2026-03-09T00:05:00-04:00', '2026-03-08T23:55:00-04:00'],
    ['autumn', '2026-11-02T00:05:00-05:00', '2026-11-01T23:55:00-05:00'],
  ]) {
    test(`separates today and yesterday after the ${season} clock change`, async ({
      page,
    }, info) => {
      await page.clock.setFixedTime(new Date(today))
      await stubApi(page)
      const items = THREADS.map((thread, index) => ({
        ...thread,
        subject: index ? 'Before midnight' : 'After midnight',
        last_date: Date.parse(index ? yesterday : today) / 1000,
      }))
      await page.route(/\/api\/conversations(?:\?|$)/, (route) =>
        route.fulfill({ json: { items, has_more: false, next_cursor: null } })
      )
      await page.goto('/mail')
      await expect(page.getByRole('listitem')).toHaveCount(2)
      await page.screenshot({ path: info.outputPath('inbox-midnight.png') })
      await expect(page.getByText('Today', { exact: true })).toBeVisible()
      await expect(page.getByText('Yesterday', { exact: true })).toBeVisible()
    })
  }
})

test.describe('mail labels on a touch screen', () => {
  test.use({ hasTouch: true, viewport: { width: 375, height: 812 } })

  test('shows the full notifications and promotions tab on a narrow phone', async ({ page }, info) => {
    await stubApi(page)
    await page.goto('/mail')
    const tab = page.getByRole('tablist', { name: 'Mail lists' }).getByRole('tab', { name: 'Notifications and promotions', exact: true })
    await tab.tap()
    await expect(tab).toHaveAttribute('aria-selected', 'true')
    const lists = page.getByRole('tablist', { name: 'Mail lists' })
    expect((await lists.boundingBox())?.height).toBeLessThanOrEqual(100)
    await expect(tab).toBeInViewport({ ratio: 1 })
    expect(await tab.evaluate(el => el.scrollWidth <= el.clientWidth)).toBe(true)
    await page.screenshot({ path: info.outputPath('notifications-and-promotions.png') })
  })

  test('select a Chinese label and return to Inbox with the keyboard', async ({
    browserName,
    page,
  }) => {
    await stubApi(page)
    const name = '收据 "2026"'
    await page.route('**/api/labels', (route) =>
      route.fulfill({ json: [{ id: 'receipts', color: 'blue', created_at: 1, name }] })
    )
    await page.goto('/mail')
    const label = page.getByRole('toolbar').getByRole('button', { name, exact: true })
    await label.tap()
    await expect(label).toHaveAttribute('aria-pressed', 'true')
    const bounds = await label.boundingBox()
    expect(bounds?.height).toBeGreaterThanOrEqual(44)
    expect(bounds?.width).toBeGreaterThanOrEqual(44)
    const inbox = page.getByRole('tab', { name: 'Inbox', exact: true })
    await expect(inbox).toHaveAttribute('aria-selected', 'false')
    await expect(inbox).toHaveAttribute('tabindex', '0')
    await label.focus()
    // WebKitGTK stays on a tapped native button on backward Tab until the
    // first forward Tab. Check both directions from the label on this port.
    if (browserName === 'webkit' && process.platform === 'linux') {
      await page.keyboard.press('Tab')
      await expect(label).not.toBeFocused()
      await page.keyboard.press('Shift+Tab')
      await expect(label).toBeFocused()
    }
    for (
      let step = 0;
      step < 5 && !(await inbox.evaluate((el) => el === document.activeElement));
      step++
    ) {
      await page.keyboard.press('Shift+Tab')
    }
    await expect(inbox).toBeFocused()
    await page.keyboard.press('Enter')
    await expect(inbox).toHaveAttribute('aria-selected', 'true')
    await expect(label).toHaveAttribute('aria-pressed', 'false')
  })
})

for (const phone of PHONES) {
  test.describe(phone.name, () => {
    test.use({ hasTouch: true, viewport: { height: phone.height, width: phone.width } })

    test('the SMTP monitor opens a session and its event stream on a phone', async ({ page }) => {
      await stubApi(page, true)
      await page.routeWebSocket('**/api/events', () => {})
      await page.route('**/api/management/session', route => route.fulfill({json:{id:'operator-id',csrf_token:'fixture-proof',username:'operator',scope:{kind:'instance'}}}))
      await page.routeWebSocket('**/api/events/smtp', (ws) => {
        ws.send(
          JSON.stringify({ type: 'ConnectionOpened', id: 9, addr: '192.0.2.16:5442', tls: true })
        )
        ws.send(
          JSON.stringify({
            type: 'CommandReceived',
            id: 9,
            command: 'EHLO mx.example.test',
            state_before: 'Ready',
          })
        )
      })
      await page.goto('/protocol')
      const row = page.getByRole('button', { name: /192\.0\.2\.16/ })
      await row.tap()
      await expect(
        page.getByRole('region', { name: 'Session conversation' }).getByText('EHLO mx.example.test')
      ).toBeInViewport()
      await page.getByRole('button', { name: 'Event stream', exact: true }).tap()
      await expect(
        page.getByRole('region', { name: 'Event stream' }).getByText('EHLO mx.example.test')
      ).toBeInViewport()
      await page.getByRole('button', { name: 'Sessions', exact: true }).tap()
      await expect(row).toBeInViewport()
    })

    /**
     * A control inside a control is invalid HTML and puts a focusable
     * element where assistive tech expects a label. Every conversation
     * row was a `<button>` wrapping four more until 2026-08-05 — found
     * only because driving the real app surfaced React saying so, not by
     * reading the file.
     */
    test('no control contains another control', async ({ page }) => {
      await stubApi(page)
      await page.goto('/mail')
      await expect(page.locator('[role="listitem"]')).toHaveCount(THREADS.length)
      const nested = await page.evaluate(() =>
        [
          ...document.querySelectorAll(
            'button button, button a[href], a[href] button, a[href] a[href]'
          ),
        ].map(
          (el) =>
            `${el.tagName.toLowerCase()} in ${el.closest('button, a[href]')?.tagName.toLowerCase()}`
        )
      )
      expect(nested).toEqual([])
    })

    /**
     * A thread is read when you read it.
     *
     * The phone auto-selects the first row as soon as the list arrives —
     * that is how the reading pane knows what to show once you tap in.
     * It is not permission to mark anything read. Until 2026-08-05 the
     * hidden desktop tree was mounted here, auto-opened that selection
     * and marked it read: arriving at your mailbox on a phone marked the
     * newest thread read, twice, without it ever being on screen.
     */
    test('arriving at the mailbox marks nothing read', async ({ page }) => {
      await stubApi(page)
      const writes = recordWrites(page)
      await page.goto('/mail')
      await expect(page.locator('[role="listitem"]')).toHaveCount(THREADS.length)
      await page.waitForTimeout(800)
      expect(writes.filter((w) => w.endsWith('/read'))).toEqual([])
    })

    test('opening held mail shows the message review on the phone', async ({ page }) => {
      await stubApi(page)
      await page.route('**/api/conversations/t1', (route) =>
        route.fulfill({ json: [{ ...MESSAGES[0], message_id: 'held-message' }] })
      )
      await page.route('**/api/messages/held-message/fraud-verdict', (route) =>
        route.fulfill({
          json: {
            verdict: {
              layers: [{ detail: '', name: 'content', outcome: 'fail', reasons: [], score: 2 }],
              quarantined: true,
              rules_version: 'lua:' + 'a'.repeat(64),
              score: 2,
            },
          },
        })
      )
      await page.goto('/mail')
      await openFirstRow(page)
      await expect(page.getByTestId('verdict-layer-content')).toBeVisible()
      const release = page.getByRole('button', { name: 'This is not fraud' })
      await expect(release).toBeInViewport({ ratio: 1 })
    })

    test('tapping the middle of a thread opens it and marks it read once', async ({
      page,
    }, info) => {
      await stubApi(page)
      const writes = recordWrites(page)
      await page.goto('/mail')
      await expect(page.getByRole('listitem').first()).toBeVisible()
      await page.screenshot({ path: info.outputPath('conversation-row.png') })
      await openFirstRow(page)
      await expect
        .poll(() => writes.filter((w) => w.endsWith('/read')).length, { timeout: 5000 })
        .toBe(1)
      expect(writes.filter((w) => w.endsWith('/archive'))).toEqual([])
      // And stays at one: both shells used to run the effect.
      await page.waitForTimeout(600)
      expect(writes.filter((w) => w.endsWith('/read'))).toEqual(['/api/conversations/t1/read'])
    })

    /**
     * A left swipe moves the conversation to the Trash, which keeps it for
     * 30 days and can put it back, so it asks nothing. What it must never
     * reach is deleting for good: until 2026-08-05 one left swipe on a
     * phone unlinked the maildir files outright.
     */
    test('a left swipe moves to the Trash and never deletes for good', async ({ page }) => {
      await stubApi(page)
      const writes = recordWrites(page)
      await page.goto('/mail')
      await expect(page.locator('[role="listitem"]')).toHaveCount(THREADS.length)

      await swipeRow(page, 1, -110)
      const id = THREADS[1].thread_id
      await expect
        .poll(() => writes.includes(`/api/conversations/${id}`), { timeout: 4000 })
        .toBe(true)
      expect(writes.filter((w) => w.endsWith('/forever'))).toEqual([])
    })

    /** Archive is reversible, so it needs no question. */
    test('a right swipe archives straight away', async ({ page }) => {
      await stubApi(page)
      const writes = recordWrites(page)
      await page.goto('/mail')
      await expect(page.locator('[role="listitem"]')).toHaveCount(THREADS.length)

      await swipeRow(page, 1, 110)
      await expect
        .poll(() => writes.some((w) => w.endsWith('/archive')), { timeout: 4000 })
        .toBe(true)
    })

    test('following up on sent mail addresses the original recipient', async ({ page }) => {
      await stubApi(page)
      await page.route('**/api/conversations/t1', (route) =>
        route.fulfill({
          json: [{ ...MESSAGES[0], sender: 'A <a@golia.jp>', recipients: 'Pat <pat@example.org>' }],
        })
      )
      await page.goto('/mail')
      await openFirstRow(page)
      await page.getByRole('button', { name: /reply/i }).first().click()
      const destination = page.getByText('to pat@example.org', { exact: true })
      await expect(destination).toBeVisible()
      expect(
        await destination.evaluate((element) => element.scrollWidth <= element.clientWidth)
      ).toBe(true)
      await expect(page.getByPlaceholder('Type a reply…')).toBeVisible()
    })

    /**
     * The Send button has to stay reachable while the keyboard is up.
     *
     * iOS draws the keyboard over the page instead of shrinking the
     * layout viewport, and the document is `overflow: hidden` on phones,
     * so anything under it cannot be scrolled to. The shell shrinks to
     * the visual viewport for that reason — but shrinking the shell only
     * helps if the column inside can shrink with it, and one wrapper was
     * a flex item without being a flex container, so ReplyBox sized to
     * its content and hung Send below a box that clips.
     */
    test('the Send button stays above the keyboard', async ({ page }) => {
      await stubApi(page)
      await page.goto('/mail')
      await openFirstRow(page)
      await page.getByRole('button', { name: /reply/i }).first().click()
      await expect(page.getByRole('button', { name: /^send$/i }).first()).toBeVisible()

      const keyboardHeight = 336
      const result = await page.evaluate((kb) => {
        const vv = window.visualViewport
        if (!vv) return null
        Object.defineProperty(vv, 'height', { configurable: true, value: window.innerHeight - kb })
        vv.dispatchEvent(new Event('resize'))
        return new Promise<{ keyboardTop: number; sendBottom: number }>((res) =>
          setTimeout(() => {
            const send = [...document.querySelectorAll('button')].find((b) =>
              /^send$/i.test(b.textContent?.trim() ?? '')
            )
            res({
              keyboardTop: window.innerHeight - kb,
              sendBottom: Math.round(send?.getBoundingClientRect().bottom ?? Number.NaN),
            })
          }, 400)
        )
      }, keyboardHeight)

      expect(result).not.toBeNull()
      expect(result!.sendBottom).toBeLessThanOrEqual(result!.keyboardTop)
    })

    test('the conversation list survives hostile subjects and addresses', async ({ page }) => {
      await stubApi(page)
      await page.goto('/mail')
      await expect(page.locator('[role="listitem"]')).toHaveCount(THREADS.length)
      expect(await offenders(page)).toEqual([])
    })

    test('a 760px email is scaled to the column, attachments and all', async ({ page }) => {
      await stubApi(page)
      await page.goto('/mail')
      await openFirstRow(page)

      // Liveness first: the body has to be on screen before its width
      // means anything. A hidden host measures 0 and would "fit".
      const body = await page.waitForFunction(() => {
        const host = [...document.querySelectorAll('div')].find(
          (d) => d.shadowRoot?.querySelector('.mail-wrap') && d.clientWidth > 0
        )
        if (!host) return null
        const wrap = host.shadowRoot?.querySelector('.mail-wrap') as HTMLElement
        const m = /scale\(([\d.]+)\)/.exec(wrap.style.transform)
        return {
          boxWidth: Math.round(wrap.getBoundingClientRect().width),
          columnWidth: host.clientWidth,
          scale: m ? Number(m[1]) : 1,
        }
      })
      const { boxWidth, columnWidth, scale } = await body.jsonValue()

      expect(scale).toBeLessThan(1)
      expect(boxWidth).toBe(columnWidth)
      // Filtered to visible, not just `.first()`: the app keeps the
      // mobile and desktop panes both mounted, so the first match is a
      // hidden copy and asserting on it proves nothing.
      for (const name of ['.pdf', '.xlsx']) {
        const shown = page.getByText(name, { exact: false }).filter({ visible: true })
        await expect(shown.first()).toBeVisible()
      }
      expect(await offenders(page)).toEqual([])
    })

    test('account actions and the selected directory tab fit on a phone', async ({ page }) => {
      await stubApi(page, true)
      await page.goto('/admin/accounts')
      const account = page
        .locator('details')
        .filter({ has: page.locator('summary').filter({ hasText: 'reader@example.test' }) })
      await account.locator('summary').click()
      const access = account.getByRole('button', { name: 'Mailbox access', exact: true })
      await expect(access).toBeInViewport({ ratio: 1 })
      await expect(account.getByRole('button', { name: 'Delete', exact: true })).toBeInViewport({
        ratio: 1,
      })
      await expect(page.getByRole('link', { name: 'Accounts', exact: true })).toBeInViewport({
        ratio: 1,
      })
    })

    test('a phone can fill and submit the entire new account form', async ({ page }, testInfo) => {
      await stubApi(page, true)
      await page.goto('/admin/accounts')
      await page.getByRole('button', { name: 'Add account' }).click()
      const save = page.getByRole('button', { name: 'Save', exact: true })
      await expect(save).toBeDisabled()
      const password = crypto.randomUUID()
      for (const [label, value] of [
        ['Username', 'new-reader'],
        ['Domain', 'example.test'],
        ['Display name', 'New Reader'],
        ['Password', password],
      ]) {
        const field = page.getByLabel(label, { exact: true })
        await expect(field).toBeInViewport({ ratio: 1 })
        await field.fill(value)
      }
      const domain = page.getByLabel('Domain', { exact: true })
      await domain.fill('https://example.test')
      await expect(save).toBeDisabled()
      await expect(domain).toHaveAccessibleDescription(
        'Enter the mail domain, for example example.org.'
      )
      await page.screenshot({ path: testInfo.outputPath('mail-domain-correction.png') })
      await domain.fill('example.test')
      const username = page.getByLabel('Username', { exact: true })
      await username.fill('team/reader')
      await expect(save).toBeDisabled()
      await expect(username).toHaveAttribute('aria-invalid', 'true')
      await username.fill('案内+news')
      await expect(save).toBeEnabled()
      const submission = page.waitForRequest(
        (request) => request.url().endsWith('/api/admin/accounts') && request.method() === 'POST'
      )
      await save.click()
      expect((await submission).postDataJSON()).toEqual({
        address: '案内+news@example.test',
        display_name: 'New Reader',
        password,
      })
      await expect(save).toBeHidden()
    })

    test('a reserved mailbox can be corrected in the open form', async ({ page }, testInfo) => {
      await stubApi(page, true)
      await page.goto('/admin/accounts')
      await page.getByRole('button', { name: 'Add account' }).click()
      const username = page.getByLabel('Username', { exact: true })
      const domain = page.getByLabel('Domain', { exact: true })
      await domain.fill('old.example.test')
      await username.evaluate((el) => {
        const data = new DataTransfer()
        data.setData('text/plain', 'reader@example.test')
        el.dispatchEvent(
          new ClipboardEvent('paste', { bubbles: true, cancelable: true, clipboardData: data })
        )
      })
      await expect(username).toHaveValue('reader')
      await expect(domain).toHaveValue('example.test')
      const password = crypto.randomUUID()
      await page.getByLabel('Password', { exact: true }).fill(password)
      await page.getByLabel('Display name', { exact: true }).fill('Reader')
      await page.route('**/api/admin/accounts', (route) => route.fulfill({ status: 409 }), {
        times: 1,
      })
      const save = page.getByRole('button', { exact: true, name: 'Save' })
      await save.click()
      const alert = page.getByRole('alert').filter({ hasText: 'reader@example.test' })
      await expect(alert).toHaveText(
        'reader@example.test is already in use or awaiting deletion. Choose another address.'
      )
      await expect(username).toHaveAccessibleDescription(await alert.innerText())
      await expect(domain).toHaveAccessibleDescription(await alert.innerText())
      await page.screenshot({ path: testInfo.outputPath('reserved-address.png') })
      await page.setViewportSize({ height: 900, width: 1440 })
      await expect(page.getByRole('table').first()).toBeVisible()
      await expect(username).toHaveValue('reader')
      await expect(domain).toHaveValue('example.test')
      await expect(page.getByLabel('Display name', { exact: true })).toHaveValue('Reader')
      await expect(page.getByLabel('Password', { exact: true })).toHaveValue(password)
      await expect(username).toHaveAccessibleDescription(await alert.innerText())
      await page.screenshot({ path: testInfo.outputPath('reserved-address-desktop.png') })
      await username.fill('another')
      await expect(alert).toHaveCount(0)
      const submitted = page.waitForRequest(
        (req) => req.url().endsWith('/api/admin/accounts') && req.method() === 'POST'
      )
      const reply = Promise.withResolvers<void>()
      await page.route('**/api/admin/accounts', async (route) => {
        if (route.request().method() !== 'POST') return route.fallback()
        await reply.promise
        await route.fulfill({ status: 204 })
      })
      await save.click()
      await submitted
      try {
        await page.setViewportSize({ height: phone.height, width: phone.width })
        await expect(page.getByRole('button', { exact: true, name: 'Saving...' })).toBeDisabled()
      } finally {
        reply.resolve()
      }
      await expect(username).toBeHidden()

      await page.getByRole('button', { name: 'Add account' }).click()
      await username.fill('unfinished')
      await page.getByLabel('Password', { exact: true }).fill(password)
      await page.getByRole('link', { exact: true, name: 'Domains' }).click()
      await expect(page.getByRole('heading', { exact: true, name: 'Domains' })).toBeVisible()
      await page.goBack()
      await page.getByRole('button', { name: 'Add account' }).click()
      await expect(username).toHaveValue('')
      await expect(page.getByLabel('Password', { exact: true })).toHaveValue('')
    })

    test('offline mailbox creation keeps the password out of browser storage', async ({ page }) => {
      await stubApi(page, true)
      await page.goto('/admin/accounts')
      await page.getByRole('button', { name: 'Add account' }).click()
      await page.getByLabel('Username', { exact: true }).fill('offline-reader')
      await page.getByLabel('Domain', { exact: true }).fill('example.test')
      const password = crypto.randomUUID()
      await page.getByLabel('Password', { exact: true }).fill(password)
      await page.route('**/api/admin/accounts', (route) => route.abort('internetdisconnected'))
      await page.context().setOffline(true)
      const failed = page.waitForEvent(
        'requestfailed',
        (req) => req.url().endsWith('/api/admin/accounts') && req.method() === 'POST'
      )
      await page.getByRole('button', { exact: true, name: 'Save' }).click()
      await failed
      await expect(page.getByRole('button', { exact: true, name: 'Save' })).toBeEnabled()
      expect(
        await page.evaluate(
          (value) =>
            [localStorage, sessionStorage].some((storage) =>
              Object.keys(storage).some((key) => storage.getItem(key)?.includes(value))
            ),
          password
        )
      ).toBe(false)
    })

    test('two-step verification requires a confirmed status before showing controls', async ({
      page,
    }, info) => {
      await stubApi(page)
      const devices = [
        {
          created_at: 1770000000,
          current: true,
          id: 'test-session',
          ip: '192.0.2.1',
          last_seen: 1770000000,
          user_agent: 'Mozilla/5.0 (Linux; Android 15) Chrome/140.0 Mobile',
        },
      ]
      await page.route('**/api/auth/sessions', (route) => route.fulfill({ json: devices }))
      let result: { enabled?: boolean } | null = null
      await page.route('**/api/auth/totp/status', (route) =>
        route.fulfill({ json: result ?? {}, status: result ? 200 : 500 })
      )
      await page.route('**/api/auth/app-passwords', (route) => route.fulfill({ json: [] }))
      await page.goto('/settings?tab=security')
      const alert = page
        .getByRole('alert')
        .filter({ hasText: 'Could not check two-step verification.' })
      await expect(alert).toBeVisible()
      await expect(page.getByText('Off', { exact: true })).toHaveCount(0)
      await expect(page.getByRole('textbox', { name: 'Device name' })).toBeVisible()
      await page.screenshot({ path: info.outputPath('two-step-unavailable.png') })
      result = {}
      const reply = page.waitForResponse(
        (r) => r.url().endsWith('/api/auth/totp/status') && r.status() === 200
      )
      await alert.getByRole('button', { name: 'Retry' }).click()
      await reply
      await expect(alert).toBeVisible()
      await expect(page.getByText('Off', { exact: true })).toHaveCount(0)
      result = { enabled: true }
      await alert.getByRole('button', { name: 'Retry' }).click()
      await expect(page.getByText('On', { exact: true })).toBeVisible()
      await expect(alert).toBeHidden()
    })

    test('enrolls an authenticator with a QR code and a manual setup key', async ({
      page,
    }, info) => {
      await stubApi(page)
      let enabled = false
      await page.route('**/api/auth/totp/status', (route) => route.fulfill({ json: { enabled } }))
      await page.route('**/api/auth/sessions', (route) => route.fulfill({ json: [] }))
      await page.route('**/api/auth/app-passwords', (route) => route.fulfill({ json: [] }))
      await page.route('**/api/auth/me', (route) =>
        route.fulfill({ json: { address: 'reader@example.test' } })
      )
      const setupKey = 'JBSWY3DPEHPK3PXP'
      const release = Promise.withResolvers<void>()
      await page.route('**/api/auth/totp/setup', async (route) => {
        await release.promise
        await route.fulfill({
          json: {
            otpauth_url: `otpauth://totp/Mailrs:reader@example.test?secret=${setupKey}&issuer=Mailrs`,
            recovery_codes: ['aabb1234', 'ccdd5678'],
            secret: setupKey,
          },
        })
      })
      await page.route('**/api/auth/totp/enable', async (route) => {
        if (route.request().postDataJSON().code === '000000') return route.fulfill({ status: 401 })
        expect(route.request().postDataJSON()).toEqual({ code: '123456' })
        enabled = true
        await route.fulfill({ status: 200, json: { success: true } })
      })
      await page.goto('/settings?tab=security')
      const setup = page.getByRole('button', { name: 'Set up two-step verification' })
      try {
        await setup.click()
        await expect(setup).toBeDisabled()
      } finally {
        release.resolve()
      }
      await expect(page.getByRole('img', { name: 'Scan the QR code' })).toBeVisible()
      await expect(page.getByText(setupKey)).toBeHidden()
      await page.screenshot({ path: info.outputPath('authenticator-enrollment.png') })
      await page.getByText('Enter a setup key instead').click()
      await expect(page.getByText(setupKey)).toBeVisible()
      await page.getByLabel('Two-step verification code', { exact: true }).fill('000000')
      await page.getByRole('button', { name: 'Verify and turn on' }).click()
      await expect(page.getByText('The code is not right')).toBeVisible()
      await expect(page.getByText(setupKey)).toBeVisible()
      await page.getByLabel('Two-step verification code', { exact: true }).fill('123456')
      await page.getByRole('button', { name: 'Verify and turn on' }).click()
      await expect(page.getByText('On', { exact: true })).toBeVisible()
      await expect(page.getByText(setupKey)).toHaveCount(0)
    })

    test('signed-in devices distinguishes an unavailable list from an empty one', async ({
      page,
    }) => {
      await stubApi(page)
      let available = false
      await page.route('**/api/auth/sessions', (route) =>
        route.fulfill({ json: [], status: available ? 200 : 500 })
      )
      await page.goto('/settings?tab=security')
      const deviceError = page
        .getByRole('alert')
        .filter({ hasText: 'Could not load signed-in devices.' })
      await expect(deviceError).toBeVisible()
      available = true
      await deviceError.getByRole('button', { name: 'Retry' }).click()
      await expect(page.getByText('No signed-in devices to show.')).toBeVisible()
    })

    test('device password settings recover a failed directory and keep a one-time password visible', async ({
      page,
    }, info) => {
      await stubApi(page)
      await page.route('**/api/auth/totp/status', (route) =>
        route.fulfill({ json: { enabled: true } })
      )
      let available = false
      let creates = 0
      await page.route('**/api/auth/app-passwords', (route) => {
        if (!available) return route.fulfill({ status: 500 })
        if (route.request().method() === 'POST') {
          creates++
          return route.fulfill({
            json: { id: 'test-device', name: 'Phone', password: 'testonlyabcdefgh' },
            status: 201,
          })
        }
        return route.fulfill({ json: [] })
      })
      await page.goto('/settings?tab=security')
      const error = page.getByRole('alert').filter({ hasText: 'Could not load app passwords.' })
      await expect(error).toBeVisible()
      available = true
      await error.getByRole('button', { name: 'Retry' }).click()
      await expect(error).toBeHidden()
      const name = page.getByRole('textbox', { name: 'Device name' })
      await name.fill('Phone')
      const create = page.getByRole('button', { exact: true, name: 'Create' })
      await create.click()
      await expect(page.getByText('test only abcd efgh')).toBeVisible()
      await name.fill('Tablet')
      await expect(create).toBeDisabled()
      await page.getByRole('button', { exact: true, name: 'Done' }).scrollIntoViewIfNeeded()
      await page.screenshot({ path: info.outputPath('device-password.png') })
      await page.getByRole('button', { exact: true, name: 'Done' }).click()
      await expect(create).toBeEnabled()
      expect(creates).toBe(1)
    })

    for (const path of ['/settings', '/admin']) {
      test(`${path} fits the screen`, async ({ page }) => {
        await stubApi(page)
        await page.goto(path)
        await expect(page.locator('main')).toBeVisible()
        expect(await offenders(page)).toEqual([])
      })
    }
  })
}
