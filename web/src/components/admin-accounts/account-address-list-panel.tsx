import { useQuery } from '@tanstack/react-query'
import { useState } from 'react'

import { AdminErrorState } from '@/components/admin-page'
import { ActionButton, TextAreaField } from '@/components/ui/form-controls'
import { useAdminMutation } from '@/hooks/use-admin-mutations'
import { useT } from '@/i18n'
import { adminKeys } from '@/lib/query-keys'
import { adminObjectGet, adminPut } from '@/wire/endpoints/admin'

const settings = {
  forwards: {
    field: 'forward_to',
    help: 'admin.accounts.forwardsHelp',
    label: 'admin.accounts.forwards',
    saved: 'admin.accounts.forwardsSaved',
    path: (address: string) => `/admin/accounts/${encodeURIComponent(address)}/forwards`,
  },
  'send-as': {
    field: 'send_as',
    help: 'admin.accounts.sendAsHelp',
    label: 'admin.accounts.sendAs',
    saved: 'admin.accounts.sendAsSaved',
    path: (address: string) => `/admin/accounts/${encodeURIComponent(address)}/send-as`,
  },
} as const

export function AccountAddressListPanel({
  address,
  mode,
  onClose,
}: {
  address: string
  mode: keyof typeof settings
  onClose: () => void
}) {
  const t = useT()
  const setting = settings[mode]
  const path = setting.path(address)
  const key = [...adminKeys.accounts(), mode, address]
  const query = useQuery({
    queryKey: key,
    queryFn: async ({ signal }) => {
      const row = await adminObjectGet<Record<string, string[]>>(path, signal)
      return row[setting.field]
    },
  })
  const [draft, setDraft] = useState<null | string>(null)
  const save = useAdminMutation({
    invalidateKey: key,
    successMsg: t(setting.saved),
    mutationFn: (addresses: string[]) => adminPut(path, { [setting.field]: addresses }),
  })
  if (query.isError) {
    return (
      <AdminErrorState
        error={query.error}
        onRetry={() => void query.refetch()}
        what={t(setting.label)}
      />
    )
  }
  if (query.isPending) return <span>{t('admin.loading')}</span>
  const saved = query.data.join('\n')
  const value = draft ?? saved
  return (
    <div className="space-y-2">
      <label>
        {t(setting.help, { address })}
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
