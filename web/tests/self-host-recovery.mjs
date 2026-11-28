import { chromium } from 'playwright'
import { readFileSync } from 'node:fs'
import { mkdir } from 'node:fs/promises'
import { join } from 'node:path'

const { host, port, pin, link, address, password } = JSON.parse(readFileSync(0, 'utf8'))
const browser = await chromium.launch({
  args: [
    `--host-resolver-rules=MAP ${host} 127.0.0.1:${port}`,
    `--ignore-certificate-errors-spki-list=${pin}`,
    '--no-proxy-server',
  ],
})
const page = await browser.newPage({ locale: 'en-US' })
const authEvents = []
function recordAuth(request, state) {
  const path = new URL(request.url()).pathname
  if (request.method() === 'POST' && ['/api/auth/reset-password', '/api/auth/login'].includes(path)) {
    authEvents.push(`${path} ${state}`)
  }
}
page.on('request', (request) => recordAuth(request, 'started'))
page.on('response', (response) => recordAuth(response.request(), `HTTP ${response.status()}`))
page.on('requestfailed', (request) => recordAuth(request, 'network failure'))
let stage = 'open the recovery email link'
try {
  page.setDefaultTimeout(15000)
  await page.goto(link)
  stage = 'find the reset form'
  await page.locator('#reset-password').waitFor()
  await capture(page, 'reset-form')
  await page.locator('#reset-password').fill(password)
  await page.locator('#reset-confirm').fill(password)
  stage = 'submit the new password'
  await page.locator('button[type="submit"]').click()
  stage = 'read the successful password reset confirmation'
  await page.getByText('Password reset successfully.', { exact: false }).waitFor()
  await capture(page, 'reset-confirmation')
  await page.locator('a[href="/login"]').click()
  stage = 'sign in with the recovered account'
  await page.locator('#login-email').fill(address)
  await page.locator('#login-password').fill(password)
  await page.locator('button[type="submit"]').click()
  await page.getByText('Delivery check', { exact: true }).first().waitFor()
  await capture(page, 'recovered-inbox')
  console.log(
    'Opened the emailed HTTPS link, set a new password, signed in and saw the original inbox message.'
  )
} catch {
  await capture(page, 'recovery-failure')
  throw new Error(`Browser failed to ${stage}; ${authEvents.join(', ') || 'no authentication requests observed'}`)
} finally {
  await browser.close()
}

async function capture(page, name) {
  const directory = process.env.MAILRS_CHECK_SCREENSHOTS
  if (directory) {
    await mkdir(directory, { recursive: true })
    await page.screenshot({ path: join(directory, name + '.png') })
  }
}
