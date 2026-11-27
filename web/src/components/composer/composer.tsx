import type { Composer as ComposerState } from './use-composer'
import type { ComposerAi } from './use-composer-ai'

import { lazy, type ReactNode, Suspense, useCallback, useState } from 'react'

import { AttachmentsNotIncluded } from '@/components/attachments-not-included'
import { AutosaveWarning } from '@/components/autosave-warning'
import { ComposerSkeleton } from '@/components/composer-skeleton'
import { type Key, useT } from '@/i18n'

import { ComposerActions } from './composer-actions'
import { ComposerFields } from './composer-fields'
import { DraftFileList } from './draft-file-list'
import { PreviewDialog } from './preview-dialog'
import { quoteOf } from './quote'
import { attachmentsNotIncluded, isReplyLike } from './start'
import { SuggestionsRow } from './suggestions-row'

const StructuredCompose = lazy(() =>
  import('@/components/structured-compose').then((m) => ({ default: m.StructuredCompose }))
)

export type ComposerLayout = 'floating' | 'inline' | 'page'

/**
 * The composer every shell shows. The shell decides the frame around it —
 * a page header, a floating window, the inline reply's mode toggle — and
 * nothing about what can be written or how it is sent.
 */
export function ComposerView({
  ai,
  c,
  children,
  compact,
  fieldsOpen,
  focusTo,
  onCancel,
}: {
  ai: ComposerAi
  c: ComposerState
  /** Between the fields and the editor: what only one shell has, like carried attachments. */
  children?: ReactNode
  /** The floating window: tighter padding on the action bar. */
  compact?: boolean
  /** The inline reply folds the fields away until asked. */
  fieldsOpen: boolean
  focusTo: boolean
  onCancel?: () => void
}) {
  const t = useT()
  const [previewHtml, setPreviewHtml] = useState<null | string>(null)
  const closePreview = useCallback(() => setPreviewHtml(null), [])
  const quote = quoteOf(c.start, t)
  const leftOut = attachmentsNotIncluded(c.start)
  return (
    <>
      {c.error && (
        <div
          className="bg-danger/10 text-danger mx-4 mt-2 shrink-0 rounded-md px-3 py-1.5 text-xs"
          role="alert"
        >
          {c.error}
        </div>
      )}
      {leftOut.length > 0 && (
        <div className="mx-4 mt-2 shrink-0 text-xs">
          <AttachmentsNotIncluded names={leftOut} />
        </div>
      )}
      {fieldsOpen && <ComposerFields ai={ai} c={c} focusTo={focusTo} />}
      {children}
      <SuggestionsRow
        onApply={ai.applySuggestion}
        onDismiss={ai.dismissSuggestions}
        suggestions={ai.suggestions}
      />
      {/* the scroll lives on the part that grows: the fields above and the
          bar below stay put, so Send is reachable however long the message */}
      <div className="min-h-0 flex-1 overflow-y-auto">
        <Suspense fallback={<ComposerSkeleton />}>
          <StructuredCompose
            disabled={c.sending}
            mode={editorMode(c)}
            onAttach={c.files.add}
            onSubmit={() => void c.send()}
            placeholder={t(placeholderOf(c))}
            quotedHeader={quote.header}
            quotedHeaderHtml={quote.headerHtml}
            quotedHtml={quote.html}
            ref={c.attachEditor}
            signature={c.signature}
            signatureEnabled={c.signature.trim().length > 0}
          />
        </Suspense>
      </div>
      <DraftFileList files={c.files} />
      {c.showOfflineNotice && (
        <p className="bg-warning/10 text-fg shrink-0 px-4 py-2 text-xs" role="status">
          {t('compose.offlineDraft')}
        </p>
      )}
      <AutosaveWarning
        error={c.autosave.lastError}
        refused={c.files.refused}
        show={!c.offline && c.autosave.shouldWarn}
      />
      <ComposerActions
        ai={ai}
        c={c}
        compact={compact}
        onCancel={onCancel}
        onPreview={() => setPreviewHtml(c.editorRef.current?.getPreviewHtml() ?? '')}
      />
      {previewHtml !== null && (
        <PreviewDialog
          html={previewHtml}
          onClose={closePreview}
          onSend={() => {
            setPreviewHtml(null)
            void c.send()
          }}
          sendDisabled={c.sending || c.offline}
        />
      )}
    </>
  )
}

function editorMode(c: ComposerState): 'forward' | 'new' | 'reply' {
  if (c.mode === 'forward') return 'forward'
  if (isReplyLike(c.start)) return 'reply'
  return 'new'
}

function placeholderOf(c: ComposerState): Key {
  if (c.mode === 'forward') return 'compose.forwardPlaceholder'
  if (isReplyLike(c.start)) return 'compose.replyPlaceholder'
  return 'compose.bodyPlaceholder'
}
