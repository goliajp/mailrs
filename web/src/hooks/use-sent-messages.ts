import { useQuery } from '@tanstack/react-query'
import { useAtomValue } from 'jotai'

import { mailKeys } from '@/lib/query-keys'
import { signedInAtom } from '@/store/auth'
import { wireListSentMessages } from '@/wire/endpoints/mail'

// per-message Sent list (one row per outbound message, not per thread).
// both lanes serve GET /api/mail/sent with the same shape.
export function useSentMessagesQuery(enabled: boolean = true) {
  const signedIn = useAtomValue(signedInAtom)
  return useQuery({
    enabled: enabled && signedIn,
    queryKey: mailKeys.sent(),
    staleTime: 30_000,
    queryFn: () => wireListSentMessages(),
  })
}
