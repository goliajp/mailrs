import type { Page } from '@playwright/test'

import { expect, test } from '@playwright/test'

/**
 * The keyboard, end to end in the real app with the API stubbed: moving
 * through the list, and the action keys reaching the endpoints the action
 * table names for them — including `z` taking the last one back.
 */

const THREADS = ['t1', 't2', 't3'].map((id, i) => ({
  last_date: 1754400000 - i * 1000,
  message_count: 1,
  participants: [`sender${i}@example.com`],
  received_count: 1,
  snippet: `snippet ${i}`,
  subject: `Subject ${i + 1}`,
  thread_id: id,
  unread_count: 0,
}))

async function app(page: Page, withImage = false): Promise<string[]> {
  const calls: string[] = []
  await page.route('**/api/**', async (route) => {
    const req = route.request()
    const path = new URL(req.url()).pathname
    if (req.method() !== 'GET') calls.push(`${req.method()} ${path}`)
    if (withImage && path.endsWith('/attachments/0')) {
      await route.fulfill({ body: Buffer.from('iVBORw0KGgoAAAANSUhEUgAAAAIAAAACCAIAAAD91JpzAAAAEklEQVR4nGNkYPjPwMDAxAAGAAsfAQMU4wsAAAAAAElFTkSuQmCC', 'base64'), contentType: 'image/png' })
      return
    }
    let json: unknown = {}
    if (/conversations$/.test(path) && req.method() === 'GET')
      json = { has_more: false, items: THREADS, next_cursor: null }
    else if (/categories|labels$|saved-searches$|rules$|sessions$/.test(path)) json = []
    else if (/conversations\/t\d$/.test(path) && req.method() === 'GET') json = [message(path, withImage)]
    // the action endpoints answer 204, as the server does
    if (req.method() !== 'GET') {
      await route.fulfill({ body: '', status: 204 })
      return
    }
    await route.fulfill({ json, status: 200 })
  })
  await page.addInitScript(() => {
    localStorage.setItem(
      'mailrs_auth',
      JSON.stringify({
        accessible_domains: ['example.com'],
        address: 'a@example.com',
        display_name: 'A',
        is_admin: false,
        is_super: false,
        permissions: [],
        token: 'stub',
      })
    )
  })
  await page.setViewportSize({ height: 900, width: 1440 })
  await page.goto('/mail')
  await expect(current(page)).toHaveAccessibleName(/Subject 1/)
  // the reading pane's actions are there once the open conversation's row is
  await expect(page.getByRole('button', { name: 'Archive' }).first()).toBeVisible()
  // keys go to the page, not to a field that happens to hold focus
  await page.evaluate(() => (document.activeElement as HTMLElement | null)?.blur())
  return calls
}

function message(path: string, withImage = false) {
  const n = Number(path.slice(-1))
  return {
    attachments: withImage ? [{ filename: 'photo.png', content_type: 'image/png', size: 68 }] : [],
    html_body: '',
    internal_date: 1754400000,
    recipients: 'a@example.com',
    sender: `sender${n - 1}@example.com`,
    subject: `Subject ${n}`,
    text_body: `body ${n}`,
    uid: n,
  }
}

const current = (page: Page) => page.locator('[aria-current="true"]').first()

test('j and k move through the list', async ({ page }) => {
  await app(page)
  await page.keyboard.press('j')
  await expect(current(page)).toHaveAccessibleName(/Subject 2/)
  await page.keyboard.press('j')
  await expect(current(page)).toHaveAccessibleName(/Subject 3/)
  await page.keyboard.press('k')
  await expect(current(page)).toHaveAccessibleName(/Subject 2/)
})

test('s stars, e archives and z takes the archive back', async ({ page }) => {
  const calls = await app(page)
  await page.keyboard.press('s')
  await expect.poll(() => calls).toContain('POST /api/conversations/t1/star')
  await page.keyboard.press('e')
  await expect.poll(() => calls).toContain('POST /api/conversations/t1/archive')
  // what can be taken back is known once the archive has succeeded
  await expect(page.getByRole('button', { name: 'Undo' })).toBeVisible()
  await page.keyboard.press('z')
  await expect.poll(() => calls).toContain('POST /api/conversations/t1/unarchive')
})

test('# moves the open conversation to the trash', async ({ page }) => {
  const calls = await app(page)
  await page.keyboard.press('#')
  await expect.poll(() => calls).toContain('DELETE /api/conversations/t1')
})

