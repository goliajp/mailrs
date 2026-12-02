import type { ReactNode } from 'react'

import { lazy, Suspense } from 'react'

const MarkdownViewer = lazy(() => import('@/components/markdown-viewer'))

// A GFM delimiter row can omit both outer pipes and can include alignment colons.
const tableDelimiter = /^ {0,3}\|?[ \t]*:?-+:?[ \t]*(?:\|[ \t]*:?-+:?[ \t]*)+\|?[ \t]*\r?$/m
const markdownSyntax =
  /^ {0,3}(?:`{3,}|~{3,}|#{1,6}\s|>\s|[-*+]\s|\d+[.)]\s)|\*\*\S|__\S|`[^`\n]+`|\[[^\]\n]+\]\([^)\n]+\)|~~[^~\n]+~~|(?:^|[\s(])(?:\*[^*\s][^*\n]*\*|_[^_\s][^_\n]*_)(?=\s|[.,!?)]|$)/m

export function MarkdownBody({
  body,
  children,
  isOwn,
}: {
  body: string
  children: ReactNode
  isOwn?: boolean
}) {
  if (!markdownSyntax.test(body) && !tableDelimiter.test(body)) return children
  return (
    <div
      className={`prose prose-sm max-w-none overflow-x-auto ${isOwn ? 'text-white' : 'text-fg'}`}
    >
      <Suspense fallback={children}>
        <MarkdownViewer body={body} />
      </Suspense>
    </div>
  )
}
