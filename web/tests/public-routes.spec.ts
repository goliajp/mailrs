import AxeBuilder from '@axe-core/playwright'
import { expect, test } from '@playwright/test'

test('the component gallery is absent from the public web client', async ({ page }) => {
  await page.goto('/playground')
  await expect(page.locator('#login-email')).toBeVisible()
  await expect(page).toHaveURL(/\/login(?:\?|$)/)
})

test('a new mailbox user can find the provisioning instructions before signing in', async ({ page }) => {
  await page.goto('/login')
  const help = page.locator('summary').filter({ hasText: 'Need a mailbox?' })
  await help.press('Enter')
  await expect(page.locator('details[open]')).toContainText('manages email for your organization')
  await expect(page.locator('#login-email')).toBeEmpty()
  await expect(page).toHaveURL(/\/login$/)
})

test('a signed-out operator can reach the independent console alongside mailbox SSO', async ({ page }) => {
  const consoleUrl = 'https://admin.example.test/admin/login'
  await page.route('**/api/auth/oidc/config', route => route.fulfill({ json: {
    enabled: true, management_console_url: consoleUrl,
    providers: [{ id: 'primary', name: 'Company', login_url: '/api/auth/oidc/login' }],
  } }))
  await page.route(consoleUrl, route => route.fulfill({ body: 'Management origin' }))
  await page.goto('/login')
  await expect(page.getByRole('link', { name: 'Sign in with Company' })).toHaveAttribute('href', '/api/auth/oidc/login')
  await page.getByRole('link', { name: 'Administrator sign-in' }).click()
  await expect(page).toHaveURL(consoleUrl)
})

test.describe('touch sign-in', () => {
  test.use({ hasTouch: true, viewport: { height: 700, width: 320 } })

  test('the whole remember-email row accepts a tap', async ({ page }) => {
    await page.goto('/login')
    const checkbox = page.getByRole('checkbox')
    const label = page.locator('label').filter({ has: checkbox })
    const box = await label.boundingBox()
    expect(box?.height).toBeGreaterThanOrEqual(44)
    await label.tap({ position: { x: 2, y: 2 } })
    await expect(checkbox).toBeChecked()
  })
})

test('a signed-in mailbox can open the independent console from account settings', async ({ page }) => {
  const destination = 'https://operator.example.test/admin/login'
  await page.route('**/api/**', (route) => route.fulfill({ json: {} }))
  await page.route('**/api/auth/me', (route) =>
    route.fulfill({ json: { address: 'reader@example.test', management_console_url: destination } })
  )
  await page.goto('/settings?tab=account')
  await expect(page.locator('main a').filter({ hasText: /Administrator sign-in|管理员登录|管理者ログイン/ })).toHaveAttribute('href', destination)
})

test('a returning mailbox user sees server drafts when the profile cannot be saved', async ({ page }) => {
  await page.addInitScript(() => {
    const write = Storage.prototype.setItem
    Storage.prototype.setItem = function (key, value) {
      if (this === localStorage && key === 'mailrs_auth') {
        throw new DOMException('Storage is full', 'QuotaExceededError')
      }
      return write.call(this, key, value)
    }
  })
  await page.route('**/api/**', (route) => route.fulfill({ json: {} }))
  await page.route('**/api/auth/me', (route) =>
    route.fulfill({ json: { address: 'reader@example.test' } })
  )
  await page.route('**/api/mail/drafts?with_attachments=true', (route) =>
    route.fulfill({ json: { items: [{
      id: 42, created_at: 1700000000, updated_at: 1700000010, subject: 'Draft after reload',
    }] } })
  )
  await page.goto('/mail?list=draft')
  await expect(page.getByText('Draft after reload', { exact: true }).first()).toBeVisible()
  expect(await page.evaluate(() => localStorage.getItem('mailrs_auth'))).toBeNull()
})

test('signing in resumes the local authorization request with its query intact', async ({ page }) => {
  const profile = { address: 'reader@example.test', display_name: 'Reader' }
  await page.route('**/api/auth/login', (route) => route.fulfill({ json: { ...profile, token: 'fixture' } }))
  const destination = '/oidc/authorize?client_id=calendar&state=fixture'
  await page.route('**/oidc/authorize?*', (route) => route.fulfill({ body: 'Authorization request' }))
  await page.goto('/login?return_to=' + encodeURIComponent(destination))
  await page.locator('#login-email').fill(profile.address)
  await page.locator('#login-password').fill('fixture-password')
  await page.locator('button[type="submit"]').click()
  await expect(page).toHaveURL((url) => url.pathname + url.search === destination)
})

test('resetting a password keeps the original sign-in destination', async ({ page }) => {
  const destination = '/oidc/authorize?client_id=calendar&state=fixture'
  await page.route('**/api/auth/password-reset', route => route.fulfill({ status: 204 }))
  await page.route('**/api/auth/login', route => route.fulfill({ json: {
    address: 'reader@example.test', display_name: 'Reader', token: 'fixture',
  } }))
  await page.route('**/oidc/authorize?*', route => route.fulfill({ body: 'Authorization request' }))
  await page.goto('/login?return_to=' + encodeURIComponent(destination))
  await page.getByRole('button', { name: /reset code/i }).press('Enter')
  await expect(page.locator('#reset-email')).toBeFocused()
  await page.getByRole('button', { name: 'Back to sign in' }).press('Enter')
  await expect(page).toHaveURL(url => url.searchParams.get('return_to') === destination)
  await page.locator('#login-email').fill('reader@example.test')
  await page.getByRole('button', { name: /reset code/i }).press('Enter')
  await expect(page.locator('#reset-code')).toBeFocused()
  await page.locator('#reset-code').fill('ABCDE23456')
  await page.locator('#reset-password').fill('sample new passphrase')
  await page.locator('#reset-repeat').fill('sample new passphrase')
  await page.locator('#reset-repeat').press('Enter')
  await expect(page.locator('#login-password')).toBeEmpty()
  await page.locator('#login-password').fill('sample new passphrase')
  await page.locator('#login-password').press('Enter')
  await expect(page).toHaveURL(url => url.pathname + url.search === destination)
})

test('the verification step identifies the mailbox and can return to a fresh sign-in', async ({ page }) => {
  await page.route('**/api/auth/login', (route) => route.fulfill({ json: { requires_totp: true } }))
  await page.goto('/login')
  const address = 'reader@example.test'
  await page.locator('#login-email').fill(address)
  await page.locator('#login-password').fill('fixture-password')
  await page.locator('button[type="submit"]').click()
  await expect(page.getByText(address, { exact: true })).toBeVisible()
  await page.locator('#login-totp').fill('unused-recovery-code')
  await page.getByRole('button', { name: 'Back to login' }).click()
  await expect(page.locator('#login-email')).toHaveValue(address)
  await expect(page.locator('#login-password')).toBeEmpty()
  await page.locator('#login-password').fill('new-fixture-password')
  await page.locator('button[type="submit"]').click()
  await expect(page.locator('#login-totp')).toBeEmpty()
})

