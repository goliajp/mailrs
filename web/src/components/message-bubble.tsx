import type { LinkWarning } from '@/lib/link-warnings'
import type { AttachmentInfo } from '@/lib/types'

import { File } from 'lucide-react'
import { memo, useCallback, useDeferredValue, useMemo, useState } from 'react'

import { HtmlFrame } from '@/components/html-frame'
import { ImagePreview } from '@/components/image-preview'
import { linkifyNodes } from '@/components/linkify-nodes'
import { MarkdownBody } from '@/components/markdown-body'
import { PdfPreview } from '@/components/pdf-preview'
import { PlainTextLines } from '@/components/plain-text-lines'
import { ActionButton, ActionLink } from '@/components/ui/form-controls'
import { type Key, useT } from '@/i18n'
import { splitEmail } from '@/lib/email-split'
import { formatSize } from '@/lib/format'
import { http } from '@/lib/http'
import { htmlMailMarkdown } from '@/lib/mail-markdown'

export const MessageBubble = memo(function MessageBubble({
  attachments,
  htmlBody,
  imagesFrom,
  imagesOf,
  isOwn,
  linkWarnings,
  showAttachments = true,
  textBody,
  uid,
}: {
  attachments: AttachmentInfo[]
  htmlBody: null | string
  /** The authenticated sender, whose images "On click" can remember. */
  imagesFrom?: string
  /** The thread, so images the server has no copy of are fetched on request. */
  imagesOf?: string
  isOwn: boolean
  /** Links the server flagged, marked where they appear in the html. */
  linkWarnings?: readonly LinkWarning[]
  showAttachments?: boolean
  textBody: null | string
  uid: number
}) {
  const t = useT()
  const hasAttachments = showAttachments && attachments.length > 0
  const [showQuoted, setShowQuoted] = useState(false)
  // Defer the body inputs through `useDeferredValue` so that clicking a new
  // conversation commits the shell (header, attachments row) at user-input
  // priority and the heavy `splitEmail` work — `new DOMParser()` over a
  // newsletter-sized HTML body costs 50-200ms — runs at transition priority
  // in the next frame instead of freezing the click commit.
  const deferredTextBody = useDeferredValue(textBody)
  const deferredHtmlBody = useDeferredValue(htmlBody)
  const { isHtml, parts } = useMemo(
    () => splitEmail(deferredTextBody, deferredHtmlBody),
    [deferredTextBody, deferredHtmlBody]
  )

  const markdown = useMemo(
    () => (isHtml ? htmlMailMarkdown(parts.body, deferredTextBody) : null),
    [isHtml, parts.body, deferredTextBody]
  )

  return (
    <div>
      {markdown ? (
        <div className="px-4 py-3 select-text">
          <MarkdownBody
            attachments={attachments}
            body={markdown}
            linkWarnings={linkWarnings}
            uid={uid}
          >
            {markdown}
          </MarkdownBody>
        </div>
      ) : isHtml ? (
        <div>
          {/* html mail is light-mode by design — container stays white in
              both themes to match the :host background inside HtmlFrame */}
          {/* `overflow-hidden` here is what made a wide email unreadable:
              the part past the column was clipped and unreachable, on a
              phone and on a desktop alike. HtmlFrame scales the body to
              fit; whatever a pathological width leaves over scrolls. */}
          <div className="border-border border bg-white select-text">
            <HtmlFrame
              attachments={attachments}
              html={parts.body}
              imagesFrom={imagesFrom}
              imagesOf={imagesOf}
              linkWarnings={linkWarnings}
              uid={uid}
            />
          </div>
        </div>
      ) : (
        <div
          className={`px-4 py-2.5 select-text ${
            isOwn ? 'bg-accent text-accent-fg' : 'bg-surface text-fg'
          }`}
        >
          <TextContent
            attachments={attachments}
            body={parts.body}
            isOwn={isOwn}
            linkWarnings={linkWarnings}
            uid={uid}
          />
        </div>
      )}

      {/* The quoted history, folded — never dropped.
          `splitEmail` cuts a forwarded chain off at Outlook's
          `#divRplyFwdMsg`, and this component used to render `body`
          and discard `quoted` with no way to ask for it: a forward
          arrived showing the covering note and none of the message it
          was forwarding. Reported 2026-08-12, with the same mail
          readable in full on iOS, which folds it behind a toggle. */}
      {parts.quoted && (
        <div className="mt-1">
          <ActionButton
            density="compact"
            onClick={() => setShowQuoted((v) => !v)}
            variant="mutedLink"
          >
            {t(quotedLabel(showQuoted))}
          </ActionButton>
          {showQuoted &&
            (isHtml ? (
              <div className="border-border mt-1 border bg-white select-text">
                <HtmlFrame
                  attachments={attachments}
                  html={parts.quoted}
                  imagesFrom={imagesFrom}
                  imagesOf={imagesOf}
                  linkWarnings={linkWarnings}
                  uid={uid}
                />
              </div>
            ) : (
              <div className="bg-surface text-fg-muted mt-1 px-4 py-2.5 select-text">
                <TextContent
                  attachments={attachments}
                  body={parts.quoted}
                  isOwn={false}
                  uid={uid}
                />
              </div>
            ))}
        </div>
      )}

      {hasAttachments && (
        <div className="mt-2 flex flex-col gap-1">
          {attachments.map((att, i) => (
            <AttachmentItem att={att} index={i} key={i} uid={uid} />
          ))}
        </div>
      )}
    </div>
  )
})

