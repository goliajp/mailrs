import assert from 'node:assert/strict'
import { readFileSync } from 'node:fs'
import { chromium } from 'playwright'

const { host, port, pin, username, grant } = JSON.parse(readFileSync(0, 'utf8'))
const origin = `https://${host}`
const browser = await chromium.launch({
  args: [
    `--host-resolver-rules=MAP ${host} 127.0.0.1:${port}`,
    `--ignore-certificate-errors-spki-list=${pin}`,
    '--no-proxy-server',
  ],
})
let stage = 'open management enrollment'
try {
  const page = await browser.newPage()
  const session = await page.context().newCDPSession(page)
  await session.send('WebAuthn.enable')
  await session.send('WebAuthn.addVirtualAuthenticator', { options: {
    protocol: 'ctap2', transport: 'internal', hasResidentKey: true,
    hasUserVerification: true, isUserVerified: true, automaticPresenceSimulation: true,
  } })
  await page.goto(`${origin}/admin/enroll`)
  stage = 'register the first passkey'
  await page.locator('#admin-username').fill(username)
  await page.locator('#enrollment-grant').fill(grant)
  const finished = page.waitForResponse(r => r.url() === `${origin}/api/management/enrollment/finish`)
  await page.locator('button[type=submit]').click()
  assert.equal((await finished).status(), 204)

  stage = 'sign in with the registered passkey'
  await page.goto(`${origin}/admin/domains`)
  await page.waitForURL(`${origin}/admin/login?reauth`)
  await page.locator('#management-login-name').fill(username)
  const signedIn = page.waitForResponse(r => r.url() === `${origin}/api/management/login/finish`)
  await page.locator('button[type=submit]').click()
  assert.equal((await signedIn).status(), 204)
  await page.waitForURL(`${origin}/admin/domains`)
  const status = path => page.evaluate(async url => (await fetch(url, { cache: 'no-store' })).status, path)
  assert.equal(await status('/api/admin/domains'), 200)
  assert.equal(await status('/api/auth/me'), 401)

  stage = 'revoke all management sessions'
  await page.goto(`${origin}/admin/login`)
  const revoked = page.waitForResponse(r => r.url() === `${origin}/api/management/sessions/revoke`)
  await page.getByRole('button', { name: 'Sign out of administration on all devices' }).click()
  assert.equal((await revoked).status(), 204)
  assert.equal(await status('/api/admin/domains'), 401)
  console.log('First administrator enrolled, signed in and revoked the management session with zero mailboxes.')
} catch {
  // Browser action diagnostics can include the enrollment grant.
  throw new Error(`Management installation check failed during: ${stage}`)
} finally {
  await browser.close()
}
