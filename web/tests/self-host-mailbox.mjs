import { readFileSync } from 'node:fs'
import { mkdir } from 'node:fs/promises'
import { join } from 'node:path'
import process from 'node:process'
import { chromium } from 'playwright'
import { checkRestoredDraft } from './self-host-draft.mjs'

const { address, draftFields, expectedVersion, host, operator, parentId, password, pin, port, subject } = JSON.parse(
  readFileSync(0, 'utf8')
)
const browser = await chromium.launch({
  args: [
    `--host-resolver-rules=MAP ${host} 127.0.0.1:${port}`,
    `--ignore-certificate-errors-spki-list=${pin}`,
    '--no-proxy-server',
  ],
})
const page = await browser.newPage({ locale: 'en-US' })
async function capture(name, target = page) {
  const directory = process.env.MAILRS_CHECK_SCREENSHOTS
  if (directory) {
    await mkdir(directory, { recursive: true })
    await target.screenshot({ path: join(directory, name + '.png') })
  }
}
async function send(action) {
  const [response] = await Promise.all([
    page.waitForResponse(
      (res) => new URL(res.url()).pathname === '/api/mail/send' && res.request().method() === 'POST'
    ),
    action(),
  ])
  if (!response.ok()) throw new Error(`Web submission returned HTTP ${response.status()}`)
  return response.json()
}
try {
  page.setDefaultTimeout(15000)
  await page.goto(`https://${host}/login`)
  await page.locator('#login-email').fill(address)
  await page.locator('#login-password').fill(password)
  const [login] = await Promise.all([
    page.waitForResponse((response) => response.request().method() === 'POST' &&
      new URL(response.url()).pathname === '/api/auth/login'),
    page.locator('button[type="submit"]').click(),
  ])
  if (!login.ok()) throw new Error(`Restored mailbox sign-in returned HTTP ${login.status()}`)
  const account = await login.json()
  if (account.address !== address) throw new Error('Sign-in did not return the restored mailbox address')
  const [thread] = await Promise.all([
    page.waitForResponse(async (response) => {
      if (response.request().method() !== 'GET' || !response.ok() ||
          !/^\/api\/conversations\/[^/]+$/.test(new URL(response.url()).pathname)) return false
      const body = await response.json()
      const messages = Array.isArray(body) ? body : body.messages ?? body.items
      return messages?.some((m) => m.message_id?.replace(/^<|>$/g, '') === parentId.replace(/^<|>$/g, ''))
    }, { timeout: 60000 }),
    (async () => {
      await page.locator('a[href="/mail"]:visible').first().click()
      await page.waitForURL((url) => url.pathname === '/mail')
      await page.getByPlaceholder('Search mail').fill('Delivery check')
      await page.getByRole('button', { name: 'sender: Delivery check', exact: true }).click()
    })(),
  ])
  const body = await thread.json()
  const messages = Array.isArray(body) ? body : body.messages ?? body.items
  const selected = messages.filter((m) => m.message_id?.replace(/^<|>$/g, '') === parentId.replace(/^<|>$/g, ''))
  if (selected.length !== 1) throw new Error('Expected one original message in the conversation')
  const row = page.locator('#msg-' + selected[0].uid)
  await row.waitFor()
  if (await row.getAttribute('aria-expanded') === 'false') await row.click()
  const original = page.locator('article#msg-' + selected[0].uid)
  await original.getByText('sender@sender.example.test', { exact: true }).first().waitFor()
  await page.getByText('to sender@sender.example.test', { exact: true }).waitFor()
  await capture('web-mail-reading')
  await original.getByRole('button', { name: 'Reply', exact: true }).click()
  const reply = page.locator('textarea:visible').first()
  await reply.fill('Reply from the restored inbox.')
  const { message_id: replyId } = await send(() => reply.press('ControlOrMeta+Enter'))
  if (!replyId) throw new Error('The submitted reply has no Message-ID')
  await page.goto(`https://${host}/`)
  await page.locator('[aria-keyshortcuts="C"]').first().click()
  const to = page.getByPlaceholder('recipient@example.com')
  await to.fill('sender@sender.example.test')
  await to.press('Tab')
  await page.getByLabel('Subject', { exact: true }).fill(subject)
  await page.locator('textarea:visible').first().fill('Sent from the web inbox.')
  await send(() => page.getByRole('button', { exact: true, name: 'Send' }).click())
  if (draftFields) {
    await page.goto(`https://${host}/mail`)
    await checkRestoredDraft(page, draftFields)
    await capture('web-restored-draft')
  }
  if (expectedVersion) {
    await page.goto(`https://${host}/protocol`)
    await page.waitForURL((url) => url.pathname === '/mail')
  }
  if (expectedVersion && operator) {
    const admin = await browser.newPage({ locale: 'en-US' })
    await admin.goto(`https://${host}/login`)
    await admin.locator('#login-email').fill(operator.address)
    await admin.locator('#login-password').fill(operator.password)
    await admin.locator('button[type="submit"]').click()
    await admin.waitForURL((url) => url.pathname !== '/login')
    await admin.goto(`https://${host}/protocol`)
    for (const label of ['web-version', 'api-version']) {
      const version = await admin.getByTestId(label).innerText()
      if (version !== expectedVersion) {
        throw new Error(`${label}: expected ${expectedVersion}, found ${version}`)
      }
    }
    await admin.getByRole('heading', { name: 'SMTP Live Monitor' }).waitFor()
    await admin.locator('main').getByText('connected', { exact: true }).waitFor()
    await capture('web-release-versions', admin)
    await admin.close()
  }
  process.stdout.write(JSON.stringify({ replyId }))
} catch (error) {
  await capture('web-mail-failure')
  throw error
} finally {
  await browser.close()
}
