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
import { ActionButton } from '@/components/ui/form-controls'
import { useAdminMutation } from '@/hooks/use-admin-mutations'
import { useT } from '@/i18n'
import { formatFullDate } from '@/lib/format'
import { adminKeys } from '@/lib/query-keys'
import { adminDelete, adminListGet } from '@/wire/endpoints/admin'

type Row = { email: string; source: string; reason: string; added_at: number | null }
type Selection = { email: string } | 'all'
const path = '/admin/suppressions'
const key = [...adminKeys.all(), 'suppressions']

export function AdminSuppressions() {
  const t = useT()
  const [target, setTarget] = useState<Selection | null>(null)
  const list = useQuery({ queryKey: key, queryFn: ({ signal }) => adminListGet<Row>(path, signal) })
  const remove = useAdminMutation({
    invalidateKey: key,
    mutationFn: (entry: Selection) =>
      adminDelete(entry === 'all' ? path : path + '?address=' + encodeURIComponent(entry.email)),
    successMsg: t('admin.suppression.updated'),
  })
  const rows = list.data ?? []
  const title = t('admin.audit.group.suppressions')
  const columns: Column<Row>[] = [
    { key: 'address', header: t('admin.col.address'), cell: (row) => row.email },
    {
      key: 'source',
      header: t('admin.aliases.source'),
      cell: (row) =>
        row.source === 'complaint'
          ? t('admin.suppression.complaint')
          : row.source === 'hard_bounce'
            ? t('admin.suppression.bounce')
            : row.source,
    },
    { key: 'reason', header: t('admin.screening.reason'), cell: (row) => row.reason },
    {
      key: 'date',
      header: t('admin.screening.when'),
      cell: (row) => (row.added_at === null ? '—' : formatFullDate(row.added_at)),
    },
    {
      key: 'action',
      header: t('admin.col.actions'),
      hideHeader: true,
      align: 'end',
      cell: (row) => (
        <ActionButton type="button" variant="link" onClick={() => setTarget({ email: row.email })}>
          {t('admin.suppression.resume')}
        </ActionButton>
      ),
    },
  ]
  return (
    <AdminPageShell
      title={title}
      actions={
        rows.length > 0 && (
          <ActionButton type="button" variant="secondary" onClick={() => setTarget('all')}>
            {t('admin.suppression.clear')}
          </ActionButton>
        )
      }
    >
      {list.isPending ? (
        <AdminTableSkeleton cols={columns.length} headers={columns.map((c) => c.header)} rows={4} />
      ) : list.isError ? (
        <AdminErrorState what={title} error={list.error} onRetry={() => list.refetch()} />
      ) : rows.length ? (
        <AdminTable columns={columns} rows={rows} rowKey={(r) => r.email} label={title} />
      ) : (
        <AdminEmptyState title={t('admin.suppression.empty')} />
      )}
      {target && (
        <ConfirmAction
          title={
            target === 'all'
              ? t('admin.suppression.confirmAll')
              : t('admin.suppression.confirmOne', { address: target.email })
          }
          confirmLabel={
            target === 'all' ? t('admin.suppression.clear') : t('admin.suppression.resume')
          }
          pending={remove.isPending}
          onCancel={() => setTarget(null)}
          onConfirm={() => remove.mutate(target, { onSuccess: () => setTarget(null) })}
        />
      )}
    </AdminPageShell>
  )
}
