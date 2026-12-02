import { useCallback, useEffect, useLayoutEffect, useRef, useState } from 'react'
import { createPortal } from 'react-dom'

import { MobileModal } from '@/components/mobile-modal'
import { ActionButton } from '@/components/ui/form-controls'
import { MenuSurface } from '@/components/ui/menu-surface'
import { useT } from '@/i18n'
import { rovingKeyDown } from '@/lib/roving'

export type ContextMenuItem = {
  danger?: boolean
  icon?: React.ReactNode
  label: string
  onClick: () => void
}

type Position = { x: number; y: number }

// mobile: bottom action sheet
export function ActionSheet({
  items,
  onClose,
  open,
}: {
  items: ContextMenuItem[]
  onClose: () => void
  open: boolean
}) {
  const t = useT()
  if (!open) return null

  return (
    <MobileModal className="items-end md:hidden" onClose={onClose} open>
      <div
        className="bg-surface animate-slide-up w-full rounded-t-2xl"
        onClick={(e) => e.stopPropagation()}
        style={{ paddingBottom: 'var(--safe-area-bottom)' }}
      >
        {/* drag handle */}
        <div className="flex justify-center py-3">
          <div className="bg-border-strong h-1 w-10 rounded-full" />
        </div>
        <div className="px-2 pb-2">
          {items.map((item, idx) => (
            <ActionButton
              key={`${item.label}-${idx}`}
              onClick={() => {
                item.onClick()
                onClose()
              }}
              variant={item.danger ? 'destructiveMenuItem' : 'menuItem'}
            >
              {item.icon && <span className="shrink-0">{item.icon}</span>}
              {item.label}
            </ActionButton>
          ))}
        </div>
        <div className="border-border border-t px-2 pt-1 pb-2">
          <ActionButton className="w-full" onClick={onClose} type="button" variant="secondary">
            {t('common.cancel')}
          </ActionButton>
        </div>
      </div>
    </MobileModal>
  )
}

// desktop: positioned dropdown menu
export function ContextMenu({
  items,
  onClose,
  position,
}: {
  items: ContextMenuItem[]
  onClose: () => void
  position: null | Position
}) {
  const ref = useRef<HTMLDivElement>(null)

  useLayoutEffect(() => {
    const menu = ref.current
    if (!position || !menu) return
    const place = () => {
      const gap = 8
      menu.style.left =
        Math.max(gap, Math.min(position.x, window.innerWidth - menu.offsetWidth - gap)) + 'px'
      menu.style.top =
        Math.max(gap, Math.min(position.y, window.innerHeight - menu.offsetHeight - gap)) + 'px'
    }
    place()
    const observer = new ResizeObserver(place)
    observer.observe(menu)
    window.addEventListener('resize', place)
    return () => {
      observer.disconnect()
      window.removeEventListener('resize', place)
    }
  }, [position])

  useEffect(() => {
    if (!position) return
    // the keyboard starts on the first item, so the arrows have somewhere to go
    ref.current?.querySelector<HTMLElement>('[role="menuitem"]')?.focus()

    const handleClick = (e: MouseEvent) => {
      if (ref.current && !ref.current.contains(e.target as Node)) {
        onClose()
      }
    }
    const handleEsc = (e: KeyboardEvent) => {
      if (e.key === 'Escape') onClose()
    }

    document.addEventListener('mousedown', handleClick)
    document.addEventListener('keydown', handleEsc)
    return () => {
      document.removeEventListener('mousedown', handleClick)
      document.removeEventListener('keydown', handleEsc)
    }
  }, [position, onClose])

  if (!position) return null

  // Portal to body so the menu escapes any ancestor `transform` (the
  // virtualized list rows + SwipeableRow both apply transforms, which
  // would otherwise re-anchor `position: fixed` to the row instead of
  // the viewport — see CSS containing-block rules).
  return createPortal(
    <MenuSurface
      onKeyDown={(e) => rovingKeyDown(e, '[role="menuitem"]', 'vertical')}
      position="cursor"
      ref={ref}
      role="menu"
    >
      {items.map((item) => (
        <ActionButton
          key={item.label}
          onClick={() => {
            item.onClick()
            onClose()
          }}
          role="menuitem"
          tabIndex={-1}
          type="button"
          variant={item.danger ? 'destructiveMenuItem' : 'menuItem'}
        >
          {item.icon && <span className="shrink-0">{item.icon}</span>}
          {item.label}
        </ActionButton>
      ))}
    </MenuSurface>,
    document.body
  )
}

// eslint-disable-next-line react-refresh/only-export-components
export function useContextMenu() {
  const [position, setPosition] = useState<null | Position>(null)
  const [actionSheetOpen, setActionSheetOpen] = useState(false)
  const longPressTimer = useRef<ReturnType<typeof setTimeout>>(null)
  const touchMoved = useRef(false)

  const open = useCallback((e: React.MouseEvent) => {
    e.preventDefault()
    setPosition({ x: e.clientX, y: e.clientY })
  }, [])

  const close = useCallback(() => {
    setPosition(null)
    setActionSheetOpen(false)
  }, [])

  // long-press handlers for mobile
  const onTouchStart = useCallback(() => {
    touchMoved.current = false
    longPressTimer.current = setTimeout(() => {
      if (!touchMoved.current) {
        // haptic feedback where supported
        if (navigator.vibrate) navigator.vibrate(10)
        setActionSheetOpen(true)
      }
    }, 500)
  }, [])

  const onTouchMove = useCallback(() => {
    touchMoved.current = true
    if (longPressTimer.current) clearTimeout(longPressTimer.current)
  }, [])

  const onTouchEnd = useCallback(() => {
    if (longPressTimer.current) clearTimeout(longPressTimer.current)
  }, [])

  return {
    actionSheetOpen,
    close,
    onTouchEnd,
    onTouchMove,
    onTouchStart,
    open,
    position,
  }
}
