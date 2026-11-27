import { createContext, useContext, useState } from 'react'

import { useAdminMutation } from '@/hooks/use-admin-mutations'
import { useT } from '@/i18n'
import { adminKeys } from '@/lib/query-keys'
import { adminPost } from '@/wire/endpoints/admin'
import { isWireError } from '@/wire/errors'

const EMPTY_FORM = { address: '', displayName: '', domain: '', password: '' }

export function useDraft() {
  const t = useT()
  const [adding, setAdding] = useState(false)
  const [form, setForm] = useState(EMPTY_FORM)

  const addAccount = useAdminMutation({
    handlesErrorInline: addressReserved,
    invalidateKey: adminKeys.accounts(),
    // A paused mutation would save the new password in the offline query cache.
    options: { gcTime: 0, networkMode: 'always' },
    // no `domain`: fastcore derives it from the address
    mutationFn: (vars: { address: string; displayName: string; password: string }) =>
      adminPost('/admin/accounts', {
        address: vars.address,
        display_name: vars.displayName,
        password: vars.password,
      }),
    successMsg: (vars) => t('admin.accounts.added', { address: vars.address }),
  })

  const username = form.address.trim()
  const domain = form.domain.trim()
  const invalidUsername = /[@\s/\\]/u.test(username) || username === '.' || username === '..'
  const invalidDomain =
    /[@\s/:?#\\]/u.test(domain) || domain.startsWith('.') || domain.includes('..')
  const address = `${username}@${domain}`
  const conflict = addressReserved(addAccount.error) && addAccount.variables?.address === address
  const incomplete = !username || !domain || !form.password || invalidUsername || invalidDomain

  const handleAdd = () => {
    if (addAccount.isPending || incomplete) return
    addAccount.mutate(
      {
        address,
        displayName: form.displayName.trim(),
        password: form.password,
      },
      {
        onSuccess: close,
      }
    )
  }

  function close() {
    setForm(EMPTY_FORM)
    addAccount.reset()
    setAdding(false)
  }

  return {
    adding,
    address,
    close,
    conflict,
    form,
    handleAdd,
    incomplete,
    invalidDomain,
    invalidUsername,
    pending: addAccount.isPending,
    setAdding,
    setForm,
  }
}

export const DraftContext = createContext<null | ReturnType<typeof useDraft>>(null)

export function useAccountDraft() {
  const draft = useContext(DraftContext)
  if (!draft) throw new Error('Missing account draft provider')
  return draft
}

function addressReserved(error: unknown): boolean {
  return isWireError(error) && error.detail.kind === 'server' && error.detail.status === 409
}
