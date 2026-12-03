import { expect, test } from '@playwright/test'

// Switch pages inside the mounted console: fresh loads alone miss scroll offsets
// carried over from the previous list. Populated tables also exercise hidden
// action headers, whose positioning used to widen the entire page in WebKit.
for (const width of [390, 1024, 2160]) {
  test(`directory navigation keeps the title and list aligned at ${width}px`, async ({
    page,
  }, testInfo) => {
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
      'email-groups': [
        {
          id: 7,
          address: 'support@example.test',
          domain: 'example.test',
          name: '客户支持',
          description: '处理客户来信',
          shared: true,
        },
      ],
      groups: [
        { id: 8, name: '客服组', description: '处理客户来信', is_builtin: false, domain: null },
      ],
    }
    await page.addInitScript((auth) => {
      localStorage.setItem('mailrs_auth', JSON.stringify(auth))
      localStorage.setItem('mailrs_lang', 'zh')
    }, profile)
    await page.route('**/api/**', (route) => {
      const path = new URL(route.request().url()).pathname
      if (path === '/api/auth/me') return route.fulfill({ json: profile })
      if (path === '/api/management/session')
        return route.fulfill({
          json: {
            id: 'operator-id',
            scope: { kind: 'instance' },
            username: 'operator',
            csrf_token: 'test-management',
          },
        })
      if (path === '/api/conversations/unseen-count')
        return route.fulfill({ json: { count: 0, inbox: 0, np: 0 } })
      if (path === '/api/mail/templates') return route.fulfill({ json: [] })
      if (path === '/api/admin/email-groups/7/members')
        return route.fulfill({ json: { items: ['customer-support-team@example.test'] } })
      if (path === '/api/admin/groups/8/members')
        return route.fulfill({ json: { members: ['customer-support-team@example.test'] } })
      if (path === '/api/admin/permissions' || path === '/api/admin/groups/8/permissions')
        return route.fulfill({ json: { permissions: ['mail.read'] } })
      const name = path.split('/').at(-1) as keyof typeof lists
      return route.fulfill({ json: { items: lists[name] ?? [] } })
    })
    await page.goto('/admin/domains')
    let baseline: number[] | undefined
    for (const [path, title, value] of [
      ['domains', '域名', 'example.test'],
      ['accounts', '账号', profile.address],
      ['aliases', '别名', 'team@example.test'],
      ['email-groups', '邮件组', 'support@example.test'],
      ['groups', '权限组', '客服组'],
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
          for (const label of ['启用', '邮箱权限', '删除']) {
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
      if (path === 'groups' || path === 'email-groups') {
        await pane
          .getByRole('button', { name: path === 'groups' ? '管理' : '成员', exact: true })
          .click()
        const members = pane.getByRole('region', { name: '成员', exact: true })
        await expect(members.getByText('customer-support-team@example.test')).toBeInViewport({
          ratio: 1,
        })
        if (width >= 768)
          await expect(members.getByRole('button', { name: '添加成员' })).toBeDisabled()
      }
      await page.screenshot({ path: testInfo.outputPath(path + '.png') })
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
        return route.fulfill({
          json: {
            id: 'operator-id',
            scope: { kind: 'instance' },
            username: 'operator',
            csrf_token: 'test-management',
          },
        })
      if (path === '/api/admin/reports/pending') {
        const subject = 'long-subject-'.repeat(22)
        return route.fulfill({
          json: {
            items: [
              {
                subject,
                from: 'sender@example.test',
                sender_domain: 'example.test',
                reporter: profile.address,
                samples: [{ user: profile.address, subject, from: 'sender@example.test' }],
                outcome: {
                  at: 1780000000,
                  decided_at: 0,
                  grounds: [],
                  inboxes: 1,
                  message_id: 'message',
                  report_id: 'report',
                  state: 'waiting',
                  taken_back: 0,
                  thread_id: 'thread',
                  waits: ['no_ground'],
                },
              },
            ],
          },
        })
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
      const items =
        area === 'settings'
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
          expect(
            await sample.evaluate((el) => el.scrollWidth - el.clientWidth)
          ).toBeLessThanOrEqual(1)
        }
        // Lazy routes can replace a visible loading page between two separate measurements.
        const [h, b] = await region.evaluate((el) =>
          [el.firstElementChild!, el.firstElementChild!.nextElementSibling!].map((child) => {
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
  await page.route('**/api/**', async (route) => {
    const path = new URL(route.request().url()).pathname
    if (path === '/api/auth/me') return route.fulfill({ status: 401 })
    if (path === '/api/management/session')
      return route.fulfill({
        json: {
          id: 'delegate',
          username: 'regional',
          csrf_token: 'delegate-proof',
          scope: { kind: 'domains', domains: ['example.test'] },
        },
      })
    if (path === '/api/admin/accounts')
      return route.fulfill({
        json: {
          items: [
            {
              active: true,
              address: 'reader@example.test',
              domain: 'example.test',
              display_name: 'Reader',
              quota_bytes: 1024,
              created_at: 1,
            },
          ],
        },
      })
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

for (const { width, mailbox } of [
  { width: 390, mailbox: false },
  { width: 2160, mailbox: false },
  { width: 2160, mailbox: true },
]) {
  test(`populated Chinese overview keeps the 14-day report readable at ${width}px (mailbox ${mailbox})`, async ({
    page,
  }, testInfo) => {
    await page.setViewportSize({ width, height: 1200 })
    await page.emulateMedia({ colorScheme: 'dark' })
    const profile = {
      address: 'qa@example.test',
      display_name: 'QA',
      is_admin: true,
      is_super: true,
      permissions: ['*'],
      accessible_domains: ['example.test'],
    }
    await page.addInitScript(
      ({ mailbox, profile }) => {
        localStorage.setItem('mailrs_lang', 'zh')
        if (mailbox) localStorage.setItem('mailrs_auth', JSON.stringify(profile))
      },
      { mailbox, profile }
    )
    const counts = [68, 116, 132, 61, 75, 56, 112, 121, 115, 86, 56, 33, 36, 67]
    const days = counts.map((suppressed_policy, i) => {
      const day = new Date(Date.UTC(2026, 11, 3 - i)).toISOString().slice(0, 10).replaceAll('-', '')
      const totals = { sent: 0, failed: 0, suppressed_policy, suppressed_quiet: 0 }
      return { day, apns: totals, web: totals, unifiedpush: totals }
    })
    await page.route('**/api/**', (route) => {
      const path = new URL(route.request().url()).pathname
      const data: Record<string, unknown> = {
        '/api/management/session': {
          id: 'operator',
          username: 'operator',
          scope: { kind: 'instance' },
          csrf_token: 'fixture',
        },
        '/api/health': { kevy: true, version: '3.0.0-preview', uptime_secs: 594000 },
        '/api/admin/flow': {
          receiving: {
            active_connections: 12,
            connections: 7724,
            spooled: 715,
            uptime_secs: 594000,
          },
          spool_backlog: 0,
          outbound: { failed: 14, failed_recent: 0, queued: 0, retrying: 0, scheduled: 0 },
          mock: { bytes: 0, max_bytes: 2147483648, received: 5, stored: 0 },
        },
        '/api/admin/push-stats': { accounts: 22, days },
        '/api/admin/audit-log': {
          items: [
            {
              id: 1,
              timestamp: Date.now() / 1000 - 2100,
              actor: 'service@example.test',
              action: 'mail.send.agent_key',
              target: 'relay@example.test',
            },
          ],
        },
      }
      if (path === '/api/auth/me')
        return mailbox ? route.fulfill({ json: profile }) : route.fulfill({ status: 401, json: {} })
      if (path === '/api/conversations/unseen-count')
        return route.fulfill({ json: { count: 0, inbox: 0, np: 0 } })
      if (path === '/api/mail/templates') return route.fulfill({ json: [] })
      return path in data
        ? route.fulfill({ json: data[path] })
        : route.fulfill({ status: 503, json: { error: 'unavailable' } })
    })
    await page.goto('/admin/overview')
    const report = page.getByRole(width === 390 ? 'list' : 'table', {
      name: '推送通知，最近 14 天',
      exact: true,
    })
    if (width === 390) {
      await expect(report.locator(':scope > li')).toHaveCount(3)
    } else {
      await expect(report.getByRole('button')).toHaveCount(3)
      await expect(report.getByRole('cell', { name: '1,134', exact: true })).toHaveCount(3)
    }
    const incoming = await page.getByRole('region', { name: '收信', exact: true }).boundingBox()
    const outgoing = await page.getByRole('region', { name: '发信', exact: true }).boundingBox()
    if (width === 2160 && !mailbox) {
      const bounds = (await page.locator('nav.section-menu').boundingBox())!
      // The shared page pane has a 4px inset around the sidebar.
      expect(1200 - bounds.y - bounds.height).toBeGreaterThanOrEqual(0)
      expect(1200 - bounds.y - bounds.height).toBeLessThanOrEqual(4)
    }
    if (width === 2160) expect(outgoing!.y).toEqual(incoming!.y)
    else expect(outgoing!.y).toBeGreaterThan(incoming!.y)
    await expect(page.getByText('mail.send.agent_key')).toBeVisible()
    await page.screenshot({ path: testInfo.outputPath('overview.png') })
    if (width === 390) {
      await report.locator('summary').filter({ hasText: '浏览器（Web Push）' }).first().click()
      const days = report.getByRole('list', { name: '浏览器（Web Push）', exact: true })
      await expect(days.locator(':scope > li')).toHaveCount(14)
      await expect(
        report.getByText('1,134', { exact: true }).filter({ visible: true })
      ).toHaveCount(1)
      await days.locator('summary').filter({ hasText: '12-03' }).click()
      await expect(days.getByText('68', { exact: true })).toBeVisible()
      await expect(
        page.getByRole('region', { name: '最近的改动' }).getByText('mail.send.agent_key')
      ).toBeVisible()
      await page.getByText('mail.send.agent_key').click()
      await expect(page.getByText('relay@example.test')).toBeVisible()
      expect(await page.evaluate(() => document.documentElement.scrollWidth)).toBeLessThanOrEqual(
        width
      )
      await page.screenshot({ path: testInfo.outputPath('daily-detail.png') })
      return
    }
    await report.getByRole('button', { name: '浏览器（Web Push）' }).click()
    const detail = page.getByRole('table', { name: '浏览器（Web Push）', exact: true })
    await expect(detail.getByRole('rowheader')).toHaveCount(14)
    for (const cells of [report.getByRole('columnheader'), detail.getByRole('rowheader')]) {
      const wrapped = await cells.evaluateAll((items) =>
        items
          .filter((item) => {
            const range = document.createRange()
            range.selectNodeContents(item)
            return new Set(Array.from(range.getClientRects(), (r) => Math.round(r.top))).size > 1
          })
          .map((item) => item.textContent)
      )
      expect(wrapped).toEqual([])
    }
    expect(await page.evaluate(() => document.documentElement.scrollWidth)).toBeLessThanOrEqual(
      width
    )
    await page.screenshot({ path: testInfo.outputPath('daily-detail.png') })
  })
}

for (const width of [390, 2160]) {
  test(`populated Chinese queue exposes historical failure reasons at ${width}px`, async ({
    page,
  }, testInfo) => {
    await page.setViewportSize({ width, height: 900 })
    await page.emulateMedia({ colorScheme: 'dark' })
    await page.addInitScript(() => localStorage.setItem('mailrs_lang', 'zh'))
    const reason =
      'connect: failed to look up address information for destination.example.test: temporary failure in name resolution'
    const items = Array.from({ length: 14 }, (_, i) => ({
      id: 348 + i,
      sender: '',
      recipient: '',
      status: 'failed',
      failed_at: 1792871464 - i * 86400,
      last_error: i % 2 ? 'malformed envelope' : reason,
    }))
    await page.route('**/api/**', (route) => {
      const path = new URL(route.request().url()).pathname
      if (path === '/api/management/session')
        return route.fulfill({
          json: {
            id: 'operator',
            username: 'operator',
            scope: { kind: 'instance' },
            csrf_token: 'fixture',
          },
        })
      if (path === '/api/auth/me') return route.fulfill({ status: 401, json: {} })
      if (path === '/api/admin/queues') return route.fulfill({ json: { items } })
      return route.fulfill({ json: { items: [] } })
    })
    await page.goto('/admin/queues')
    if (width < 768) {
      const list = page.getByRole('list', { name: '外发队列' })
      await expect(list.getByRole('listitem')).toHaveCount(14)
      await expect(list.getByText(reason, { exact: true }).first()).toBeInViewport({ ratio: 1 })
      await list.getByText('#348', { exact: true }).click()
      await expect(list.getByText('失败时间').first()).toBeVisible()
    } else {
      const table = page.getByRole('table', { name: '外发队列' })
      await expect(table.getByRole('row')).toHaveCount(15)
      await expect(table.getByRole('columnheader')).toHaveCount(4)
      await expect(table.getByRole('rowheader', { name: '#348' })).toBeVisible()
      await expect(table.getByText(reason, { exact: true }).first()).toBeInViewport({ ratio: 1 })
    }
    expect(await page.evaluate(() => document.documentElement.scrollWidth)).toBeLessThanOrEqual(
      width
    )
    await page.screenshot({ path: testInfo.outputPath('queue.png') })
  })
}

for (const width of [390, 2160]) {
  test(`populated Chinese DMARC sources and reports at ${width}px`, async ({ page }, testInfo) => {
    await page.setViewportSize({ width, height: 1000 })
    await page.emulateMedia({ colorScheme: 'dark' })
    await page.addInitScript(() => localStorage.setItem('mailrs_lang', 'zh'))
    const ip = '2001:db8:abcd:1234:5678:9999:aaaa:bbbb'
    await page.route('**/api/**', (route) => {
      const url = new URL(route.request().url())
      if (url.pathname === '/api/management/session')
        return route.fulfill({
          json: {
            id: 'operator',
            username: 'operator',
            scope: { kind: 'instance' },
            csrf_token: 'fixture',
          },
        })
      if (url.pathname === '/api/auth/me') return route.fulfill({ status: 401, json: {} })
      if (url.pathname === '/api/admin/dmarc/sources') {
        const total = url.searchParams.get('days') === '7' ? 20 : 40
        return route.fulfill({
          json: {
            items: [{ source_ip: ip, passing: 20, total, domains: ['reports.example.test'] }],
            total,
            passing: 20,
            reports: 1,
          },
        })
      }
      if (url.pathname === '/api/admin/dmarc/reports')
        return route.fulfill({
          json: {
            items: [
              {
                sid: 'example!1',
                org_name: 'reporter.example.test',
                email: 'dmarc@example.test',
                policy_domain: 'reports.example.test',
                p: 'reject',
                rows: 1,
                begin: 1792108800,
                end: 1792195199,
                total: 40,
                passing: 20,
              },
            ],
          },
        })
      return route.fulfill({ json: { items: [] } })
    })
    await page.goto('/admin/dmarc')
    const kind = width < 768 ? 'list' : 'table'
    const sources = page.getByRole(kind, { name: '发信来源' })
    const reports = page.getByRole(kind, { name: 'DMARC 报告' })
    await expect(sources.getByText(ip)).toBeInViewport({ ratio: 1 })
    await page.getByRole('button', { name: '7 天' }).click()
    await expect(sources.getByText('100.0%')).toBeVisible()
    if (width < 768) {
      await sources.getByText(ip).click()
      await reports.getByText('reporter.example.test').click()
    }
    await expect(reports.getByText('reject')).toBeVisible()
    await expect(sources.getByText('reports.example.test')).toBeVisible()
    expect(await page.evaluate(() => document.documentElement.scrollWidth)).toBeLessThanOrEqual(
      width
    )
    await page.screenshot({ path: testInfo.outputPath('dmarc.png') })
  })
}

for (const width of [390, 2160]) {
  test(`populated Chinese mock storage settings at ${width}px`, async ({ page }, testInfo) => {
    await page.setViewportSize({ width, height: 1100 })
    await page.emulateMedia({ colorScheme: 'dark' })
    await page.addInitScript(() => localStorage.setItem('mailrs_lang', 'zh'))
    const settings = {
      create: 'all-users',
      enabled: true,
      max_messages: 500,
      max_namespaces_per_user: 10,
      max_total_mb: 2048,
      retention_days: 3,
    }
    await page.route('**/api/**', (route) => {
      const path = new URL(route.request().url()).pathname
      if (path === '/api/management/session')
        return route.fulfill({
          json: {
            id: 'operator',
            username: 'operator',
            scope: { kind: 'instance' },
            csrf_token: 'fixture',
          },
        })
      if (path === '/api/auth/me') return route.fulfill({ status: 401, json: {} })
      if (path === '/api/admin/mock/settings' && route.request().method() === 'PUT') {
        expect(route.request().headers()['x-mailrs-admin-csrf']).toBe('fixture')
        Object.assign(settings, route.request().postDataJSON())
        return route.fulfill({ json: settings })
      }
      if (path === '/api/admin/mock')
        return route.fulfill({
          json: {
            domain: 'mock.example.test',
            settings,
            usage: {
              bytes: 877,
              dropped: 3,
              namespaces: 2,
              owners: 2,
              received: 12,
              rejected_unknown_ns: 4,
            },
          },
        })
      return route.fulfill({ json: { items: [] } })
    })
    await page.goto('/admin/mock')
    const days = page.getByLabel('邮件保留天数')
    const save = page.getByRole('button', { name: '保存设置' })
    await expect(days).toHaveValue('3')
    await days.fill('7')
    await save.click()
    await expect.poll(() => settings.retention_days).toBe(7)
    await expect(save).toBeDisabled()
    await expect(page.getByText('mock.example.test')).toBeVisible()
    expect(await page.evaluate(() => document.documentElement.scrollWidth)).toBeLessThanOrEqual(
      width
    )
    await page.evaluate(
      () => document.activeElement instanceof HTMLElement && document.activeElement.blur()
    )
    await page.screenshot({ path: testInfo.outputPath('mock.png'), fullPage: true })
  })
}

for (const width of [390, 2160]) {
  test(`instance administrator creates an email group without a mailbox at ${width}px`, async ({
    page,
  }, testInfo) => {
    await page.setViewportSize({ width, height: 950 })
    await page.addInitScript(() => localStorage.setItem('mailrs_lang', 'zh'))
    const groups: object[] = []
    await page.route('**/api/**', (route) => {
      const req = route.request()
      const path = new URL(req.url()).pathname
      if (path === '/api/auth/me') return route.fulfill({ status: 401, json: {} })
      if (path === '/api/management/session')
        return route.fulfill({
          json: {
            id: 'operator',
            username: 'operator',
            scope: { kind: 'instance' },
            csrf_token: 'proof',
          },
        })
      if (path === '/api/admin/domains')
        return route.fulfill({ json: { items: [{ name: 'example.test', created_at: 1 }] } })
      if (path === '/api/admin/email-groups') {
        if (req.method() === 'POST') {
          expect(req.headers()['x-mailrs-admin-csrf']).toBe('proof')
          expect(req.postDataJSON()).toEqual({
            address: 'support@example.test',
            domain: 'example.test',
            name: '客户支持',
            description: '',
          })
          const group = { id: 7, created_at: 1, ...req.postDataJSON() }
          groups.push(group)
          return route.fulfill({ json: group })
        }
        return route.fulfill({ json: { items: groups } })
      }
      return route.fulfill({ json: { items: [] } })
    })
    await page.goto('/admin/email-groups')
    await page.getByRole('button', { name: '添加邮件组' }).click()
    await page.getByLabel('邮箱地址', { exact: true }).fill('support@example.test')
    await page.getByRole('combobox').selectOption('example.test')
    await page.getByLabel('组名', { exact: true }).fill('客户支持')
    expect(await page.evaluate(() => document.documentElement.scrollWidth)).toBeLessThanOrEqual(
      width
    )
    await expect(page.getByRole('table')).toHaveCount(0)
    const selectBox = await page.getByRole('combobox').boundingBox()
    const inputBox = await page.getByLabel('邮箱地址', { exact: true }).boundingBox()
    expect(selectBox!.height).toBeCloseTo(inputBox!.height, 0)
    await page.screenshot({ path: testInfo.outputPath('email-group-form.png') })
    await page.getByLabel('组名', { exact: true }).press('Enter')
    await expect(page.getByText('support@example.test', { exact: true })).toBeVisible()
    await expect(page.getByRole('button', { name: '添加邮件组' })).toBeVisible()
  })
}

for (const width of [390, 2160]) {
  test(`instance administrator creates a permission group without a mailbox at ${width}px`, async ({
    page,
  }, testInfo) => {
    await page.setViewportSize({ width, height: 950 })
    await page.addInitScript(() => localStorage.setItem('mailrs_lang', 'zh'))
    const groups = [{ id: 3, name: '旧权限组', description: '', is_builtin: false }]
    let permissions = ['admin.accounts']
    await page.route('**/api/**', (route) => {
      const request = route.request()
      const path = new URL(request.url()).pathname
      if (path === '/api/auth/me') return route.fulfill({ status: 401, json: {} })
      if (path === '/api/management/session')
        return route.fulfill({
          json: {
            id: 'operator',
            username: 'operator',
            scope: { kind: 'instance' },
            csrf_token: 'proof',
          },
        })
      if (request.method() !== 'GET') expect(request.headers()['x-mailrs-admin-csrf']).toBe('proof')
      if (path === '/api/admin/groups') {
        if (request.method() === 'POST') {
          expect(request.postDataJSON()).toEqual({ name: '支持团队', description: '' })
          const group = { ...request.postDataJSON(), id: 4, is_builtin: false }
          groups.push(group)
          return route.fulfill({ json: group })
        }
        return route.fulfill({ json: { items: groups } })
      }
      if (path === '/api/admin/groups/3/permissions') {
        if (request.method() === 'PUT') {
          permissions = request.postDataJSON().permissions
          return route.fulfill({ status: 204 })
        }
        return route.fulfill({ json: { permissions } })
      }
      if (path === '/api/admin/permissions')
        return route.fulfill({ json: { permissions: ['mail.read', 'mail.send'] } })
      if (path === '/api/admin/groups/3/members') return route.fulfill({ json: { members: [] } })
      return route.fulfill({ json: { items: [] } })
    })
    await page.goto('/admin/groups')
    await page.getByRole('button', { name: '添加权限组' }).click()
    await page.getByLabel('组名', { exact: true }).fill('支持团队')
    expect(await page.evaluate(() => document.documentElement.scrollWidth)).toBeLessThanOrEqual(
      width
    )
    await page.screenshot({ path: testInfo.outputPath('permission-group-form.png') })
    await page.getByLabel('组名', { exact: true }).press('Enter')
    await expect(page.getByText('支持团队', { exact: true })).toBeVisible()
    await page
      .getByRole('row')
      .filter({ hasText: '旧权限组' })
      .getByRole('button', { name: '管理' })
      .click()
    await expect(page.getByRole('button', { name: '添加成员' })).toHaveCount(0)
    const legacyGrant = page.getByLabel('admin.accounts', { exact: true })
    await expect(legacyGrant).toBeChecked()
    await legacyGrant.click()
    await expect(page.getByRole('button', { name: '添加成员' })).toBeVisible()
    await expect(page.getByLabel('admin.accounts', { exact: true })).toHaveCount(0)
  })
}

for (const width of [390, 2160]) {
  test(`mailbox access controls persist an explicit decision at ${width}px`, async ({
    page,
  }, testInfo) => {
    await page.setViewportSize({ width, height: 950 })
    await page.addInitScript(() => localStorage.setItem('mailrs_lang', 'zh'))
    const address = 'staff@example.test'
    let revision = 'initial'
    let overrides: { permission: string; granted: boolean }[] = []
    await page.route('**/api/**', (route) => {
      const req = route.request()
      const path = decodeURIComponent(new URL(req.url()).pathname)
      if (path === '/api/auth/me') return route.fulfill({ status: 401, json: {} })
      if (path === '/api/management/session')
        return route.fulfill({
          json: {
            id: 'operator',
            username: 'operator',
            scope: { kind: 'instance' },
            csrf_token: 'proof',
          },
        })
      if (path === '/api/admin/accounts')
        return route.fulfill({
          json: {
            items: [
              {
                active: true,
                address,
                domain: 'example.test',
                display_name: 'Staff',
                quota_bytes: 1024,
              },
            ],
          },
        })
      if (path.endsWith('/groups')) return route.fulfill({ json: { groups: [] } })
      if (path.endsWith('/overrides')) {
        if (req.method() === 'PUT') {
          expect(req.headers()['x-mailrs-admin-csrf']).toBe('proof')
          if (req.postDataJSON().revision !== revision)
            return route.fulfill({ status: 409, json: {} })
          expect(req.postDataJSON()).toEqual({
            revision: 'initial',
            overrides: [{ permission: 'mail.send', granted: false }],
          })
          revision = 'changed'
          overrides = req.postDataJSON().overrides
          return route.fulfill({ status: 204 })
        }
        return route.fulfill({
          json: { overrides, revision },
        })
      }
      return route.fulfill({ json: { items: [] } })
    })
    await page.goto('/admin/accounts')
    if (width === 390) await page.locator('summary').filter({ hasText: address }).click()
    await page.getByRole('button', { name: '邮箱权限' }).click()
    const send = page.getByRole('combobox', { name: '发送邮件', exact: true })
    const save = page.getByRole('button', { name: '保存', exact: true })
    await expect(send).toHaveValue('default')
    await expect(save).toBeDisabled()
    await send.selectOption('deny')
    await save.click()
    await expect(save).toBeDisabled()
    await expect(send).toHaveValue('deny')
    await expect(page.getByRole('combobox', { name: '读取邮件', exact: true })).toHaveValue(
      'default'
    )
    expect(await page.evaluate(() => document.documentElement.scrollWidth)).toBeLessThanOrEqual(
      width
    )
    await page.screenshot({ path: testInfo.outputPath('mailbox-access.png') })
    await send.selectOption('allow')
    revision = 'another-operator'
    overrides = [{ permission: 'mail.read', granted: false }]
    await save.click()
    const alert = page.getByRole('alert').filter({ hasText: '此邮箱或权限已变更' })
    await expect(alert).toBeVisible()
    await expect(save).toBeDisabled()
    await alert.getByRole('button', { name: '刷新' }).click()
    await expect(alert).toHaveCount(0)
    await expect(send).toHaveValue('default')
    await expect(page.getByRole('combobox', { name: '读取邮件', exact: true })).toHaveValue('deny')
  })
}

test('audit thread requires a reason and discards the body after revocation', async ({ page }) => {
  const grantId = '79deaff1-c528-46f8-ac62-45eec7cb02bf'
  const rawId = 'bf43e7dc-2536-40f6-a185-0c943ea72946'
  let rawRevoked = false
  const address = 'staff@example.test'
  let opened = 0
  let revoked = false
  await page.addInitScript(() => localStorage.setItem('mailrs_lang', 'zh'))
  await page.route('**/api/**', (route) => {
    const req = route.request()
    const path = new URL(req.url()).pathname
    if (path === '/api/auth/me') return route.fulfill({ status: 401, json: {} })
    if (path === '/api/management/session')
      return route.fulfill({
        json: {
          id: 'operator',
          username: 'operator',
          scope: { kind: 'instance' },
          csrf_token: 'proof',
        },
      })
    if (path === '/api/management/audit-access') {
      const raw = req.postDataJSON().resource.raw === 17
      expect(req.postDataJSON()).toEqual({
        user: address,
        reason: '投递调查',
        resource: raw ? { raw: 17 } : { thread: 'incident' },
      })
      expect(req.headers()['x-mailrs-admin-csrf']).toBe('proof')
      return route.fulfill({
        status: 201,
        json: {
          id: raw ? rawId : grantId,
          reason: '投递调查',
          expires_at: Math.floor(Date.now() / 1000) + 300,
        },
      })
    }
    if (path === '/api/management/audit-access/' + grantId) {
      expect(req.method()).toBe('DELETE')
      revoked = true
      return route.fulfill({ status: 204 })
    }
    if (path === '/api/admin/audit/messages/17/raw') {
      expect(req.headers()['x-mailrs-audit-grant']).toBe(rawId)
      return route.fulfill({ contentType: 'message/rfc822', body: 'Subject: Support\r\n\r\nTest' })
    }
    if (path === '/api/management/audit-access/' + rawId) {
      expect(req.method()).toBe('DELETE')
      rawRevoked = true
      return route.fulfill({ status: 204 })
    }
    if (path.endsWith('/incident/messages')) {
      expect(req.headers()['x-mailrs-audit-grant']).toBe(grantId)
      opened++
      return route.fulfill({
        json: {
          items: [
            {
              subject: 'Support',
              sender: 'sender@example.test',
              uid: 17,
              text_body: '只在授权期间显示',
              html_body: null,
              internal_date: 1786000000,
              recipients: address,
              risk_score: 0,
              attachments: [],
            },
          ],
        },
      })
    }
    return route.fulfill({ json: { items: [] } })
  })
  await page.goto('/admin/mail-audit?address=staff%40example.test&thread=incident')
  await page.getByRole('textbox', { name: '访问原因' }).fill('投递调查')
  expect(opened).toBe(0)
  await page.getByRole('button', { name: '授权查看此会话五分钟' }).click()
  await expect(page.getByText('只在授权期间显示')).toBeVisible()
  const download = page.waitForEvent('download')
  await page.getByRole('button', { name: '下载 .eml' }).click()
  expect((await download).suggestedFilename()).toBe('Support.eml')
  await expect.poll(() => rawRevoked).toBe(true)
  await page.getByRole('button', { name: '结束授权' }).click()
  await expect(page.getByRole('textbox', { name: '访问原因' })).toBeVisible()
  await expect(page.getByText('只在授权期间显示')).toHaveCount(0)
  expect(revoked).toBe(true)
})

test('ownership handoff uses the selected administrator and requires the recipient proof', async ({
  page,
}) => {
  const admin = (id: string) => ({ id, username: id, scope: { kind: 'instance' }, revision: 1 })
  let viewer = 'first'
  let pending = false
  let accepted = false
  const privateProof = 'c'.repeat(64)
  await page.addInitScript(() => localStorage.setItem('mailrs_lang', 'zh'))
  await page.route('**/api/**', async (route) => {
    const req = route.request()
    const path = new URL(req.url()).pathname
    if (path === '/api/management/session')
      return route.fulfill({ json: { ...admin(viewer), csrf_token: 'proof-for-session' } })
    if (path === '/api/management/administrators')
      return route.fulfill({ json: { items: ['first', 'second'].map(admin) } })
    if (path === '/api/management/ownership' && req.method() === 'GET')
      return route.fulfill({
        json: {
          viewer_id: viewer,
          revision: 0,
          owner: admin('first'),
          generation: pending ? 'new-kit' : null,
          offer: pending
            ? {
                id: 'transfer',
                from_id: 'first',
                to_id: 'second',
                to_username: 'second',
                expires_at: 2000000000,
              }
            : null,
        },
      })
    if (path.startsWith('/api/management/ownership') && req.method() === 'POST') {
      expect(req.headers()['x-mailrs-admin-csrf']).toBe('proof-for-session')
      if (path.endsWith('/accept')) {
        expect(req.postDataJSON()).toEqual({ proof: privateProof })
        accepted = true
      } else {
        expect(req.postDataJSON()).toEqual({ target_id: 'second', username: 'second', revision: 0 })
        pending = true
      }
      return route.fulfill({ status: 204 })
    }
    return route.fulfill({ json: { items: [] } })
  })
  await page.goto('/admin/administrators')
  await page.getByLabel('接收管理员').selectOption('second')
  await page.getByRole('button', { name: '发起所有权移交' }).click()
  await expect(page.getByRole('button', { name: '取消交接' })).toBeVisible()
  await expect(page.getByLabel('交接凭证')).toHaveCount(0)
  viewer = 'second'
  await page.reload()
  const accept = page.getByRole('button', { name: '接受所有权并重新登录' })
  await expect(accept).toBeDisabled()
  await page.getByLabel('交接凭证').fill(privateProof)
  await accept.click()
  await expect.poll(() => accepted).toBe(true)
})