test('a sign-in outage explains when to retry and keeps the entered address', async ({ page }) => {
  const endpoint = '**/api/auth/login'
  await page.route(endpoint, (route) => route.fulfill({ status: 500, body: '' }))
  await page.goto('/login')
  await page.locator('#login-email').fill('reader@example.test')
  await page.locator('#login-password').fill('fixture-password')
  const submit = page.locator('button[type="submit"]')
  await page.route(endpoint, (route) => route.abort('connectionreset'), { times: 1 })
  await submit.click()
  await expect(page.getByRole('alert')).toHaveText('Couldn’t reach the mail server. Check your connection and try again.')
  await expect(page.locator('#login-email')).toHaveValue('reader@example.test')
  await submit.click()
  await expect(page.getByRole('alert')).toHaveText('Sign-in is temporarily unavailable. Try again in a moment.')
  for (const colorScheme of ['light', 'dark'] as const) {
    await page.emulateMedia({ colorScheme })
    const contrast = await new AxeBuilder({ page }).include('[role="alert"]').withRules(['color-contrast']).analyze()
    expect(contrast.violations).toEqual([])
    expect(contrast.passes.some((pass) => pass.id === 'color-contrast')).toBe(true)
  }
  await expect(page.locator('#login-email')).toHaveValue('reader@example.test')
  await page.unroute(endpoint)
  await page.route(endpoint, (route) => route.fulfill({ json: { requires_totp: true } }))
  await submit.click()
  await expect(page.locator('#login-totp')).toBeVisible()
  await expect(page.getByRole('alert')).toHaveCount(0)
})

test('email recovery survives reload and browser navigation without exposing either address', async ({ page }) => {
  const destination = '/oidc/authorize?client_id=calendar&state=recovery'
  await page.goto('/login?return_to=' + encodeURIComponent(destination))
  await page.locator('#login-email').fill('reader@example.test')
  await page.getByRole('button', { name: 'Forgot password?' }).click()
  await expect(page.locator('#forgot-email')).toHaveValue('reader@example.test')
  await page.locator('#forgot-recovery').fill('backup@example.test')
  await expect(page).toHaveURL(url => url.searchParams.get('mode') === 'forgot-password' &&
    url.searchParams.get('return_to') === destination && !url.href.includes('example.test'))
  await page.reload()
  await expect(page.locator('#forgot-recovery')).toBeEmpty()
  await page.goBack()
  await expect(page.locator('#login-password')).toBeVisible()
  await page.goForward()
  await expect(page.locator('#forgot-email')).toBeVisible()
  await page.getByRole('button', { name: 'Back to login' }).click()
  await expect(page).toHaveURL(url => !url.searchParams.has('mode') && url.searchParams.get('return_to') === destination)
  await page.goBack()
  await expect(page.locator('#login-password')).toBeVisible()
})

test('a recovery request can be retried after a lost connection', async ({ page }) => {
  await page.goto('/login')
  await page.getByRole('button', { name: 'Forgot password?' }).click()
  await page.locator('#forgot-email').fill('reader@example.test')
  await page.locator('#forgot-recovery').fill('recovery@example.test')
  const endpoint = '**/api/auth/forgot-password'
  await page.route(endpoint, (route) => route.abort('internetdisconnected'))
  const submit = page.locator('button[type="submit"]')
  await submit.click()
  await expect(page.getByRole('alert')).toHaveText('Could not request a reset link. Try again.')
  await page.unroute(endpoint)
  await page.route(endpoint, (route) => route.fulfill({ status: 204 }))
  await submit.click()
  await expect(page.getByRole('status')).toContainText('If the account and recovery email match')
  await expect(page.getByRole('alert')).toHaveCount(0)
})

test('an emailed reset link stays open while signed out', async ({ page }) => {
  const privateRequests: string[] = []
  await page.route(/\/api\/(settings\/sectioned-inbox|conversations)(?:[/?]|$)/, (route) => {
    privateRequests.push(new URL(route.request().url()).pathname)
    return route.fulfill({ status: 401 })
  })
  await page.goto('/reset-password?token=fixture', { waitUntil: 'networkidle' })
  await expect(page.locator('#reset-password')).toBeVisible()
  await expect(page.locator('#reset-password')).toHaveAccessibleDescription('At least 12 characters')
  await expect(page).toHaveURL(/\/reset-password\?token=fixture$/)
  expect(privateRequests).toEqual([])
})

test('an expired email link offers a fresh recovery request', async ({ page }) => {
  await page.route('**/api/auth/reset-password', route => route.fulfill({ status: 401 }))
  await page.goto('/reset-password?token=expired-fixture')
  await page.locator('#reset-password').fill('example-long-password')
  await page.locator('#reset-confirm').fill('example-long-password')
  await page.locator('button[type="submit"]').click()
  await expect(page).toHaveURL(url => url.pathname === '/reset-password' && !url.search)
  await expect(page.getByRole('alert')).toContainText('reset link')
  await page.getByRole('link', { name: 'Request a new reset link' }).click()
  await expect(page.locator('#forgot-email')).toBeVisible()
  await expect(page.locator('#forgot-recovery')).toBeVisible()
  await expect(page).toHaveURL(/\/login\?mode=forgot-password$/)
})

test('password recovery counts Unicode characters before submitting', async ({ page }) => {
  let submitted = 0
  await page.route('**/api/auth/reset-password', (route) => {
    submitted++
    return route.fulfill({ status: 204 })
  })
  await page.goto('/reset-password?token=fixture')
  for (const count of [11, 12]) {
    const password = '🔑'.repeat(count)
    await page.locator('#reset-password').fill(password)
    await page.locator('#reset-confirm').fill(password)
    await page.locator('button[type="submit"]').click()
    if (count === 11) {
      await expect(page.getByRole('alert')).toContainText('at least 12 characters')
      expect(submitted).toBe(0)
      for (const colorScheme of ['light', 'dark'] as const) {
        await page.emulateMedia({ colorScheme })
        const result = await new AxeBuilder({ page })
          .include('[role="alert"]')
          .withRules(['color-contrast'])
          .analyze()
        expect(result.violations).toEqual([])
        expect(result.passes.some((pass) => pass.id === 'color-contrast')).toBe(true)
      }
    } else {
      await expect(page.getByRole('status')).toContainText('Password reset successfully')
      expect(submitted).toBe(1)
    }
  }
})

for (const colorScheme of ['light', 'dark'] as const) {
  test(`password reset confirmation is readable in ${colorScheme} mode`, async ({ page }) => {
    await page.emulateMedia({ colorScheme })
    await page.route('**/api/auth/reset-password', (route) => route.fulfill({ status: 204 }))
    await page.goto('/reset-password?token=fixture')
    await page.locator('#reset-password').fill('fixture-password')
    await page.locator('#reset-confirm').fill('fixture-password')
    await page.locator('button[type="submit"]').click()
    await expect(page.getByRole('status')).toContainText('Password reset successfully')
    const result = await new AxeBuilder({ page })
      .include('[role="status"]')
      .withRules(['color-contrast'])
      .analyze()
    expect(result.violations).toEqual([])
    expect(result.passes.some((pass) => pass.id === 'color-contrast')).toBe(true)
  })
}