test('x selects for a batch action', async ({ page }) => {
  await app(page)
  await page.keyboard.press('x')
  await expect(page.getByText('1 selected')).toBeVisible()
})

test('? shows the shortcuts and Escape closes them', async ({ page }) => {
  await app(page)
  await page.keyboard.press('?')
  await expect(page.getByText('Keyboard Shortcuts')).toBeVisible()
  await page.keyboard.press('Escape')
  await expect(page.getByText('Keyboard Shortcuts')).toBeHidden()
})

test('choosing an address-book contact sends one recipient per mailbox', async ({ page }) => {
  await app(page)
  const name = 'Patel, Mira <mira@example.com>'
  await page.route('**/api/contacts?**', (route) => route.fulfill({ json: [name] }))
  await page.route('**/api/mail/drafts', (route) => route.fulfill({ json: { id: 1 } }))
  await page.route('**/api/mail/send', (route) => route.fulfill({ json: { success: true } }))
  await page.goto('/')
  await page.locator('[aria-keyshortcuts="C"]').first().click()
  const to = page.getByPlaceholder('recipient@example.com')
  await to.fill('"Lee, Avery" <lee@example.com>; Patel')
  await expect(page.getByRole('option', { name })).toBeVisible()
  await to.press('ArrowDown')
  await to.press('Enter')
  await expect(to).toHaveValue('"Lee, Avery" <lee@example.com>; "Patel, Mira" <mira@example.com>, ')
  await page.getByLabel('Subject', { exact: true }).fill('Meeting')
  await page.locator('textarea:visible').first().fill('Please confirm.')
  const send = page.waitForRequest((req) => new URL(req.url()).pathname === '/api/mail/send')
  await page.getByRole('button', { name: 'Send', exact: true }).click()
  expect((await send).postDataJSON().to).toEqual([
    '"Lee, Avery" <lee@example.com>',
    '"Patel, Mira" <mira@example.com>',
  ])
})

test('a draft remains editable when a pasted image needs replacing', async ({ page }) => {
  await app(page)
  await page.route('**/api/mail/drafts', (route) => route.fulfill({ json: { id: 1 } }))
  await page.route('**/api/mail/send', (route) =>
    route.fulfill({ json: { code: 'inline_image_unavailable' }, status: 409 })
  )
  await page.goto('/')
  await page.locator('[aria-keyshortcuts="C"]').first().click()
  await page.getByPlaceholder('recipient@example.com').fill('reader@example.org')
  const subject = page.getByLabel('Subject', { exact: true })
  await subject.fill('Site photos')
  const body = page.locator('textarea:visible').first()
  await body.fill('Photos from the visit.')
  await page.getByRole('button', { name: 'Send', exact: true }).click()
  await expect(page.getByText('A pasted image is unavailable. Remove it or paste it again before sending.', { exact: true })).toBeVisible()
  await expect(subject).toHaveValue('Site photos')
  await expect(body).toHaveValue('Photos from the visit.')
  await body.fill('I will send the photos separately.')
  await page.route('**/api/mail/send', (route) => route.fulfill({ json: { success: true } }))
  await page.getByRole('button', { name: 'Send', exact: true }).click()
  await expect(subject).toBeHidden()
})

for (const autosaveInFlight of [false, true]) {
  const timing = autosaveInFlight ? 'during autosave' : 'before autosave'
  test(`sending a reply by keyboard ${timing} uses the edited body and the saved draft`, async ({
    page,
  }) => {
    await app(page)
    let finishSave!: () => void
    const saving = new Promise<void>((resolve) => {
      finishSave = resolve
    })
    const sent: Record<string, unknown>[] = []
    await page.route('**/api/mail/drafts', async (route) => {
      await saving
      await route.fulfill({ json: { id: 37 } })
    })
    await page.route('**/api/mail/send', (route) => {
      sent.push(route.request().postDataJSON())
      return route.fulfill({ json: { success: true, message_id: '<reply@example.com>' } })
    })
    await page
      .locator('article[id^="msg-"]')
      .getByRole('button', { name: 'Reply', exact: true })
      .click()
    const body = page.locator('textarea:visible').first()
    const draft = page.waitForRequest(
      (req) => req.method() === 'POST' && new URL(req.url()).pathname === '/api/mail/drafts'
    )
    try {
      if (autosaveInFlight) {
        await body.fill('First draft.')
        await draft
      }
      await body.fill('Reply before the draft finishes saving.')
      await body.press('ControlOrMeta+Enter')
      await draft
      expect(sent).toHaveLength(0)
    } finally {
      finishSave()
    }
    await expect.poll(() => sent.length).toBe(1)
    expect(sent[0]).toMatchObject({
      draft_id: 37,
      reply_to_thread_id: 't1',
      to: ['sender0@example.com'],
    })
    expect(sent[0].body).toContain('Reply before the draft finishes saving.')
  })
}

