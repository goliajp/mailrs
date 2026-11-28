import { Button } from '@goliapkg/gds'
/**
 * Route-level error fallback — v2.1 §13.4 (2026-07-08).
 *
 * Rendered by react-router when any route (loader, action, or
 * component render) throws. Consumes `useRouteError()`; distinguishes
 * `WireErrorException` for wire-specific messages from arbitrary
 * runtime errors.
 */
import { useNavigate, useRouteError } from 'react-router'

import { type Translate, useT } from '@/i18n'
import { reloadRoute } from '@/lib/route-reload'
import { WireErrorException } from '@/wire/errors'

export function RouteErrorFallback() {
  const t = useT()
  const err = useRouteError()
  const navigate = useNavigate()

  const message = describe(err, t)
  const isAuth = err instanceof WireErrorException && err.detail.kind === 'auth'

  return (
    <div className="flex min-h-[60vh] flex-col items-center justify-center gap-4 px-6 text-center">
      <h1 className="text-fg text-2xl font-semibold">{t('error.title')}</h1>
      <p className="text-fg-secondary max-w-md text-sm">{message}</p>
      <div className="flex gap-2 max-sm:[&_button]:min-h-11">
        {isAuth ? (
          <Button onClick={() => navigate('/login')} variant="primary">
            {t('login.signIn')}
          </Button>
        ) : (
          <>
            <Button onClick={() => void reloadRoute()} variant="primary">
              {t('error.reload')}
            </Button>
            <Button onClick={() => navigate('/')} variant="secondary">
              {t('nav.home')}
            </Button>
          </>
        )}
      </div>
    </div>
  )
}

function describe(err: unknown, t: Translate): string {
  if (err instanceof WireErrorException) {
    switch (err.detail.kind) {
      case 'aborted':
        return t('error.aborted')
      case 'auth':
        return t('error.auth')
      case 'disabled':
        return err.detail.message
      case 'forbidden':
        return t('error.forbidden')
      case 'network':
        return t('error.network')
      case 'not-found':
        return t('error.missing')
      case 'unconfirmed':
        return t('error.unconfirmed')
      default:
        return t('error.retry')
    }
  }
  if (
    err instanceof Error &&
    /dynamically imported module|module script|loading chunk/i.test(err.message)
  ) {
    return t('error.network')
  }
  return t('error.retry')
}
