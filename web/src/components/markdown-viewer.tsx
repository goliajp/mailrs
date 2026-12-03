import 'highlight.js/styles/github-dark.css'

import type { AttachmentInfo } from '@/lib/types'
import type { Components, ExtraProps } from 'react-markdown'

import { useAtomValue } from 'jotai'
import { lazy, Suspense, useEffect, useId, useMemo, useRef, useState } from 'react'
import Markdown, { defaultUrlTransform } from 'react-markdown'
import rehypeHighlight from 'rehype-highlight'
import rehypeSlug from 'rehype-slug'
import remarkBreaks from 'remark-breaks'
import remarkGfm from 'remark-gfm'

import { ActionButton, ActionLink } from '@/components/ui/form-controls'
import { either, langAtom, useT } from '@/i18n'
import { inlineImageUrls, normalizeCid } from '@/lib/inline-attachments'
import { type LinkWarning, markLinkWarnings } from '@/lib/link-warnings'
import { scopeMarkdownAnchors } from '@/lib/markdown-anchors'
import { reasonText } from '@/lib/reasons'

const Diagram = lazy(() =>
  import('@/components/markdown-diagram').then((m) => ({ default: m.MarkdownDiagram }))
)

function CodeBlock({ children, node }: ExtraProps & React.HTMLAttributes<HTMLPreElement>) {
  const t = useT()
  const ref = useRef<HTMLPreElement>(null)
  const [copied, setCopied] = useState(false)

  const code = node?.children[0]
  const classes = code?.type === 'element' ? code.properties.className : undefined
  const lang = Array.isArray(classes)
    ? classes.find((name) => String(name).startsWith('language-'))
    : undefined

  const copy = async () => {
    await navigator.clipboard.writeText((ref.current?.textContent ?? '').replace(/\n$/, ''))
    setCopied(true)
    setTimeout(() => setCopied(false), 2000)
  }

  if (lang === 'language-mermaid' && code?.type === 'element') {
    const source = code.children
      .map((child) => (child.type === 'text' ? child.value : ''))
      .join('')
      .trimEnd()
    return (
      <Suspense fallback={<pre>{children}</pre>}>
        <Diagram key={source} source={source} />
      </Suspense>
    )
  }
  return (
    <div className="group relative">
      <pre className="overflow-x-auto" ref={ref}>
        {children}
      </pre>
      {lang && (
        <span className="bg-bg-secondary text-fg-muted absolute top-1 right-12 px-1 text-xs">
          {String(lang).slice('language-'.length)}
        </span>
      )}
      <ActionButton
        aria-label={t(either(copied, 'copy.toClipboard', 'copy.code'))}
        className="absolute top-1 right-1"
        density="compact"
        onClick={copy}
        type="button"
        variant="secondary"
      >
        {t(either(copied, 'copy.copiedBang', 'copy.short'))}
      </ActionButton>
    </div>
  )
}

const markdownComponents: Components = {
  // A plain-text email must not fetch a sender-controlled tracking image.
  pre: CodeBlock,
  a: ({ 'aria-describedby': describedBy, 'aria-label': label, children, href, id }) =>
    href && (/^(https?:|mailto:)/i.test(href) || href.startsWith('#')) ? (
      <ActionLink
        aria-describedby={describedBy}
        aria-label={label}
        href={href}
        id={id}
        onClick={
          href.startsWith('#')
            ? (event) => {
                event.preventDefault()
                let destination: string
                try {
                  destination = decodeURIComponent(href.slice(1))
                } catch {
                  return
                }
                const target =
                  document.getElementById(destination) ?? document.getElementById(href.slice(1))
                if (target) {
                  if (target.tabIndex < 0) target.tabIndex = -1
                  target.focus({ preventScroll: true })
                  target.scrollIntoView({ block: 'nearest' })
                }
              }
            : undefined
        }
        rel="noopener noreferrer"
        target={href.startsWith('#') ? undefined : '_blank'}
        variant="inline"
      >
        {children}
      </ActionLink>
    ) : (
      <>{children}</>
    ),
  img: ({ alt, src }) =>
    src ? <img alt={alt ?? ''} loading="lazy" src={src} /> : <span>{alt}</span>,
}

export function MarkdownViewer({
  attachments,
  body,
  linkWarnings,
  uid,
}: {
  attachments?: readonly AttachmentInfo[]
  body: string
  linkWarnings?: readonly LinkWarning[]
  uid?: number
}) {
  const images = useMemo(
    () => (uid !== undefined && attachments ? inlineImageUrls(uid, attachments) : undefined),
    [uid, attachments]
  )
  const prefix = 'mail-markdown-' + useId() + '-'
  const root = useRef<HTMLDivElement>(null)
  const t = useT()
  const lang = useAtomValue(langAtom)
  useEffect(() => {
    if (root.current && linkWarnings?.length)
      markLinkWarnings(
        root.current,
        linkWarnings,
        (w) => w.reasons.map((reason) => reasonText(reason, lang, t) ?? reason.code).join(' '),
        (reason) => window.confirm(t('link.warning.confirm', { reasons: reason }))
      )
  }, [body, linkWarnings, lang, t])
  return (
    <div ref={root}>
      <Markdown
        components={markdownComponents}
        rehypePlugins={[
          rehypeSlug,
          [scopeMarkdownAnchors, prefix],
          [rehypeHighlight, { plainText: ['mermaid'] }],
        ]}
        remarkPlugins={[remarkGfm, remarkBreaks]}
        urlTransform={(url, key, node) => {
          if (node.tagName === 'img' && key === 'src') {
            return /^cid:/i.test(url) ? (images?.get(normalizeCid(url.slice(4))) ?? '') : ''
          }
          return defaultUrlTransform(url)
        }}
      >
        {body}
      </Markdown>
    </div>
  )
}

export default MarkdownViewer
