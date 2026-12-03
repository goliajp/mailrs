import { useState } from 'react'

import { AdminErrorState } from '@/components/admin-page'
import { AuthField } from '@/components/auth/auth-field'
import { ActionButton, TextLink } from '@/components/ui/form-controls'
import { useT } from '@/i18n'
import { z } from '@/lib/zod'
import { wireFetch } from '@/wire/client'
import { WireErrorException } from '@/wire/errors'

const base = '/management/authenticator/'
const setupSchema = z.object({ flow: z.string(), secret: z.string() })

export function AdminAuthenticator({ enabled }: { enabled: boolean }) {
  const t = useT()
  const [setup, setSetup] = useState<null | z.infer<typeof setupSchema>>(null)
  const [codes, setCodes] = useState<string[]>([])
  const [code, setCode] = useState('')
  const [busy, setBusy] = useState(false)
  const [error, setError] = useState<Error | null>(null)

  async function submit(event: React.FormEvent) {
    event.preventDefault()
    if (busy) return
    setBusy(true)
    setError(null)
    try {
      if (enabled) {
        await wireFetch(z.undefined(), {
          allowEmpty: true,
          body: { code },
          method: 'POST',
          path: base + 'remove',
        })
        window.location.replace('/admin/login?reauth&passkeys')
      } else if (setup) {
        const result = await wireFetch(z.object({ backup_codes: z.array(z.string()) }), {
          body: { code, flow: setup.flow },
          method: 'POST',
          path: base + 'finish',
        })
        setCodes(result.backup_codes)
        setSetup(null)
      } else {
        setSetup(await wireFetch(setupSchema, { method: 'POST', path: base + 'start' }))
      }
    } catch (cause) {
      setSetup(null)
      if (
        cause instanceof WireErrorException &&
        cause.detail.kind === 'server' &&
        cause.detail.status === 422
      ) {
        setError(new Error(t(enabled ? 'adminFactor.wrong' : 'adminFactor.restart')))
      } else if (
        cause instanceof WireErrorException &&
        cause.detail.kind === 'server' &&
        cause.detail.status === 429
      ) {
        setError(new Error(t('adminFactor.wait')))
      } else {
        setError(cause instanceof Error ? cause : new Error(t('adminLogin.unavailable')))
      }
    } finally {
      setBusy(false)
      setCode('')
    }
  }

  return (
    <section aria-label={t('adminFactor.title')}>
      <h2>{t('adminFactor.title')}</h2>
      {codes.length ? (
        <>
          <p>{t('adminFactor.save')}</p>
          <pre>{codes.join('\n')}</pre>
          <TextLink to="/admin/login?reauth&passkeys">{t('adminLogin.signIn')}</TextLink>
        </>
      ) : (
        <form onSubmit={submit}>
          {setup && (
            <>
              <p>{t('adminFactor.enter')}</p>
              <code>{setup.secret}</code>
            </>
          )}
          {(setup || enabled) && (
            <AuthField
              autoComplete="one-time-code"
              label={t('adminFactor.code')}
              onChange={setCode}
              required
              value={code}
            />
          )}
          <ActionButton disabled={busy} type="submit" variant="secondary">
            {t(
              enabled ? 'adminFactor.disable' : setup ? 'adminFactor.confirm' : 'adminFactor.enable'
            )}
          </ActionButton>
        </form>
      )}
      {error && <AdminErrorState error={error} />}
    </section>
  )
}
