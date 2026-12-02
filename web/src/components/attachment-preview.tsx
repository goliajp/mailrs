import type { AttachmentInfo } from '@/lib/types'

import { Download, File, FileText } from 'lucide-react'

import { Copyable, CopyButton } from '@/components/copy-button'
import { ImagePreview } from '@/components/image-preview'
import { OfficePreview } from '@/components/office-preview'
import { PdfPreview } from '@/components/pdf-preview'
import { ActionLink } from '@/components/ui/form-controls'
import { useT } from '@/i18n'
import { formatSize } from '@/lib/format'
import { visibleAttachments } from '@/lib/inline-attachments'
import { isOfficeFile } from '@/lib/office'

const IMAGE_EXTENSIONS = new Set(['bmp', 'gif', 'ico', 'jpeg', 'jpg', 'png', 'svg', 'webp'])

export function AttachmentPreview({
  attachments,
  html,
  uid,
}: {
  attachments: AttachmentInfo[]
  /**
   * The body about to be rendered. Inline images this HTML already
   * draws are the sender's decoration, not the reader's attachments —
   * see `visibleAttachments`.
   */
  html?: null | string
  uid: number
}) {
  const t = useT()
  const visible = visibleAttachments(attachments, html)
  if (visible.length === 0) return null

  const images = visible.filter(({ att }) => isImageAttachment(att))
  const others = visible.filter(({ att }) => !isImageAttachment(att))

  return (
    <div className="px-4 py-3">
      <div className="mb-2 flex items-center gap-2">
        <span className="text-fg-muted text-xs font-medium tracking-wide uppercase select-none">
          {t('attachment.count', { count: visible.length })}
        </span>
      </div>

      {/* image thumbnails grid */}
      {images.length > 0 && (
        <div className="mb-3 flex flex-wrap gap-2">
          {images.map(({ att, index }) => (
            <ImageThumbnail att={att} index={index} key={index} uid={uid} />
          ))}
        </div>
      )}

      {/* non-image file list */}
      {others.length > 0 && (
        <div className="flex flex-col gap-2">
          {others.map(({ att, index }) => (
            <FileRow att={att} index={index} key={index} uid={uid} />
          ))}
        </div>
      )}
    </div>
  )
}

function attachmentUrl(uid: number, index: number): string {
  return `/api/mail/messages/${uid}/attachments/${index}`
}

// generic file icon
function FileIcon({ className }: { className?: string }) {
  return <File className={className} />
}

// non-image file row
function FileRow({ att, index, uid }: { att: AttachmentInfo; index: number; uid: number }) {
  const t = useT()
  const url = attachmentUrl(uid, index)
  const isPdf = isPdfAttachment(att)

  // The row is a <div>, not an <a>. `Copyable` renders a <button>, and a
  // <button> inside an <a> is invalid HTML — the parser hoists it out,
  // which took the anchor apart and left the whole row unclickable. The
  // link and the copy button are now siblings.
  return (
    <div className="border-border hover:bg-bg-secondary flex flex-wrap items-center gap-2 rounded-md border px-3 py-2 text-sm transition-colors">
      {isPdf ? (
        <PdfIcon className="text-danger h-5 w-5 shrink-0" />
      ) : (
        <FileIcon className="text-fg-muted h-5 w-5 shrink-0" />
      )}
      <div className="min-w-0 flex-1">
        <p className="text-fg-secondary truncate">
          <ActionLink href={url} rel="noopener noreferrer" target="_blank" variant="filename">
            {att.filename}
          </ActionLink>
        </p>
        <p className="text-fg-muted text-xs">
          {att.content_type} · {formatSize(att.size)}
        </p>
      </div>
      <CopyButton value={att.filename} />
      <ActionLink
        aria-label={t('attachment.downloadNamed', { name: att.filename })}
        className="inline-flex items-center justify-center"
        download={att.filename}
        href={url}
        title={t('attachment.download')}
        variant="icon"
      >
        <Download className="h-4 w-4" />
      </ActionLink>
      {att.content_type === 'application/pdf' && <PdfPreview filename={att.filename} url={url} />}
      {isOfficeFile(att.content_type, att.filename) && <OfficePreview index={index} uid={uid} />}
    </div>
  )
}

function ImageThumbnail({ att, index, uid }: { att: AttachmentInfo; index: number; uid: number }) {
  return (
    <div className="group relative min-w-0">
      <ImagePreview name={att.filename} url={attachmentUrl(uid, index)} />
      <p className="text-fg-muted mt-1 truncate text-xs">
        <Copyable value={att.filename}>{att.filename}</Copyable>
        <span className="text-fg-muted ml-1">({formatSize(att.size)})</span>
      </p>
    </div>
  )
}

function isImageAttachment(att: AttachmentInfo): boolean {
  if (att.content_type.startsWith('image/')) return true
  const ext = att.filename.split('.').pop()?.toLowerCase() ?? ''
  return IMAGE_EXTENSIONS.has(ext)
}

function isPdfAttachment(att: AttachmentInfo): boolean {
  if (att.content_type === 'application/pdf') return true
  return att.filename.toLowerCase().endsWith('.pdf')
}

// pdf icon
function PdfIcon({ className }: { className?: string }) {
  return <FileText className={className} />
}
