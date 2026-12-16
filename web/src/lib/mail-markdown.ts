import remarkGfm from 'remark-gfm'
import remarkParse from 'remark-parse'
import TurndownService from 'turndown'
import { gfm } from 'turndown-plugin-gfm'
import { unified } from 'unified'
import { EXIT, visit } from 'unist-util-visit'

import { splitTextEmail } from '@/lib/email-split'

const markdownParser = unified().use(remarkParse).use(remarkGfm)
const markdownNodes = new Set([
  'delete',
  'emphasis',
  'footnoteReference',
  'image',
  'imageReference',
  'inlineCode',
  'linkReference',
  'strong',
  'table',
])

/** Require an explicit Markdown signal before changing the reader's view. */
export function hasMailMarkdown(source: string): boolean {
  if (!/[#*_~`|[!]/.test(source)) return false
  let found = false
  visit(markdownParser.parse(source), (node) => {
    // Mail often has separators, underlined titles, indentation, numbered
    // lines and bare URLs. CommonMark can parse these without any intent to
    // write Markdown. Keep rendering them in messages with a stronger signal.
    const offset = node.position?.start.offset
    const marker = offset === undefined ? '' : source[offset]
    if (
      markdownNodes.has(node.type) ||
      (node.type === 'heading' && marker === '#') ||
      (node.type === 'code' && (marker === '`' || marker === '~')) ||
      (node.type === 'link' && marker === '[') ||
      (node.type === 'listItem' && node.checked != null)
    ) {
      found = true
      return EXIT
    }
  })
  return found
}

const converter = new TurndownService({ codeBlockStyle: 'fenced', headingStyle: 'atx' })
converter.use(gfm)
// The visible text already contains Markdown. Escaping it here recreates the original bug.
converter.escape = (text) => text

export function htmlMailMarkdown(
  html: string,
  alternative: null | string
): null | { body: string; preferMarkdown: boolean } {
  const template = document.createElement('template')
  template.innerHTML = html
  const content = template.content
  content
    .querySelectorAll('script,style,template,head,iframe,object,[hidden],[aria-hidden="true"]')
    .forEach((e) => e.remove())
  for (const el of content.querySelectorAll<HTMLElement>('[style]')) {
    if (el.style.display === 'none' || el.style.visibility === 'hidden') el.remove()
  }
  const block = content.ownerDocument.createElement('div')
  block.append(content)
  // Detect literal syntax before converting tags, so a newsletter's HTML
  // links, headings or table layout do not turn on the Markdown reader.
  const visible = block.cloneNode(true) as HTMLElement
  visible.querySelectorAll('br').forEach((e) => e.replaceWith('\n'))
  visible.querySelectorAll('p,div,li,tr,section,pre').forEach((e) => e.append('\n'))
  const text = visible.textContent
  if (!hasMailMarkdown(text)) {
    const fallback = alternative ? splitTextEmail(alternative).body : ''
    return hasMailMarkdown(fallback) ? { body: fallback, preferMarkdown: false } : null
  }
  const pre = block.querySelector('pre:only-child')
  if (
    pre &&
    pre.textContent.trim() === text.trim() &&
    !pre.querySelector('code[class*="language-"]')
  )
    return { body: pre.textContent, preferMarkdown: true }
  if (
    !block.querySelector(
      'a[href],img,table,ul,ol,pre,code,strong,b,em,i,h1,h2,h3,h4,h5,h6,blockquote,hr'
    )
  )
    return { body: text.replace(/\n+$/, ''), preferMarkdown: true }
  return { body: converter.turndown(block), preferMarkdown: false }
}
