import type { AttachmentInfo } from '../src/lib/types'
import type { Page } from '@playwright/test'

import { expect, test } from '@playwright/test'

/**
 * The reading pane's message header in a narrow window.
 *
 * At 768 px the reading pane is about 210 px wide. The five header
 * actions kept their width and squeezed the sender and date column to
 * nothing, so the date was laid out one character per line — 0 px wide
 * and 144 px tall in Chinese. Measured in a browser, because jsdom does
 * no layout and would report every box as 0 x 0 whether broken or not.
 */

const MESSAGES = [
  {
    attachments: [] as AttachmentInfo[],
    html_body: '',
    internal_date: 1754400000,
    recipients: 'a@golia.jp',
    sender: '山田 太郎 <taro@example.co.jp>',
    subject: '請求書の件',
    text_body: 'ご確認ください。',
    uid: 1,
  },
]

const THREADS = [
  {
    last_date: 1754400000,
    message_count: 1,
    participants: [MESSAGES[0].sender],
    received_count: 1,
    snippet: 'ご確認ください。',
    subject: MESSAGES[0].subject,
    thread_id: 't1',
    unread_count: 1,
  },
]
const BADGE_SUBJECT = 'タグ付きの未読メール'

async function openConversation(
  page: Page,
  lang: string,
  messages = MESSAGES,
  listOnly = false
) {
  await page.route('**/api/**', async (route) => {
    const path = new URL(route.request().url()).pathname
    if (path === '/api/mail/messages/1/attachments/1')
      return route.fulfill({
        contentType: 'image/gif',
        body: Buffer.from('R0lGODlhAQABAIAAAAAAAP///ywAAAAAAQABAAACAUwAOw==', 'base64'),
      })
    let json: unknown = {}
    if (/categories/.test(path)) json = []
    else if (path === '/api/labels') {
      json = [{ color: 'blue', created_at: 1754400000, id: 'tag-work', name: 'Review' }]
    } else if (/conversations\/t1$/.test(path)) json = messages
    else if (/conversations$/.test(path)) {
      const items = listOnly
        ? [
            { ...THREADS[0], unread_count: 0 },
            {
              ...THREADS[0],
              category: 'inbox',
              labels: ['tag-work'],
              last_date: THREADS[0].last_date - 1,
              subject: BADGE_SUBJECT,
              thread_id: 't2',
              unread_count: 12,
            },
          ]
        : THREADS
      json = { has_more: false, items, next_cursor: null }
    }
    await route.fulfill({ json, status: 200 })
  })
  await page.addInitScript((l) => {
    localStorage.setItem('mailrs_lang', l)
    localStorage.setItem(
      'mailrs_auth',
      JSON.stringify({
        accessible_domains: ['golia.jp'],
        address: 'a@golia.jp',
        display_name: 'A',
        permissions: [],
        token: 'stub',
      })
    )
  }, lang)
  await page.goto('/mail')
  const row = page.locator('[role="listitem"]').first()
  await row.waitFor()
  if (listOnly) return
  const box = await row.boundingBox()
  if (!box) throw new Error('no conversation row to open')
  await page.mouse.click(box.x + 60, box.y + box.height / 2)
}

test.use({ viewport: { height: 1024, width: 768 } })

test('the inbox tag and unread badge share a height and align with the subject', async ({
  page,
}) => {
  await openConversation(page, 'zh', MESSAGES, true)
  const row = page
    .getByRole('listitem')
    .filter({ has: page.getByText(BADGE_SUBJECT, { exact: true }) })
  const subject = row.getByText(BADGE_SUBJECT, { exact: true })
  const pills = [
    row.getByTitle('Review'),
    row.getByText('收件箱', { exact: true }),
    row.getByText('12', { exact: true }),
  ]
  for (const width of [768, 1440]) {
    await page.setViewportSize({ height: 1024, width })
    const subjectBox = (await subject.boundingBox())!
    for (const pill of pills) {
      await expect(pill).toBeVisible()
      const box = (await pill.boundingBox())!
      expect(box.height).toBe(20)
      expect(box.y + box.height / 2).toBeCloseTo(subjectBox.y + subjectBox.height / 2, 0)
    }
  }
})