function AttachmentItem({ att, index, uid }: { att: AttachmentInfo; index: number; uid: number }) {
  const t = useT()
  const isImage = att.content_type.startsWith('image/')
  const isPdf = att.content_type === 'application/pdf'
  const url = `/api/mail/messages/${uid}/attachments/${index}`
  const [showContent, setShowContent] = useState(false)
  const [extractedText, setExtractedText] = useState<null | string>(null)
  const [loading, setLoading] = useState(false)

  const fetchContent = useCallback(async () => {
    if (extractedText !== null) {
      setShowContent((v) => !v)
      return
    }
    setLoading(true)
    try {
      const res = await http(`/api/mail/messages/${uid}/attachments/${index}/content`)
      if (!res.ok) {
        setExtractedText('')
        setShowContent(false)
        return
      }
      const data = await res.json()
      if (data.success && data.extracted_text) {
        setExtractedText(data.extracted_text)
        setShowContent(true)
      } else {
        setExtractedText('')
        setShowContent(false)
      }
    } catch {
      setExtractedText('')
    } finally {
      setLoading(false)
    }
  }, [uid, index, extractedText])

  return (
    <div className="border-border border">
      <div className="flex flex-wrap items-center gap-2 px-3 py-2 text-sm">
        {isImage ? (
          <ImagePreview compact name={att.filename} url={url} />
        ) : (
          <ActionLink
            aria-label={att.filename}
            className="inline-flex items-center justify-center"
            href={url}
            rel="noopener noreferrer"
            target="_blank"
            variant="icon"
          >
            <File className="text-fg-muted h-5 w-5" />
          </ActionLink>
        )}
        <div className="min-w-0 flex-1">
          <ActionLink
            className="block truncate"
            href={url}
            rel="noopener noreferrer"
            target="_blank"
            variant="filename"
          >
            {att.filename}
          </ActionLink>
          <p className="text-fg-muted text-xs">{formatSize(att.size)}</p>
        </div>
        {isExtractable(att.content_type) && (
          <ActionButton
            density="compact"
            disabled={loading}
            onClick={fetchContent}
            title={t('attachment.showText')}
            type="button"
            variant="secondary"
          >
            {ocrLabel(loading, showContent, t)}
          </ActionButton>
        )}
        {isPdf && <PdfPreview filename={att.filename} url={url} />}
      </div>

      {/* extracted text panel */}
      {showContent && extractedText && (
        <div className="border-border border-t px-3 py-2">
          <pre className="text-fg-secondary max-h-48 overflow-auto text-xs whitespace-pre-wrap">
            {extractedText}
          </pre>
        </div>
      )}
    </div>
  )
}

function isExtractable(contentType: string): boolean {
  return contentType.startsWith('image/') || contentType === 'application/pdf'
}

function ocrLabel(loading: boolean, shown: boolean, t: (k: Key) => string): string {
  if (loading) return '...'
  if (shown) return t('attachment.hideText')
  return t('attachment.ocr')
}

function PlainPre({ body, isOwn }: { body: string; isOwn: boolean }) {
  // linkify bare http(s) URLs — a text/plain body (e.g. a bank/transactional
  // notice) would otherwise show its links as dead text. HTML bodies keep
  // their own anchors (HtmlFrame); markdown bodies autolink via remark-gfm.
  return (
    <PlainTextLines
      className={`font-sans text-sm break-words ${isOwn ? 'text-white' : 'text-fg'}`}
      renderLine={(line) => linkifyNodes([line], isOwn ? 'inverse' : 'inline')}
      text={body}
    />
  )
}

// check if content type supports OCR/text extraction
function quotedLabel(shown: boolean): Key {
  if (shown) return 'read.quoted.hide'
  return 'read.quoted.show'
}

function TextContent({
  attachments,
  body,
  isOwn,
  linkWarnings,
  uid,
}: {
  attachments: AttachmentInfo[]
  body: string
  isOwn: boolean
  linkWarnings?: readonly LinkWarning[]
  uid: number
}) {
  return (
    <MarkdownBody
      attachments={attachments}
      body={body}
      isOwn={isOwn}
      linkWarnings={linkWarnings}
      uid={uid}
    >
      <PlainPre body={body} isOwn={isOwn} />
    </MarkdownBody>
  )
}