test('returning from recovery can start a new sign-in while the previous request is pending', async ({ page }) => {
  let releaseFirst!: () => void
  const firstResponse = new Promise<void>(resolve => { releaseFirst = resolve })
  const addresses: string[] = []
  await page.route('**/api/auth/login', async route => {
    addresses.push(route.request().postDataJSON().address)
    if (addresses.length === 1) await firstResponse
    await route.fulfill({ json: { requires_totp: true } })
  })
  try {
    await page.goto('/login')
    await page.locator('#login-email').fill('first@example.test')
    await page.locator('#login-password').fill('first test passphrase')
    await page.getByRole('button', { name: 'Sign in', exact: true }).click()
    await expect.poll(() => addresses).toEqual(['first@example.test'])
    await page.getByRole('button', { name: 'Forgot password?' }).click()
    await page.getByRole('button', { name: 'Back to login' }).click()
    await page.locator('#login-email').fill('second@example.test')
    await page.locator('#login-password').fill('second test passphrase')
    await page.getByRole('button', { name: 'Sign in', exact: true }).click()
    await expect.poll(() => addresses).toEqual(['first@example.test', 'second@example.test'])
    await expect(page.locator('#login-totp')).toBeVisible()
    await expect(page.getByText('second@example.test', { exact: true })).toBeVisible()
  } finally {
    releaseFirst()
  }
})

test('first administrator enrollment handles a refused host code', async ({ page }) => {
  await page.route('**/api/management/enrollment/start', route => route.fulfill({ status: 403 }))
  await page.goto('/admin/enroll')
  await page.evaluate(() => {
    // The server refuses the grant before the browser needs to parse any options.
    if (!window.PublicKeyCredential) {
      Object.defineProperty(window, 'PublicKeyCredential', { value: class {} })
    }
    if (!PublicKeyCredential.parseCreationOptionsFromJSON) {
      Object.defineProperty(PublicKeyCredential, 'parseCreationOptionsFromJSON', {
        value() {
          throw new Error('A refused grant must not start passkey creation')
        },
      })
    }
  })
  await page.locator('#admin-username').fill('operator')
  await page.locator('#enrollment-grant').fill('expired')
  await page.getByRole('button', { name: 'Register passkey' }).click()
  await expect(page.getByRole('alert')).toContainText('fresh enrollment code')
  await expect(page).toHaveURL(/\/admin\/enroll$/)
})

test('first administrator enrollment serializes a browser-created passkey', async ({ page, browserName }) => {
  test.skip(browserName !== 'chromium', 'The virtual authenticator uses Chromium DevTools Protocol')
  const session = await page.context().newCDPSession(page)
  await session.send('WebAuthn.enable')
  await session.send('WebAuthn.addVirtualAuthenticator', { options: {
    protocol: 'ctap2', transport: 'internal', hasResidentKey: true,
    hasUserVerification: true, isUserVerified: true, automaticPresenceSimulation: true,
  } })
  await page.route('**/api/management/enrollment/start', route => route.fulfill({json: {
    publicKey: { rp: { id: 'localhost', name: 'Mailrs' },
      user: { id: 'b3BlcmF0b3I', name: 'operator', displayName: 'operator' },
      challenge: Buffer.alloc(32, 42).toString('base64url'),
      pubKeyCredParams: [{ type: 'public-key', alg: -7 }],
      authenticatorSelection: { userVerification: 'required' },
    },
  }}))
  await page.route('**/api/management/enrollment/finish', route => {
    const payload = route.request().postDataJSON()
    expect(payload.username).toBe('operator')
    expect(payload.credential.type).toBe('public-key')
    expect(payload.credential.response.attestationObject).toBeTruthy()
    expect(payload).not.toHaveProperty('grant')
    return route.fulfill({status: 204})
  })
  await page.goto('/admin/enroll')
  await page.locator('#admin-username').fill('operator')
  await page.locator('#enrollment-grant').fill('fixture')
  await page.getByRole('button', { name: 'Register passkey' }).click()
  await expect(page.getByRole('status').filter({ hasText: 'Your administrator passkey is registered' })).toBeVisible()
})


test('domain management opens without a mailbox and uses administrator CSRF', async ({ page }) => {
  await page.route('**/api/management/session', route => route.fulfill({json:{ id:'operator-id',scope:{kind:'instance'},username:'operator',csrf_token:'admin-proof' }}))
  let created = false
  await page.route('**/api/admin/domains', route => {
    if (route.request().method() === 'POST') {
      expect(route.request().headers()['x-mailrs-admin-csrf']).toBe('admin-proof')
      expect(route.request().postDataJSON()).toEqual({name:'added.example.test'})
      created = true
      return route.fulfill({status:204})
    }
    return route.fulfill({json:{items:created ? [{name:'added.example.test',created_at:1}] : [],mail_hostname:'mx.example.test'}})
  })
  await page.goto('/admin/domains')
  const pane = page.getByRole('region', { name:'Domains',exact:true })
  await expect(pane.getByRole('heading',{name:'Domains',exact:true})).toBeVisible()
  await pane.getByRole('button',{name:'Add domain',exact:true}).click()
  await pane.getByRole('textbox').fill('added.example.test')
  await pane.getByRole('textbox').press('Enter')
  await expect(pane.getByText('added.example.test',{exact:true})).toBeVisible()
})

test('an administrator signs out all devices from the management console', async ({ page }) => {
  await page.route('**/api/management/session', route =>
    route.fulfill({ json: { id:'operator-id',scope:{kind:'instance'},username: 'operator', csrf_token: 'admin-proof' } })
  )
  let requests = 0
  await page.route('**/api/management/sessions/revoke', async route => {
    expect(route.request().method()).toBe('POST')
    expect(route.request().headers()['x-mailrs-admin-csrf']).toBe('admin-proof')
    requests++
    await route.fulfill({ status: 204 })
  })
  await page.goto('/admin/login')
  await page.getByRole('button', { name: 'Sign out of administration on all devices' }).click()
  await expect(page.locator('#management-login-name')).toBeVisible()
  await expect(page.getByRole('status')).toContainText('All administrator sessions have been signed out.')
  expect(requests).toBe(1)
})

for (const status of [401, 403]) {
  test(`HTTP ${status} asks for a passkey before signing out all devices`, async ({ page }) => {
    await page.route('**/api/management/session', route =>
      route.fulfill({ json: { id:'operator-id',scope:{kind:'instance'},username: 'operator', csrf_token: 'admin-proof' } })
    )
    await page.route('**/api/management/sessions/revoke', route =>
      route.fulfill({ status, json: { error: 'management_reauthentication_required' } })
    )
    await page.goto('/admin/login')
    await page.getByRole('button', { name: 'Sign out of administration on all devices' }).click()
    await expect(page).toHaveURL(/\/admin\/login\?reauth&sessions$/)
    await expect(page.locator('#management-login-name')).toBeVisible()
    await expect(page.getByText('Sign in again, then confirm sign-out on all devices.')).toBeVisible()
  })
}

