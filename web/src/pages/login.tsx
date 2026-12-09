import type { AuthInfo } from '@/store/auth'

import { Alert, Button } from '@goliapkg/gds'
import { useSetAtom } from 'jotai'
import { useEffect, useRef, useState } from 'react'
import { useNavigate, useSearchParams } from 'react-router'

import { AuthCard } from '@/components/auth/auth-card'
import { AuthField } from '@/components/auth/auth-field'
import { BrandHeader } from '@/components/auth/brand-header'
import { ResetWithCode } from '@/components/auth/reset-with-code'
import { ActionButton, ActionLink, ChoiceField } from '@/components/ui/form-controls'
import { useT } from '@/i18n'
import { loginReturnUrl } from '@/lib/login-return-url'
import { type ResetContact } from '@/lib/password-clear'
import { authAtom } from '@/store/auth'
import { wireGetMe, wireLogin } from '@/wire/endpoints/auth'
import { WireErrorException } from '@/wire/errors'

import { ExternalResultNotice, ExternalSignInLinks } from './login-external'
import { ForgotPassword } from './login-forgot-password'
import { loginErrorText, submitLabel } from './login-labels'
import { useSignInOptions } from './login-sign-in-options'

export function Login() {
  const t = useT()
  const setAuth = useSetAtom(authAtom)
  const navigate = useNavigate()
  const [searchParams, setSearchParams] = useSearchParams()
  const [address, setAddress] = useState(() => localStorage.getItem('mailrs_saved_email') ?? '')
  const [password, setPassword] = useState('')
  const [error, setError] = useState('')
  const [loading, setLoading] = useState(false)
  const [rememberMe, setRememberMe] = useState(Boolean(address))
  const [totpRequired, setTotpRequired] = useState(false)
  const [totpCode, setTotpCode] = useState('')
  const [adminRequired, setAdminRequired] = useState(false)
  const [adminCode, setAdminCode] = useState('')
  // whom to ask for a reset code, from a sign-in to a cleared account
  const [cleared, setCleared] = useState<null | ResetContact>(null)
  const [notice, setNotice] = useState('')
  const mode = searchParams.get('mode')
  const externalProfile = useRef<AbortController | null>(null)
  const signInRequest = useRef<AbortController | null>(null)
  useEffect(() => () => signInRequest.current?.abort(), [mode])

  const returnTo = searchParams.get('return_to')
  const returnParams: Record<string, string> = returnTo ? { return_to: returnTo } : {}
  const openRecovery = (
    mode: 'forgot-password' | 'reset-code',
    contact: null | ResetContact = null
  ) => {
    externalProfile.current?.abort()
    signInRequest.current?.abort()
    setLoading(false)
    setCleared(contact)
    setError('')
    setSearchParams({ ...returnParams, mode })
  }
  const closeReset = () => setSearchParams(returnParams)

  const { externalProviders, oidcConfig, oidcProviders } = useSignInOptions()

  // What the callback sent us back with. `link` is the one that matters:
  // the identity authenticated but belongs to no mailbox yet, so the
  // password below is what will attach it.
  const externalResult = searchParams.get('external')

  // A third-party sign-in finished: the callback set the session cookie and
  // sent the browser here. The profile comes from the cookie, never the URL.
  useEffect(() => {
    if (externalResult !== 'ok') return
    const request = new AbortController()
    externalProfile.current = request
    wireGetMe(request.signal)
      .then((me) => {
        if (request.signal.aborted) return
        setAuth(me)
        navigate('/', { replace: true })
      })
      .catch(() => {
        if (!request.signal.aborted) navigate('/login?external=failed', { replace: true })
      })
    return () => request.abort()
  }, [externalResult, setAuth, navigate])

  const handleSubmit = async (e: React.FormEvent) => {
    e.preventDefault()
    externalProfile.current?.abort()
    if (signInRequest.current && !signInRequest.current.signal.aborted) return
    const request = new AbortController()
    signInRequest.current = request
    setError('')
    setLoading(true)

    try {
      const data = await wireLogin(
        address,
        password,
        totpRequired && totpCode ? totpCode : undefined,
        request.signal,
        adminCode || undefined
      )
      if (request.signal.aborted) return

      // server asks for TOTP code
      if (data.requires_totp === true) {
        setAdminRequired(data.factor === 'administrator')
        setTotpRequired(true)
        return
      }

      const auth: AuthInfo = {
        accessible_domains: data.accessible_domains,
        address: data.address,
        display_name: data.display_name,
        is_admin: data.is_admin,
        is_super: data.is_super,
        permissions: data.permissions,
      }
      setAuth(auth)
      try {
        if (rememberMe) {
          localStorage.setItem('mailrs_saved_email', address)
        } else {
          localStorage.removeItem('mailrs_saved_email')
        }
      } catch {
        // The email preference is optional when browser storage is unavailable.
      }

      // follow return_to if present (OIDC authorize flow)
      const destination = loginReturnUrl(returnTo, window.location.origin)
      if (destination) {
        window.location.href = destination
      } else {
        navigate('/', { replace: true })
      }
    } catch (e) {
      if (request.signal.aborted) return
      if (e instanceof WireErrorException && e.detail.kind === 'password-cleared') {
        openRecovery('reset-code', e.detail.contact)
        return
      }
      setError(loginErrorText(e, t))
    } finally {
      if (signInRequest.current === request) {
        signInRequest.current = null
        setLoading(false)
      }
    }
  }

  if (mode === 'reset-code') {
    return (
      <ResetWithCode
        address={address}
        contact={cleared}
        onCancel={closeReset}
        onDone={(done) => {
          setAddress(done)
          setPassword('')
          setNotice(t('login.newPasswordSet'))
          closeReset()
        }}
      />
    )
  }

  if (mode === 'forgot-password') {
    return (
      <ForgotPassword
        initialAddress={address}
        onBack={() => setSearchParams(returnParams, { replace: true })}
      />
    )
  }

  return (
    <AuthCard onSubmit={handleSubmit}>
      <BrandHeader subtitle={totpRequired ? address : t('login.title')} />

      {notice && (
        <Alert role="status" variant="success">
          {notice}
        </Alert>
      )}

      {error && (
        <Alert role="alert" variant="danger">
          <span className="text-fg">{error}</span>
        </Alert>
      )}

      {!totpRequired && (
        <>
          <AuthField
            autoComplete="email"
            autoFocus
            id="login-email"
            label={t('login.email')}
            onChange={setAddress}
            placeholder="you@example.com"
            required
            type="email"
            value={address}
          />

          <AuthField
            autoComplete="current-password"
            id="login-password"
            label={t('login.password')}
            onChange={setPassword}
            passwordToggle
            required
            type="password"
            value={password}
          />
        </>
      )}

      {totpRequired && (
        <AuthField
          autoComplete="one-time-code"
          autoFocus
          helperText={t(adminRequired ? 'login.adminHelp' : 'login.totpHelp')}
          id="login-totp"
          inputMode="text"
          label={t(adminRequired ? 'login.adminCode' : 'login.totpLabel')}
          onChange={adminRequired ? setAdminCode : setTotpCode}
          required
          value={adminRequired ? adminCode : totpCode}
        />
      )}

      {!totpRequired && (
        <label className="flex items-center gap-2 pointer-coarse:min-h-11">
          <ChoiceField
            checked={rememberMe}
            onChange={(e) => setRememberMe(e.target.checked)}
            type="checkbox"
          />
          <span className="text-fg-secondary text-sm">{t('login.rememberEmail')}</span>
        </label>
      )}

      <Button disabled={loading} fullWidth loading={loading} type="submit" variant="primary">
        {t(submitLabel(loading, totpRequired))}
      </Button>

      {totpRequired ? (
        <ActionButton
          className="text-sm"
          disabled={loading}
          onClick={() => {
            setTotpRequired(false)
            setAdminRequired(false)
            setAdminCode('')
            setTotpCode('')
            setPassword('')
            setError('')
          }}
          type="button"
          variant="link"
        >
          {t('login.backToLogin')}
        </ActionButton>
      ) : (
        <div className="flex flex-wrap justify-center gap-x-4 gap-y-1">
          <ActionButton
            className="text-sm"
            onClick={() => openRecovery('forgot-password')}
            type="button"
            variant="link"
          >
            {t('login.forgotPassword')}
          </ActionButton>
          <ActionButton
            className="text-sm"
            onClick={() => openRecovery('reset-code')}
            type="button"
            variant="link"
          >
            {t('login.haveResetCode')}
          </ActionButton>
          {oidcConfig?.management_console_url && (
            <ActionLink href={oidcConfig.management_console_url} variant="inline">
              {t('adminLogin.title')}
            </ActionLink>
          )}
        </div>
      )}

      {externalResult && <ExternalResultNotice externalResult={externalResult} />}

      {!totpRequired && (oidcProviders.length > 0 || externalProviders.length > 0) && (
        <ExternalSignInLinks externalProviders={externalProviders} oidcProviders={oidcProviders} />
      )}
      {!totpRequired && (
        <details className="text-fg-secondary text-sm">
          <summary className="cursor-pointer py-3 pointer-fine:py-0">
            {t('login.needMailbox')}
          </summary>
          <p className="mt-2">{t('login.requestMailbox')}</p>
        </details>
      )}
    </AuthCard>
  )
}
