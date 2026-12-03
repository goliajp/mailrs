import { Alert, Button } from '@goliapkg/gds'
import { useEffect, useState } from 'react'

import { AuthCard } from '@/components/auth/auth-card'
import { AuthField } from '@/components/auth/auth-field'
import { BrandHeader } from '@/components/auth/brand-header'
import { TextLink } from '@/components/ui/form-controls'
import { useT } from '@/i18n'
import { http } from '@/lib/http'
import { managementPageAfterLogin } from '@/lib/management-pages'

interface Session {
  csrf_token: string
  username: string
}

export function AdminLogin() {
  const t = useT()
  const reauthenticate = new URLSearchParams(window.location.search).has('reauth')
  const search = new URLSearchParams(window.location.search)
  const [revoked, setRevoked] = useState(false)
  const [code, setCode] = useState('')
  const [username, setUsername] = useState('')
  const [session, setSession] = useState<null | Session>(null)
  const [busy, setBusy] = useState(true)
  const [error, setError] = useState('')
  useEffect(() => {
    const controller = new AbortController()
    readSession(controller.signal)
      .then((current) => setSession(reauthenticate ? null : current))
      .catch(() => {
        if (!controller.signal.aborted) setError(t('adminLogin.unavailable'))
      })
      .finally(() => {
        if (!controller.signal.aborted) setBusy(false)
      })
    return () => controller.abort()
  }, [t, reauthenticate])

  async function signOutEverywhere() {
    if (!session || busy) return
    setError('')
    setBusy(true)
    try {
      const response = await http('/api/management/sessions/revoke', {
        headers: { 'X-Mailrs-Admin-CSRF': session.csrf_token },
        method: 'POST',
      })
      if (
        response.status === 401 ||
        (response.status === 403 &&
          (await response.json()).error === 'management_reauthentication_required')
      ) {
        window.location.assign('/admin/login?reauth&sessions')
        return
      }
      if (!response.ok) throw new Error()
      setRevoked(true)
      setSession(null)
    } catch {
      setError(t('adminLogin.unavailable'))
    } finally {
      setBusy(false)
    }
  }

  async function submit(event: React.FormEvent) {
    event.preventDefault()
    if (busy) return
    setError('')
    setBusy(true)
    try {
      if (session) {
        const res = await http('/api/management/logout', {
          headers: { 'X-Mailrs-Admin-CSRF': session.csrf_token },
          method: 'POST',
        })
        if (!res.ok && res.status !== 401) throw new Error()
        setSession(null)
        return
      }
      if (
        typeof PublicKeyCredential === 'undefined' ||
        !PublicKeyCredential.parseRequestOptionsFromJSON
      ) {
        setError(t('adminEnroll.browser'))
        return
      }
      const init = await http('/api/management/login/start', {
        body: JSON.stringify({ username }),
        headers: { 'Content-Type': 'application/json' },
        method: 'POST',
      })
      if (!init.ok) {
        setError(t(init.status === 429 ? 'adminLogin.wait' : 'adminLogin.unavailable'))
        return
      }
      const options = await init.json()
      const publicKey = PublicKeyCredential.parseRequestOptionsFromJSON(options.publicKey)
      const assertion = await navigator.credentials.get({ publicKey })
      if (!(assertion instanceof PublicKeyCredential)) throw new Error()
      const result = await http('/api/management/login/finish', {
        body: JSON.stringify({
          ...assertion.toJSON(),
          ...(code && { verification_code: code.trim() }),
        }),
        headers: { 'Content-Type': 'application/json' },
        method: 'POST',
      })
      setCode('')
      if (result.status === 429) {
        setError(t('adminFactor.wait'))
        return
      }
      if (!result.ok) throw new Error()
      const current = await readSession()
      if (!current) throw new Error()
      if (reauthenticate) {
        window.location.replace(managementPageAfterLogin(search))
        return
      }
      setRevoked(false)
      setSession(current)
    } catch {
      setError(t(session ? 'adminLogin.unavailable' : 'adminLogin.failed'))
    } finally {
      setBusy(false)
    }
  }

  return (
    <AuthCard onSubmit={submit}>
      <BrandHeader subtitle={t('adminLogin.title')} />
      {error && (
        <Alert role="alert" variant="danger">
          {error}
        </Alert>
      )}
      {revoked && !session && (
        <Alert role="status" variant="success">
          {t('adminLogin.revoked')}
        </Alert>
      )}
      {reauthenticate && search.has('sessions') && !session && <p>{t('adminLogin.confirmAll')}</p>}
      {session ? (
        <Alert role="status" variant="success">
          {t('adminLogin.active')} {session.username}
        </Alert>
      ) : (
        <>
          <AuthField
            autoComplete="username"
            id="management-login-name"
            label={t('adminEnroll.username')}
            onChange={setUsername}
            required
            value={username}
          />
          <AuthField
            autoComplete="one-time-code"
            label={t('adminFactor.optional')}
            onChange={setCode}
            value={code}
          />
        </>
      )}
      <Button disabled={busy} fullWidth loading={busy} type="submit" variant="primary">
        {t(session ? 'adminLogin.logout' : 'adminLogin.signIn')}
      </Button>
      {session && (
        <Button
          disabled={busy}
          fullWidth
          onClick={signOutEverywhere}
          type="button"
          variant="secondary"
        >
          {t('adminLogin.logoutAll')}
        </Button>
      )}
      {session && <TextLink to="/admin/domains">{t('admin.domains.title')}</TextLink>}
      {!session && <TextLink to="/admin/enroll">{t('adminEnroll.title')}</TextLink>}
    </AuthCard>
  )
}

async function readSession(signal?: AbortSignal): Promise<null | Session> {
  const res = await http('/api/management/session', { cache: 'no-store', signal })
  if (res.status === 401) return null
  if (!res.ok) throw new Error()
  return res.json()
}