test('opening Domains with an expired management session starts passkey reauthentication', async ({ page }) => {
  await page.route('**/api/management/session', route => route.fulfill({ status: 401 }))
  await page.goto('/admin/domains')
  await expect(page).toHaveURL(/\/admin\/login\?reauth$/)
  await expect(page.locator('#management-login-name')).toBeVisible()
})

test('an expired domain write returns to passkey reauthentication without submitting the write', async ({ page }) => {
  let expired = false
  let writes = 0
  await page.route('**/api/management/session', route => route.fulfill(expired
    ? { status: 401 }
    : { json: { id:'operator-id',scope:{kind:'instance'},username: 'operator', csrf_token: 'current' } }))
  await page.route('**/api/admin/domains', route => {
    if (route.request().method() !== 'GET') writes++
    return route.fulfill({ json: { items: [] } })
  })
  await page.goto('/admin/domains')
  const pane = page.getByRole('region', { name: 'Domains', exact: true })
  await pane.getByRole('button', { name: 'Add domain', exact: true }).click()
  await pane.getByRole('textbox').fill('expired.example.test')
  expired = true
  await pane.getByRole('textbox').press('Enter')
  await expect(page).toHaveURL(/\/admin\/login\?reauth$/)
  await expect(page.locator('#management-login-name')).toBeVisible()
  expect(writes).toBe(0)
})

test('switching administrator sessions cancels a domain change opened by the previous administrator', async ({ page }) => {
  let id = 'first'
  let writes = 0
  await page.route('**/api/management/session', route => route.fulfill({ json: {
    id, username: id, csrf_token: id + '-proof', scope: { kind: 'instance' },
  } }))
  await page.route('**/api/admin/domains', route => {
    if (route.request().method() !== 'GET') writes++
    return route.fulfill({ json: { items: [], can_manage_hosting: true } })
  })
  await page.goto('/admin/domains')
  const pane = page.getByRole('region', { name: 'Domains', exact: true })
  await pane.getByRole('button', { name: 'Add domain', exact: true }).click()
  await pane.getByRole('textbox').fill('pending.example.test')
  id = 'second'
  await pane.getByRole('textbox').press('Enter')
  await expect(page).toHaveURL(/\/admin\/login\?reauth$/)
  expect(writes).toBe(0)
})

test('the instance administrator directory uses the server menu without a mailbox', async ({ page }) => {
  await page.route('**/api/management/session', route => route.fulfill({json: {id:'first-id',scope:{kind:'instance'},username: 'first', csrf_token: 'fixture'}}))
  await page.route('**/api/management/administrators', route => route.fulfill({json: {recovery_kit:{generation:"test-generation",remaining:7},items: [
    {username: 'first', id: 'first-identity'}, {username: 'second', id: 'second-identity'}
  ]}}))
  await page.route('**/api/admin/domains', route => route.fulfill({json: {items: []}}))
  await page.goto('/admin/domains')
  await page.getByRole('link', {name: 'Instance administrators'}).click()
  const directory = page.getByRole('region', {name: 'Instance administrators', exact:true})
  await expect(directory.getByRole('heading', {name: 'Instance administrators'})).toBeVisible()
  await expect(directory.getByRole('row', {name:/second .*second-identity/})).toBeVisible()
  await expect(directory.getByText('Owner recovery kit test-generation · 7 unused codes')).toBeVisible()
  await expect(page.getByRole('link', {name:'Domains', exact:true})).toBeVisible()
})

test('the instance monitor refreshes after a maintenance change without a mailbox', async ({ page }) => {
  const {default: daemon} = await import('../src/components/admin-monitor/__tests__/fixtures/daemon-state.json', { with: { type: 'json' } })
  const {default: history} = await import('../src/components/admin-monitor/__tests__/fixtures/daemon-history.json', { with: { type: 'json' } })
  let active = false
  await page.route('**/api/management/session', route => route.fulfill({json:{id:'operator-id',username:'operator',scope:{kind:'instance'},csrf_token:'ops-proof'}}))
  await page.route('**/api/admin/ops/history', route => route.fulfill({json:history}))
  await page.route('**/api/admin/ops/state', route => route.fulfill({json:{
    reach:'ok',stale:false,silent_after_secs:600,state:{...daemon,maintenance:active ? {by:'webapi:operator-id',reason:'rehearsal',started_at:daemon.now,until:daemon.now+3600} : null}
  }}))
  await page.route('**/api/admin/ops/maintenance',route => {
    expect(route.request().headers()['x-mailrs-admin-csrf']).toBe('ops-proof')
    expect(route.request().postDataJSON()).toMatchObject({action:'start',reason:'rehearsal'})
    active = true
    return route.fulfill({json:{}})
  })
  await page.goto('/admin/monitor')
  const panel = page.getByRole('region',{name:'Maintenance',exact:true})
  await panel.getByLabel('Reason').fill('rehearsal')
  await panel.getByRole('button',{name:'Start maintenance'}).click()
  await expect(panel.getByText(/webapi:operator-id/)).toBeVisible()
})

test('the instance overview loads mail flow without a mailbox', async ({ page }) => {
  const totals = {sent:3,failed:0,suppressed_policy:0,suppressed_quiet:0}
  await page.route('**/api/health', route => route.fulfill({json:{kevy:true}}))
  await page.route('**/api/management/session', route => route.fulfill({json:{id:'operator-id',csrf_token:'fixture-proof',username:'operator',scope:{kind:'instance'}}}))
  await page.route('**/api/admin/flow', route => route.fulfill({json:{receiving:null,spool_backlog:0,outbound:null,mock:null}}))
  await page.route('**/api/admin/push-stats?*', route => route.fulfill({json:{accounts:1,days:[{day:'20261203',apns:totals,web:totals,unifiedpush:totals}]}}))
  await page.route('**/api/admin/audit-log?*', route => route.fulfill({json:{items:[]}}))
  await page.goto('/admin/overview')
  await expect(page.getByRole('region',{name:'Overview',exact:true}).getByRole('group',{name:'Mail flow'})).toBeVisible()
  await expect(page.getByRole('link',{name:'Instance administrators'})).toBeVisible()
  await page.setViewportSize({width:390,height:844})
  await page.locator('summary').filter({hasText:'Browsers (Web Push)'}).click()
  const daily = page.getByRole('list',{name:'Browsers (Web Push)',exact:true})
  const day = daily.getByText('12-03',{exact:true})
  await expect(day).toBeVisible()
  expect(await day.evaluate(el => {
    const range = document.createRange()
    range.selectNodeContents(el)
    return new Set(Array.from(range.getClientRects(), rect => rect.bottom)).size
  })).toBe(1)
  expect(await page.evaluate(() => document.documentElement.scrollWidth)).toBeLessThanOrEqual(390)
})

