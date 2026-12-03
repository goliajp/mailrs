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

type Row = { added_at: null | number; email: string; reason: string; source: string }
type Selection = 'all' | { email: string }
const path = '/admin/suppressions'
const key = [...adminKeys.all(), 'suppressions']

export function AdminSuppressions() {
  const t = useT()
  const [target, setTarget] = useState<null | Selection>(null)
  const list = useQuery({ queryKey: key, queryFn: ({ signal }) => adminListGet<Row>(path, signal) })
  const remove = useAdminMutation({
    invalidateKey: key,
    successMsg: t('admin.suppression.updated'),
    mutationFn: (entry: Selection) =>
      adminDelete(entry === 'all' ? path : path + '?address=' + encodeURIComponent(entry.email)),
  })
  const rows = list.data ?? []
  const title = t('admin.audit.group.suppressions')
  const columns: Column<Row>[] = [
    { header: t('admin.col.address'), key: 'address', cell: (row) => row.email },
    {
      header: t('admin.aliases.source'),
      key: 'source',
      cell: (row) =>
        row.source === 'complaint'
          ? t('admin.suppression.complaint')
          : row.source === 'hard_bounce'
            ? t('admin.suppression.bounce')
            : row.source,
    },
    { header: t('admin.screening.reason'), key: 'reason', cell: (row) => row.reason },
    {
      header: t('admin.screening.when'),
      key: 'date',
      cell: (row) => (row.added_at === null ? '—' : formatFullDate(row.added_at)),
    },
    {
      align: 'end',
      header: t('admin.col.actions'),
      hideHeader: true,
      key: 'action',
      cell: (row) => (
        <ActionButton onClick={() => setTarget({ email: row.email })} type="button" variant="link">
          {t('admin.suppression.resume')}
        </ActionButton>
      ),
    },
  ]
  return (
    <AdminPageShell
      actions={
        rows.length > 0 && (
          <ActionButton onClick={() => setTarget('all')} type="button" variant="secondary">
            {t('admin.suppression.clear')}
          </ActionButton>
        )
      }
      title={title}
    >
      {list.isPending ? (
        <AdminTableSkeleton cols={columns.length} headers={columns.map((c) => c.header)} rows={4} />
      ) : list.isError ? (
        <AdminErrorState error={list.error} onRetry={() => list.refetch()} what={title} />
      ) : rows.length ? (
        <AdminTable columns={columns} label={title} rowKey={(r) => r.email} rows={rows} />
      ) : (
        <AdminEmptyState title={t('admin.suppression.empty')} />
      )}
      {target && (
        <ConfirmAction
          confirmLabel={
            target === 'all' ? t('admin.suppression.clear') : t('admin.suppression.resume')
          }
          onCancel={() => setTarget(null)}
          onConfirm={() => remove.mutate(target, { onSuccess: () => setTarget(null) })}
          pending={remove.isPending}
          title={
            target === 'all'
              ? t('admin.suppression.confirmAll')
              : t('admin.suppression.confirmOne', { address: target.email })
          }
        />
      )}
    </AdminPageShell>
  )
}
