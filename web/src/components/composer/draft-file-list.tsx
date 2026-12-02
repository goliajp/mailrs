import type { DraftFile, DraftFiles } from './use-draft-files'

import { Paperclip } from 'lucide-react'

import { ActionLink } from '@/components/ui/form-controls'
import { useT } from '@/i18n'
import { formatFileSize } from '@/lib/html-utils'
import { draftAttachmentUrl } from '@/wire/endpoints/draft-attachments'

import { AttachmentChip } from './attachment-chip'

/**
 * The files in the composer. One the server keeps opens through the draft
 * file route; one still uploading, or refused, is only in this window.
 */
export function DraftFileList({ files }: { files: DraftFiles }) {
  if (files.all.length === 0) return null
  return (
    <ul className="border-border/60 flex shrink-0 flex-wrap gap-1.5 border-t px-3 py-2">
      {files.all.map((f) => (
        <Row file={f} key={f.key} onRemove={() => files.remove(f.key)} />
      ))}
    </ul>
  )
}

function Name({ file }: { file: DraftFile }) {
  const t = useT()
  if (file.kind === 'stored')
    return (
      <ActionLink
        className="max-w-[16rem] truncate"
        href={draftAttachmentUrl(file.stored)}
        rel="noopener"
        target="_blank"
        variant="filename"
      >
        {file.stored.name}
      </ActionLink>
    )
  return (
    <>
      <span className="max-w-[16rem] truncate">{file.file.name}</span>
      {file.kind === 'uploading' && (
        <span className="text-fg-muted text-mini">{t('composer.uploading')}</span>
      )}
    </>
  )
}

function nameOf(f: DraftFile): string {
  if (f.kind === 'stored') return f.stored.name
  return f.file.name
}

function Row({ file, onRemove }: { file: DraftFile; onRemove: () => void }) {
  const t = useT()
  const name = nameOf(file)
  return (
    <li className="flex">
      <AttachmentChip
        action={t('composer.removeNamed', { name })}
        onClick={onRemove}
        size={formatFileSize(sizeOf(file))}
      >
        <Paperclip aria-hidden className="text-fg-muted h-3 w-3 shrink-0" />
        <Name file={file} />
      </AttachmentChip>
    </li>
  )
}

function sizeOf(f: DraftFile): number {
  if (f.kind === 'stored') return f.stored.size
  return f.file.size
}
