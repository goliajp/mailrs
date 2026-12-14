import type { MailListId } from '@/lib/mail-lists'

import { useAtomValue, useSetAtom } from 'jotai'

import { useCurrentSelection } from '@/hooks/use-current-list'
import {
  activeListAtom,
  categoryFilterAtom,
  importanceSectionAtom,
  selectLabelAtom,
  selectMailListAtom,
} from '@/store/ui'

/** Opens one label's list, keeping the open conversation when the label has it. */
export function useOpenLabel(): (id: string) => void {
  const select = useSetAtom(selectLabelAtom)
  const shown = useCurrentSelection()
  return (id) => select(id, shown)
}

/**
 * Opens a mail list, dropping the refinements stacked on the old one: a
 * category chosen inside Inbox is not a question about Junk, and leaving it
 * applied is how a list could open empty for no visible reason. The tab
 * chips and the folder column both open lists through this.
 */
export function useOpenList(): (id: MailListId) => void {
  const active = useAtomValue(activeListAtom)
  const select = useSetAtom(selectMailListAtom)
  const setCategory = useSetAtom(categoryFilterAtom)
  const setSection = useSetAtom(importanceSectionAtom)
  const shown = useCurrentSelection()
  return (id) => {
    if (id === active) return
    setCategory(null)
    setSection(null)
    select(id, shown)
  }
}
