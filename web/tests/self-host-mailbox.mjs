import { readFileSync } from 'node:fs'
import { mkdir } from 'node:fs/promises'
import { join } from 'node:path'
import process from 'node:process'
import { chromium } from 'playwright'
import { checkRestoredDraft } from './self-host-draft.mjs'

const { address, draftFields, expectedVersion, host, operator, password, pin, port, subject } = JSON.parse(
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
async function send(label, action) {
  const started = Date.now()
  const events = []
  const record = (request, state) => {
    const path = new URL(request.url()).pathname
    if (['/api/mail/drafts', '/api/mail/send', '/api/mail/send-multipart'].includes(path)) {
      events.push(`${Date.now() - started}ms ${request.method()} ${path} ${state}`)
    }
  }
  const sent = (request) => record(request, 'started')
  const answered = (response) => record(response.request(), response.status())
  const failed = (request) => {
    const reason = request.failure()?.errorText.match(/net::ERR_[A-Z0-9_]+/)?.[0]
    record(request, reason ?? 'network failure')
  }
  page.on('request', sent).on('response', answered).on('requestfailed', failed)
  try {
    const [response] = await Promise.all([
      page.waitForResponse(
        (res) => new URL(res.url()).pathname === '/api/mail/send' && res.request().method() === 'POST'
      ),
      action(),
    ])
    if (!response.ok()) throw new Error(`HTTP ${response.status()}`)
    return await response.json()
  } catch (error) {
    throw new Error(`${label}: ${events.join(', ') || 'no draft or submission requests observed'}`, { cause: error })
  } finally {
    page.off('request', sent).off('response', answered).off('requestfailed', failed)
  }
}
async function signIn(target, mailbox, secret, entry = '/login') {
  await target.goto(`https://${host}${entry}`)
  await target.locator('#login-email').fill(mailbox)
  await target.locator('#login-password').fill(secret)
  const isLogin = request => request.method() === 'POST' &&
    new URL(request.url()).pathname === '/api/auth/login'
  // A failed transport produces a requestfailed event and no response.
  // Keep the timeout for a stalled server or a form that never submitted.
  let networkFailure
  const recordFailure = request => {
    if (isLogin(request)) {
      networkFailure = request.failure()?.errorText.match(/net::ERR_[A-Z0-9_]+/)?.[0] ?? 'network failure'
    }
  }
  target.on('requestfailed', recordFailure)
  let login
  try {
    const [response] = await Promise.all([
      target.waitForResponse(response => isLogin(response.request())),
      target.locator('button[type="submit"]').click(),
    ])
    login = response
  } catch (error) {
    if (networkFailure) throw new Error(`Sign-in failed before an HTTP response: ${networkFailure}`)
    throw error
  } finally {
    target.off('requestfailed', recordFailure)
  }
  if (!login.ok()) throw new Error(`Sign-in for ${mailbox} returned HTTP ${login.status()}`)
  await target.waitForURL((url) => url.pathname !== '/login')
  await checkMailboxSession(target, mailbox)
}

async function checkMailboxSession(target, mailbox) {
  const signedInAddress = await target.evaluate(async () => {
    const profile = await fetch('/api/auth/me')
    if (!profile.ok) throw new Error(`Session profile returned HTTP ${profile.status}`)
    return (await profile.json()).address
  })
  if (signedInAddress !== mailbox) throw new Error(`Sign-in did not establish a session for ${mailbox}`)
}
let failurePage = page
try {
  page.setDefaultTimeout(15000)
  const securityEntry = '/settings?tab=security#account'
  await signIn(page, address, password, securityEntry)
  await page.waitForURL(`https://${host}${securityEntry}`)
  await page.getByRole('tab', { name: 'Security', selected: true }).waitFor()
  await page.locator('a[href="/mail"]:visible').first().click()
  await page.waitForURL((url) => url.pathname === '/mail')
  await page.getByPlaceholder('Search mail').fill('Delivery check')
  await page.getByRole('button', { name: /^sender: Delivery check(?:,|$)/ }).click()
  const original = page.locator('article[id^="msg-"]').filter({
    has: page.getByText('sender@sender.example.test', { exact: true }),
  })
  const collapsed = page.locator('button[data-stack-header][aria-expanded="false"]').filter({
    has: page.getByText('sender', { exact: true }),
  })
  await original.or(collapsed).waitFor()
  if (await collapsed.isVisible()) await collapsed.click()
  await original.getByText('sender@sender.example.test', { exact: true }).first().waitFor()
  await page.getByText('to sender@sender.example.test', { exact: true }).waitFor()
  await capture('web-mail-reading')
  await original.getByRole('button', { name: 'Reply', exact: true }).click()
  const reply = page.locator('textarea:visible').first()
  await reply.fill('Reply from the restored inbox.')
  const { message_id: replyId } = await send('Reply from the restored inbox', () => reply.press('ControlOrMeta+Enter'))
  if (!replyId) throw new Error('The submitted reply has no Message-ID')
  await page.goto(`https://${host}/`)
  await page.locator('[aria-keyshortcuts="C"]').first().click()
  const to = page.getByPlaceholder('recipient@example.com')
  await to.fill('sender@sender.example.test')
  await to.press('Tab')
  await page.getByLabel('Subject', { exact: true }).fill(subject)
  await page.locator('textarea:visible').first().fill('Sent from the web inbox.')
  await send('New message from webmail', () => page.getByRole('button', { exact: true, name: 'Send' }).click())
  if (draftFields) {
    await page.goto(`https://${host}/mail`)
    await checkRestoredDraft(page, draftFields)
    await capture('web-restored-draft')
  }
  if (expectedVersion) {
    await page.goto(`https://${host}/protocol`)
    if (operator?.session) {
      await page.waitForURL(`https://${host}/admin/login?reauth&protocol`)
      console.error('SMTP monitor requires administrator sign-in with only a mailbox session.')
    } else {
      await page.waitForURL((url) => url.pathname === '/mail')
    }
  }
  if (expectedVersion && operator) {
    // The diagnostics bar belongs to the mailbox shell. Keep the mailbox
    // session and add the separate administrator session for this check.
    const admin = operator.session ? page : await browser.newPage({ locale: 'en-US' })
    failurePage = admin
    if (operator.session) {
      await admin.context().addCookies([operator.session])
    } else {
      await signIn(admin, operator.address, operator.password)
    }
    await admin.goto(`https://${host}/protocol`)
    await admin.getByRole('heading', { name: 'SMTP Live Monitor' }).waitFor()
    await admin.locator('main').getByText('connected', { exact: true }).waitFor()
    if (operator.session) {
      console.error('Administrator passkey session opened the live SMTP monitor.')
      await checkMailboxSession(admin, address)
    }
    for (const label of ['web-version', 'api-version']) {
      const version = await admin.getByTestId(label).innerText()
      if (version !== expectedVersion) {
        throw new Error(`${label}: expected ${expectedVersion}, found ${version}`)
      }
    }
    if (operator.session) {
      console.error('Original mailbox session remains active and shows both release versions.')
    }
    await capture('web-release-versions', admin)
    if (admin !== page) await admin.close()
  }
  process.stdout.write(JSON.stringify({ replyId }))
} catch (error) {
  await capture('web-mail-failure', failurePage)
  throw error
} finally {
  await browser.close()
}