for (const lang of ['zh', 'ja', 'en']) {
  test(`the date in the message header reads across, ${lang}`, async ({ page }) => {
    await openConversation(page, lang)
    const date = page.locator('article [data-message-date]').first()
    await expect(date).toBeVisible()
    const box = await date.boundingBox()
    if (!box) throw new Error('the date has no box')
    const lineHeight = await date.evaluate((el) => parseFloat(getComputedStyle(el).lineHeight))
    // a column wide enough for the date's words, and at most one break
    // between date and time
    expect(box.width).toBeGreaterThan(100)
    expect(box.height).toBeLessThanOrEqual(lineHeight * 2 + 1)
  })
}

test('a plain newsletter with separators keeps its plain text body', async ({ page }) => {
  await openConversation(page, 'en', [
    {
      ...MESSAGES[0],
      text_body: [
        '        カードニュース',
        '────────────────────────',
        'ご案内はこちら',
        'https://example.test/news',
        '========================',
        '',
        '1. お申込み',
        '2. お問い合わせ',
        '------------------------',
      ].join('\n'),
    },
  ])
  const message = page.locator('article[id="msg-1"]')
  await expect(message.getByText('ご案内はこちら', { exact: true })).toBeVisible()
  await expect(message.getByRole('link', { name: 'https://example.test/news' })).toBeVisible()
  await expect(message.getByText('========================', { exact: true })).toBeVisible()
  await expect(message.getByRole('region', { name: 'Markdown view' })).toHaveCount(0)
})

test('an HTML sign-in email keeps its formatting when its plain alternative looks like Markdown', async ({
  page,
}) => {
  await page.setViewportSize({ width: 1440, height: 960 })
  const href = 'https://example.test/sign-in'
  await openConversation(page, 'en', [
    {
      ...MESSAGES[0],
      html_body: `<table><tr><td><h1>Sign in to your account</h1><a href="${href}" style="display:inline-block;background-color:#234567;padding:12px">Continue</a></td></tr></table>`,
      text_body: '---\n\n' + `[Read the plain alternative](${href})`,
    },
  ])
  const reader = page.getByRole('region', { name: 'Markdown view' })
  const html = reader.getByRole('button', { name: 'HTML email' })
  await expect(html).toHaveAttribute('aria-pressed', 'true')
  const button = reader.getByRole('link', { name: 'Continue' })
  await expect(button).toHaveAttribute('href', `/api/proxy/link?url=${encodeURIComponent(href)}`)
  await expect(button).toHaveCSS('background-color', 'rgb(35, 69, 103)')
  await reader.getByRole('button', { name: 'Rendered Markdown' }).click()
  await expect(reader.getByRole('link', { name: 'Read the plain alternative' })).toHaveAttribute(
    'href',
    href
  )
  await expect(button).toHaveCount(0)
  await html.click()
  await expect(button).toBeVisible()
})

test('the body view buttons keep their positions and dimensions as selection changes', async ({
  page,
}) => {
  await openConversation(page, 'zh', [
    {
      ...MESSAGES[0],
      html_body: '<div>**本周进度**</div>',
    },
  ])
  const group = page.getByRole('group', { name: 'Markdown 视图' })
  const buttons = group.getByRole('button')
  await expect(buttons).toHaveCount(4)
  await page.evaluate(async () => {
    await document.fonts.ready
  })
  const measure = () =>
    buttons.evaluateAll((elements) =>
      elements.map((element) => {
        const { left, top, width, height } = element.getBoundingClientRect()
        const group = element.parentElement!.getBoundingClientRect()
        return [left - group.left, top - group.top, width, height]
      })
    )
  for (const width of [768, 1440]) {
    await page.setViewportSize({ height: 1024, width })
    const initial = await measure()
    for (const name of ['左原文右渲染', '原文', 'HTML 邮件', 'Markdown 渲染']) {
      const button = group.getByRole('button', { exact: true, name })
      await button.click()
      await expect(button).toHaveAttribute('aria-pressed', 'true')
      expect(await measure()).toEqual(initial)
    }
  }
})

