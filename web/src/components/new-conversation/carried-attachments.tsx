import type { ComposeRedraftSource } from '@/store/ui'

import { Paperclip } from 'lucide-react'

import { AttachmentChip } from '@/components/composer/attachment-chip'
import { useT } from '@/i18n'

type Carried = ComposeRedraftSource['attachments'][number]

/**
 * The attachments a re-edit carries from the send it repairs.
 *
 * Shown as chips because there is nothing to upload — the bytes stayed on
 * the server and go out again by index. Each can be removed; removing all
 * of them is different from carrying all of them, and the send path keeps
 * that difference (`[]` versus absent).
 */
export function CarriedAttachments({
  items,
  kept,
  onToggle,
}: {
  items: readonly Carried[]
  kept: ReadonlySet<number>
  onToggle: (index: number) => void
}) {
  const t = useT()
  if (items.length === 0) return null

  return (
    <div className="border-border/60 flex flex-wrap items-center gap-1.5 border-t px-3 py-2">
      <span className="text-fg-muted text-mini mr-1 inline-flex items-center gap-1">
        <Paperclip aria-hidden className="h-3 w-3" />
        {t('compose.fromOriginal')}
      </span>
      {items.map((item) => (
        <Chip
          item={item}
          kept={kept.has(item.index)}
          key={item.index}
          onToggle={() => onToggle(item.index)}
        />
      ))}
    </div>
  )
}

function Chip({ item, kept, onToggle }: { item: Carried; kept: boolean; onToggle: () => void }) {
  return (
    <AttachmentChip
      action={toggleLabel(kept, item.filename)}
      included={kept}
      onClick={onToggle}
      size={formatSize(item.size)}
    >
      <span className="max-w-[16rem] truncate">{item.filename}</span>
    </AttachmentChip>
  )
}

function formatSize(bytes: number): string {
  if (bytes < 1024) return `${bytes} B`
  if (bytes < 1024 * 1024) return `${Math.round(bytes / 1024)} KB`
  return `${(bytes / (1024 * 1024)).toFixed(1)} MB`
}

function toggleLabel(kept: boolean, filename: string): string {
  if (kept) return `Remove ${filename}`
  return `Keep ${filename}`
}
