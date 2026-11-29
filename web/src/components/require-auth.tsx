import { useAtomValue } from 'jotai'
import { Fragment, type ReactNode } from 'react'
import { Navigate, useLocation } from 'react-router'

import { LoadingFallback } from '@/components/loading-fallback'
import { useRefreshProfile } from '@/hooks/use-refresh-profile'
import { authAtom } from '@/store/auth'

export function RequireAuth({ children }: { children: ReactNode }) {
  const auth = useAtomValue(authAtom)
  const { hash, pathname, search } = useLocation()
  const settled = useRefreshProfile()
  if (auth) return <Fragment key={auth.address}>{children}</Fragment>
  // no stored profile is not yet "signed out": the cookie may say otherwise
  if (!settled) return <LoadingFallback />
  const destination = pathname + search + hash
  return <Navigate replace to={`/login?return_to=${encodeURIComponent(destination)}`} />
}
