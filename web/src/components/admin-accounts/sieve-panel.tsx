import { useQuery } from '@tanstack/react-query'
import { useEffect, useState } from 'react'

import { AdminErrorState, ConfirmAction } from '@/components/admin-page'
import { ActionButton, TextAreaField } from '@/components/ui/form-controls'
import { useAdminMutation } from '@/hooks/use-admin-mutations'
import { type Key, useT } from '@/i18n'
import { adminKeys } from '@/lib/query-keys'
import { adminDelete, adminObjectGet, adminPost } from '@/wire/endpoints/admin'

/** The account's sieve script, editable under its row. */
export function SievePanel({ address, onClose }: { address: string; onClose: () => void }) {
  const t = useT()
  const [script, setScript] = useState('')
  const [confirming, setConfirming] = useState(false)

  const sieveKey = [...adminKeys.accounts(), 'sieve', address]

  const query = useQuery({
    queryKey: sieveKey,
    queryFn: async ({ signal }) => {
      const result = await adminObjectGet<{ script: string }>(
        `/admin/accounts/${encodeURIComponent(address)}/sieve`,
        signal
      )
      return result.script
    },
  })
  const { data } = query

  useEffect(() => {
    if (data !== undefined) setScript(data)
  }, [data])

  const saveScript = useAdminMutation({
    invalidateKey: sieveKey,
    successMsg: t('admin.sieve.saved'),
    mutationFn: (text: string) =>
      adminPost(`/admin/accounts/${encodeURIComponent(address)}/sieve`, { script: text }),
  })

  const deleteScript = useAdminMutation({
    invalidateKey: sieveKey,
    successMsg: t('admin.sieve.deleted'),
    mutationFn: () => adminDelete(`/admin/accounts/${encodeURIComponent(address)}/sieve`),
  })

  const handleDelete = () => {
    deleteScript.mutate(undefined, {
      onSettled: () => setConfirming(false),
      onSuccess: () => {
        setScript('')
        onClose()
      },
    })
  }

  if (query.isError) {
    return (
      <AdminErrorState
        error={query.error}
        onRetry={() => void query.refetch()}
        what={t('admin.sieve.script')}
      />
    )
  }
  if (query.isPending) {
    return <span className="text-fg-muted text-xs">{t('admin.loading')}</span>
  }

  const busy = saveScript.isPending || deleteScript.isPending

  return (
    <div className="space-y-2">
      <TextAreaField
        aria-label={t('admin.sieve.script')}
        className="w-full font-mono"
        disabled={busy}
        onChange={(e) => setScript(e.target.value)}
        placeholder='require "fileinto"; ...'
        rows={6}
        value={script}
      />
      {saveScript.error instanceof Error && (
        <p className="text-danger text-xs">{saveScript.error.message}</p>
      )}
      <div className="flex gap-3 text-xs">
        <ActionButton
          disabled={busy}
          onClick={() => saveScript.mutate(script)}
          type="button"
          variant="link"
        >
          {t(pendingLabel(saveScript.isPending, 'admin.saving', 'admin.sieve.save'))}
        </ActionButton>
        <ActionButton
          disabled={busy}
          onClick={() => setConfirming(true)}
          type="button"
          variant="destructiveLink"
        >
          {t('admin.sieve.delete')}
        </ActionButton>
        <ActionButton density="compact" onClick={onClose} type="button" variant="mutedLink">
          {t('common.close')}
        </ActionButton>
      </div>
      {confirming && (
        <ConfirmAction
          confirmLabel={t(
            pendingLabel(deleteScript.isPending, 'admin.deleting', 'admin.sieve.delete')
          )}
          consequence={t('admin.sieve.deleteConsequence', { address })}
          onCancel={() => setConfirming(false)}
          onConfirm={handleDelete}
          pending={deleteScript.isPending}
          title={t('admin.sieve.deleteTitle', { address })}
        />
      )}
    </div>
  )
}

function pendingLabel(pending: boolean, busy: Key, idle: Key): Key {
  if (pending) return busy
  return idle
}
