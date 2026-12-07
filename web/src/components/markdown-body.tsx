import type { LinkWarning } from '@/lib/link-warnings'
import type { AttachmentInfo } from '@/lib/types'
import type { ReactNode } from 'react'

import { lazy, Suspense, useMemo, useState } from 'react'

import { ActionButton } from '@/components/ui/form-controls'
import { useT } from '@/i18n'
import { hasMailMarkdown } from '@/lib/mail-markdown'

const MarkdownViewer = lazy(() => import('@/components/markdown-viewer'))
const modes = ['rendered', 'split', 'original'] as const
const htmlModes = ['html', ...modes] as const

export function MarkdownBody({
  attachments,
  body,
  children,
  html,
  isOwn,
  linkWarnings,
  uid,
}: {
  attachments?: readonly AttachmentInfo[]
  body: string
  children: ReactNode
  html?: 'available' | 'default'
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
      html={html}
      isOwn={isOwn}
      key={body}
      linkWarnings={linkWarnings}
      uid={uid}
    >
      {children}
    </MarkdownViews>
  )
}

function MarkdownViews({
  attachments,
  body,
  children,
  html,
  isOwn,
  linkWarnings,
  uid,
}: {
  attachments?: readonly AttachmentInfo[]
  body: string
  children: ReactNode
  html?: 'available' | 'default'
  isOwn?: boolean
  linkWarnings?: readonly LinkWarning[]
  uid?: number
}) {
  const [mode, setMode] = useState<(typeof htmlModes)[number]>(
    html === 'default' ? 'html' : 'rendered'
  )
  const t = useT()
  const source = (
    <pre className="min-w-0 overflow-auto font-mono text-sm wrap-anywhere whitespace-pre-wrap">
      {body}
    </pre>
  )
  return (
    <section aria-label={t('read.markdown.view')} className="min-w-0">
      <div
        aria-label={t('read.markdown.view')}
        className={`mb-3 flex flex-wrap gap-1 ${html ? 'px-4 pt-3' : ''}`}
        role="group"
      >
        {(html ? htmlModes : modes).map((m) => (
          <ActionButton
            aria-pressed={mode === m}
            className="min-h-7"
            density="compact"
            key={m}
            onClick={() => setMode(m)}
            type="button"
            variant="viewToggle"
          >
            {t(`read.markdown.${m}`)}
          </ActionButton>
        ))}
      </div>
      {mode === 'html' ? (
        children
      ) : (
        <div
          className={`min-w-0 ${mode === 'split' ? 'grid grid-cols-2 items-start gap-3' : ''} ${html ? 'px-4 pb-3 select-text' : ''}`}
        >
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
      )}
    </section>
  )
}
