import { useId } from 'react'

import {
  DirectoryField,
  DirectoryFields,
  DirectoryForm,
} from '@/components/admin-page/directory-form'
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
    <DirectoryForm
      onSubmit={(event) => {
        event.preventDefault()
        handleAdd()
      }}
    >
      <DirectoryFields>
        <DirectoryField label={t('admin.username')}>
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
        </DirectoryField>
        <DirectoryField label={t('admin.col.domain')}>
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
        </DirectoryField>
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
        <DirectoryField label={t('admin.displayName')}>
          <TextField
            className="min-w-0"
            onChange={(e) => setForm({ ...form, displayName: e.target.value })}
            value={form.displayName}
          />
        </DirectoryField>
        <DirectoryField label={t('admin.password')}>
          <TextField
            autoComplete="new-password"
            className="min-w-0"
            onChange={(e) => setForm({ ...form, password: e.target.value })}
            type="password"
            value={form.password}
          />
        </DirectoryField>
      </DirectoryFields>
      <div className="flex gap-2">
        <ActionButton disabled={incomplete || pending} type="submit" variant="primary">
          {t(saveLabel(pending))}
        </ActionButton>
        <ActionButton onClick={close} type="button" variant="secondary">
          {t('common.cancel')}
        </ActionButton>
      </div>
    </DirectoryForm>
  )
}

function saveLabel(pending: boolean): Key {
  if (pending) return 'admin.saving'
  return 'admin.save'
}
