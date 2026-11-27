import type { ReactNode } from 'react'

import { DraftContext, useDraft } from './account-draft'

export function AccountDraftProvider({ children }: { children: ReactNode }) {
  const draft = useDraft()
  return <DraftContext.Provider value={draft}>{children}</DraftContext.Provider>
}
