import { readFileSync } from 'node:fs'
import { mkdir } from 'node:fs/promises'
import { join } from 'node:path'
import { chromium } from 'playwright'

const { host, port, pin, admin, password, address, choice, adminSession } = JSON.parse(readFileSync(0, 'utf8'))
const origin = 'https://' + host
const browser = await chromium.launch({
  args: [
    `--host-resolver-rules=MAP ${host} 127.0.0.1:${port}`,
    `--ignore-certificate-errors-spki-list=${pin}`,
    '--no-proxy-server',
  ],
})
try {
  const page = await browser.newPage({ locale: 'en-US' })
  page.setDefaultTimeout(15000)
  await page.goto(origin + '/login')
  await page.locator('#login-email').fill(admin)
  await page.locator('#login-password').fill(password)
  await page.locator('button[type="submit"]').click()
  await page.waitForURL((url) => url.pathname !== '/login')
  if (adminSession) await page.context().addCookies([adminSession])
  await page.goto(origin + '/admin/queues')
  const panel = page.getByRole('alert').filter({ hasText: address })
  const label = choice === 'send' ? 'Release and send' : 'Release and discard'
  await panel.getByRole('button', { name: label }).click()
  const dialog = page.getByRole('alertdialog')
  const buttons = dialog.getByRole('button', { name: label, exact: true })
  const response = page.waitForResponse(
    (r) => r.request().method() === 'POST' && new URL(r.url()).pathname.endsWith('/resume')
  )
  await buttons.click()
  let reply = await response
  if (reply.status() === 403 && (await reply.json()).error === 'confirm_required') {
    const field = page.locator('input[autocomplete="current-password"]')
    await field.fill(password)
    const retry = page.waitForResponse(
      (r) => r.request().method() === 'POST' && new URL(r.url()).pathname.endsWith('/resume')
    )
    await field.press('Enter')
    reply = await retry
  }
  if (!reply.ok()) throw new Error('Release failed with HTTP ' + reply.status())
  const result = await reply.json()
  const status = page.getByRole('status').filter({ hasText: 'Account released.' })
  await status.waitFor()
  const footer = page.getByRole('status', { name: 'System status', exact: true })
  if (/\b(?:web dev|api 0\.0\.0)\b/.test(await footer.innerText())) {
    throw new Error('The account status bar contains a development version placeholder')
  }
  if (process.env.MAILRS_CHECK_SCREENSHOTS) {
    await mkdir(process.env.MAILRS_CHECK_SCREENSHOTS, { recursive: true })
    await page.screenshot({
      path: join(process.env.MAILRS_CHECK_SCREENSHOTS, 'queue-' + choice + '.png'),
    })
  }
  process.stdout.write(JSON.stringify(result))
} finally {
  await browser.close()
}
