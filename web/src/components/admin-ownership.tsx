import { Alert } from '@goliapkg/gds'
import { useQuery } from '@tanstack/react-query'
import { useId, useState } from 'react'

import { AdminErrorState, AdminSection } from '@/components/admin-page'
import { Field } from '@/components/settings/_shared'
import { ActionButton, SelectField, TextField } from '@/components/ui/form-controls'
import { useT } from '@/i18n'
import { http } from '@/lib/http'
import { managementLoginFor } from '@/lib/management-pages'

type Admin = { id: string; username: string }
type Ownership = {
  generation: null | string
  offer: null | {
    expires_at: number
    from_id: string
    id: string
    to_id: string
    to_username: string
  }
  owner: Admin
  revision: number
  viewer_id: string
}
const endpoint = '/api/management/ownership'

export function AdminOwnership({ candidates }: { candidates: Admin[] }) {
  const t = useT()
  const fieldId = useId()
  const [selected, setSelected] = useState('')
  const [proof, setProof] = useState('')
  const [busy, setBusy] = useState(false)
  const [error, setError] = useState('')
  const query = useQuery({
    queryKey: ['management', 'ownership'],
    queryFn: async ({ signal }): Promise<Ownership> => {
      const response = await http(endpoint, { cache: 'no-store', signal })
      if (!response.ok) throw new Error(t('admin.opFailed'))
      return response.json()
    },
    refetchInterval: (q) => (q.state.data?.offer ? 15000 : false),
  })
  if (query.isPending) return null
  if (query.isError)
    return (
      <AdminErrorState
        error={query.error}
        onRetry={() => query.refetch()}
        what={t('owner.title')}
      />
    )
  const { generation, offer, owner, revision, viewer_id } = query.data
  if (!owner) return null
  async function change(action: 'accept' | 'cancel' | 'offer') {
    setBusy(true)
    setError('')
    const target = candidates.find((row) => row.id === selected)
    try {
      const path =
        action === 'offer'
          ? endpoint
          : endpoint + '/' + encodeURIComponent(offer!.id) + (action === 'accept' ? '/accept' : '')
      const body =
        action === 'offer'
          ? { revision, target_id: selected, username: target?.username }
          : action === 'accept'
            ? { proof: proof.trim() }
            : undefined
      const response = await http(path, {
        body: JSON.stringify(body),
        headers: { 'Content-Type': 'application/json' },
        method: action === 'cancel' ? 'DELETE' : 'POST',
      })
      if (!response.ok)
        throw new Error(
          t(
            response.status === 409
              ? 'owner.changed'
              : response.status === 403
                ? 'owner.refused'
                : 'admin.opFailed'
          )
        )
      if (action === 'accept') {
        window.location.assign(managementLoginFor('/admin/administrators'))
        return
      }
      setSelected('')
      await query.refetch()
    } catch (e) {
      setError(e instanceof Error ? e.message : t('admin.opFailed'))
      await query.refetch()
    } finally {
      setProof('')
      setBusy(false)
    }
  }
  return (
    <AdminSection title={t('owner.title')}>
      <p>{t('owner.current', { name: owner.username })}</p>
      {offer ? (
        <>
          <p>
            {t('owner.pending', {
              name: offer.to_username,
              until: new Date(offer.expires_at * 1000).toLocaleString(),
            })}
          </p>
          {!generation && <p>{t('owner.stage', { id: offer.id })}</p>}
          {viewer_id === offer.to_id && generation && (
            <>
              <Field htmlFor={fieldId} label={t('owner.proof')}>
                <TextField
                  autoComplete="off"
                  id={fieldId}
                  maxLength={64}
                  onChange={(e) => setProof(e.target.value)}
                  type="password"
                  value={proof}
                />
              </Field>
              <ActionButton
                disabled={busy || !/^[a-f0-9]{64}$/.test(proof.trim())}
                onClick={() => void change('accept')}
                variant="primary"
              >
                {t('owner.accept')}
              </ActionButton>
            </>
          )}
          {(viewer_id === offer.from_id || viewer_id === offer.to_id) && (
            <ActionButton disabled={busy} onClick={() => void change('cancel')} variant="secondary">
              {t('owner.cancel')}
            </ActionButton>
          )}
        </>
      ) : (
        viewer_id === owner.id && (
          <>
            <Field htmlFor={fieldId} label={t('owner.target')}>
              <SelectField
                id={fieldId}
                onChange={(e) => setSelected(e.target.value)}
                value={selected}
              >
                <option value="">{t('owner.select')}</option>
                {candidates
                  .filter((row) => row.id !== owner.id)
                  .map((row) => (
                    <option key={row.id} value={row.id}>
                      {row.username}
                    </option>
                  ))}
              </SelectField>
            </Field>
            <ActionButton
              disabled={busy || !selected}
              onClick={() => void change('offer')}
              variant="secondary"
            >
              {t('owner.offer')}
            </ActionButton>
          </>
        )
      )}
      {error && (
        <Alert role="alert" variant="danger">
          {error}
        </Alert>
      )}
    </AdminSection>
  )
}
