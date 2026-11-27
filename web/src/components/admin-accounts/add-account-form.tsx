import { useId } from 'react'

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
          <input
            aria-describedby={
              invalidUsername ? `${addressErrorId}-username` : conflict ? addressErrorId : undefined
            }
            aria-invalid={invalidUsername || conflict || undefined}
            autoCapitalize="none"
            autoFocus
            className="border-border bg-bg-secondary text-fg min-w-0 rounded-md border px-3 py-1.5"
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
          <input
            aria-describedby={
              invalidDomain ? `${addressErrorId}-domain` : conflict ? addressErrorId : undefined
            }
            aria-invalid={invalidDomain || conflict || undefined}
            autoCapitalize="none"
            className="border-border bg-bg-secondary text-fg min-w-0 rounded-md border px-3 py-1.5"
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
          <input
            className="border-border bg-bg-secondary text-fg min-w-0 rounded-md border px-3 py-1.5"
            onChange={(e) => setForm({ ...form, displayName: e.target.value })}
            value={form.displayName}
          />
        </label>
        <label className="text-fg-secondary grid min-w-0 gap-1 text-sm">
          {t('admin.password')}
          <input
            autoComplete="new-password"
            className="border-border bg-bg-secondary text-fg min-w-0 rounded-md border px-3 py-1.5"
            onChange={(e) => setForm({ ...form, password: e.target.value })}
            type="password"
            value={form.password}
          />
        </label>
      </div>
      <div className="flex gap-2">
        <button
          className="bg-fg text-bg rounded-md px-3 py-1.5 text-sm disabled:opacity-50"
          disabled={incomplete || pending}
          type="submit"
        >
          {t(saveLabel(pending))}
        </button>
        <button
          className="text-fg-secondary hover:bg-bg-secondary rounded-md px-3 py-1.5 text-sm transition-colors"
          onClick={close}
          type="button"
        >
          {t('common.cancel')}
        </button>
      </div>
    </form>
  )
}

function saveLabel(pending: boolean): Key {
  if (pending) return 'admin.saving'
  return 'admin.save'
}
