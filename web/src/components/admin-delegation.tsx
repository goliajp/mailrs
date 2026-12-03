import { Alert } from '@goliapkg/gds'
import { useQuery } from '@tanstack/react-query'
import { useId, useState } from 'react'

import { AdminErrorState, AdminSection } from '@/components/admin-page'
import { Field } from '@/components/settings/_shared'
import { ActionButton, ChoiceField, TextField } from '@/components/ui/form-controls'
import { useT } from '@/i18n'
import { http } from '@/lib/http'
import { managementLoginFor } from '@/lib/management-pages'
import { adminListGet } from '@/wire/endpoints/admin'

export type EditableDelegation = {
  domains: string[]
  id: string
  revision: number
  username: string
}

export function AdminDelegation({
  editing,
  onClose,
  onCreated,
}: {
  editing?: EditableDelegation
  onClose: () => void
  onCreated: () => void
}) {
  const t = useT()
  const id = useId()
  const [username, setUsername] = useState(editing?.username ?? '')
  const [domains, setDomains] = useState<string[]>(editing?.domains ?? [])
  const [grant, setGrant] = useState('')
  const [stale, setStale] = useState(false)
  const [busy, setBusy] = useState(false)
  const [error, setError] = useState('')
  const inventory = useQuery({
    queryKey: ['management', 'delegation-domains'],
    queryFn: ({ signal }) => adminListGet<{ name: string }>('/admin/domains', signal),
  })

  const choices = [
    ...new Set([...(inventory.data ?? []).map(({ name }) => name), ...(editing?.domains ?? [])]),
  ].sort()
  const cannotSubmit = busy || stale || !username.trim() || (!editing && !domains.length)

  async function submit(event: React.FormEvent) {
    event.preventDefault()
    if (cannotSubmit) return
    setBusy(true)
    setError('')
    try {
      const res = await http(
        editing
          ? `/api/management/administrators/${encodeURIComponent(editing.id)}/domains`
          : '/api/management/administrators',
        {
          body: JSON.stringify({ domains, revision: editing?.revision, username: username.trim() }),
          headers: { 'Content-Type': 'application/json' },
          method: editing ? 'PUT' : 'POST',
        }
      )
      if (res.status === 401) {
        window.location.assign(managementLoginFor('/admin/administrators'))
        return
      }
      if (res.status === 409) {
        if (editing) {
          setStale(true)
          onCreated()
        }
        setError(t(editing ? 'adminDirectory.changed' : 'adminDirectory.nameTaken'))
        return
      }
      if (res.status === 422) {
        await inventory.refetch()
        setError(t('adminDirectory.selectHosted'))
        return
      }
      if (!res.ok) throw new Error()
      if (editing) {
        onCreated()
        onClose()
        return
      }
      const data = await res.json()
      if (typeof data.enrollment_grant !== 'string' || !data.enrollment_grant) throw new Error()
      setGrant(data.enrollment_grant)
      onCreated()
    } catch {
      setError(t('admin.opFailed'))
    } finally {
      setBusy(false)
    }
  }
  return (
    <AdminSection title={t(editing ? 'adminDirectory.edit' : 'adminDirectory.delegate')}>
      {grant ? (
        <>
          <Alert role="status" variant="success">
            {t('adminDirectory.grantHelp', { username: username.trim() })}
          </Alert>
          <Field htmlFor={id + '-grant'} label={t('adminEnroll.grant')}>
            <TextField
              id={id + '-grant'}
              onFocus={(event) => event.target.select()}
              readOnly
              value={grant}
            />
          </Field>
          <ActionButton onClick={onClose} variant="secondary">
            {t('common.close')}
          </ActionButton>
        </>
      ) : (
        <form onSubmit={submit}>
          <Field htmlFor={id + '-username'} label={t('adminEnroll.username')}>
            <TextField
              autoComplete="off"
              disabled={busy}
              id={id + '-username'}
              maxLength={64}
              onChange={(event) => setUsername(event.target.value)}
              pattern={String.raw`[A-Za-z][A-Za-z0-9._\-]{0,63}`}
              readOnly={!!editing}
              required
              value={username}
            />
          </Field>
          <fieldset disabled={busy}>
            <legend>{t('adminDirectory.scope')}</legend>
            {inventory.isError ? (
              <AdminErrorState error={inventory.error} onRetry={() => inventory.refetch()} />
            ) : !inventory.isPending && choices.length === 0 ? (
              <p>{t('adminDirectory.selectHosted')}</p>
            ) : (
              choices.map((name) => (
                <Field htmlFor={id + name} key={name} label={name}>
                  <ChoiceField
                    checked={domains.includes(name)}
                    id={id + name}
                    onChange={(event) => {
                      const checked = event.target.checked
                      setDomains((previous) =>
                        checked ? [...previous, name] : previous.filter((domain) => domain !== name)
                      )
                    }}
                    type="checkbox"
                  />
                </Field>
              ))
            )}
          </fieldset>
          {error && (
            <Alert role="alert" variant="danger">
              {error}
            </Alert>
          )}
          <ActionButton disabled={cannotSubmit} type="submit" variant="primary">
            {t(editing ? 'admin.save' : 'adminDirectory.delegate')}
          </ActionButton>
          <ActionButton disabled={busy} onClick={onClose} type="button" variant="secondary">
            {t('common.cancel')}
          </ActionButton>
        </form>
      )}
    </AdminSection>
  )
}
