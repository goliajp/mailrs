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
      const destination = topics.getByRole('link', { name: link, exact: true })
      await destination.focus()
      assert.ok(await destination.evaluate(element => element === document.activeElement))
      await Promise.all([
        page.waitForURL(guide + hash),
        page.keyboard.press('Enter'),
      ])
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
    await section.getByRole('link', { name: 'verify the JMAP sign-in endpoint' }).click()
    assert.ok(page.url().endsWith('/install.html#jmap'))
    const instructions = page.locator('#jmap')
    assert.match(await instructions.locator('pre').innerText(), /--jmap/)
    assert.ok(await instructions.getByText(/HTTP 401 with a Basic authentication challenge/).isVisible())
    await instructions.getByRole('link', { name: 'JMAP app setup instructions' }).click()
    assert.ok(page.url().endsWith('/guide.html#jmap'))
    await section.getByRole('link', { name: 'app password for this device' }).click()
    assert.equal(new URL(page.url()).hash, '#app-password')
    const heading = await page.getByRole('heading', { name: 'Get an app password' }).boundingBox()
    assert.ok(heading.y >= 0 && heading.y + heading.height <= 640)
  } finally {
    await browser.close()
  }
})

test('Apple Mail setup leads to device credentials and verified manual settings', async () => {
  const browser = await chromium.launch()
  try {
    const page = await browser.newPage({ viewport: { width: 320, height: 640 } })
    const guide = new URL('../../website/dist/guide.html#apple-mail', import.meta.url).href
    const section = page.locator('#apple-mail')
    for (const [name, hash] of [['app password', '#app-password'], ['manual IMAP and SMTP settings', '#mail-connection-settings']]) {
      await page.goto(guide)
      assert.equal(await section.getByText('mail.golia.ai', { exact: true }).count(), 1)
      await section.getByRole('link', { name, exact: true }).click()
      assert.equal(new URL(page.url()).hash, hash)
      if (hash === '#mail-connection-settings') {
        const table = page.getByRole('table', { name: 'Mail connection settings' })
        for (const [service, port, encryption] of [
          ['Incoming IMAP', '993', 'SSL/TLS'],
          ['Outgoing SMTP', '465', 'SSL/TLS'],
          ['SMTP alternative', '587', 'STARTTLS'],
        ]) {
          const row = table.getByRole('row').filter({ has: page.getByRole('rowheader', { name: service, exact: true }) })
          assert.deepEqual(await row.getByRole('cell').allTextContents(), [port, encryption])
        }
        const bounds = await table.boundingBox()
        assert.ok(bounds.y >= 0 && bounds.y + bounds.height <= 640)
      } else {
        const hosted = page.getByRole('link', { name: 'webmail Security settings' })
        assert.equal(await hosted.getAttribute('href'), 'https://mail.golia.ai/settings?tab=security')
        assert.ok(await page.getByText('For a self-hosted mailbox, sign in on your own server', { exact: false }).isVisible())
      }
    }
  } finally {
    await browser.close()
  }
})

test('manual calendar and contact setup links to device credentials and server checks', async () => {
  const browser = await chromium.launch()
  try {
    const page = await browser.newPage({ viewport: { width: 320, height: 640 } })
    const guide = new URL('../../website/dist/guide.html#dav', import.meta.url).href
    const section = page.locator('#dav')
    await page.goto(guide)
    assert.ok(await section.getByText('https://mail.golia.ai/dav/', { exact: true }).isVisible())
    assert.ok(await page.evaluate(() => document.documentElement.scrollWidth <= innerWidth))
    await section.getByRole('link', { name: 'app password for this device' }).click()
    assert.equal(new URL(page.url()).hash, '#app-password')
    await page.goBack()
    await section.getByRole('link', { name: 'check calendar and contact discovery' }).click()
    assert.ok(page.url().endsWith('/install.html#dav'))
    assert.ok(await page.locator('#dav h2').isVisible())
  } finally {
    await browser.close()
  }
})
