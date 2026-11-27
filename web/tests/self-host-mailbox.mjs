import { readFileSync } from 'node:fs'
import { mkdir } from 'node:fs/promises'
import { join } from 'node:path'
import process from 'node:process'
import { chromium } from 'playwright'

const { address, host, password, pin, port, subject } = JSON.parse(readFileSync(0, 'utf8'))
const browser = await chromium.launch({
  args: [
    `--host-resolver-rules=MAP ${host} 127.0.0.1:${port}`,
    `--ignore-certificate-errors-spki-list=${pin}`,
    '--no-proxy-server',
  ],
})
const page = await browser.newPage({ locale: 'en-US' })
async function capture(name) {
  const directory = process.env.MAILRS_CHECK_SCREENSHOTS
  if (directory) {
    await mkdir(directory, { recursive: true })
    await page.screenshot({ path: join(directory, name + '.png') })
  }
}
try {
  page.setDefaultTimeout(15000)
  await page.goto(`https://${host}/login`)
  await page.locator('#login-email').fill(address)
  await page.locator('#login-password').fill(password)
  await page.locator('button[type="submit"]').click()
  await page.getByText('Delivery check', { exact: true }).first().click()
  await page.waitForURL((url) => url.pathname === '/mail')
  await page
    .locator('article')
    .getByText('Hello from the SMTP peer.', { exact: false })
    .first()
    .waitFor()
  await capture('web-mail-reading')
  await page.goto(`https://${host}/`)
  await page.locator('[aria-keyshortcuts="C"]').first().click()
  const to = page.getByPlaceholder('recipient@example.com')
  await to.fill('sender@sender.example.test')
  await to.press('Tab')
  await page.getByLabel('Subject', { exact: true }).fill(subject)
  await page.locator('textarea:visible').first().fill('Sent from the web inbox.')
  const response = page.waitForResponse(
    (res) => new URL(res.url()).pathname === '/api/mail/send' && res.request().method() === 'POST'
  )
  await page.getByRole('button', { exact: true, name: 'Send' }).click()
  const sent = await response
  if (!sent.ok()) throw new Error(`Web submission returned HTTP ${sent.status()}`)
} catch (error) {
  await capture('web-mail-failure')
  throw error
} finally {
  await browser.close()
}