test('an unconfirmed reply keeps its draft and asks the sender to check Sent', async ({ page }) => {
  await app(page)
  let attempts = 0
  await page.route('**/api/mail/drafts', (route) => route.fulfill({ json: { id: 37 } }))
  await page.route('**/api/mail/send', (route) => {
    attempts++
    return route.abort('connectionreset')
  })
  await page.locator('article[id^="msg-"]').getByRole('button', { name: 'Reply', exact: true }).click()
  const body = page.locator('textarea:visible').first()
  await body.fill('See you on Tuesday.')
  await body.press('ControlOrMeta+Enter')
  await expect(page.getByText('Mailrs could not confirm this send. Check Sent before sending again.', { exact: true })).toBeVisible()
  await expect(body).toHaveValue('See you on Tuesday.')
  await expect(page.getByRole('button', { name: 'Retry', exact: true })).toHaveCount(0)
  expect(attempts).toBe(1)
  await test.info().attach('unconfirmed-reply', { body: await page.screenshot(), contentType: 'image/png' })
})

test('typed reply survives moving from desktop to phone width', async ({ page }) => {
  await app(page)
  await page.route('**/api/mail/drafts', (route) => route.fulfill({ json: { id: 37 } }))
  await page.locator('article[id^="msg-"]').getByRole('button', { name: 'Reply', exact: true }).click()
  const body = page.locator('textarea:visible').first()
  await body.fill('Reply written before resize.')
  await expect(body).toHaveValue('Reply written before resize.')
  await body.evaluate((el: HTMLTextAreaElement) => el.setSelectionRange(6, 13))
  await page.setViewportSize({ width: 390, height: 844 })
  await expect(page.getByRole('navigation').getByRole('link', { name: 'Settings' }).filter({ visible: true })).toBeVisible()
  await expect(body).toHaveValue('Reply written before resize.')
  await expect(body).toBeFocused()
  expect(await body.evaluate((el: HTMLTextAreaElement) => [el.selectionStart, el.selectionEnd])).toEqual([6, 13])
  await test.info().attach('resized-reply', { body: await page.screenshot(), contentType: 'image/png' })
  await body.fill('Edited on my phone.')
  await page.setViewportSize({ width: 1440, height: 900 })
  await expect(page.getByRole('button', { name: 'Hide folders' })).toBeVisible()
  await expect(body).toHaveValue('Edited on my phone.')
})

test('a reply awaiting its receipt stays in flight across a layout change', async ({ page }) => {
  await app(page)
  let finish!: () => void
  const pending = new Promise<void>((resolve) => { finish = resolve })
  let attempts = 0
  await page.route('**/api/mail/drafts', (route) => route.fulfill({ json: { id: 37 } }))
  await page.route('**/api/mail/send', async (route) => {
    attempts++
    await pending
    await route.fulfill({ json: { success: true, message_id: 'reply@example.com' } })
  })
  await page.locator('article[id^="msg-"]').getByRole('button', { name: 'Reply', exact: true }).click()
  const body = page.locator('textarea:visible').first()
  await body.fill('This reply should arrive once.')
  await body.press('ControlOrMeta+Enter')
  try {
    await expect.poll(() => attempts).toBe(1)
    await page.setViewportSize({ width: 390, height: 844 })
    await expect(page.getByRole('navigation').getByRole('link', { name: 'Settings' }).filter({ visible: true })).toBeVisible()
    await expect(body).toHaveValue('This reply should arrive once.')
    await expect(page.getByRole('button', { name: 'Sending…', exact: true })).toBeDisabled()
  } finally {
    finish()
  }
  await expect(body).toBeHidden()
  expect(attempts).toBe(1)
})

