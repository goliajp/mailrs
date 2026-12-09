import type { WireOidcConfig } from '@/wire/schemas/auth'

import { useEffect, useState } from 'react'

import { wireExternalProviders, wireGetOidcConfig } from '@/wire/endpoints/auth'

export type OidcProvider = NonNullable<WireOidcConfig['providers']>[number]

/** The sign-in options this deployment offers besides a password. */
export function useSignInOptions() {
  const [oidcConfig, setOidcConfig] = useState<null | WireOidcConfig>(null)
  const [externalProviders, setExternalProviders] = useState<string[]>([])

  // fetch OIDC config
  useEffect(() => {
    wireGetOidcConfig()
      .then(setOidcConfig)
      .catch(() => {})
  }, [])

  const oidcProviders = oidcConfig?.enabled
    ? (oidcConfig.providers ?? [
        {
          id: 'primary',
          login_url: oidcConfig.login_url ?? '/api/auth/oidc/login',
          name: oidcConfig.provider_name ?? 'SSO',
        },
      ])
    : []

  // Which third-party sign-ins this deployment actually has credentials for.
  // An unconfigured provider is absent rather than a button leading nowhere.
  useEffect(() => {
    wireExternalProviders()
      .then((keys) => setExternalProviders([...keys]))
      .catch(() => {})
  }, [])

  return { externalProviders, oidcConfig, oidcProviders }
}