test('delegating hosted domains reveals one enrollment code and updates the administrator directory', async ({ page }) => {
  await page.route('**/api/management/session', route => route.fulfill({json: {
    id:'founder-id',username:'founder', csrf_token:'owner-proof', scope:{kind:'instance'}
  }}))
  await page.route('**/api/admin/domains', route => route.fulfill({json:{items:[{name:'east.test'},{name:'west.test'}]}}))
  let delegated = false
  await page.route('**/api/management/administrators', route => {
    if (route.request().method() === 'POST') {
      expect(route.request().headers()['x-mailrs-admin-csrf']).toBe('owner-proof')
      expect(route.request().postDataJSON()).toEqual({username:'regional',domains:['east.test']})
      delegated = true
      return route.fulfill({status:201,json:{enrollment_grant:'fixture-enrollment-code'}})
    }
    const items = [{id:'founder-id',username:'founder',scope:{kind:'instance'}}]
    return route.fulfill({json:{items:delegated ? [...items,{id:'regional-id',username:'regional',scope:{kind:'domains',domains:['east.test']}}] : items}})
  })
  await page.goto('/admin/administrators')
  await page.getByRole('button',{name:'Delegate domains'}).click()
  await page.getByLabel('Administrator username').fill('regional')
  await page.getByLabel('east.test', {exact:true}).check()
  await page.getByRole('button',{name:'Delegate domains'}).click()
  await expect(page.getByLabel('Enrollment code')).toHaveValue('fixture-enrollment-code')
  await page.getByRole('button',{name:'Close',exact:true}).click()
  await expect(page.getByRole('row',{name:/regional east\.test regional-id/})).toBeVisible()
  await expect(page.getByLabel('Enrollment code')).toHaveCount(0)
})

test('delegated administrators see their domains without instance hosting controls', async ({ page }) => {
  await page.route('**/api/management/session', route => route.fulfill({json:{id:'regional-id',username:'regional',csrf_token:'proof',scope:{kind:'domains',domains:['east.test']}}}))
  await page.route('**/api/admin/domains', route => route.fulfill({json:{can_manage_hosting:false,items:[{name:'east.test',created_at:1}]}}))
  await page.goto('/admin/dmarc')
  await expect(page).toHaveURL(/\/admin\/domains$/)
  await expect(page.getByRole('row',{name:/east\.test/})).toBeVisible()
  await expect(page.getByRole('link',{name:'Instance administrators'})).toHaveCount(0)
  await expect(page.getByRole('link',{name:'DMARC',exact:true})).toHaveCount(0)
  await page.goto('/admin/administrators')
  await expect(page).toHaveURL(/\/admin\/domains$/)
  await expect(page.getByRole('button',{name:'Add domain',exact:true})).toHaveCount(0)
  await expect(page.getByRole('button',{name:'Delete',exact:true})).toHaveCount(0)
  await page.route('**/api/admin/aliases', route => route.fulfill({json:{items:[{
    source_address:'assistant@east.test',target_address:'center@east.test',id:'assistant@east.test',domain:'east.test'
  }]}}))
  await page.getByRole('link', {name:'Aliases',exact:true}).click()
  await expect(page).toHaveURL(/\/admin\/aliases$/)
  await expect(page.getByRole('row',{name:/assistant@east.test/})).toBeVisible()
  await expect(page.getByText(/Use addresses in your delegated domains/)).toBeVisible()

})

test('delegated administrators see only current domains after returning to the tab', async ({ page }) => {
  let domains = ['east.test', 'west.test']
  let secondRead = false
  let releaseRead!: () => void
  const ready = new Promise<void>(resolve => { releaseRead = resolve })
  await page.route('**/api/management/session', route => route.fulfill({ json: {
    id: 'regional-id', username: 'regional', csrf_token: 'same-session', scope: { kind: 'domains', domains },
  } }))
  await page.route('**/api/admin/domains', async route => {
    if (domains.length === 1) {
      secondRead = true
      await ready
    }
    await route.fulfill({ json: {
      can_manage_hosting: false, items: domains.map(name => ({ name, created_at: 1 })),
    } })
  })
  await page.goto('/admin/domains')
  await expect(page.getByRole('row', { name: /west\.test/ })).toBeVisible()
  domains = ['east.test']
  await page.evaluate(() => document.dispatchEvent(new Event('visibilitychange')))
  try {
    await expect.poll(() => secondRead).toBe(true)
    await expect(page.getByRole('row', { name: /west\.test/ })).toHaveCount(0)
  } finally {
    releaseRead()
  }
  await expect(page.getByRole('row', { name: /east\.test/ })).toBeVisible()
})

test('delegating hosted domains permits revocation and rejects a stale editor', async ({ page }) => {
  let revision = 1
  let domains = ['east.test']
  await page.route('**/api/management/session', route => route.fulfill({json:{id:'founder-id',username:'founder',csrf_token:'proof',scope:{kind:'instance'}}}))
  await page.route('**/api/admin/domains', route => route.fulfill({json:{items:[{name:'east.test'},{name:'west.test'}]}}))
  const entry = () => ({ id:'regional-id', username:'regional', scope:{kind:'domains',domains}, revision })
  await page.route('**/api/management/administrators', route => route.fulfill({json:{items:[entry()]}}))
  await page.route('**/api/management/administrators/regional-id/domains', route => {
    expect(route.request().method()).toBe('PUT')
    expect(route.request().headers()['x-mailrs-admin-csrf']).toBe('proof')
    const update = route.request().postDataJSON()
    expect(update.username).toBe('regional')
    if (revision !== update.revision) return route.fulfill({status:409})
    domains = update.domains
    revision++
    return route.fulfill({json:entry()})
  })
  await page.goto('/admin/administrators')
  const edit = page.getByRole('button',{name:'Edit domains'})
  await edit.click()
  await page.getByLabel('east.test',{exact:true}).uncheck()
  revision++
  domains = ['west.test']
  const save = page.getByRole('button',{name:'Save',exact:true})
  await save.click()
  await expect(page.getByRole('region',{name:'Edit domains'}).getByRole('alert')).toContainText('This delegation has changed')
  await expect(save).toBeDisabled()
  await page.getByRole('button',{name:'Cancel'}).click()
  await edit.click()
  await expect(page.getByLabel('west.test',{exact:true})).toBeChecked()
  await page.getByLabel('west.test',{exact:true}).uncheck()
  await save.click()
  await expect(page.getByRole('cell',{name:'No domains',exact:true})).toBeVisible()
})

test('instance audit log uses the management session and limits access by role', async ({ page }) => {
  let role = 'instance'
  let reads = 0
  await page.route('**/api/management/session', route => route.fulfill({json:{id:'operator-id',csrf_token:'fixture-proof',username:'operator',scope:{kind:role,domains:[]}}}))
  await page.route('**/api/admin/audit-log?*', route => {
    reads++
    return route.fulfill({json:{items:[{id:42, actor:'operator-42',action:'management.test',target:'target',detail:'',timestamp:1700000000}]}})
  })
  await page.goto('/admin/audit-log')
  await expect(page.getByText('operator-42',{exact:true}).first()).toBeVisible()
  const initial = reads
  expect(initial).toBeGreaterThan(0)
  role = 'domains'
  await page.reload()
  await expect(page).toHaveURL(/\/admin\/domains$/)
  expect(reads).toBe(initial)
  await page.route('**/api/management/session', route => route.fulfill({status:401}))
  await page.goto('/admin/audit-log')
  await expect(page).toHaveURL(/\/admin\/login\?reauth&audit-log$/)
})

