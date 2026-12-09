import type { OidcProvider } from './login-sign-in-options'

import { Alert } from '@goliapkg/gds'
import { ExternalLink } from 'lucide-react'

import { ActionLink } from '@/components/ui/form-controls'
import { type Key, useT } from '@/i18n'

/** Display names for the provider keys the backend reports. */
const PROVIDER_LABELS: Record<string, string> = {
  apple: 'Apple',
  github: 'GitHub',
  google: 'Google',
  microsoft: 'Microsoft',
  portal: 'GOLIA Portal',
}

/**
 * What to say when the browser comes back from a provider.
 *
 * `link` is not an error and must not read like one: the identity
 * authenticated fine, it just does not belong to a mailbox yet, and the
 * password below is what attaches it. Every other value is a genuine
 * failure and says which.
 */
const EXTERNAL_MESSAGES: Record<string, { text: Key; tone: 'error' | 'info' }> = {
  denied: { text: 'login.external.denied', tone: 'info' },
  expired: { text: 'login.external.expired', tone: 'error' },
  failed: { text: 'login.external.failed', tone: 'error' },
  incomplete: { text: 'login.external.incomplete', tone: 'error' },
  link: { text: 'login.external.link', tone: 'info' },
  'no-account': { text: 'login.external.noAccount', tone: 'error' },
  unavailable: { text: 'login.external.unavailable', tone: 'error' },
}

export function ExternalResultNotice({ externalResult }: { externalResult: string }) {
  const t = useT()
  if (!EXTERNAL_MESSAGES[externalResult]) return null
  return (
    <Alert
      role="status"
      variant={EXTERNAL_MESSAGES[externalResult].tone === 'info' ? 'info' : 'danger'}
    >
      {t(EXTERNAL_MESSAGES[externalResult].text)}
    </Alert>
  )
}

export function ExternalSignInLinks({
  externalProviders,
  oidcProviders,
}: {
  externalProviders: string[]
  oidcProviders: OidcProvider[]
}) {
  const t = useT()
  return (
    <>
      <div className="flex items-center gap-3">
        <div className="bg-border h-px flex-1" />
        <span className="text-fg-muted text-xs">{t('login.or')}</span>
        <div className="bg-border h-px flex-1" />
      </div>
      {oidcProviders.map((provider) => (
        <ActionLink
          className="w-full"
          href={provider.login_url}
          key={provider.id}
          variant="outline"
        >
          <ExternalLink className="h-4 w-4" />
          {t('login.signInWith', { provider: provider.name })}
        </ActionLink>
      ))}
      {externalProviders.map((key) => (
        <ActionLink
          className="w-full"
          href={`/api/auth/external/${encodeURIComponent(key)}`}
          key={key}
          variant="outline"
        >
          <ExternalLink className="h-4 w-4" />
          {t('login.signInWith', { provider: PROVIDER_LABELS[key] ?? key })}
        </ActionLink>
      ))}
    </>
  )
}
