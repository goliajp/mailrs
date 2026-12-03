import type { GroupInfo } from '@/components/admin-groups/group-info'

import { useQuery } from '@tanstack/react-query'
import { ShieldCheck } from 'lucide-react'
import { useState } from 'react'

import { GroupDetail } from '@/components/admin-groups/group-detail'
import {
  AdminEmptyState,
  AdminErrorState,
  AdminPageShell,
  AdminTable,
  AdminTableSkeleton,
  type Column,
  ConfirmAction,
} from '@/components/admin-page'
import {
  DirectoryField,
  DirectoryFields,
  DirectoryForm,
} from '@/components/admin-page/directory-form'
import { ActionButton, TextField } from '@/components/ui/form-controls'
import { useAdminMutation } from '@/hooks/use-admin-mutations'
import { type Key, useT } from '@/i18n'
import { adminKeys } from '@/lib/query-keys'
import { adminDelete, adminListGet, adminPost } from '@/wire/endpoints/admin'

const HEADERS: Key[] = ['admin.col.name', 'admin.col.type', 'admin.col.description']

const EMPTY_FORM = { description: '', name: '' }

export function AdminGroups() {
  const t = useT()
  const { data, error, isPending, refetch } = useQuery({
    queryKey: adminKeys.groups(),
    queryFn: ({ signal }) => adminListGet<GroupInfo>('/admin/groups', signal),
  })
  const groups = data ?? []

  const [adding, setAdding] = useState(false)
  const [expandedId, setExpandedId] = useState<null | number>(null)
  const [deleteTarget, setDeleteTarget] = useState<GroupInfo | null>(null)
  const [form, setForm] = useState(EMPTY_FORM)

  const addGroup = useAdminMutation({
    invalidateKey: adminKeys.groups(),
    mutationFn: (vars: { description: string; name: string }) => adminPost('/admin/groups', vars),
    successMsg: (vars) => t('admin.groups.added', { name: vars.name }),
  })

  const deleteGroup = useAdminMutation({
    invalidateKey: adminKeys.groups(),
    successMsg: t('admin.groups.deleted'),
    mutationFn: (id: number) => adminDelete(`/admin/groups/${id}`),
  })

  const handleAdd = () => {
    if (!form.name.trim()) return
    addGroup.mutate(
      {
        description: form.description.trim(),
        name: form.name.trim(),
      },
      {
        onSuccess: () => {
          setForm(EMPTY_FORM)
          setAdding(false)
        },
      }
    )
  }

  const handleDelete = (id: number) => {
    deleteGroup.mutate(id, {
      onSettled: () => {
        setDeleteTarget(null)
        if (expandedId === id) setExpandedId(null)
      },
    })
  }

  const toggle = (id: number) => {
    if (expandedId === id) setExpandedId(null)
    else setExpandedId(id)
  }

  const columns: Column<GroupInfo>[] = [
    {
      header: t('admin.col.name'),
      key: 'name',
      cell: (g) => <span className="font-medium">{g.name}</span>,
    },
    {
      header: t('admin.col.type'),
      key: 'type',
      cell: (g) => <span className="text-fg-secondary">{t(builtinLabel(g))}</span>,
    },
    {
      header: t('admin.col.description'),
      key: 'description',
      cell: (g) => <span className="text-fg-secondary">{g.description}</span>,
    },
    {
      align: 'end',
      header: t('admin.col.actions'),
      hideHeader: true,
      key: 'actions',
      cell: (g) => (
        <div className="flex justify-end gap-3 text-xs">
          <ActionButton
            aria-expanded={expandedId === g.id}
            onClick={() => toggle(g.id)}
            type="button"
            variant="link"
          >
            {t(manageLabel(expandedId === g.id))}
          </ActionButton>
          {!g.is_builtin && (
            <ActionButton
              onClick={() => setDeleteTarget(g)}
              type="button"
              variant="destructiveLink"
            >
              {t('admin.delete')}
            </ActionButton>
          )}
        </div>
      ),
    },
  ]

  const detailOf = (g: GroupInfo) => {
    if (expandedId !== g.id) return null
    return <GroupDetail group={g} />
  }

  const renderList = () => {
    if (isPending) {
      return <AdminTableSkeleton cols={4} headers={[...HEADERS.map((h) => t(h)), '']} rows={4} />
    }
    if (error) {
      return (
        <AdminErrorState
          error={error}
          onRetry={() => refetch()}
          what={t('admin.groups.listName')}
        />
      )
    }
    if (groups.length === 0) {
      if (adding) return null
      return (
        <AdminEmptyState
          description={t('admin.groups.emptyHelp')}
          icon={<ShieldCheck className="h-10 w-10" />}
          title={t('admin.groups.empty')}
        />
      )
    }
    return (
      <AdminTable
        columns={columns}
        detail={detailOf}
        label={t('admin.permissionGroups')}
        rowKey={(g) => String(g.id)}
        rows={groups}
      />
    )
  }

  return (
    <AdminPageShell
      actions={
        !adding && (
          <ActionButton onClick={() => setAdding(true)} variant="primary">
            {t('admin.groups.add')}
          </ActionButton>
        )
      }
      subtitle={t('admin.groups.subtitle')}
      title={t('admin.permissionGroups')}
    >
      {adding && (
        <DirectoryForm
          onSubmit={(event) => {
            event.preventDefault()
            handleAdd()
          }}
        >
          <DirectoryFields>
            <DirectoryField label={t('admin.groups.name')}>
              <TextField
                autoFocus
                onChange={(e) => setForm({ ...form, name: e.target.value })}
                value={form.name}
              />
            </DirectoryField>
            <DirectoryField label={t('admin.col.description')}>
              <TextField
                onChange={(e) => setForm({ ...form, description: e.target.value })}
                value={form.description}
              />
            </DirectoryField>
          </DirectoryFields>
          <div className="flex gap-2">
            <ActionButton
              disabled={!form.name.trim() || addGroup.isPending}
              type="submit"
              variant="primary"
            >
              {t(pendingLabel(addGroup.isPending, 'admin.saving', 'admin.save'))}
            </ActionButton>
            <ActionButton
              onClick={() => {
                setForm(EMPTY_FORM)
                setAdding(false)
              }}
              type="button"
              variant="secondary"
            >
              {t('common.cancel')}
            </ActionButton>
          </div>
        </DirectoryForm>
      )}

      {renderList()}

      {deleteTarget && (
        <ConfirmAction
          confirmLabel={t(
            pendingLabel(deleteGroup.isPending, 'admin.deleting', 'admin.groups.delete')
          )}
          consequence={t('admin.groups.deleteConsequence')}
          onCancel={() => setDeleteTarget(null)}
          onConfirm={() => handleDelete(deleteTarget.id)}
          pending={deleteGroup.isPending}
          title={t('admin.deleteTitle', { name: deleteTarget.name })}
        />
      )}
    </AdminPageShell>
  )
}

function builtinLabel(g: GroupInfo): Key {
  if (g.is_builtin) return 'admin.groups.builtin'
  return 'admin.groups.custom'
}

function manageLabel(open: boolean): Key {
  if (open) return 'admin.hide'
  return 'admin.groups.manage'
}

function pendingLabel(pending: boolean, busy: Key, idle: Key): Key {
  if (pending) return busy
  return idle
}
