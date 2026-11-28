import type { ReactNode } from 'react'

import { createContext, useCallback, useContext, useState } from 'react'
import { createPortal } from 'react-dom'

import { NewConversation } from './new-conversation'

const ComposerSlot = createContext<((slot: HTMLDivElement | null) => void) | undefined>(undefined)

/** Move the page editor between layouts without unmounting its draft or send in flight. */
export function PageComposerHost({ children }: { children: ReactNode }) {
  const [container] = useState(() => {
    const element = document.createElement('div')
    element.className = 'h-full min-h-0'
    return element
  })
  const [open, setOpen] = useState(false)
  const attach = useCallback(
    (slot: HTMLDivElement | null) => {
      if (slot) {
        slot.appendChild(container)
      } else {
        const focused = container.querySelector<HTMLElement>(':focus')
        container.remove()
        if (focused) {
          queueMicrotask(() => {
            if (focused.isConnected && document.activeElement === document.body) {
              focused.focus({ preventScroll: true })
            }
          })
        }
      }
      setOpen(slot !== null)
    },
    [container]
  )
  return (
    <ComposerSlot.Provider value={attach}>
      {children}
      {open && createPortal(<NewConversation />, container)}
    </ComposerSlot.Provider>
  )
}

export function PageComposerSlot() {
  const attach = useContext(ComposerSlot)
  return <div className="h-full min-h-0 flex-1" ref={attach} />
}
