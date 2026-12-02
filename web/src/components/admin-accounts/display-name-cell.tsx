import type { AccountInfo } from '@/lib/types'

import { useState } from 'react'

import { ActionButton, TextField } from '@/components/ui/form-controls'
import { useAdminMutation } from '@/hooks/use-admin-mutations'
import { type Key, useT } from '@/i18n'
import { adminKeys } from '@/lib/query-keys'
import { adminPut } from '@/wire/endpoints/admin'

export function DisplayNameCell({ account }: { account: AccountInfo }) {
  const t = useT()
  const [editing, setEditing] = useState(false)
  const [value, setValue] = useState(account.display_name)

  const updateName = useAdminMutation({
    invalidateKey: adminKeys.accounts(),
    mutationFn: (displayName: string) =>
      adminPut(`/admin/accounts/${encodeURIComponent(account.address)}`, {
        display_name: displayName,
      }),
    successMsg: () => t('admin.accounts.nameUpdated', { address: account.address }),
  })

  const handleSave = () => {
    const trimmed = value.trim()
    if (trimmed === account.display_name) {
      setEditing(false)
      return
    }
    updateName.mutate(trimmed, { onSuccess: () => setEditing(false) })
  }

  if (!editing) {
    return (
      <ActionButton
        className="w-full justify-start text-left"
        onClick={() => {
          setValue(account.display_name)
          setEditing(true)
        }}
        title={t('admin.clickToEdit')}
        type="button"
        variant="mutedLink"
      >
        {account.display_name || '—'}
      </ActionButton>
    )
  }

  return (
    <div className="flex items-center gap-1.5">
      <TextField
        aria-label={t('admin.displayName')}
        autoFocus
        className="w-32"
        disabled={updateName.isPending}
        onChange={(e) => setValue(e.target.value)}
        onKeyDown={(e) => {
          if (e.key === 'Enter') handleSave()
          if (e.key === 'Escape') setEditing(false)
        }}
        value={value}
      />
      <ActionButton
        density="compact"
        disabled={updateName.isPending}
        onClick={handleSave}
        variant="confirmLink"
      >
        {t(saveLabel(updateName.isPending))}
      </ActionButton>
      <ActionButton
        density="compact"
        disabled={updateName.isPending}
        onClick={() => setEditing(false)}
        variant="mutedLink"
      >
        {t('common.cancel')}
      </ActionButton>
    </div>
  )
}

function saveLabel(pending: boolean): Key {
  if (pending) return 'admin.busyDots'
  return 'admin.save'
}
