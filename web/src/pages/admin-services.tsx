import { useQuery } from '@tanstack/react-query'
import { useState } from 'react'

import {
  AdminEmptyState,
  AdminErrorState,
  AdminPageShell,
  AdminTable,
  AdminTableSkeleton,
  type Column,
  ConfirmAction,
} from '@/components/admin-page'
import { Copyable } from '@/components/copy-button'
import { ActionButton, TextField } from '@/components/ui/form-controls'
import { Panel } from '@/components/ui/panel'
import { useAdminMutation } from '@/hooks/use-admin-mutations'
import { useT } from '@/i18n'
import { formatFullDate } from '@/lib/format'
import { adminKeys } from '@/lib/query-keys'
import { z } from '@/lib/zod'
import { wireFetch } from '@/wire/client'

const base = '/management/services'
const key = [...adminKeys.all(), 'services']
const row = z.object({
  created_at: z.number(),
  created_by: z.string(),
  id: z.string(),
  name: z.string(),
  retired_at: z.number().nullable(),
  retired_by: z.string().nullable(),
})
type Service = z.infer<typeof row>
const listSchema = z.object({ items: z.array(row) })
type Draft = { id: string; name: string }

export function AdminServices() {
  const t = useT()
  const [draft, setDraft] = useState<Draft | null>(null)
  const [selected, select] = useState<null | Service>(null)
  const list = useQuery({
    queryKey: key,
    queryFn: ({ signal }) => wireFetch(listSchema, { path: base, signal }),
  })
  const add = useAdminMutation({
    invalidateKey: key,
    successMsg: t('admin.services.registered'),
    mutationFn: (entry: Draft) =>
      wireFetch(row, {
        body: { name: entry.name.trim() },
        method: 'PUT',
        path: base + '/' + entry.id,
      }),
  })
  const retire = useAdminMutation({
    invalidateKey: key,
    successMsg: t('admin.services.retired'),
    mutationFn: (id: string) =>
      wireFetch(z.undefined(), { allowEmpty: true, method: 'DELETE', path: base + '/' + id }),
  })
  const rows = list.data?.items ?? []
  const title = t('admin.services.title')
  const columns: Column<Service>[] = [
    { header: t('admin.col.name'), key: 'name', cell: (s) => s.name },
    {
      header: t('admin.services.id'),
      key: 'id',
      cell: (s) => <Copyable value={s.id}>{s.id}</Copyable>,
    },
    { header: t('admin.services.created'), key: 'date', cell: (s) => formatFullDate(s.created_at) },
    {
      header: t('admin.col.status'),
      key: 'status',
      cell: (s) => (s.retired_at === null ? t('admin.active') : t('admin.services.retired')),
    },
    {
      align: 'end',
      header: t('admin.col.actions'),
      hideHeader: true,
      key: 'action',
      cell: (s) =>
        s.retired_at === null && (
          <ActionButton onClick={() => select(s)} variant="destructiveLink">
            {t('admin.services.retire')}
          </ActionButton>
        ),
    },
  ]
  return (
    <AdminPageShell
      actions={
        !draft && (
          <ActionButton
            onClick={() => setDraft({ id: crypto.randomUUID(), name: '' })}
            variant="primary"
          >
            {t('admin.services.add')}
          </ActionButton>
        )
      }
      subtitle={t('admin.services.help')}
      title={title}
    >
      {draft && (
        <Panel
          as="form"
          onSubmit={(event) => {
            event.preventDefault()
            if (draft.name.trim() && !add.isPending)
              add.mutate(draft, { onSuccess: () => setDraft(null) })
          }}
        >
          <TextField
            aria-label={t('admin.col.name')}
            autoFocus
            disabled={add.isPending}
            maxLength={80}
            onChange={(event) => setDraft({ ...draft, name: event.target.value })}
            placeholder={t('admin.col.name')}
            value={draft.name}
          />
          <ActionButton
            disabled={!draft.name.trim() || add.isPending}
            type="submit"
            variant="primary"
          >
            {t('admin.save')}
          </ActionButton>
          <ActionButton
            disabled={add.isPending}
            onClick={() => setDraft(null)}
            type="button"
            variant="secondary"
          >
            {t('common.cancel')}
          </ActionButton>
        </Panel>
      )}
      {list.isPending ? (
        <AdminTableSkeleton cols={columns.length} headers={columns.map((c) => c.header)} />
      ) : list.isError ? (
        <AdminErrorState error={list.error} onRetry={() => list.refetch()} what={title} />
      ) : rows.length ? (
        <AdminTable columns={columns} label={title} rowKey={(s) => s.id} rows={rows} />
      ) : (
        <AdminEmptyState title={t('admin.services.empty')} />
      )}
      {selected && (
        <ConfirmAction
          confirmLabel={t('admin.services.retire')}
          consequence={t('admin.services.consequence')}
          onCancel={() => select(null)}
          onConfirm={() => retire.mutate(selected.id, { onSuccess: () => select(null) })}
          pending={retire.isPending}
          title={t('admin.services.retireName', { name: selected.name })}
        />
      )}
    </AdminPageShell>
  )
}
