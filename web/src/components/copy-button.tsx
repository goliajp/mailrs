import { Check, Copy } from 'lucide-react'
import { useCallback, useState } from 'react'

import { ActionButton } from '@/components/ui/form-controls'
import { type Translate, useT } from '@/i18n'
import { cn } from '@/lib/cn'

// wrapper that shows copy button on hover
export function Copyable({
  children,
  className,
  value,
}: {
  children: React.ReactNode
  className?: string
  value: string
}) {
  return (
    <span className={`group/action inline-flex items-center gap-0.5 ${className ?? ''}`}>
      <span className="select-text">{children}</span>
      <CopyButton value={value} />
    </span>
  )
}

// inline copy button shown on hover next to copyable identifiers
export function CopyButton({ className, value }: { className?: string; value: string }) {
  const t = useT()
  const [copied, setCopied] = useState(false)

  const handleCopy = useCallback(
    (e: React.MouseEvent) => {
      e.stopPropagation()
      navigator.clipboard.writeText(value).then(() => {
        setCopied(true)
        setTimeout(() => setCopied(false), 1500)
      })
    },
    [value]
  )

  return (
    <ActionButton
      aria-label={copyLabel(copied, value, t)}
      className={cn('touch-target size-5', className)}
      onClick={handleCopy}
      revealOnHover
      title={copyTitle(copied, value, t)}
      variant="icon"
    >
      {copied ? <Check className="text-success h-3 w-3" /> : <Copy className="h-3 w-3" />}
    </ActionButton>
  )
}

function copyLabel(copied: boolean, value: string, t: Translate): string {
  if (copied) return t('copy.copied')
  return t('copy.label', { value })
}

function copyTitle(copied: boolean, value: string, t: Translate): string {
  if (copied) return t('copy.copiedBang')
  return t('copy.title', { value })
}
