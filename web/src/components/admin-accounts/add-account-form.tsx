import { useId } from 'react'

import { ActionButton, TextField } from '@/components/ui/form-controls'
import { type Key, useT } from '@/i18n'

import { useAccountDraft } from './account-draft'

export function AddAccountForm() {
  const t = useT()
  const addressErrorId = useId()
  const {
    address,
    close,
    conflict,
    form,
    handleAdd,
    incomplete,
    invalidDomain,
    invalidUsername,
    pending,
    setForm,
  } = useAccountDraft()
  return (
    <form
      className="border-border mb-4 space-y-3 rounded-lg border p-4"
      onSubmit={(event) => {
        event.preventDefault()
        handleAdd()
      }}
    >
      <div className="grid gap-3 sm:grid-cols-2">
        <label className="text-fg-secondary grid min-w-0 gap-1 text-sm">
          {t('admin.username')}
          <TextField
            aria-describedby={
              invalidUsername ? `${addressErrorId}-username` : conflict ? addressErrorId : undefined
            }
            aria-invalid={invalidUsername || conflict || undefined}
            autoCapitalize="none"
            autoFocus
            className="min-w-0"
            onChange={(e) => setForm({ ...form, address: e.target.value })}
            onPaste={(event) => {
              const address = event.clipboardData.getData('text').trim()
              const parts = /^([^@\s]+)@([^@\s]+)$/.exec(address)
              if (parts) {
                event.preventDefault()
                setForm({ ...form, address: parts[1], domain: parts[2] })
              }
            }}
            spellCheck={false}
            value={form.address}
          />
        </label>
        <label className="text-fg-secondary grid min-w-0 gap-1 text-sm">
          {t('admin.col.domain')}
          <TextField
            aria-describedby={
              invalidDomain ? `${addressErrorId}-domain` : conflict ? addressErrorId : undefined
            }
            aria-invalid={invalidDomain || conflict || undefined}
            autoCapitalize="none"
            className="min-w-0"
            onChange={(e) => setForm({ ...form, domain: e.target.value })}
            placeholder="example.com"
            spellCheck={false}
            value={form.domain}
          />
        </label>
        {invalidUsername && (
          <p className="text-fg-secondary text-sm sm:col-span-2" id={`${addressErrorId}-username`}>
            {t('admin.accounts.usernameHint')}
          </p>
        )}
        {invalidDomain && (
          <p className="text-fg-secondary text-sm sm:col-span-2" id={`${addressErrorId}-domain`}>
            {t('admin.accounts.domainHint')}
          </p>
        )}
        {conflict && (
          <p
            className="border-danger text-fg border-s-2 ps-2 text-sm break-words sm:col-span-2"
            id={addressErrorId}
            role="alert"
          >
            {t('admin.accounts.addressReserved', { address })}
          </p>
        )}
        <label className="text-fg-secondary grid min-w-0 gap-1 text-sm">
          {t('admin.displayName')}
          <TextField
            className="min-w-0"
            onChange={(e) => setForm({ ...form, displayName: e.target.value })}
            value={form.displayName}
          />
        </label>
        <label className="text-fg-secondary grid min-w-0 gap-1 text-sm">
          {t('admin.password')}
          <TextField
            autoComplete="new-password"
            className="min-w-0"
            onChange={(e) => setForm({ ...form, password: e.target.value })}
            type="password"
            value={form.password}
          />
        </label>
      </div>
      <div className="flex gap-2">
        <ActionButton disabled={incomplete || pending} type="submit" variant="primary">
          {t(saveLabel(pending))}
        </ActionButton>
        <ActionButton onClick={close} type="button" variant="secondary">
          {t('common.cancel')}
        </ActionButton>
      </div>
    </form>
  )
}

function saveLabel(pending: boolean): Key {
  if (pending) return 'admin.saving'
  return 'admin.save'
}
