import { expect, test } from '@playwright/test'

// Switch pages inside the mounted console: fresh loads alone miss scroll offsets
// carried over from the previous list. Populated tables also exercise hidden
// action headers, whose positioning used to widen the entire page in WebKit.
for (const width of [390, 1024, 1530]) {
  test(`directory navigation keeps the title and list aligned at ${width}px`, async ({ page }) => {
    await page.setViewportSize({ width, height: 900 })
    const profile = {
      accessible_domains: ['example.test'],
      address: 'qa@example.test',
      display_name: 'QA',
      is_admin: true,
      is_super: true,
      permissions: ['*'],
    }
    const lists = {
      accounts: [
        {
          active: true,
          address: profile.address,
          display_name: 'QA',
          domain: 'example.test',
          quota_bytes: 1024,
        },
      ],
      aliases: [
        {
          id: 'team@example.test',
          source_address: 'team@example.test',
          target_address: profile.address,
          domain: 'example.test',
        },
      ],
      domains: [{ name: 'example.test', created_at: 1780000000 }],
    }
    await page.addInitScript((auth) => {
      localStorage.setItem('mailrs_auth', JSON.stringify(auth))
      localStorage.setItem('mailrs_lang', 'zh')
    }, profile)
    await page.route('**/api/**', (route) => {
      const path = new URL(route.request().url()).pathname
      if (path === '/api/auth/me') return route.fulfill({ json: profile })
      if (path === '/api/management/session')
        return route.fulfill({ json: { id:'operator-id',scope:{kind:'instance'},username: 'operator', csrf_token: 'test-management' } })
      if (path === '/api/conversations/unseen-count')
        return route.fulfill({ json: { count: 0, inbox: 0, np: 0 } })
      if (path === '/api/mail/templates') return route.fulfill({ json: [] })
      const name = path.split('/').at(-1) as keyof typeof lists
      return route.fulfill({ json: { items: lists[name] ?? [] } })
    })
    await page.goto('/admin/domains')
    let baseline: number[] | undefined
    for (const [path, title, value] of [
      ['domains', '域名', 'example.test'],
      ['accounts', '账号', profile.address],
      ['aliases', '别名', 'team@example.test'],
      ['domains', '域名', 'example.test'],
    ]) {
      await page.locator(`a[href="/admin/${path}"]:visible`).click()
      const pane = page.getByRole('region', { name: title, exact: true })
      await expect(pane.getByText(value, { exact: true }).first()).toBeVisible()
      const heading = (await pane.getByRole('heading', { name: title, exact: true }).boundingBox())!
      const geometry = [heading.x, heading.y]
      if (width >= 768) {
        const table = (await pane.getByRole('table').first().boundingBox())!
        geometry.push(table.x, table.y, table.width)
        if (path === 'accounts') {
          for (const label of ['启用', '权限组', '删除']) {
            const text = pane.getByText(label, { exact: true }).first()
            const lines = await text.evaluate((el) => {
              const range = document.createRange()
              range.selectNodeContents(el.lastChild ?? el)
              return new Set(
                Array.from(range.getClientRects(), (rect) => Math.round(rect.bottom)).filter(
                  (bottom) => bottom > 0
                )
              ).size
            })
            expect(lines).toBe(1)
          }
        }
      }
      expect(geometry).toEqual(baseline ?? geometry)
      baseline = geometry
      expect(await page.evaluate(() => document.documentElement.scrollWidth)).toBeLessThanOrEqual(
        width
      )
    }

    const directoryMenu = await page.locator('nav.section-menu').boundingBox()
    await page.goto('/settings?tab=templates')
    const active = page.getByRole('tab', { name: '模板', selected: true })
    await expect(active).toBeVisible()
    const settingsMenu = await page.locator('nav.section-menu').boundingBox()
    expect(settingsMenu).toEqual(directoryMenu)
    const settingsTitle = page.getByRole('tabpanel').getByRole('heading', { level: 2 })
    await expect(settingsTitle).toBeVisible()
    const heading = (await settingsTitle.boundingBox())!
    expect([heading.x, heading.y]).toEqual(baseline!.slice(0, 2))
    await active.press('ArrowRight')
    const rules = page.getByRole('tab', { name: '规则', selected: true })
    await expect(rules).toBeFocused()
    await rules.press('End')
    await page.setViewportSize({ width, height: 440 })
    await expect
      .poll(() =>
        page.locator('nav.section-menu').evaluate((menu) => {
          const bounds = menu.getBoundingClientRect()
          const active = menu.querySelector('[aria-selected="true"]')!.getBoundingClientRect()
          return (
            active.left >= bounds.left - 1 &&
            active.right <= bounds.right + 1 &&
            active.top >= bounds.top - 1 &&
            active.bottom <= bounds.bottom + 1
          )
        })
      )
      .toBe(true)
  })
}

