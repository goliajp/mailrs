import { useCallback, useEffect, useEffectEvent, useRef } from 'react'
import { createPortal } from 'react-dom'

import { useVisualViewport } from '@/hooks/use-visual-viewport'

type MobileModalProps = {
  ariaLabel?: string
  children: React.ReactNode
  className?: string
  onClose: () => void
  open: boolean
  role?: 'alertdialog' | 'dialog'
}

// keyboard-aware modal overlay with focus trap
// on mobile: adjusts height when virtual keyboard appears
// on desktop: standard fixed inset-0 overlay
export function MobileModal({
  ariaLabel,
  children,
  className,
  onClose,
  open,
  role = 'dialog',
}: MobileModalProps) {
  const { isKeyboardOpen, keyboardHeight } = useVisualViewport()
  const overlayRef = useRef<HTMLDivElement>(null)
  const dismiss = useEffectEvent(onClose)

  useEffect(() => {
    const overlay = overlayRef.current
    if (!open || !overlay) return
    const previous = document.activeElement
    const tabStops = () =>
      Array.from(
        overlay.querySelectorAll<HTMLElement>('button, [href], input, select, textarea, [tabindex]')
      ).filter(
        (el) =>
          el.tabIndex >= 0 &&
          !el.matches(':disabled') &&
          !el.closest('[hidden], [inert]') &&
          (el.checkVisibility?.() ?? true)
      )

    const first = tabStops()[0] ?? overlay
    first.focus({ preventScroll: true })

    const handleKey = (e: KeyboardEvent) => {
      const origin = e.target instanceof Element ? e.target : document.activeElement
      if (e.defaultPrevented || origin?.closest('[aria-modal="true"]') !== overlay) return
      if (e.key === 'Escape') {
        e.preventDefault()
        dismiss()
        return
      }
      if (e.key !== 'Tab') return
      const stops = tabStops()
      const first = stops[0] ?? overlay
      const last = stops.at(-1) ?? overlay
      if (e.shiftKey && (document.activeElement === first || document.activeElement === overlay)) {
        e.preventDefault()
        last.focus()
      } else if (
        !e.shiftKey &&
        (document.activeElement === last || document.activeElement === overlay)
      ) {
        e.preventDefault()
        first.focus()
      }
    }

    document.addEventListener('keydown', handleKey)
    return () => {
      document.removeEventListener('keydown', handleKey)
      if (previous instanceof HTMLElement && previous.isConnected)
        previous.focus({ preventScroll: true })
    }
  }, [open])

  const handleOverlayClick = useCallback(
    (e: React.MouseEvent) => {
      if (e.target === e.currentTarget) onClose()
    },
    [onClose]
  )

  if (!open) return null

  const style: React.CSSProperties = isKeyboardOpen
    ? { bottom: keyboardHeight, overscrollBehavior: 'contain' }
    : { overscrollBehavior: 'contain' }

  // Portal to body so `fixed inset-0` is anchored to the viewport, not
  // to whatever transformed ancestor (virtualized row, swipeable row,
  // dropdown shell) happens to contain the trigger.
  return createPortal(
    <div
      aria-label={ariaLabel}
      aria-modal="true"
      className={`fixed inset-0 z-50 flex items-center justify-center bg-black/50 backdrop-blur-sm ${className ?? ''}`}
      onClick={handleOverlayClick}
      ref={overlayRef}
      role={role}
      style={style}
      tabIndex={-1}
    >
      {children}
    </div>,
    document.body
  )
}
