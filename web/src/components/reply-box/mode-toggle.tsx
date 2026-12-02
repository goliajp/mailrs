import type { ReplyMode } from './types'

import { Pencil } from 'lucide-react'

import { ActionButton } from '@/components/ui/form-controls'
import { type Key, useT } from '@/i18n'

import { MODE_LABELS } from './types'

type ModeToggleProps = {
  fieldsOpen: boolean
  mode: ReplyMode
  onChange: (mode: ReplyMode) => void
  onToggleFields: () => void
  /** Whom the reply goes to now, as typed or as it started. */
  recipients: string
}

export function ModeToggle({
  fieldsOpen,
  mode,
  onChange,
  onToggleFields,
  recipients,
}: ModeToggleProps) {
  const t = useT()
  return (
    <div className="border-border @container flex shrink-0 flex-wrap items-center gap-1 border-b px-4 py-2 select-none">
      {(Object.keys(MODE_LABELS) as ReplyMode[]).map((m) => (
        <ActionButton
          aria-pressed={mode === m}
          density="compact"
          key={m}
          onClick={() => onChange(m)}
          type="button"
          variant="tab"
        >
          {t(MODE_LABELS[m])}
        </ActionButton>
      ))}
      {mode !== 'forward' && (
        <div className="ml-auto flex min-w-0 flex-1 items-center justify-end gap-1 @max-[24rem]:basis-full @max-[24rem]:justify-between">
          <span className="text-fg-muted min-w-0 truncate text-xs" title={recipients}>
            {t('compose.toRecipients', { recipients })}
          </span>
          <ActionButton
            aria-expanded={fieldsOpen}
            aria-label={t(toggleLabel(fieldsOpen))}
            className="h-7 w-7"
            onClick={onToggleFields}
            title={t(toggleLabel(fieldsOpen))}
            type="button"
            variant="icon"
          >
            <Pencil className="h-3.5 w-3.5" />
          </ActionButton>
        </div>
      )}
    </div>
  )
}

function toggleLabel(open: boolean): Key {
  if (open) return 'composer.hideFields'
  return 'composer.editFields'
}
