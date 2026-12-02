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
              return new Set(Array.from(range.getClientRects(), (rect) => Math.round(rect.bottom))
                .filter((bottom) => bottom > 0)).size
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
    await expect.poll(() => page.locator('nav.section-menu').evaluate((menu) => {
      const bounds = menu.getBoundingClientRect()
      const active = menu.querySelector('[aria-selected="true"]')!.getBoundingClientRect()
      return active.left >= bounds.left - 1 && active.right <= bounds.right + 1 &&
        active.top >= bounds.top - 1 && active.bottom <= bounds.bottom + 1
    })).toBe(true)
  })
}
