import { describe, expect, it } from 'vitest'

import { hasMailMarkdown, htmlMailMarkdown } from '../mail-markdown'

describe('Markdown in message bodies', () => {
  it('recognizes inline syntax inside prose, GFM and reference links', () => {
    for (const text of [
      '正文中**重要**。',
      '文字\n\nA | B\n--- | ---\na | b',
      '见 [附件][doc]\n\n[doc]: https://example.org',
      '正文[^注]。\n\n[^注]: 带有多个词的注解',
      '- [x] 第一项',
      '## 進捗',
      '```sql\nSELECT count\n```',
      '```mermaid\nflowchart LR\n A --> B\n```',
    ])
      expect(hasMailMarkdown(text)).toBe(true)
    for (const text of [
      '普通邮件。',
      'contact me@example.org',
      'https://example.org',
      'file_name.txt',
      '1. 第一项\n2. 第二项',
      '    Indented letterhead',
      '[1]: https://example.org',
    ])
      expect(hasMailMarkdown(text)).toBe(false)
  })
  it('keeps decorative separators and bare URLs in the plain email reader', () => {
    const text = [
      '        カードニュース',
      '────────────────────────',
      'ご案内はこちら',
      'https://example.org/news',
      '========================',
      '',
      '1. お申込み',
      '2. お問い合わせ',
      '------------------------',
      '',
      'お問い合わせ先 <info@example.org>',
    ].join('\n')
    expect(hasMailMarkdown(text)).toBe(false)
    expect(htmlMailMarkdown('<p>Newsletter</p>', text)).toBeNull()
    expect(hasMailMarkdown(text + '\n\n補足 **重要**')).toBe(true)
  })
  it('ignores HTML markup and hidden content and preserves visible source lines', () => {
    expect(
      htmlMailMarkdown(
        '<h1>News</h1><p><a href="https://example.org">Read</a></p><span hidden>**hide**</span>',
        null
      )
    ).toBeNull()
    expect(htmlMailMarkdown('<pre>开头\n\n**标题**\n- 一</pre>', null)).toEqual({
      body: '开头\n\n**标题**\n- 一',
      preferMarkdown: true,
    })
    expect(htmlMailMarkdown('<pre>    SELECT count\n    FROM mail  \n</pre>', null)).toBeNull()
    expect(htmlMailMarkdown('<div>    SELECT count<br>    FROM mail</div>', null)).toBeNull()
    expect(htmlMailMarkdown('<div>开头<br>**标题**</div>', null)).toEqual({
      body: '开头\n**标题**',
      preferMarkdown: true,
    })
    expect(
      htmlMailMarkdown('<div>**标题**</div><p><a href="https://example.org">网址</a></p>', null)
    ).toEqual({
      body: expect.stringContaining('[网址](https://example.org)'),
      preferMarkdown: false,
    })
  })
})
