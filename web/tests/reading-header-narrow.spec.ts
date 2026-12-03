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

async function openConversation(page: Page, lang: string, messages = MESSAGES) {
  await page.route('**/api/**', async (route) => {
    const path = new URL(route.request().url()).pathname
    if (path === '/api/mail/messages/1/attachments/1')
      return route.fulfill({
        contentType: 'image/gif',
        body: Buffer.from('R0lGODlhAQABAIAAAAAAAP///ywAAAAAAQABAAACAUwAOw==', 'base64'),
      })
    let json: unknown = {}
    if (/categories/.test(path)) json = []
    else if (/conversations\/t1$/.test(path)) json = messages
    else if (/conversations$/.test(path)) {
      json = { has_more: false, items: THREADS, next_cursor: null }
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
  const box = await row.boundingBox()
  if (!box) throw new Error('no conversation row to open')
  await page.mouse.click(box.x + 60, box.y + box.height / 2)
}

test.use({ viewport: { height: 1024, width: 768 } })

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