test('mixed Markdown in an HTML-only message switches views and draws diagrams', async ({
  page,
}, testInfo) => {
  await page.setViewportSize({ width: 1440, height: 960 })
  const source = [
    '李总：',
    '',
    '## 本周进度',
    '',
    '普通正文里的 **需要您定的一件事**。',
    '',
    '| 项目 | 状态 |',
    '| --- | --- |',
    '| 邮件 | 完成 |',
    '',
    '[项目文档](https://example.test/guide)',
    '',
    '```rust',
    'fn main() {}',
    '```',
    '',
    '```mermaid',
    'flowchart LR',
    ' A[收信] --> B[回复]',
    '```',
    '',
    '```mermaid',
    'pie title 邮件',
    ' "完成" : 3',
    ' "待办" : 1',
    '```',
  ].join('\n')
  await openConversation(page, 'zh', [
    {
      ...MESSAGES[0],
      text_body: '',
      html_body: '<div>' + source.replaceAll('\n', '<br>') + '</div>',
    },
  ])
  const reader = page.getByRole('region', { name: 'Markdown 视图' })
  await expect(reader.getByRole('button', { name: 'Markdown 渲染' })).toHaveAttribute(
    'aria-pressed',
    'true'
  )
  await expect(reader.locator('strong')).toHaveText('需要您定的一件事')
  await expect(reader.getByRole('cell', { name: '完成' })).toBeVisible()
  await expect(reader.getByRole('link', { name: '项目文档' })).toHaveAttribute(
    'href',
    'https://example.test/guide'
  )
  await expect(reader.locator('code .hljs-keyword').first()).toBeVisible()
  const heading = reader.getByRole('heading', { name: '本周进度' })
  const fontSize = (element: Element) => parseFloat(getComputedStyle(element).fontSize)
  expect(await heading.evaluate(fontSize)).toBeGreaterThan(await reader.locator('p').first().evaluate(fontSize))
  const copy = await reader.getByRole('button', { name: '复制代码' }).boundingBox()
  const code = await reader.locator('pre').filter({ hasText: 'fn main' }).boundingBox()
  expect(copy!.y + copy!.height).toBeLessThanOrEqual(code!.y)

  for (const i of [0, 1])
    await expect(reader.frameLocator('iframe').nth(i).locator('#diagram svg')).toBeVisible()
  const themeButton = page.getByRole('button', { name: /^切换主题/ })
  for (const mode of ['light', 'dark']) {
    for (let clicks = 0; clicks < 3 && !(await themeButton.getAttribute('aria-label'))?.endsWith(mode); clicks++)
      await themeButton.click()
    const drawing = reader.frameLocator('iframe').first()
    await expect(drawing.locator('html')).toHaveCSS('color-scheme', mode)
    await expect(drawing.locator('#diagram svg')).toBeVisible()
  }
  await reader.getByRole('button', { name: '左原文右渲染' }).click()
  const raw = reader.locator('pre').filter({ hasText: '**需要您定的一件事**' })
  await expect(raw).toHaveText(source)
  expect((await raw.boundingBox())!.x).toBeLessThan(
    (await reader.locator('strong').boundingBox())!.x
  )
  await page.screenshot({ path: testInfo.outputPath('markdown-comparison.png') })
  await reader.getByRole('button', { name: '原文', exact: true }).click()
  await expect(reader.getByRole('table')).toHaveCount(0)
  await expect(raw).toBeVisible()
  await reader.getByRole('button', { name: 'HTML 邮件' }).click()
  await expect(reader.getByText('## 本周进度', { exact: false })).toBeVisible()
})

for (const format of ['HTML', 'Markdown']) {
  test(`the reading pane shows an attached CID image in ${format}`, async ({ page }) => {
    const contact = 'https://images.example.test/read.gif'
    const requests: string[] = []
    await page.route(contact, async route => {
      requests.push(route.request().url())
      await route.abort()
    })
    const parts = [
      { filename: 'notes.txt', size: 12, content_type: 'text/plain' },
      { filename: 'plot.gif', size: 34, content_type: 'image/gif', content_id: '<Chart@example.test>' },
    ]
    const html = '<p>Figures</p><img src="cid:chart@example.test" alt="Attached chart">'
    const markdown = `**Figures**\n\n![Attached chart](cid:chart@example.test)\n\n![Remote chart](${contact})`
    await openConversation(page, 'en', [{
      ...MESSAGES[0], attachments: parts,
      html_body: format === 'HTML' ? html : '', text_body: format === 'Markdown' ? markdown : '',
    }])
    const chart = page.getByRole('img', { name: 'Attached chart' })
    await expect(chart).toHaveAttribute('src', '/api/mail/messages/1/attachments/1')
    await expect.poll(() => chart.evaluate(el => (el as HTMLImageElement).naturalWidth)).toBe(1)
    expect(requests).toEqual([])
  })
}

