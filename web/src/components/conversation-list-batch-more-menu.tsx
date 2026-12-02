import { MoreVertical } from 'lucide-react'
import { useEffect, useRef } from 'react'

import { ActionButton } from '@/components/ui/form-controls'
import { MenuSurface } from '@/components/ui/menu-surface'
import { useT } from '@/i18n'
import { type ActionId, ACTIONS } from '@/lib/actions'
import { rovingKeyDown } from '@/lib/roving'

/** The batch bar's actions that are not drawn inline, in a menu that opens upward. */
export function BatchMoreMenu({
  disabled,
  ids,
  onOpenChange,
  onRun,
  open,
}: {
  disabled: boolean
  ids: ActionId[]
  onOpenChange: (open: boolean) => void
  onRun: (id: ActionId) => void
  open: boolean
}) {
  const t = useT()
  const ref = useRef<HTMLDivElement>(null)

  useEffect(() => {
    if (!open) return
    const box = ref.current
    box?.querySelector<HTMLElement>('[role="menuitem"]')?.focus()
    const handle = (e: MouseEvent) => {
      if (box && !box.contains(e.target as Node)) onOpenChange(false)
    }
    document.addEventListener('mousedown', handle)
    return () => {
      document.removeEventListener('mousedown', handle)
      // closed from the keyboard: focus goes back to the button it left
      if (box?.contains(document.activeElement)) box.querySelector('button')?.focus()
    }
  }, [open, onOpenChange])

  return (
    <div className="relative shrink-0" ref={ref}>
      <ActionButton
        aria-expanded={open}
        aria-haspopup="menu"
        aria-label={t('batch.more')}
        className="touch-target"
        disabled={disabled}
        onClick={() => onOpenChange(!open)}
        title={t('batch.more')}
        type="button"
        variant="icon"
      >
        <MoreVertical aria-hidden="true" className="h-[18px] w-[18px]" />
      </ActionButton>
      {open && (
        <MenuSurface
          onKeyDown={(e) => rovingKeyDown(e, '[role="menuitem"]', 'vertical')}
          position="aboveEnd"
          role="menu"
        >
          {ids.map((id) => {
            const spec = ACTIONS[id]
            const Icon = spec.icon
            return (
              <ActionButton
                data-batch-action={id}
                key={id}
                onClick={() => onRun(id)}
                role="menuitem"
                tabIndex={-1}
                type="button"
                variant="menuItem"
              >
                <Icon aria-hidden="true" className="h-4 w-4 shrink-0" />
                <span className="flex-1">{t(spec.label)}</span>
                {spec.keys[0] && (
                  <kbd className="text-fg-muted hidden pl-3 font-sans text-xs md:inline">
                    {spec.keys[0]}
                  </kbd>
                )}
              </ActionButton>
            )
          })}
        </MenuSurface>
      )}
    </div>
  )
}