test('floating drafts remain editable when the window narrows', async ({ page }) => {
  await app(page)
  const saved = new Map<number, string>()
  await page.route('**/api/mail/drafts', (route) => {
    if (route.request().method() !== 'POST') return route.fallback()
    const draft = route.request().postDataJSON() as { body: string; id?: number }
    const id = draft.id ?? saved.size + 1
    saved.set(id, draft.body)
    return route.fulfill({ json: { id, success: true } })
  })
  for (const subject of ['First draft', 'Second draft']) {
    await page.keyboard.press('c')
    const editor = page.getByRole('dialog').last()
    await editor.getByLabel('Subject', { exact: true }).fill(subject)
    await editor.getByPlaceholder('Write your message…').fill(subject + ' body')
    await editor.getByPlaceholder('Write your message…').blur()
  }
  await page.setViewportSize({ width: 390, height: 844 })
  for (const subject of ['Second draft', 'First draft']) {
    const editor = page.getByRole('dialog', { name: subject, exact: true })
    const body = editor.getByPlaceholder('Write your message…')
    await expect(body).toHaveValue(subject + ' body')
    const bounds = await editor.boundingBox()
    if (!bounds) throw new Error('The draft window disappeared')
    await page.mouse.move(195, 360)
    await page.mouse.wheel(bounds.x < 0 ? -390 : 390, 0)
    await expect(editor).toBeInViewport({ ratio: 0.95 })
    await body.click()
    await expect(body).toBeFocused()
    await body.fill(subject + ' revised')
    await expect.poll(() => [...saved.values()]).toContain(subject + ' revised')
    await test.info().attach(subject, { body: await page.screenshot(), contentType: 'image/png' })
  }
  expect([...saved.values()].sort()).toEqual(['First draft revised', 'Second draft revised'])
  await expect.poll(() => page.evaluate(() => document.documentElement.scrollWidth)).toBe(390)
  await page.setViewportSize({ width: 1440, height: 900 })
  for (const subject of ['First draft', 'Second draft']) {
    await expect(
      page.getByRole('dialog', { name: subject }).getByPlaceholder('Write your message…')
    ).toHaveValue(subject + ' revised')
  }
})

test('archive notification has a uniform frame and supports Undo on narrow screens', async ({
  page,
}, testInfo) => {
  const calls = await app(page)
  await page.keyboard.press('e')
  const undo = page.getByRole('button', { name: 'Undo' })
  await expect(undo).toBeVisible()
  await page.setViewportSize({ width: 390, height: 844 })
  const notification = page.locator('[data-component="toast"]').filter({ has: undo })
  await expect(notification).toHaveCSS('border-radius', '0px')
  const box = await notification.evaluate((element) => {
    const style = getComputedStyle(element)
    const rect = element.getBoundingClientRect()
    return {
      left: rect.left,
      right: rect.right,
      leftBorder: style.borderLeft,
      rightBorder: style.borderRight,
    }
  })
  expect(box.leftBorder).toBe(box.rightBorder)
  expect(box.left).toBeGreaterThanOrEqual(0)
  expect(box.right).toBeLessThanOrEqual(390)
  await notification.screenshot({ path: testInfo.outputPath('notification.png') })
  await undo.click()
  await expect.poll(() => calls).toContain('POST /api/conversations/t1/unarchive')
})

test('the row menu stays inside the viewport at the bottom right and after resize', async ({ page }) => {
  await app(page)
  await current(page).evaluate((row) => {
    row.dispatchEvent(new MouseEvent('contextmenu', { bubbles: true, cancelable: true, button: 2, clientX: 1439, clientY: 899 }))
  })
  const menu = page.getByRole('menu')
  await expect(menu.getByRole('menuitem').first()).toBeFocused()
  for (const [width, height] of [[1440, 900], [1080, 620]]) {
    await page.setViewportSize({ width, height })
    await expect.poll(async () => {
      const rect = await menu.boundingBox()
      return rect !== null && rect.x >= 8 && rect.y >= 8 &&
        rect.x + rect.width <= width - 8 && rect.y + rect.height <= height - 8
    }).toBe(true)
  }
  await page.keyboard.press('Escape')
  await expect(menu).toHaveCount(0)
})

for (const width of [390, 1440]) {
  test(`image preview opens from the keyboard and restores focus at ${width}px`, async ({ page }) => {
    await app(page, true)
    if (width === 390) {
      await page.setViewportSize({ height: 844, width })
      await page.goto('/mail')
      await page.getByRole('listitem').first().click()
    }
    const thumbnail = page.getByTitle('photo.png - click to enlarge').first()
    await thumbnail.focus()
    await page.keyboard.press('Enter')
    const dialog = page.getByRole('dialog', { name: 'Image preview: photo.png' })
    await expect(dialog.getByRole('button', { name: 'Close preview' })).toBeFocused()
    await expect(dialog.getByRole('img')).toHaveJSProperty('naturalWidth', 2)
    await page.keyboard.press('Escape')
    await expect(dialog).toHaveCount(0)
    await expect(thumbnail).toBeFocused()
  })
}