test('Markdown heading and footnote links stay in their own message', async ({ page }) => {
  await page.setViewportSize({ width: 1440, height: 960 })
  const text_body = '[跳转](#小结-1)\n\n## 小结\n\n## 小结\n\n备注[^a]\n\n[^a]: 一条脚注'
  await openConversation(
    page,
    'zh',
    [1, 2].map((uid) => ({ ...MESSAGES[0], uid, text_body }))
  )
  const readers = page.getByRole('region', { name: 'Markdown 视图' })
  await expect(readers).toHaveCount(2)
  const original = page.url()
  for (const reader of await readers.all()) {
    await reader.getByRole('link', { name: '跳转' }).click()
    await expect(reader.getByRole('heading', { name: '小结' }).nth(1)).toBeFocused()
    const ref = reader.getByRole('link', { name: '1', exact: true })
    await ref.click()
    await expect(reader.locator('li').filter({ hasText: '一条脚注' })).toBeFocused()
    await reader.locator('li a').click()
    await expect(ref).toBeFocused()
  }
  expect(page.url()).toBe(original)
})

test('the reply caret stays on its text line', async ({ page }, testInfo) => {
  await page.setViewportSize({ width: 1440, height: 900 })
  await openConversation(page, 'en')
  const editor = page.locator('textarea:visible').last()
  await editor.fill('Hgj\nHgj')
  // Keep the real editor font metrics and padding. Distinct colours let us
  // measure the native caret separately from the glyphs and their antialiasing.
  await editor.evaluate((node) => {
    node.style.caretColor = 'magenta'
    node.style.color = 'green'
    node.style.background = 'white'
  })
  await editor.press('End')
  const fontSize = await editor.evaluate((node) => parseFloat(getComputedStyle(node).fontSize))
  await expect(async () => {
    const path = testInfo.outputPath('reply-caret.png')
    const capture = await editor.screenshot({ caret: 'initial', scale: 'css', path })
    const rows = await page.evaluate(async (encoded) => {
      const bytes = Uint8Array.from(atob(encoded), c => c.charCodeAt(0))
      const image = await createImageBitmap(new Blob([bytes], { type: 'image/png' }))
      const canvas = document.createElement('canvas')
      canvas.width = image.width
      canvas.height = image.height
      const context = canvas.getContext('2d')!
      context.drawImage(image, 0, 0)
      image.close()
      const { data } = context.getImageData(0, 0, canvas.width, canvas.height)
      const ink: number[] = []
      const caret: number[] = []
      for (let y = 0; y < canvas.height; y++) {
        let glyph = false
        let cursor = false
        for (let x = 0; x < canvas.width; x++) {
          const i = (y * canvas.width + x) * 4
          glyph ||= data[i + 1] > 80 && data[i] < 100 && data[i + 2] < 100
          cursor ||= data[i] > 180 && data[i + 1] < 100 && data[i + 2] > 180
        }
        if (glyph) ink.push(y)
        if (cursor) caret.push(y)
      }
      return { ink, caret }
    }, capture.toString('base64'))
    const split = rows.ink.findIndex((y, i) => i > 0 && y > rows.ink[i - 1] + 1)
    expect(split).toBeGreaterThan(0)
    expect(rows.caret.length).toBeGreaterThan(0)
    expect(rows.caret[0]).toBeGreaterThan(rows.ink[split - 1])
    expect(rows.caret.length).toBeLessThanOrEqual(Math.ceil(fontSize * 1.35))
    const centre = (lines: number[]) => (lines[0] + lines[lines.length - 1]) / 2
    expect(Math.abs(centre(rows.caret) - centre(rows.ink.slice(split)))).toBeLessThan(4)
    await testInfo.attach('reply-caret', { path, contentType: 'image/png' })
  }).toPass({ timeout: 6_000 })
})
