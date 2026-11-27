import assert from 'node:assert/strict'
import { test } from 'node:test'
import { chromium } from 'playwright'

const guide = new URL('../../website/dist/guide.html', import.meta.url).href

test('account setup topics work with a keyboard on a narrow screen', async () => {
  const browser = await chromium.launch()
  try {
    const page = await browser.newPage({ viewport: { width: 320, height: 640 } })
    await page.goto(guide)
    const summary = page.locator('summary')
    await summary.focus()
    await page.keyboard.press('Enter')
    const topics = page.getByRole('navigation', { name: 'Account setup topics' })
    for (const link of await topics.getByRole('link').all()) {
      const hash = await link.getAttribute('href')
      assert.equal(await page.locator(hash + ' h2').count(), 1)
      assert.ok((await link.boundingBox()).height >= 44)
    }
    const settings = topics.getByRole('link', { name: 'IMAP and SMTP' })
    await settings.focus()
    await page.keyboard.press('Enter')
    assert.equal(page.url(), guide + '#mail-app')
    const heading = await page.locator('#mail-app h2').boundingBox()
    assert.ok(heading.y >= 0 && heading.y + heading.height <= 640)
    assert.ok(await page.evaluate(() => document.documentElement.scrollWidth <= innerWidth))
  } finally {
    await browser.close()
  }
})
