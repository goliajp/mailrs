import { useQuery } from '@tanstack/react-query'
import { useState } from 'react'

import { AdminDelegation } from '@/components/admin-delegation'
import {
  AdminErrorState,
  AdminPageShell,
  AdminTable,
  AdminTableSkeleton,
  type Column,
} from '@/components/admin-page'
import { ActionButton } from '@/components/ui/form-controls'
import { useT } from '@/i18n'
import { http } from '@/lib/http'
import { managementLoginFor } from '@/lib/management-pages'

type Administrator = {
  id: string
  scope?: { domains: string[]; kind: 'domains' } | { kind: 'instance' }
  username: string
}

export function AdminAdministrators() {
  const t = useT()
  const [adding, setAdding] = useState(false)
  const title = t('adminDirectory.title')
  const query = useQuery({
    queryKey: ['management', 'administrators'],
    queryFn: async ({ signal }): Promise<Administrator[]> => {
      const response = await http('/api/management/administrators', { cache: 'no-store', signal })
      if (response.status === 401)
        window.location.assign(managementLoginFor('/admin/administrators'))
      if (!response.ok) throw new Error(t('admin.opFailed'))
      return (await response.json()).items
    },
  })
  const columns: Column<Administrator>[] = [
    { header: t('adminEnroll.username'), key: 'username', cell: (row) => row.username },
    {
      header: t('adminDirectory.scope'),
      key: 'scope',
      cell: (row) =>
        row.scope?.kind === 'domains' ? row.scope.domains.join(', ') : t('adminDirectory.instance'),
    },
    { header: t('adminDirectory.id'), key: 'id', cell: (row) => row.id },
  ]
  return (
    <AdminPageShell
      actions={
        !adding && (
          <ActionButton onClick={() => setAdding(true)} variant="primary">
            {t('adminDirectory.delegate')}
          </ActionButton>
        )
      }
      subtitle={t('adminDirectory.description')}
      title={title}
    >
      {adding && (
        <AdminDelegation onClose={() => setAdding(false)} onCreated={() => void query.refetch()} />
      )}
      {query.isPending ? (
        <AdminTableSkeleton
          cols={columns.length}
          headers={columns.map((col) => col.header)}
          rows={3}
        />
      ) : query.isError ? (
        <AdminErrorState error={query.error} onRetry={() => query.refetch()} what={title} />
      ) : (
        <AdminTable columns={columns} label={title} rowKey={(row) => row.id} rows={query.data} />
      )}
    </AdminPageShell>
  )
}
