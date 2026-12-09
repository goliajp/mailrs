import { type Key } from '@/i18n'
import { WireErrorException } from '@/wire/errors'

export function loginErrorText(e: unknown, t: (key: Key) => string): string {
  if (!(e instanceof WireErrorException)) return t('login.failed')
  if (e.detail.kind === 'server') {
    if (e.detail.status >= 500) return t('login.temporarilyUnavailable')
    return e.detail.message || t('login.failed')
  }
  if (e.detail.kind === 'network') return t('login.connectionFailed')
  return t('login.failed')
}

export function submitLabel(loading: boolean, totpRequired: boolean): Key {
  if (loading) return 'login.signingIn'
  if (totpRequired) return 'login.verify'
  return 'login.signIn'
}
