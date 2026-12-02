import { useEffect, useEffectEvent, useRef } from 'react'

/** Keep the trigger and its panel together. Escape returns focus to the trigger. */
export function useDismissPopover(open: boolean, onClose: () => void) {
  const ref = useRef<HTMLDivElement>(null)
  const close = useEffectEvent(onClose)
  useEffect(() => {
    if (!open) return
    const outside = (event: MouseEvent) => {
      if (!ref.current?.contains(event.target as Node)) close()
    }
    const escape = (event: KeyboardEvent) => {
      if (event.key !== 'Escape' || !ref.current?.contains(event.target as Node)) return
      event.preventDefault()
      event.stopPropagation()
      ref.current.querySelector<HTMLElement>('[aria-expanded]')?.focus()
      close()
    }
    document.addEventListener('mousedown', outside)
    document.addEventListener('keydown', escape, true)
    return () => {
      document.removeEventListener('mousedown', outside)
      document.removeEventListener('keydown', escape, true)
    }
  }, [open])
  return ref
}