test('instance sign-in history requires the installation session', async ({ page }) => {
  let role = 'instance'
  let reads = 0
  await page.route('**/api/management/session', route => route.fulfill({json:{id:'reviewer-id',csrf_token:'fixture-proof',username:'reviewer',scope:{kind:role,domains:[]}}}))
  await page.route('**/api/admin/auth-events?*', route => {
    reads++
    return route.fulfill({json:{items:[{account:'reader@example.test',channel:'imap',credential:'password',occurred_at:1700000000,product:'mailrs',result:'locked',source_ip:'192.0.2.1'}]}})
  })
  await page.goto('/admin/sign-ins')
  await expect(page.getByText('reader@example.test',{exact:true}).first()).toBeVisible()
  const initial = reads
  role = 'domains'
  await page.reload()
  await expect(page).toHaveURL(/\/admin\/domains$/)
  expect(reads).toBe(initial)
  await page.route('**/api/management/session', route => route.fulfill({status:401}))
  await page.goto('/admin/sign-ins')
  await expect(page).toHaveURL(/\/admin\/login\?reauth&sign-ins$/)
})

test('protocol password changes use the instance session and its CSRF token', async ({ page }) => {
  const account = 'reader@example.test'
  let scope = 'instance'
  let policy = 'inherit'
  await page.route('**/api/management/session', route => route.fulfill({
    json: { id:'operator-id',username: 'operator', scope: { kind:scope,domains:[]}, csrf_token: 'instance-csrf' },
  }))
  await page.route('**/api/admin/protocol-logins?*', route => route.fulfill({
    json: { days: 30, default: 'allow', policies: { [account]: policy }, items: [{
      account, channel: 'imap', password_last: null, password_logins: 0,
      app_password_last: null, app_password_logins: 0,
    }] },
  }))
  await page.route('**/api/admin/accounts/*/protocol-password', route => {
    expect(route.request().method()).toBe('PUT')
    expect(route.request().headers()['x-mailrs-admin-csrf']).toBe('instance-csrf')
    policy = route.request().postDataJSON().policy
    return route.fulfill({ status: 204 })
  })
  await page.goto('/admin/protocol-sign-ins')
  await page.getByRole('combobox', { name: /reader@example\.test/ }).selectOption('app-only')
  await expect.poll(() => policy).toBe('app-only')
  scope = 'domains'
  await page.reload()
  await expect(page).toHaveURL(/\/admin\/domains$/)
})

test('protocol password changes with an expired management session preserve the mailbox', async ({ page }) => {
  const profile = { address: 'reader@example.test', is_admin: false, permissions: [] }
  await page.route('**/api/**', route => route.fulfill({json:{items:[]}}))
  await page.route('**/api/auth/me', route => route.fulfill({json:profile}))
  await page.route('**/api/management/session', route => route.fulfill({json:{id:'operator-id',csrf_token:'fixture-proof',scope:{kind:'instance'},username:'operator'}}))
  await page.route('**/api/admin/protocol-logins?*', route => route.fulfill({status:401}))
  await page.goto('/login')
  await page.evaluate(who => localStorage.setItem('mailrs_auth', JSON.stringify(who)), profile)
  await page.goto('/admin/protocol-sign-ins')
  await expect(page).toHaveURL(/\/admin\/login\?reauth&protocol-sign-ins$/)
  expect(await page.evaluate(() => JSON.parse(localStorage.getItem('mailrs_auth') ?? 'null')?.address)).toBe(profile.address)
})

test('SMTP monitor requires an instance administrator before opening its live stream', async ({ page }) => {
  let scope = 'domains'
  let attempts = 0
  await page.route('**/api/management/session', route => route.fulfill({
    json: { id:'operator-id',csrf_token:'fixture-proof',username: 'operator', scope: { kind:scope,domains:[]} },
  }))
  await page.route('**/api/status', route => route.fulfill({json:{}}))
  await page.routeWebSocket('**/api/events/smtp', socket => {
    attempts++
    socket.close({code:1008, reason:'signed out'})
  })
  await page.goto('/protocol')
  await expect(page).toHaveURL(/\/admin\/domains$/)
  expect(attempts).toBe(0)
  scope = 'instance'
  await page.goto('/protocol')
  await expect(page).toHaveURL(/\/admin\/login\?reauth&protocol$/)
  expect(attempts).toBe(1)
})

test('outbound queue retry uses the instance session', async ({ page }) => {
  let scope = 'instance'
  let retries = 0
  await page.route('**/api/management/session', route => route.fulfill({
    json: { id:'operator-id',username: 'operator', scope: { kind:scope,domains:[]}, csrf_token: 'queue-csrf' },
  }))
  await page.route('**/api/admin/outbound/paused', route => route.fulfill({ json: { items: [] } }))
  await page.route('**/api/admin/queues', route => route.fulfill({
    json: { items: [{ id: 17, sender: 'alice@example.test', recipient: 'bob@example.test', status: 'retrying' }] },
  }))
  await page.route('**/api/queue/17/retry', route => {
    expect(route.request().method()).toBe('POST')
    expect(route.request().headers()['x-mailrs-admin-csrf']).toBe('queue-csrf')
    retries++
    return route.fulfill({ status: 204 })
  })
  await page.goto('/admin/queues')
  await page.getByRole('button', { name: 'Retry now' }).click()
  await page.getByRole('alertdialog').getByRole('button', { name: 'Retry now' }).click()
  await expect.poll(() => retries).toBe(1)
  scope = 'domains'
  await page.reload()
  await expect(page).toHaveURL(/\/admin\/domains$/)
})

test('screening records a hash with the instance session and refreshes its audit row', async ({ page }) => {
  const hash = 'a'.repeat(64)
  const reason = 'Attachment review fixture'
  let recorded = false
  await page.route('**/api/management/session', route => route.fulfill({json: {
    id: 'operator-id', username: 'operator', scope: {kind: 'instance'}, csrf_token: 'screening-proof',
  }}))
  await page.route('**/api/admin/screening/observations', route => route.fulfill({json: {
    observations: [], hashes: recorded ? [{
      id: 'record-id', sha256: hash, stance: 'deny', reason, actor: 'operator-id', at: 100,
    }] : [],
  }}))
  await page.route('**/api/admin/screening/hashes', route => {
    expect(route.request().method()).toBe('POST')
    expect(route.request().headers()['x-mailrs-admin-csrf']).toBe('screening-proof')
    expect(route.request().headers().authorization).toBeUndefined()
    expect(route.request().postDataJSON()).toEqual({sha256: hash, stance: 'deny', reason})
    recorded = true
    return route.fulfill({json: {id: 'record-id'}})
  })
  await page.goto('/admin/screening')
  await page.getByRole('textbox', {name: 'SHA-256'}).fill(hash)
  const reasonField = page.getByRole('textbox', {name: 'Hash reason'})
  await reasonField.fill(reason)
  await reasonField.press('Enter')
  await expect(page.getByRole('row').filter({hasText: hash})).toContainText(reason)
})

