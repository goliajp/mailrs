import { useStore } from 'jotai'
import { useEffect, useState } from 'react'

import { authAtom } from '@/store/auth'
import { wireGetMe } from '@/wire/endpoints/auth'

/**
 * Reload the stored profile once per page load. Permissions and the admin
 * flag are decided by the server and can change after sign-in; a profile
 * kept from the sign-in alone would show entries the server now refuses,
 * or hide ones it now allows. A failure leaves the stored profile as it is:
 * an expired session is caught by the first real request's 401.
 *
 * Returns whether the answer is in. A browser can hold a live session
 * cookie and no stored profile (site data cleared, or signed in by another
 * route); it is signed in, and the caller waits for this before deciding
 * it is not.
 */
export function useRefreshProfile(): boolean {
  const store = useStore()
  const [settled, setSettled] = useState(false)
  useEffect(() => {
    const request = new AbortController()
    const owner = store.get(authAtom)?.address
    wireGetMe(request.signal)
      .then((me) => {
        if (!request.signal.aborted && store.get(authAtom)?.address === owner) {
          store.set(authAtom, me)
        }
      })
      .catch(() => {})
      .finally(() => {
        if (!request.signal.aborted) setSettled(true)
      })
    return () => request.abort()
  }, [store])
  return settled
}
