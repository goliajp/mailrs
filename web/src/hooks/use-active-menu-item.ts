import { useLayoutEffect, useRef } from 'react'

/** Reveal the current section without moving the content pane or the page. */
export function useActiveMenuItem(active: string, itemCount: number) {
  const ref = useRef<HTMLElement>(null)
  useLayoutEffect(() => {
    const menu = ref.current
    const item = menu?.querySelector<HTMLElement>('[aria-current="page"], [aria-selected="true"]')
    if (!menu || !item) return

    const reveal = () => {
      const bounds = menu.getBoundingClientRect()
      const selected = item.getBoundingClientRect()
      const inset = 8
      if (menu.scrollWidth > menu.clientWidth) {
        if (selected.left < bounds.left + inset)
          menu.scrollLeft += selected.left - bounds.left - inset
        else if (selected.right > bounds.right - inset)
          menu.scrollLeft += selected.right - bounds.right + inset
      }
      if (menu.scrollHeight > menu.clientHeight) {
        if (selected.top < bounds.top + inset) menu.scrollTop += selected.top - bounds.top - inset
        else if (selected.bottom > bounds.bottom - inset)
          menu.scrollTop += selected.bottom - bounds.bottom + inset
      }
    }

    reveal()
    const observer = new ResizeObserver(reveal)
    observer.observe(menu)
    return () => observer.disconnect()
  }, [active, itemCount])
  return ref
}