test('outbound suppression removal names the address and keeps the second recipient', async ({ page }) => {
  const first = 'first+test@example.test'
  const second = 'second@example.test'
  let items = [first, second]
  await page.route('**/api/management/session', route => route.fulfill({json: {
    id: 'operator-id', username: 'operator', scope: {kind: 'instance'}, csrf_token: 'removal-proof',
  }}))
  await page.route('**/api/admin/suppressions*', route => {
    if (route.request().method() === 'DELETE') {
      expect(route.request().headers()['x-mailrs-admin-csrf']).toBe('removal-proof')
      expect(new URL(route.request().url()).searchParams.get('address')).toBe(first)
      items = [second]
      return route.fulfill({status: 204})
    }
    return route.fulfill({json: {items: items.map(email => ({
      email, source: 'complaint', reason: 'recipient complaint', added_at: 42,
    }))}})
  })
  await page.goto('/admin/suppressions')
  const row = page.getByRole('row').filter({hasText: first})
  await row.getByRole('button', {name: 'Resume delivery'}).click()
  await page.getByRole('alertdialog').getByRole('button', {name: 'Resume delivery'}).click()
  await expect(row).toHaveCount(0)
  await expect(page.getByRole('row').filter({hasText: second})).toBeVisible()
})

test('a delegated operator retires their backup passkey and keeps the last key', async ({page}) => {
  let backup = true
  await page.route('**/api/management/session', route => route.fulfill({json:{
    id:'regional-id', username:'regional',scope:{kind:'domains',domains:['east.test']},csrf_token:'device-proof',
  }}))
  const first = {id:'first',label:'',current:true,enrolled_at:42}
  await page.route('**/api/management/passkeys', route => route.fulfill({json:{
    items:backup ? [first,{id:'backup',label:'Office key',current:false,enrolled_at:44}] : [first],
  }}))
  await page.route('**/api/management/passkeys/backup', route => {
    expect(route.request().method()).toBe('DELETE')
    expect(route.request().headers()['x-mailrs-admin-csrf']).toBe('device-proof')
    backup=false
    return route.fulfill({status:204})
  })
  await page.goto('/admin/passkeys')
  await page.getByRole('row').filter({hasText:'Office key'}).getByRole('button',{name:'Delete'}).click()
  const confirm = page.getByRole('alertdialog')
  await expect(confirm).toContainText('Office key')
  await confirm.getByRole('button',{name:'Delete'}).click()
  await expect(page.getByRole('row').filter({hasText:'Office key'})).toHaveCount(0)
  await expect(page.getByRole('row').filter({hasText:'First passkey'}).getByRole('button',{name:'Delete'})).toBeDisabled()
})

test('an instance administrator releases a recall batch with the management session', async ({page}) => {
  let released = 0
  await page.route('**/api/management/session', route => route.fulfill({json: {
    id: 'operator-id', username: 'operator', scope: {kind: 'instance'}, csrf_token: 'recall-proof',
  }}))
  await page.route('**/api/admin/rejudge/batches', route => route.fulfill({json: {items: [{
    observation: 'review-17', at: 1000, confirmed_at: 1100, conversations: 3,
    discarded_at: 0, pending: false, released_at: released, rules: [], would_hold: 3,
  }]}}))
  await page.route('**/api/admin/rejudge/batches/review-17/release', route => {
    expect(route.request().method()).toBe('POST')
    expect(route.request().headers()['x-mailrs-admin-csrf']).toBe('recall-proof')
    expect(route.request().headers().authorization).toBeUndefined()
    released = 1200
    return route.fulfill({json: {released: 3}})
  })
  await page.goto('/admin/recall-batches')
  const row = page.getByRole('row').filter({hasText: 'review-17'})
  await row.getByRole('button', {name: 'Put all back'}).click()
  await expect(row.getByRole('button')).toHaveCount(0)
  expect(released).toBe(1200)
})

test('a pending recall offers only the decision already recorded', async ({page}) => {
  let discarded = false
  await page.route('**/api/management/session', route => route.fulfill({json: {
    id: 'operator-id', username: 'operator', scope: {kind: 'instance'}, csrf_token: 'resume-proof',
  }}))
  await page.route('**/api/admin/rejudge/batches', route => route.fulfill({json: {items: [{
    observation: 'review-18', at: 1000, confirmed_at: 0, conversations: 0,
    discarded_at: discarded ? 1200 : 0, pending: !discarded,
    pending_decision: discarded ? undefined : 'discard', released_at: 0, rules: [], would_hold: 3,
  }]}}))
  await page.route('**/api/admin/rejudge/batches/review-18/discard', route => {
    expect(route.request().headers()['x-mailrs-admin-csrf']).toBe('resume-proof')
    discarded = true
    return route.fulfill({json: {would_hold: 3}})
  })
  await page.goto('/admin/recall-batches')
  const row = page.getByRole('row').filter({hasText: 'review-18'})
  await expect(row).toContainText('Discard requested')
  await expect(row.getByRole('button')).toHaveCount(1)
  await row.getByRole('button', {name: 'Discard'}).click()
  await page.getByRole('alertdialog').getByRole('button', {name: 'Discard'}).click()
  await expect(row).toContainText('Discarded')
  await expect(row.getByRole('button')).toHaveCount(0)
})

test('an operator registers and retires a service after a lost registration response', async ({page}) => {
  const name = 'Dispatch desk'
  let id = ''
  let attempts = 0
  let retired = false
  await page.route('**/api/management/session', route => route.fulfill({json: {
    id: 'operator-id', username: 'operator', scope: {kind: 'instance'}, csrf_token: 'service-proof',
  }}))
  const service = () => ({id,name,created_at:100,created_by:'operator-id',
    retired_at: retired ? 200 : null, retired_by: retired ? 'operator-id' : null})
  await page.route('**/api/management/services', route => route.fulfill({json:{items:id?[service()]:[]}}))
  await page.route('**/api/management/services/*', route => {
    expect(route.request().headers()['x-mailrs-admin-csrf']).toBe('service-proof')
    const requested = new URL(route.request().url()).pathname.split('/').pop()!
    if (id) expect(requested).toBe(id)
    if (route.request().method() === 'PUT') {
      expect(route.request().postDataJSON()).toEqual({name})
      id = requested
      attempts++
      if (attempts===1) return route.abort('failed')
      return route.fulfill({json:service()})
    }
    expect(route.request().method()).toBe('DELETE')
    retired=true
    return route.fulfill({status:204})
  })
  await page.goto('/admin/services')
  await page.getByRole('button',{name:'Register service'}).click()
  await page.getByRole('textbox',{name:'Name'}).fill(name)
  const save=page.getByRole('button',{name:'Save',exact:true})
  await save.click()
  await expect.poll(()=>attempts).toBe(1)
  await save.click()
  const row=page.getByRole('row').filter({hasText:name})
  await expect(row).toContainText(id)
  await row.getByRole('button',{name:'Retire',exact:true}).click()
  await page.getByRole('alertdialog').getByRole('button',{name:'Retire',exact:true}).click()
  await expect(row).toContainText('Retired')
  expect(attempts).toBe(2)
})

