import { useQuery } from '@tanstack/react-query'
import { useState } from 'react'

import { AdminErrorState } from '@/components/admin-page'
import { ActionButton, TextAreaField } from '@/components/ui/form-controls'
import { useAdminMutation } from '@/hooks/use-admin-mutations'
import { useT } from '@/i18n'
import { adminKeys } from '@/lib/query-keys'
import { adminObjectGet, adminPut } from '@/wire/endpoints/admin'

export function SendAsPanel({ address, onClose }: { address: string; onClose: () => void }) {
  const t = useT()
  const path = `/admin/accounts/${encodeURIComponent(address)}/send-as`
  const key = [...adminKeys.accounts(), 'send-as', address]
  const query = useQuery({
    queryKey: key,
    queryFn: ({ signal }) => adminObjectGet<{ send_as: string[] }>(path, signal),
  })
  const [draft, setDraft] = useState<null | string>(null)
  const save = useAdminMutation({
    invalidateKey: key,
    successMsg: t('admin.accounts.sendAsSaved'),
    mutationFn: (addresses: string[]) => adminPut(path, { send_as: addresses }),
  })
  if (query.isError) {
    return (
      <AdminErrorState
        error={query.error}
        onRetry={() => void query.refetch()}
        what={t('admin.accounts.sendAs')}
      />
    )
  }
  if (query.isPending) return <span>{t('admin.loading')}</span>
  const saved = query.data.send_as.join('\n')
  const value = draft ?? saved
  return (
    <div className="space-y-2">
      <label>
        {t('admin.accounts.sendAsHelp', { address })}
        <TextAreaField
          className="w-full"
          disabled={save.isPending}
          onChange={(e) => setDraft(e.target.value)}
          rows={3}
          value={value}
        />
      </label>
      <div className="flex gap-3 text-xs">
        <ActionButton
          disabled={save.isPending || value === saved}
          onClick={() =>
            save.mutate(
              value
                .split('\n')
                .map((line) => line.trim())
                .filter(Boolean),
              { onSuccess: onClose }
            )
          }
          type="button"
          variant="link"
        >
          {save.isPending ? t('admin.saving') : t('admin.save')}
        </ActionButton>
        <ActionButton disabled={save.isPending} onClick={onClose} type="button" variant="mutedLink">
          {t('common.close')}
        </ActionButton>
      </div>
    </div>
  )
}
