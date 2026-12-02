import { Alert, Button } from '@goliapkg/gds'
import { useState } from 'react'

import { AuthCard } from '@/components/auth/auth-card'
import { AuthField } from '@/components/auth/auth-field'
import { BrandHeader } from '@/components/auth/brand-header'
import { TextLink } from '@/components/ui/form-controls'
import { useT } from '@/i18n'
import { http } from '@/lib/http'

export function AdminEnrollment() {
  const t = useT()
  const [username, setUsername] = useState('')
  const [grant, setGrant] = useState('')
  const [busy, setBusy] = useState(false)
  const [complete, setComplete] = useState(false)
  const [error, setError] = useState('')
  async function enroll(event: React.FormEvent) {
    event.preventDefault()
    if (busy) return
    setError('')
    if (
      typeof PublicKeyCredential === 'undefined' ||
      !PublicKeyCredential.parseCreationOptionsFromJSON
    ) {
      setError(t('adminEnroll.browser'))
      return
    }
    setBusy(true)
    try {
      const start = await enrollRequest('start', { grant: grant.trim(), username })
      if (!start.ok) {
        setError(t(start.status === 403 ? 'adminEnroll.invalid' : 'adminEnroll.unavailable'))
        return
      }
      setGrant('')
      const options = await start.json()
      const publicKey = PublicKeyCredential.parseCreationOptionsFromJSON(options.publicKey)
      const credential = await navigator.credentials.create({ publicKey })
      if (!(credential instanceof PublicKeyCredential)) throw new Error()
      const finish = await enrollRequest('finish', { credential: credential.toJSON(), username })
      if (!finish.ok) throw new Error()
      setComplete(true)
    } catch {
      setError(t('adminEnroll.incomplete'))
    } finally {
      setBusy(false)
    }
  }
  return (
    <AuthCard onSubmit={enroll}>
      <BrandHeader subtitle={t('adminEnroll.title')} />
      {complete ? (
        <>
          <Alert role="status" variant="success">
            {t('adminEnroll.done')}
          </Alert>
          <TextLink to="/admin/login">{t('adminLogin.signIn')}</TextLink>
        </>
      ) : (
        <>
          {error && (
            <Alert role="alert" variant="danger">
              {error}
            </Alert>
          )}
          <AuthField
            autoComplete="username"
            id="admin-username"
            label={t('adminEnroll.username')}
            onChange={setUsername}
            required
            value={username}
          />
          <AuthField
            autoComplete="off"
            helperText={t('adminEnroll.help')}
            id="enrollment-grant"
            label={t('adminEnroll.grant')}
            onChange={setGrant}
            required
            type="password"
            value={grant}
          />
          <Button disabled={busy} fullWidth loading={busy} type="submit" variant="primary">
            {t('adminEnroll.register')}
          </Button>
        </>
      )}
    </AuthCard>
  )
}

function enrollRequest(step: 'finish' | 'start', body: unknown) {
  return http(`/api/management/enrollment/${step}`, {
    body: JSON.stringify(body),
    cache: 'no-store',
    credentials: 'omit',
    headers: { 'Content-Type': 'application/json' },
    method: 'POST',
  })
}
