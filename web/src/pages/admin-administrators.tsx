import { useQuery } from '@tanstack/react-query'
import { useState } from 'react'

import { AdminDelegation, type EditableDelegation } from '@/components/admin-delegation'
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
  revision: number
  scope?: { domains: string[]; kind: 'domains' } | { kind: 'instance' }
  username: string
}

export function AdminAdministrators() {
  const t = useT()
  const [editor, setEditor] = useState<'new' | EditableDelegation | null>(null)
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
        row.scope?.kind === 'domains'
          ? row.scope.domains.join(', ') || t('adminDirectory.noDomains')
          : t('adminDirectory.instance'),
    },
    { header: t('adminDirectory.id'), key: 'id', cell: (row) => row.id },
    {
      header: t('admin.col.actions'),
      hideHeader: true,
      key: 'actions',
      cell: (row) => {
        const scope = row.scope
        if (scope?.kind !== 'domains') return null
        return (
          <ActionButton
            onClick={() =>
              setEditor({
                domains: scope.domains,
                id: row.id,
                revision: row.revision,
                username: row.username,
              })
            }
            variant="link"
          >
            {t('adminDirectory.edit')}
          </ActionButton>
        )
      },
    },
  ]
  return (
    <AdminPageShell
      actions={
        !editor && (
          <ActionButton onClick={() => setEditor('new')} variant="primary">
            {t('adminDirectory.delegate')}
          </ActionButton>
        )
      }
      subtitle={t('adminDirectory.description')}
      title={title}
    >
      {editor && (
        <AdminDelegation
          editing={editor === 'new' ? undefined : editor}
          key={editor === 'new' ? 'new' : editor.id}
          onClose={() => setEditor(null)}
          onCreated={() => void query.refetch()}
        />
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
