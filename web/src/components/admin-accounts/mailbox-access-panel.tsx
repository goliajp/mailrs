import { useQuery } from '@tanstack/react-query'
import { useState } from 'react'

import { AdminErrorState } from '@/components/admin-page'
import {
  DirectoryField,
  DirectoryFields,
  DirectoryForm,
} from '@/components/admin-page/directory-form'
import { ActionButton, SelectField } from '@/components/ui/form-controls'
import { useAdminMutation } from '@/hooks/use-admin-mutations'
import { useT } from '@/i18n'
import { adminKeys } from '@/lib/query-keys'
import { adminObjectGet, adminPut } from '@/wire/endpoints/admin'
import { isWireError } from '@/wire/errors'

const permissions = ['mail.read', 'mail.send'] as const
type Decision = 'allow' | 'default' | 'deny'
type Entry = { granted: boolean; permission: Permission }
type Permission = (typeof permissions)[number]

type Snapshot = { overrides: Entry[]; revision: string }

export function MailboxAccessPanel({ address }: { address: string }) {
  const t = useT()
  const path = `/admin/accounts/${encodeURIComponent(address)}/overrides`
  const key = [...adminKeys.accounts(), 'overrides', address]
  const query = useQuery({
    queryKey: key,
    queryFn: ({ signal }) => adminObjectGet<Snapshot>(path, signal),
  })
  const [draft, setDraft] = useState<Partial<Record<Permission, Decision>>>({})
  const [baseline, setBaseline] = useState<null | Snapshot>(null)
  const save = useAdminMutation({
    handlesErrorInline: stale,
    invalidateKey: key,
    successMsg: t('admin.access.saved'),
    mutationFn: (snapshot: Snapshot) => adminPut(path, snapshot),
  })
  if (query.error)
    return <AdminErrorState error={query.error} onRetry={() => void query.refetch()} />
  if (!query.data) return <span>{t('admin.loading')}</span>
  const snapshot = baseline ?? query.data
  const saved = (permission: Permission): Decision => {
    const entry = snapshot.overrides.find((row) => row.permission === permission)
    return entry ? (entry.granted ? 'allow' : 'deny') : 'default'
  }
  const value = (permission: Permission) => draft[permission] ?? saved(permission)
  return (
    <DirectoryForm
      onSubmit={(event) => {
        event.preventDefault()
        const rows = permissions.flatMap((permission) =>
          value(permission) === 'default'
            ? []
            : [{ granted: value(permission) === 'allow', permission }]
        )
        save.mutate(
          { overrides: rows, revision: snapshot.revision },
          {
            onSuccess: () => {
              setDraft({})
              setBaseline(null)
            },
          }
        )
      }}
    >
      <DirectoryFields>
        {permissions.map((permission) => (
          <DirectoryField
            key={permission}
            label={t(permission === 'mail.read' ? 'admin.access.read' : 'admin.access.send')}
          >
            <SelectField
              disabled={save.isPending}
              onChange={(e) => {
                setBaseline(snapshot)
                setDraft({ ...draft, [permission]: e.target.value as Decision })
              }}
              value={value(permission)}
            >
              <option value="default">{t('admin.access.default')}</option>
              <option value="allow">{t('admin.access.allow')}</option>
              <option value="deny">{t('admin.access.deny')}</option>
            </SelectField>
          </DirectoryField>
        ))}
      </DirectoryFields>
      {stale(save.error) && (
        <div role="alert">
          {t('admin.access.stale')}{' '}
          <ActionButton
            onClick={async () => {
              const result = await query.refetch()
              if (result.isSuccess) {
                setDraft({})
                setBaseline(null)
                save.reset()
              }
            }}
            type="button"
            variant="secondary"
          >
            {t('admin.refresh')}
          </ActionButton>
        </div>
      )}
      <ActionButton
        disabled={
          stale(save.error) || save.isPending || permissions.every((p) => value(p) === saved(p))
        }
        type="submit"
        variant="primary"
      >
        {t('admin.save')}
      </ActionButton>
    </DirectoryForm>
  )
}

function stale(error: unknown) {
  return isWireError(error) && error.detail.kind === 'server' && error.detail.status === 409
}
