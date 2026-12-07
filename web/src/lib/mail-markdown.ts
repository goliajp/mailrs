import remarkGfm from 'remark-gfm'
import remarkParse from 'remark-parse'
import TurndownService from 'turndown'
import { gfm } from 'turndown-plugin-gfm'
import { unified } from 'unified'
import { EXIT, visit } from 'unist-util-visit'

import { splitTextEmail } from '@/lib/email-split'

const markdownParser = unified().use(remarkParse).use(remarkGfm)
const markdownNodes = new Set([
  'blockquote',
  'code',
  'definition',
  'delete',
  'emphasis',
  'footnoteDefinition',
  'footnoteReference',
  'heading',
  'image',
  'imageReference',
  'inlineCode',
  'linkReference',
  'list',
  'strong',
  'table',
  'thematicBreak',
])

/** Recognize parsed syntax anywhere in the message, including a single inline span. */
export function hasMailMarkdown(source: string): boolean {
  if (!/[#*_~`|[<>!+=\\-]|^(?: {4}|\t)[ \t]*\S|^\s*\d+[.)]\s/m.test(source)) return false
  let found = false
  visit(markdownParser.parse(source), (node) => {
    // A bare email address or URL is also a GFM link. Only an explicitly
    // written link should change how an otherwise plain letter is displayed.
    const offset = node.position?.start.offset
    if (
      markdownNodes.has(node.type) ||
      (node.type === 'link' && offset !== undefined && ['<', '['].includes(source[offset]))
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
