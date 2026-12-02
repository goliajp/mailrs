import type { AccountInfo } from '@/lib/types'

import { useState } from 'react'

import { ActionButton, TextField } from '@/components/ui/form-controls'
import { useAdminMutation } from '@/hooks/use-admin-mutations'
import { type Key, useT } from '@/i18n'
import { adminKeys } from '@/lib/query-keys'
import { adminPost } from '@/wire/endpoints/admin'

import { CompromiseResetDialog } from './compromise-reset-dialog'
import { ResetCodeButton } from './reset-code-dialog'

export function PasswordCell({ account }: { account: AccountInfo }) {
  const t = useT()
  const [editing, setEditing] = useState(false)
  const [password, setPassword] = useState('')
  const [compromised, setCompromised] = useState(false)

  const updatePassword = useAdminMutation({
    invalidateKey: adminKeys.accounts(),
    // its own route: re-posting the account to create one rewrote the
    // whole account, resetting quota and recovery email
    mutationFn: (newPassword: string) =>
      adminPost(`/admin/accounts/${encodeURIComponent(account.address)}/password`, {
        password: newPassword,
      }),
    successMsg: () => t('admin.accounts.passwordUpdated', { address: account.address }),
  })

  const handleSave = () => {
    if (!password) return
    updatePassword.mutate(password, {
      onSuccess: () => {
        setPassword('')
        setEditing(false)
      },
    })
  }

  if (!editing) {
    return (
      <div className="flex flex-wrap items-center gap-2">
        {account.password_cleared_at !== undefined && (
          <>
            <span className="text-warning text-xs whitespace-nowrap">
              {t('admin.accounts.passwordCleared')}
            </span>
            <ResetCodeButton address={account.address} />
          </>
        )}
        <ActionButton className="text-xs" onClick={() => setEditing(true)} variant="link">
          {t('admin.change')}
        </ActionButton>
        <ActionButton
          className="text-xs"
          onClick={() => setCompromised(true)}
          title={t('admin.accounts.compromisedTitle')}
          variant="destructiveLink"
        >
          {t('admin.accounts.compromised')}
        </ActionButton>
        {compromised && (
          <CompromiseResetDialog address={account.address} onClose={() => setCompromised(false)} />
        )}
      </div>
    )
  }

  return (
    <div className="flex items-center gap-1.5">
      <TextField
        aria-label={t('admin.newPassword')}
        autoComplete="new-password"
        autoFocus
        className="w-28"
        disabled={updatePassword.isPending}
        onChange={(e) => setPassword(e.target.value)}
        onKeyDown={(e) => {
          if (e.key === 'Enter') handleSave()
          if (e.key === 'Escape') {
            setPassword('')
            setEditing(false)
          }
        }}
        placeholder={t('admin.newPassword')}
        type="password"
        value={password}
      />
      <ActionButton
        density="compact"
        disabled={updatePassword.isPending || !password}
        onClick={handleSave}
        variant="confirmLink"
      >
        {t(saveLabel(updatePassword.isPending))}
      </ActionButton>
      <ActionButton
        density="compact"
        disabled={updatePassword.isPending}
        onClick={() => {
          setPassword('')
          setEditing(false)
        }}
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
