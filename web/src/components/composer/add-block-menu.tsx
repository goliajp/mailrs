import type { BlockType } from './types'

import { Minus, Paperclip, Plus, Type } from 'lucide-react'
import { useState } from 'react'

import { ActionButton } from '@/components/ui/form-controls'
import { MenuSurface } from '@/components/ui/menu-surface'
import { useDismissPopover } from '@/hooks/use-dismiss-popover'
import { type Key, useT } from '@/i18n'

const BLOCK_OPTIONS: { icon: typeof Type; label: Key; type: BlockType }[] = [
  { icon: Type, label: 'composer.block.text', type: 'text' },
  { icon: Minus, label: 'composer.block.divider', type: 'divider' },
]

type Props = {
  onAdd: (type: BlockType) => void
  onAddFile: () => void
}

export function AddBlockMenu({ onAdd, onAddFile }: Props) {
  const t = useT()
  const [open, setOpen] = useState(false)
  const menuRef = useDismissPopover(open, () => setOpen(false))

  return (
    <div className="relative" ref={menuRef}>
      <ActionButton
        aria-expanded={open}
        density="compact"
        onClick={() => setOpen((v) => !v)}
        type="button"
        variant="secondary"
      >
        <Plus className="h-3.5 w-3.5" /> {t('composer.addBlock')}
      </ActionButton>
      {open && (
        <MenuSurface position="aboveStart">
          {BLOCK_OPTIONS.map(({ icon: Icon, label, type }) => (
            <ActionButton
              key={type}
              onClick={() => {
                onAdd(type)
                setOpen(false)
              }}
              variant="menuItem"
            >
              <Icon className="text-fg-muted h-3.5 w-3.5 shrink-0" />
              {t(label)}
            </ActionButton>
          ))}
          <ActionButton
            onClick={() => {
              onAddFile()
              setOpen(false)
            }}
            variant="menuItem"
          >
            <Paperclip className="text-fg-muted h-3.5 w-3.5 shrink-0" />
            {t('composer.attachment')}
          </ActionButton>
        </MenuSurface>
      )}
    </div>
  )
}