for (const width of [390, 1024, 2160]) {
  test(`every management page uses the same content bounds at ${width}px`, async ({ page }) => {
    test.setTimeout(120_000)
    await page.setViewportSize({ width, height: 900 })
    const profile = {
      address: 'qa@example.test',
      display_name: 'QA',
      is_admin: true,
      is_super: true,
      is_reset_issuer: true,
      permissions: ['*'],
      accessible_domains: ['example.test'],
    }
    await page.addInitScript((auth) => {
      localStorage.setItem('mailrs_auth', JSON.stringify(auth))
    }, profile)
    await page.route('**/api/**', (route) => {
      const path = new URL(route.request().url()).pathname
      if (path === '/api/auth/me') return route.fulfill({ json: profile })
      if (path === '/api/management/session')
        return route.fulfill({ json: { id:'operator-id',scope:{kind:'instance'},username: 'operator', csrf_token: 'test-management' } })
      if (path === '/api/admin/reports/pending') {
        const subject = 'long-subject-'.repeat(22)
        return route.fulfill({ json: { items: [{
          subject, from: 'sender@example.test', sender_domain: 'example.test',
          reporter: profile.address, samples: [{ user: profile.address, subject, from: 'sender@example.test' }],
          outcome: { at: 1780000000, decided_at: 0, grounds: [], inboxes: 1, message_id: 'message',
            report_id: 'report', state: 'waiting', taken_back: 0, thread_id: 'thread', waits: ['no_ground'] },
        }] } })
      }
      if (path === '/api/admin/queues')
        return route.fulfill({
          json: {
            items: [
              {
                attempts: 1,
                id: 7,
                recipient: 'receiver@example.test',
                sender: profile.address,
                status: 'retrying',
              },
            ],
          },
        })
      if (path === '/api/agent/keys')
        return route.fulfill({
          json: {
            items: [
              {
                created_at: 1780000000,
                id: 7,
                name: 'queue-layout-test',
                prefix: 'mk_demo',
                scopes: ['mail:send'],
              },
            ],
          },
        })
      return route.fulfill({ status: 503, json: { error: 'unavailable' } })
    })
    let baseline: number[] | undefined
    for (const area of ['admin/domains', 'settings']) {
      await page.goto('/' + area)
      const menu = page.locator('nav.section-menu')
      const items = area === 'settings'
        ? menu.getByRole('tab')
        : menu.locator('a[href]:not([href="/admin/login"])')
      const count = area === 'settings' ? 15 : 25
      await expect(items).toHaveCount(count)
      const paths = await items.evaluateAll((menuItems) =>
        menuItems.map((item) =>
          item instanceof HTMLAnchorElement
            ? item.pathname
            : '/settings?tab=' + item.id.split('-tab-').pop()
        )
      )
      for (const path of paths) {
        if (area === 'settings') {
          const tab = new URL(path, page.url()).searchParams.get('tab')
          const target = items.and(menu.locator(`[id$="-tab-${tab}"]`))
          await target.click()
          await expect(target).toHaveAttribute('aria-selected', 'true')
        } else {
          await menu.locator(`a[href="${path}"]`).click()
          await expect.poll(() => new URL(page.url()).pathname).toBe(path)
          await expect(items).toHaveCount(count)
        }
        const region = page.locator(
          'main[role=region]:visible:has(> header > h2):not(:has(> div > [role=status][aria-busy=true]))'
        )
        await expect(region).toHaveCount(1)
        const header = region.locator(':scope > header')
        const body = region.locator(':scope > header + div')
        await expect(header).toBeVisible()
        await expect(body).toBeVisible()
        if (path === '/admin/reports') {
          const sample = body.getByText('long-subject-'.repeat(22), { exact: true })
          await expect(sample).toBeVisible()
          expect(await sample.evaluate(el => el.scrollWidth - el.clientWidth)).toBeLessThanOrEqual(1)
        }
        // Lazy routes can replace a visible loading page between two separate measurements.
        const [h, b] = await region.evaluate(el =>
          [el.firstElementChild!, el.firstElementChild!.nextElementSibling!].map(child => {
            const { x, y, width } = child.getBoundingClientRect()
            return { x, y, width }
          })
        )
        expect([h.x, h.y, h.width]).toEqual(baseline ?? [h.x, h.y, h.width])
        baseline = [h.x, h.y, h.width]
        if (width >= 1280) {
          const menu = (await page.locator('nav.section-menu').boundingBox())!
          expect(h.x - menu.x - menu.width).toBe(32)
          expect(width - h.x - h.width).toBeGreaterThanOrEqual(32)
          expect(width - h.x - h.width).toBeLessThanOrEqual(56)
          const url = new URL(page.url())
          if (url.pathname.endsWith('/queues') || url.searchParams.get('tab') === 'api-keys') {
            await expect(
              body.getByText(
                url.pathname.endsWith('/queues') ? 'receiver@example.test' : 'queue-layout-test',
                { exact: true }
              )
            ).toBeVisible()
            const table = (await body.getByRole('table').last().boundingBox())!
            expect(Math.abs(table.x - h.x)).toBeLessThanOrEqual(2)
            expect(Math.abs(table.width - h.width)).toBeLessThanOrEqual(4)
          }
        }
        expect([b.x, b.width]).toEqual([h.x, h.width])
        expect(await page.evaluate(() => document.documentElement.scrollWidth)).toBeLessThanOrEqual(
          width
        )
      }
    }
  })
}

