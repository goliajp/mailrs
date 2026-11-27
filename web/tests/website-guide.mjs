import assert from 'node:assert/strict'
import { test } from 'node:test'
import { chromium } from 'playwright'

const guides = [
  { file: 'guide.html', menu: 'Account setup topics', link: 'IMAP and SMTP', hash: '#mail-app' },
  { file: 'install.html', menu: 'Self-hosting topics', link: 'Backup and restore', hash: '#recovery' },
]

for (const { file, menu, link, hash } of guides) {
  test(`${menu} work with a keyboard on a narrow screen`, async () => {
    const browser = await chromium.launch()
    try {
      const page = await browser.newPage({ viewport: { width: 320, height: 640 } })
      await page.route('https://api.github.com/**', route => route.abort())
      const guide = new URL(`../../website/dist/${file}`, import.meta.url).href
      await page.goto(guide)
      await page.locator('summary').focus()
      await page.keyboard.press('Enter')
      const topics = page.getByRole('navigation', { name: menu })
      for (const topic of await topics.getByRole('link').all()) {
        const destination = await topic.getAttribute('href')
        assert.equal(await page.locator(destination + ' h2').count(), 1)
        assert.ok((await topic.boundingBox()).height >= 44)
      }
      await topics.getByRole('link', { name: link }).focus()
      await page.keyboard.press('Enter')
      assert.equal(page.url(), guide + hash)
      const heading = await page.locator(hash + ' h2').boundingBox()
      assert.ok(heading.y >= 0 && heading.y + heading.height <= 640)
      assert.ok(await page.evaluate(() => document.documentElement.scrollWidth <= innerWidth))
    } finally {
      await browser.close()
    }
  })
}
