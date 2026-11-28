import { useMutation, useQuery, useQueryClient } from '@tanstack/react-query'
import { useAtomValue } from 'jotai'

import { deleteDraft, listDrafts, saveDraft, type SaveDraftRequest } from '@/lib/api'
import { mailKeys } from '@/lib/query-keys'
import { signedInAtom } from '@/store/auth'

// server-backed drafts (both lanes serve /api/mail/drafts — fastcore over
// kevy, monolith over the PG `drafts` table). saveDraft upserts when the
// request carries an id, so a compose session updates one draft.

export function useDeleteDraftMutation() {
  const qc = useQueryClient()
  return useMutation({
    mutationFn: (id: number) => deleteDraft(id),
    onSuccess: () => {
      void qc.invalidateQueries({ queryKey: mailKeys.drafts() })
    },
  })
}

export function useDraftsQuery(enabled: boolean = true) {
  const signedIn = useAtomValue(signedInAtom)
  return useQuery({
    enabled: enabled && signedIn,
    queryFn: listDrafts,
    queryKey: mailKeys.drafts(),
    refetchOnMount: 'always',
  })
}

export function useSaveDraftMutation() {
  const qc = useQueryClient()
  return useMutation({
    mutationFn: (req: SaveDraftRequest) => saveDraft(req),
    onSuccess: () => {
      void qc.invalidateQueries({ queryKey: mailKeys.drafts() })
    },
  })
}
