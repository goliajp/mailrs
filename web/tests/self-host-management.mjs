import assert from 'node:assert/strict'
import { randomUUID } from 'node:crypto'
import { readFileSync } from 'node:fs'
import { chromium } from 'playwright'

const { host, port, pin, username, grant, verificationCode, directory, exerciseMailbox, ownership, auditQuery, credential, preRestoreSession, verifyRestoredKeyDenied } = JSON.parse(readFileSync(0, 'utf8'))
const origin = `https://${host}`
const browser = await chromium.launch({
  args: [
    `--host-resolver-rules=MAP ${host} 127.0.0.1:${port}`,
    `--ignore-certificate-errors-spki-list=${pin}`,
    '--no-proxy-server',
  ],
})
let stage = 'open management enrollment'
let lastManagementResponse = 'none'
let documentStatus = 'none'
let mailboxWrite = 'not requested'
let enrollmentOptions = 'not read'
let authenticatorCreatedCredential = false
let networkError = 'none'
let failedAssets = 0
let scriptErrors = 0
// A WebAuthn or page evaluation can outlive an action timeout. Report the stage
// while the process is still alive so the outer deadline retains the evidence.
const stalled = setInterval(() => {
  console.error(`Management installation check waiting during ${stage} (${lastManagementResponse})`)
}, 15_000)
stalled.unref()
try {
  const page = await browser.newPage()
  // Report a sanitized stage before the parent process reaches its deadline.
  page.setDefaultTimeout(30_000)
  const isAccountCreation = request => request.method() === 'POST' && request.url() === origin + '/api/admin/accounts'
  page.on('request', request => { if (isAccountCreation(request)) mailboxWrite = 'request sent' })
  page.on('pageerror', () => { scriptErrors++ })
  const isAsset = request => ['script', 'stylesheet'].includes(request.resourceType())
  page.on('requestfailed', request => {
    if (isAccountCreation(request)) mailboxWrite = 'request failed'
    if (isAsset(request)) failedAssets++
    if (request.url().startsWith(origin + '/api/')) {
      const code = request.failure()?.errorText ?? ''
      networkError = /^net::ERR_[A-Z0-9_]+$/.test(code) ? code : 'request failed'
    }
  })
  page.on('response', response => {
    if (isAccountCreation(response.request())) mailboxWrite = 'HTTP ' + response.status()
    if (isAsset(response.request()) && response.status() >= 400) failedAssets++
    const url = new URL(response.url())
    if (url.origin === origin && url.pathname === '/api/management/enrollment/start' && response.ok()) {
      enrollmentOptions = 'response headers received'
      void response.json().then(data => {
        enrollmentOptions = typeof data?.publicKey?.challenge === 'string' ? 'challenge received' : 'missing challenge'
      }, () => { enrollmentOptions = 'unreadable response body' })
    }
    if (url.origin === origin && /^\/api\/management\/(?:(enrollment|login)\/(start|finish)|session|administrators|ownership)$/.test(url.pathname))
      lastManagementResponse = url.pathname + ' HTTP ' + response.status()
  })
  const session = await page.context().newCDPSession(page)
  session.on('WebAuthn.credentialAdded', () => { authenticatorCreatedCredential = true })
  await session.send('WebAuthn.enable', { enableUI: false })
  const { authenticatorId } = await session.send('WebAuthn.addVirtualAuthenticator', { options: {
    protocol: 'ctap2', transport: 'internal', hasResidentKey: true,
    hasUserVerification: true, isUserVerified: true, automaticPresenceSimulation: true,
  } })
  if (preRestoreSession) {
    stage = 'reject a session copied from the backup'
    await page.context().addCookies([preRestoreSession])
    await page.goto(origin + '/api/management/session')
    assert.equal(await page.evaluate(async () => (await fetch('/api/management/session')).status), 401)
    await page.context().clearCookies()
  }
  if (verifyRestoredKeyDenied) {
    stage = 'reject a registered authenticator copied from the backup'
    assert.ok(credential && preRestoreSession)
    await session.send('WebAuthn.addCredential', { authenticatorId, credential })
    await page.goto(origin + '/admin/login')
    const status = await page.evaluate(async username => {
      const start = await fetch('/api/management/login/start', { method: 'POST',
        headers: {'Content-Type': 'application/json'}, body: JSON.stringify({username}) })
      if (start.status === 401) return 401
      if (!start.ok) throw new Error('Login service unavailable')
      const options = await start.json()
      const publicKey = PublicKeyCredential.parseRequestOptionsFromJSON(options.publicKey)
      const assertion = await navigator.credentials.get({publicKey})
      const end = await fetch('/api/management/login/finish', {method:'POST',
        headers:{'Content-Type':'application/json'},body:JSON.stringify(assertion.toJSON())})
      return end.status
    }, username)
    assert.equal(status, 401)
    await browser.close()
    process.exit(0)
  }
  if (credential) {
    await session.send('WebAuthn.addCredential', { authenticatorId, credential })
  } else {
    const document = await page.goto(`${origin}/admin/enroll`)
    documentStatus = document?.status() ?? 'none'
    assert.equal(documentStatus, 200)
    stage = 'locate the enrollment username field'
    await page.locator('#admin-username').fill(username)
    stage = 'locate the enrollment grant field'
    await page.locator('#enrollment-grant').fill(grant)
    stage = 'check browser support for passkey registration'
    assert.ok(await page.evaluate(() =>
      window.isSecureContext && typeof window.PublicKeyCredential?.parseCreationOptionsFromJSON === 'function'
    ))
    stage = 'submit passkey registration'
    const [finished] = await Promise.all([
      page.waitForResponse(r => r.url() === `${origin}/api/management/enrollment/finish`),
      page.locator('button[type=submit]').click(),
    ])
    assert.equal(finished.status(), 204)
  }

  stage = 'redirect a signed-out operator to management login'
  await page.goto(`${origin}/admin/domains`)
  await page.waitForURL(`${origin}/admin/login?reauth`)
  stage = 'start a login with the registered passkey'
  await page.locator('#management-login-name').fill(username)
  if (verificationCode)
    await page.getByLabel('Authenticator or backup code (if enrolled)').fill(verificationCode)
  const signedIn = page.waitForResponse(r => r.url() === `${origin}/api/management/login/finish`)
  await page.locator('button[type=submit]').click()
  stage = 'receive a management login assertion response'
  const loginStatus = (await signedIn).status()
  stage = `accept a management login assertion (HTTP ${loginStatus})`
  assert.equal(loginStatus, 204)
  stage = 'return to the domain directory after management login'
  await page.waitForURL(`${origin}/admin/domains`)
  const status = path => page.evaluate(async url => (await fetch(url, { cache: 'no-store' })).status, path)
  stage = 'authorize the management session for the domain directory'
  assert.equal(await status('/api/admin/domains'), 200)
  stage = 'keep the authenticated operator separate from the mailbox session'
  assert.equal(await status('/api/auth/me'), 401)

  if (ownership) {
    stage = 'open the ownership page'
    await page.goto(origin + '/admin/administrators', {waitUntil:'domcontentloaded'})
    if (ownership.recipient) {
      stage = 'read the eligible administrators and current owner'
      const eligibility = await page.evaluate(async recipient => {
        const [directory, ownership] = await Promise.all(
          ['/api/management/administrators', '/api/management/ownership'].map(path =>
            fetch(path, { cache: 'no-store', signal: AbortSignal.timeout(10000) })
          )
        )
        if (!directory.ok || !ownership.ok) return { directory: directory.status, ownership: ownership.status }
        const { items } = await directory.json()
        const state = await ownership.json()
        return {
          viewerIsOwner: state.viewer_id === state.owner?.id,
          hasPendingOffer: Boolean(state.offer),
          eligible: items.some(row => row.username === recipient && row.scope?.kind === 'instance'),
        }
      }, ownership.recipient)
      stage = 'verify ownership and successor eligibility ' + JSON.stringify(eligibility)
      assert.deepEqual(eligibility, {viewerIsOwner: true, hasPendingOffer: false, eligible: true})
      stage = 'select the enrolled successor'
      await page.getByLabel('Receiving administrator').selectOption({ label: ownership.recipient })
      stage = 'submit the ownership offer and receive its response'
      const [response] = await Promise.all([
        page.waitForResponse(r => r.url() === origin + '/api/management/ownership' && r.request().method() === 'POST', {timeout: 30000}),
        page.getByRole('button', {name: 'Offer ownership'}).click(),
      ])
      stage = 'validate the submitted offer (HTTP ' + response.status() + ')'
      assert.equal(response.status(), 200)
      stage = 'display the pending ownership handoff'
      await page.getByRole('button', { name: 'Cancel handoff' }).waitFor()
      stage = 'reload the pending ownership handoff'
      await page.reload({ waitUntil: 'domcontentloaded' })
      await page.getByRole('button', { name: 'Cancel handoff' }).waitFor()
      stage = 'read back the persisted handoff from the authenticated browser'
      const state = await page.evaluate(async () => {
        const res = await fetch('/api/management/ownership', {
          cache: 'no-store', signal: AbortSignal.timeout(10000),
        })
        if (!res.ok) throw new Error('Ownership state unavailable')
        return res.json()
      })
      const offer = state.offer
      assert.ok(offer?.id)
      assert.equal(offer.from_id, state.viewer_id)
      assert.equal(offer.from_id, state.owner.id)
      assert.equal(offer.to_username, ownership.recipient)
      process.stdout.write(JSON.stringify({offer: offer.id, from: offer.from_id, to: offer.to_id}))
    } else {
      stage = 'accept ownership with the new custodian proof'
      await page.getByLabel('Acceptance proof').fill(ownership.proof)
      const accepted = page.waitForResponse(r => r.url() === origin + '/api/management/ownership/' + ownership.offer + '/accept')
      await page.getByRole('button', {name: 'Accept ownership and sign in again'}).click()
      assert.equal((await accepted).status(), 204)
      await page.waitForURL(/\/admin\/login/)
      assert.equal(await status('/api/management/session'), 401)
    }
  } else if (auditQuery !== undefined) {
    stage = 'read retained audit records with the reviewer passkey'
    const report = await page.evaluate(async query => {
      const response = await fetch('/api/admin/audit-log/export?' + new URLSearchParams(query), {
        cache: 'no-store', signal: AbortSignal.timeout(15_000),
      })
      const data = response.ok ? await response.json().catch(() => null) : null
      return { status: response.status, items: data?.items }
    }, auditQuery)
    stage = `validate retained audit export (HTTP ${report.status}, list=${Array.isArray(report.items)})`
    assert.equal(report.status, 200)
    assert.ok(Array.isArray(report.items))
    const { items } = report
    stage = 'retain the reviewer authenticator'
    const { credentials } = await session.send('WebAuthn.getCredentials', { authenticatorId })
    assert.equal(credentials.length, 1)
    // Only the private parent process reads this pipe. Keep the rehearsal
    // authenticator in memory so it can sign again after restoring the service.
    stage = 'retain the reviewer session cookie'
    const cookie = (await page.context().cookies(origin)).find(c => c.name === '__Host-mailrs_admin')
    assert.ok(cookie)
    if (preRestoreSession) {
      stage = 'verify the host recorded the restore'
      const count = await page.evaluate(async () => {
        const response = await fetch('/api/admin/audit-log?action=management.sessions.restore')
        if (!response.ok) throw new Error('Cannot read restoration audit')
        return (await response.json()).items.filter(row => row.action === 'management.sessions.restore').length
      })
      assert.ok(count > 0)
    }
    process.stdout.write(JSON.stringify({ items, credential: credentials[0], session: cookie }))
  } else {
    stage = 'open mailbox management without a mailbox session'
    await page.getByRole('link', {name: 'Accounts', exact: true}).click()
    stage = 'open the new mailbox form'
    await page.getByRole('button', {name: 'Add account'}).click()
    if (exerciseMailbox) {
      stage = 'fill the new mailbox form'
      const local = 'installation-' + randomUUID()
      const address = local + '@example.test'
      await page.getByLabel('Username', {exact:true}).fill(local)
      await page.getByLabel('Domain', {exact:true}).fill('example.test')
      await page.getByLabel('Display name', {exact:true}).fill('Installation check')
      await page.getByLabel('Password', {exact:true}).fill(randomUUID())
      stage = 'check that the completed account form permits saving'
      const save = page.getByRole('button', {name:'Save',exact:true})
      assert.ok(await save.isEnabled())
      stage = 'click Save in the completed account form'
      const [saved] = await Promise.all([
        page.waitForResponse(r => isAccountCreation(r.request())),
        save.click().then(() => { stage = 'receive the mailbox creation response' }),
      ])
      const saveStatus = saved.status()
      stage = `receive mailbox creation response (HTTP ${saveStatus})`
      assert.equal(saveStatus,204)
      stage = 'locate the new mailbox and open its delete confirmation'
      const row = page.getByRole('row').filter({hasText:address})
      await row.getByRole('button',{name:'Delete',exact:true}).click()
      stage = 'confirm mailbox deletion'
      const removed = page.waitForResponse(r => r.request().method() === 'DELETE' && decodeURIComponent(new URL(r.url()).pathname) === '/api/admin/accounts/' + address)
      await page.getByRole('alertdialog').getByRole('button',{name:'Delete account',exact:true}).click()
      const deleteStatus = (await removed).status()
      stage = `receive mailbox deletion response (HTTP ${deleteStatus})`
      assert.equal(deleteStatus,204)
      stage = 'remove the deleted mailbox from the directory'
      await row.waitFor({state:'detached'})
    } else {
      await page.getByRole('button', {name:'Cancel', exact:true}).click()
    }
    assert.equal(await status('/api/auth/me'),401)
    stage = 'verify the administrator directory and identity'
    await page.getByRole('link', {name: 'Instance administrators'}).click()
    const table = page.getByRole('table', {name: 'Instance administrators'})
    await table.waitFor()
    const rows = table.locator('tbody tr')
    await rows.first().waitFor()
    assert.deepEqual(await rows.locator('td:first-child').allTextContents(), directory)
    const me = await page.evaluate(async () => {
      const response = await fetch('/api/management/session', {cache: 'no-store'})
      if (!response.ok) throw new Error('Management session unavailable')
      const {id, username} = await response.json()
      return {id, username}
    })
    assert.equal(me.username, username)
    assert.ok(me.id)
    const ownRow = rows.filter({has: page.getByRole('cell', {name: username, exact:true})})
    assert.equal(await ownRow.getByRole('cell', {name: me.id, exact: true}).innerText(), me.id)

    stage = 'read and export the installation audit log'
    const audit = await page.evaluate(async () => {
      const exported = await fetch('/api/admin/audit-log/export', { cache: 'no-store' })
      if (!exported.ok) throw new Error('Audit export failed')
      const { items } = await exported.json()
      const receipt = await fetch('/api/admin/audit-log?action=audit.export&limit=1', { cache: 'no-store' })
      if (!receipt.ok) throw new Error('Audit receipt unavailable')
      return { count: items.length, row: (await receipt.json()).items[0] }
    })
    assert.equal(audit.row.actor, me.id)
    assert.equal(audit.row.detail, `rows=${audit.count}`)

    stage = 'revoke all management sessions'
    await page.goto(`${origin}/admin/login`)
    const revoked = page.waitForResponse(r => r.url() === `${origin}/api/management/sessions/revoke`)
    await page.getByRole('button', { name: 'Sign out of administration on all devices' }).click()
    assert.equal((await revoked).status(), 204)
    assert.equal(await status('/api/admin/domains'), 401)
    assert.equal(await status('/api/admin/audit-log/export'), 401)
    console.log(JSON.stringify({id: me.id}))
  }
} catch {
  // Browser action diagnostics can include the enrollment grant.
  throw new Error(`Management installation check failed during: ${stage} (last management response: ${lastManagementResponse}, enrollment document: ${documentStatus}, failed assets: ${failedAssets}, script errors: ${scriptErrors}, mailbox write: ${mailboxWrite}, options: ${enrollmentOptions}, authenticator created credential: ${authenticatorCreatedCredential}, API network error: ${networkError})`)
} finally {
  clearInterval(stalled)
  await browser.close()
}
