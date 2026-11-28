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
      await page.locator('summary').filter({ hasText: 'On this page' }).focus()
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

test('a JMAP user can find the session URL and the device password instructions', async () => {
  const browser = await chromium.launch()
  try {
    const page = await browser.newPage({ viewport: { width: 320, height: 640 } })
    await page.goto(new URL('../../website/dist/guide.html#jmap', import.meta.url).href)
    const section = page.locator('#jmap')
    const endpoint = section.getByText('https://mail.golia.ai/.well-known/jmap', { exact: true })
    assert.ok(await endpoint.isVisible())
    assert.ok(await page.evaluate(() => document.documentElement.scrollWidth <= innerWidth))
    await section.getByRole('link', { name: 'app password for this device' }).click()
    assert.equal(new URL(page.url()).hash, '#app-password')
    const heading = await page.getByRole('heading', { name: 'Get an app password' }).boundingBox()
    assert.ok(heading.y >= 0 && heading.y + heading.height <= 640)
  } finally {
    await browser.close()
  }
})

test('the hosted Apple Mail form submits only the full mailbox address', async () => {
  const browser = await chromium.launch()
  try {
    const page = await browser.newPage({ viewport: { width: 320, height: 640 } })
    const guide = new URL('../../website/dist/guide.html#apple-mail', import.meta.url).href
    const endpoint = 'https://mail.golia.ai/.well-known/apple-mobileconfig'
    await page.route(endpoint + '*', route => route.fulfill({ body: 'Profile response' }))
    await page.goto(guide)
    const manual = page.locator('#apple-mail').getByRole('link', { name: 'manual IMAP and SMTP settings' })
    assert.equal(await manual.getAttribute('href'), '#mail-app')
    assert.ok(await manual.evaluate(link =>
      Boolean(link.compareDocumentPosition(document.querySelector('.profile-download')) & Node.DOCUMENT_POSITION_FOLLOWING)))
    const address = page.getByLabel('Hosted mailbox address')
    await page.getByRole('button', { name: 'Download mail profile' }).click()
    assert.equal(page.url(), guide)
    assert.equal(await address.evaluate(input => input.validity.valueMissing), true)
    await address.fill('reader+travel@golia.jp')
    await address.press('Enter')
    await page.waitForURL(endpoint + '*')
    const url = new URL(page.url())
    assert.deepEqual([...url.searchParams], [['emailaddress', 'reader+travel@golia.jp']])
  } finally {
    await browser.close()
  }
})