test('a delegated account directory opens without signing in to a mailbox', async ({ page }) => {
  await page.setViewportSize({ width: 1280, height: 800 })
  await page.route('**/api/**', async route => {
    const path = new URL(route.request().url()).pathname
    if (path === '/api/auth/me') return route.fulfill({ status: 401 })
    if (path === '/api/management/session') return route.fulfill({ json: {
      id: 'delegate', username: 'regional', csrf_token: 'delegate-proof',
      scope: { kind: 'domains', domains: ['example.test'] },
    } })
    if (path === '/api/admin/accounts') return route.fulfill({ json: { items: [{
      active: true, address: 'reader@example.test', domain: 'example.test',
      display_name: 'Reader', quota_bytes: 1024, created_at: 1,
    }] } })
    return route.fulfill({ status: 404 })
  })
  await page.goto('/admin/accounts?delete=reader%40example.test')
  await expect(page.getByRole('button', { name: 'Reader', exact: true })).toBeVisible()
  await expect(page.getByRole('alertdialog')).toHaveCount(0)
  await expect(page.getByRole('button', { name: 'Delete', exact: true })).toHaveCount(0)
  await expect(page.getByRole('button', { name: 'Change', exact: true })).toHaveCount(0)
  await page.getByRole('button', { name: 'Add account' }).click()
  await page.getByLabel('Username', { exact: true }).fill('draft')
  await page.setViewportSize({ width: 390, height: 844 })
  await expect(page.getByLabel('Username', { exact: true })).toHaveValue('draft')
})
