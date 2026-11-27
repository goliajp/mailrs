import { useId, useState } from 'react'

import { useAdminMutation } from '@/hooks/use-admin-mutations'
import { type Key, useT } from '@/i18n'
import { adminKeys } from '@/lib/query-keys'
import { adminPost } from '@/wire/endpoints/admin'
import { isWireError } from '@/wire/errors'

const EMPTY_FORM = { address: '', displayName: '', domain: '', password: '' }

export function AddAccountForm({ onDone }: { onDone: () => void }) {
  const t = useT()
  const addressErrorId = useId()
  const [form, setForm] = useState(EMPTY_FORM)

  const addAccount = useAdminMutation({
    handlesErrorInline: addressReserved,
    invalidateKey: adminKeys.accounts(),
    // no `domain`: fastcore derives it from the address
    mutationFn: (vars: { address: string; displayName: string; password: string }) =>
      adminPost('/admin/accounts', {
        address: vars.address,
        display_name: vars.displayName,
        password: vars.password,
      }),
    successMsg: (vars) => t('admin.accounts.added', { address: vars.address }),
  })

  const address = `${form.address.trim()}@${form.domain.trim()}`
  const conflict = addressReserved(addAccount.error) && addAccount.variables?.address === address
  const incomplete = !form.address.trim() || !form.domain.trim() || !form.password

  const handleAdd = () => {
    if (addAccount.isPending || incomplete) return
    addAccount.mutate(
      {
        address,
        displayName: form.displayName.trim(),
        password: form.password,
      },
      {
        onSuccess: () => {
          setForm(EMPTY_FORM)
          onDone()
        },
      }
    )
  }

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
            aria-describedby={conflict ? addressErrorId : undefined}
            aria-invalid={conflict || undefined}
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
            pattern="[^@\s]+"
            spellCheck={false}
            value={form.address}
          />
        </label>
        <label className="text-fg-secondary grid min-w-0 gap-1 text-sm">
          {t('admin.col.domain')}
          <input
            aria-describedby={conflict ? addressErrorId : undefined}
            aria-invalid={conflict || undefined}
            autoCapitalize="none"
            className="border-border bg-bg-secondary text-fg min-w-0 rounded-md border px-3 py-1.5"
            onChange={(e) => setForm({ ...form, domain: e.target.value })}
            placeholder="example.com"
            spellCheck={false}
            value={form.domain}
          />
        </label>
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
          disabled={incomplete || addAccount.isPending}
          type="submit"
        >
          {t(saveLabel(addAccount.isPending))}
        </button>
        <button
          className="text-fg-secondary hover:bg-bg-secondary rounded-md px-3 py-1.5 text-sm transition-colors"
          onClick={() => {
            setForm(EMPTY_FORM)
            onDone()
          }}
          type="button"
        >
          {t('common.cancel')}
        </button>
      </div>
    </form>
  )
}

function addressReserved(error: unknown): boolean {
  return isWireError(error) && error.detail.kind === 'server' && error.detail.status === 409
}

function saveLabel(pending: boolean): Key {
  if (pending) return 'admin.saving'
  return 'admin.save'
}
