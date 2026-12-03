import type { LinkWarning } from '@/lib/link-warnings'
import type { AttachmentInfo } from '@/lib/types'
import type { ReactNode } from 'react'

import { lazy, Suspense, useMemo, useState } from 'react'

import { ActionButton } from '@/components/ui/form-controls'
import { useT } from '@/i18n'
import { hasMailMarkdown } from '@/lib/mail-markdown'

const MarkdownViewer = lazy(() => import('@/components/markdown-viewer'))
const modes = ['rendered', 'split', 'original'] as const

export function MarkdownBody({
  attachments,
  body,
  children,
  isOwn,
  linkWarnings,
  uid,
}: {
  attachments?: readonly AttachmentInfo[]
  body: string
  children: ReactNode
  isOwn?: boolean
  linkWarnings?: readonly LinkWarning[]
  uid?: number
}) {
  const detected = useMemo(() => hasMailMarkdown(body), [body])
  if (!detected) return children
  return (
    <MarkdownViews
      attachments={attachments}
      body={body}
      isOwn={isOwn}
      key={body}
      linkWarnings={linkWarnings}
      uid={uid}
    />
  )
}

function MarkdownViews({
  attachments,
  body,
  isOwn,
  linkWarnings,
  uid,
}: {
  attachments?: readonly AttachmentInfo[]
  body: string
  isOwn?: boolean
  linkWarnings?: readonly LinkWarning[]
  uid?: number
}) {
  const [mode, setMode] = useState<(typeof modes)[number]>('rendered')
  const t = useT()
  const source = (
    <pre className="min-w-0 overflow-auto font-mono text-sm wrap-anywhere whitespace-pre-wrap">
      {body}
    </pre>
  )
  return (
    <section aria-label={t('read.markdown.view')} className="min-w-0">
      <div aria-label={t('read.markdown.view')} className="mb-3 flex flex-wrap gap-1" role="group">
        {modes.map((m) => (
          <ActionButton
            aria-pressed={mode === m}
            density="compact"
            key={m}
            onClick={() => setMode(m)}
            type="button"
            variant={mode === m ? 'primary' : 'secondary'}
          >
            {t(`read.markdown.${m}`)}
          </ActionButton>
        ))}
      </div>
      <div className={mode === 'split' ? 'grid min-w-0 grid-cols-2 items-start gap-3' : 'min-w-0'}>
        {mode !== 'rendered' && source}
        {mode !== 'original' && (
          <div
            className={`prose prose-sm max-w-none min-w-0 overflow-x-auto wrap-anywhere ${isOwn ? 'text-white' : 'text-fg'}`}
          >
            <Suspense fallback={source}>
              <MarkdownViewer
                attachments={attachments}
                body={body}
                linkWarnings={linkWarnings}
                uid={uid}
              />
            </Suspense>
          </div>
        )}
      </div>
    </section>
  )
}