test('mailbox owner grants, rotates and revokes a service credential', async ({page})=>{
  const service='bed19231-7296-437d-a4b4-6958720575ab'
  const profile={address:'owner@example.test',display_name:'Owner'}
  await page.addInitScript(auth=>localStorage.setItem('mailrs_auth',JSON.stringify(auth)),profile)
  await page.route('**/api/**',route=>route.fulfill({json:{}}))
  await page.route('**/api/auth/me',route=>route.fulfill({json:profile}))
  await page.route('**/api/agent/keys',route=>route.fulfill({json:{items:[]}}))
  let grant: Record<string,unknown>|undefined
  let count=0
  await page.route('**/api/auth/service-grants',route=>route.fulfill({json:{items:grant?[grant]:[]}}))
  await page.route('**/api/auth/service-grants/*',route=>{
    if(route.request().method()==='DELETE'){
      grant!.status='revoked'
      return route.fulfill({status:204})
    }
    const body=route.request().postDataJSON()
    expect(body.actions).toEqual(['list_conversations','send_mail'])
    expect(body.send_as).toEqual(['ada@example.test'])
    expect(body.service_id).toBe(service)
    grant={...body,id:new URL(route.request().url()).pathname.split('/').pop(),credential_id:null,service_name:'Mail helper',status:'active'}
    return route.fulfill({status:201,json:grant})
  })
  await page.route('**/api/auth/service-grants/*/credential',route=>{
    expect(route.request().postDataJSON()).toEqual({previous_credential_id:grant!.credential_id})
    count++
    grant!.credential_id='credential-'+count
    return route.fulfill({json:{credential_id:grant!.credential_id,secret:'fixture-secret-'+count}})
  })
  await page.goto('/settings?tab=api-keys')
  const panel=page.getByRole('region',{name:'Mailbox service access'})
  await panel.getByRole('button',{name:'Grant access'}).click()
  await panel.getByLabel('Service ID').fill(service)
  await panel.getByLabel('Expires at').fill('2030-12-01T12:00')
  await panel.getByLabel('List conversations').check()
  await panel.getByLabel('Send mail from this mailbox').check()
  await panel.getByLabel(/Additional permitted sender addresses/).fill('ada@example.test')
  await panel.getByRole('button',{name:'Grant access'}).click()
  const row=panel.getByRole('row').filter({hasText:'Mail helper'})
  await expect(row).toContainText('ada@example.test')
  await row.getByRole('button',{name:'Issue credential'}).click()
  await expect(panel.locator('input[readonly]')).toHaveValue('fixture-secret-1')
  await row.getByRole('button',{name:'Rotate credential'}).click()
  await page.getByRole('alertdialog').getByRole('button',{name:'Confirm',exact:true}).click()
  await expect(panel.locator('input[readonly]')).toHaveValue('fixture-secret-2')
  await row.getByRole('button',{name:'Revoke access'}).click()
  await page.getByRole('alertdialog').getByRole('button',{name:'Confirm',exact:true}).click()
  await expect(row).toContainText('Revoked')
  await expect(panel.locator('input[readonly]')).toHaveCount(0)
})

test('the mailbox webhook table keeps the saved sender and thread filters', async ({ page }) => {
  const profile = {address:'owner@example.test', display_name:'Owner'}
  await page.addInitScript(auth=>localStorage.setItem('mailrs_auth',JSON.stringify(auth)),profile)
  await page.route('**/api/**',route=>route.fulfill({json:{}}))
  await page.route('**/api/auth/me',route=>route.fulfill({json:profile}))
  await page.route('**/api/agent/webhooks',route=>route.fulfill({json:{items:[{
    id:3,url:'https://receiver.test/incoming',active:true,event_type:'mail.received',created_at:1700000000,
    filter_sender:'filtered@example.test',filter_thread_id:'thread-345',
  }]}}))
  await page.goto('/settings?tab=webhooks')
  const row=page.getByRole('row').filter({hasText:'https://receiver.test/incoming'})
  await expect(row.getByRole('cell',{name:'filtered@example.test'})).toBeVisible()
  await expect(row.getByRole('cell',{name:'thread-345'})).toBeVisible()
})

test('an administrator saves authenticator backup codes and removes the factor after sign-in', async ({ page }) => {
  const first = { id: 'key', label: 'Desk', current: true, enrolled_at: 42 }
  const backup = 'a'.repeat(32)
  const second = 'b'.repeat(32)
  let enabled = false
  await page.route('**/api/management/session', route => route.fulfill({json: {
    id: 'regional-id', username: 'regional', scope: {kind: 'domains', domains: ['east.test']}, csrf_token: 'admin-proof',
  }}))
  await page.route('**/api/management/passkeys', route => route.fulfill({json: {items: [first], totp_enabled: enabled}}))
  await page.route('**/api/management/authenticator/*', route => {
    const req = route.request()
    expect(req.method()).toBe('POST')
    expect(req.headers()['x-mailrs-admin-csrf']).toBe('admin-proof')
    expect(req.headers().authorization).toBeUndefined()
    switch (new URL(req.url()).pathname.split('/').pop()) {
      case 'start':
        return route.fulfill({json: {flow: 'test-flow', secret: 'TESTSETUPKEY'}})
      case 'finish':
        expect(req.postDataJSON()).toEqual({code: '123456', flow: 'test-flow'})
        enabled = true
        return route.fulfill({json: {backup_codes: [backup, second]}})
      case 'remove':
        expect(req.postDataJSON()).toEqual({code: backup})
        enabled = false
        return route.fulfill({status: 204})
      default:
        throw new Error('Unexpected authenticator operation')
    }
  })
  await page.goto('/admin/passkeys')
  const panel = page.getByRole('region', {name: 'Authenticator app'})
  await panel.getByRole('button', {name: 'Set up authenticator'}).click()
  await expect(panel).toContainText('TESTSETUPKEY')
  await panel.getByLabel('Authenticator or backup code').fill('123456')
  await panel.getByRole('button', {name: 'Confirm enrollment'}).click()
  await expect(panel.locator('pre')).toHaveText(backup + '\n' + second)
  await expect(panel).not.toContainText('TESTSETUPKEY')
  await panel.getByRole('link', {name: 'Sign in with passkey'}).click()
  await expect(page).toHaveURL(/\/admin\/login\?reauth&passkeys$/)
  await expect(page.getByLabel('Authenticator or backup code (if enrolled)')).toBeVisible()
  await page.goto('/admin/passkeys')
  await expect(panel.locator('pre')).toHaveCount(0)
  await panel.getByLabel('Authenticator or backup code').fill(backup)
  await panel.getByRole('button', {name: 'Disable authenticator'}).click()
  await expect(page).toHaveURL(/\/admin\/login\?reauth&passkeys$/)
  expect(enabled).toBe(false)
})
