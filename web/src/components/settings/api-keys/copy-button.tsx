import { Check, Copy } from 'lucide-react'
import { useEffect, useRef, useState } from 'react'

import { ActionButton } from '@/components/ui/form-controls'
import { type Key, useT } from '@/i18n'

import { copyText } from './copy-text'

type Variant = 'ghost' | 'solid'

/**
 * Copy-to-clipboard button that confirms in place for 1.4s. `label` names
 * what is being copied and is used for both the toast and the a11y name.
 */
export function CopyButton({
  className = '',
  label,
  value,
  variant = 'ghost',
  withText = false,
}: {
  className?: string
  label: string
  value: string
  variant?: Variant
  withText?: boolean
}) {
  const t = useT()
  const [copied, setCopied] = useState(false)
  const timer = useRef<null | ReturnType<typeof setTimeout>>(null)

  useEffect(() => {
    return () => {
      if (timer.current) clearTimeout(timer.current)
    }
  }, [])

  const handleClick = () => {
    void copyText(value, label).then((ok) => {
      if (!ok) return
      setCopied(true)
      if (timer.current) clearTimeout(timer.current)
      timer.current = setTimeout(() => setCopied(false), 1400)
    })
  }

  const icon = renderIcon(copied)

  return (
    <ActionButton
      aria-label={t('settings.copyNamed', { label })}
      className={className}
      density="compact"
      onClick={handleClick}
      type="button"
      variant={variant === 'solid' ? 'primary' : 'icon'}
    >
      {icon}
      {withText && <span>{t(copyWord(copied))}</span>}
    </ActionButton>
  )
}

function copyWord(copied: boolean): Key {
  if (copied) return 'common.copied'
  return 'common.copy'
}

function renderIcon(copied: boolean) {
  if (copied) return <Check aria-hidden className="text-success h-3.5 w-3.5" />
  return <Copy aria-hidden className="h-3.5 w-3.5" />
}
