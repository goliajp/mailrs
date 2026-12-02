import 'highlight.js/styles/github-dark.css'

import type { Components, ExtraProps } from 'react-markdown'

import { useRef, useState } from 'react'
import Markdown from 'react-markdown'
import rehypeHighlight from 'rehype-highlight'
import remarkBreaks from 'remark-breaks'
import remarkGfm from 'remark-gfm'

import { ActionButton } from '@/components/ui/form-controls'
import { either, useT } from '@/i18n'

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
  img: ({ alt }) => <span>{alt}</span>,
}

export function MarkdownViewer({ body }: { body: string }) {
  return (
    <Markdown
      components={markdownComponents}
      rehypePlugins={[rehypeHighlight]}
      remarkPlugins={[remarkGfm, remarkBreaks]}
    >
      {body}
    </Markdown>
  )
}

export default MarkdownViewer
