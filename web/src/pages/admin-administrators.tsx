import { useQuery } from '@tanstack/react-query'

import {
  AdminErrorState,
  AdminPageShell,
  AdminTable,
  AdminTableSkeleton,
  type Column,
} from '@/components/admin-page'
import { useT } from '@/i18n'
import { http } from '@/lib/http'
import { managementLoginFor } from '@/lib/management-pages'

type Administrator = { id: string; username: string }

export function AdminAdministrators() {
  const t = useT()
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
    { header: t('adminDirectory.id'), key: 'id', cell: (row) => row.id },
  ]
  return (
    <AdminPageShell subtitle={t('adminDirectory.description')} title={title}>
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
