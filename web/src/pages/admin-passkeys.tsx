import { useMutation, useQuery } from '@tanstack/react-query'
import { useState } from 'react'

import {
  AdminErrorState,
  AdminPageShell,
  AdminTable,
  AdminTableSkeleton,
  ConfirmAction,
} from '@/components/admin-page'
import { ActionButton, TextField } from '@/components/ui/form-controls'
import { useT } from '@/i18n'
import { formatFullDate } from '@/lib/format'
import { adminKeys } from '@/lib/query-keys'
import { z } from '@/lib/zod'
import { wireFetch } from '@/wire/client'

import { AdminAuthenticator } from './admin-authenticator'

const base = '/management/passkeys'
const entry = z.object({
  current: z.boolean(),
  enrolled_at: z.number(),
  id: z.string(),
  label: z.string(),
})
type Entry = z.infer<typeof entry>
const listSchema = z.object({ items: z.array(entry), totp_enabled: z.boolean().optional() })
// The browser validates and decodes the WebAuthn JSON structure before the ceremony.
const startSchema = z.object({
  flow: z.string(),
  options: z.object({
    publicKey: z.custom<PublicKeyCredentialCreationOptionsJSON>(
      (v) => !!v && typeof v === 'object'
    ),
  }),
})

export function AdminPasskeys() {
  const t = useT()
  const [label, setLabel] = useState('')
  const [selected, select] = useState<Entry | null>(null)
  const list = useQuery({
    queryKey: [...adminKeys.all(), 'passkeys'],
    queryFn: ({ signal }) => wireFetch(listSchema, { path: base, signal }),
  })
  const rows = list.data?.items ?? []
  const add = useMutation({
    mutationFn: async () => {
      if (
        typeof PublicKeyCredential === 'undefined' ||
        !PublicKeyCredential.parseCreationOptionsFromJSON
      )
        throw new Error(t('adminEnroll.browser'))
      const { flow, options } = await wireFetch(startSchema, {
        body: { label: label.trim() },
        method: 'POST',
        path: base + '/start',
      })
      const publicKey = PublicKeyCredential.parseCreationOptionsFromJSON(options.publicKey)
      const credential = await navigator.credentials.create({ publicKey })
      if (!(credential instanceof PublicKeyCredential)) throw new Error(t('adminEnroll.incomplete'))
      await wireFetch(z.undefined(), {
        body: { credential: credential.toJSON(), flow },
        method: 'POST',
        path: base + '/finish',
      })
    },
    onSuccess: () => {
      setLabel('')
      void list.refetch()
    },
  })
  const remove = useMutation({
    mutationFn: (key: Entry) =>
      wireFetch(z.undefined(), {
        allowEmpty: true,
        method: 'DELETE',
        path: base + '/' + encodeURIComponent(key.id),
      }),
    onSuccess: (_, key) => {
      select(null)
      if (key.current) window.location.assign('/admin/login?reauth&passkeys')
      else void list.refetch()
    },
  })
  const title = t('admin.passkeys.title')
  const nameOf = (row: Entry) => row.label || t('admin.passkeys.first')
  const columns = [
    { header: t('admin.passkeys.name'), key: 'name', cell: (row: Entry) => nameOf(row) },
    {
      header: t('admin.screening.when'),
      key: 'time',
      cell: (row: Entry) => formatFullDate(row.enrolled_at),
    },
    {
      header: t('admin.col.status'),
      key: 'current',
      cell: (row: Entry) => (row.current ? t('admin.passkeys.current') : '—'),
    },
    {
      header: t('admin.col.actions'),
      key: 'actions',
      cell: (row: Entry) => (
        <ActionButton
          disabled={rows.length < 2 || remove.isPending}
          onClick={() => select(row)}
          type="button"
          variant="destructiveLink"
        >
          {t('admin.delete')}
        </ActionButton>
      ),
    },
  ]
  return (
    <AdminPageShell title={title}>
      {list.isPending && <AdminTableSkeleton cols={4} headers={columns.map((c) => c.header)} />}
      {list.isError && (
        <AdminErrorState error={list.error} onRetry={() => list.refetch()} what={title} />
      )}
      {list.isSuccess && (
        <>
          <AdminTable columns={columns} label={title} rowKey={(r) => r.id} rows={rows} />
          <form
            onSubmit={(event) => {
              event.preventDefault()
              if (label.trim() && !add.isPending && rows.length < 8) add.mutate()
            }}
          >
            <TextField
              aria-label={t('admin.passkeys.name')}
              maxLength={80}
              onChange={(e) => setLabel(e.target.value)}
              placeholder={t('admin.passkeys.name')}
              value={label}
            />
            <ActionButton
              disabled={!label.trim() || add.isPending || rows.length >= 8}
              type="submit"
              variant="secondary"
            >
              {t('admin.passkeys.add')}
            </ActionButton>
          </form>
          {list.data.totp_enabled !== undefined && (
            <AdminAuthenticator enabled={list.data.totp_enabled} />
          )}
        </>
      )}
      {add.isError && <AdminErrorState error={add.error} />}
      {remove.isError && <AdminErrorState error={remove.error} />}
      {selected && (
        <ConfirmAction
          confirmLabel={t('admin.delete')}
          consequence={t('admin.passkeys.consequence')}
          onCancel={() => select(null)}
          onConfirm={() => remove.mutate(selected)}
          pending={remove.isPending}
          title={t('admin.passkeys.remove', { name: nameOf(selected) })}
        />
      )}
    </AdminPageShell>
  )
}
