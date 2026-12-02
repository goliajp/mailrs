import type { ReactNode } from 'react'

import { RotateCcw, X } from 'lucide-react'

import { ActionButton } from '@/components/ui/form-controls'
import { cn } from '@/lib/cn'

export function AttachmentChip({
  action,
  children,
  included = true,
  onClick,
  size,
}: {
  action: string
  children: ReactNode
  included?: boolean
  onClick: () => void
  size: string
}) {
  const Icon = included ? X : RotateCcw
  return (
    <span
      className={cn(
        'text-mid inline-flex items-center gap-1.5 rounded-md border px-2 py-0.5',
        included
          ? 'border-border bg-bg-secondary text-fg-secondary'
          : 'border-border/40 text-fg-muted line-through'
      )}
    >
      {children}
      <span className="text-fg-muted text-mini">{size}</span>
      <ActionButton
        aria-label={action}
        className="-mr-0.5 size-6"
        onClick={onClick}
        type="button"
        variant="icon"
      >
        <Icon aria-hidden className="size-3" />
      </ActionButton>
    </span>
  )
}
