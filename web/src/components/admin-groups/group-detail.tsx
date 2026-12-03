import type { GroupInfo } from './group-info'

import { useQuery } from '@tanstack/react-query'
import { useState } from 'react'

import { MemberEditor } from '@/components/admin-groups/member-editor'
import { AdminErrorState, AdminTableSkeleton, ConfirmAction } from '@/components/admin-page'
import { ChoiceField } from '@/components/ui/form-controls'
import { useAdminMutation } from '@/hooks/use-admin-mutations'
import { type Key, useT } from '@/i18n'
import { adminKeys } from '@/lib/query-keys'
import { adminDelete, adminPost, adminPut, adminStringListGet } from '@/wire/endpoints/admin'

export function GroupDetail({ group }: { group: GroupInfo }) {
  const t = useT()
  const [newMember, setNewMember] = useState('')
  const [removeTarget, setRemoveTarget] = useState<null | string>(null)

  const catalog = useQuery({
    queryKey: adminKeys.permissions(),
    queryFn: ({ signal }) => adminStringListGet('/admin/permissions', signal),
  })
  const grants = useQuery({
    queryKey: adminKeys.groupPermissions(group.id),
    queryFn: ({ signal }) => adminStringListGet(`/admin/groups/${group.id}/permissions`, signal),
  })
  const permissions = grants.data ?? []

  const membership = useQuery({
    queryKey: adminKeys.groupMembers(group.id),
    queryFn: ({ signal }) => adminStringListGet(`/admin/groups/${group.id}/members`, signal),
  })
  const members = membership.data ?? []

  const updatePermissions = useAdminMutation({
    invalidateKey: adminKeys.groupPermissions(group.id),
    successMsg: t('admin.groups.permissionsUpdated'),
    mutationFn: (perms: string[]) =>
      adminPut(`/admin/groups/${group.id}/permissions`, { permissions: perms }),
  })

  const addMember = useAdminMutation({
    invalidateKey: adminKeys.groupMembers(group.id),
    mutationFn: (address: string) => adminPost(`/admin/groups/${group.id}/members`, { address }),
    successMsg: (address) => t('admin.memberAdded', { address }),
  })

  const removeMember = useAdminMutation({
    invalidateKey: adminKeys.groupMembers(group.id),
    mutationFn: (address: string) =>
      adminDelete(`/admin/groups/${group.id}/members/${encodeURIComponent(address)}`),
    successMsg: (address) => t('admin.memberRemoved', { address }),
  })

  const handleTogglePermission = (perm: string, checked: boolean) => {
    updatePermissions.mutate(toggled(permissions, perm, checked))
  }

  const handleAddMember = () => {
    const address = newMember.trim()
    if (!address) return
    addMember.mutate(address, {
      onSuccess: () => {
        setNewMember('')
      },
    })
  }

  const handleRemove = (address: string) => {
    removeMember.mutate(address, { onSettled: () => setRemoveTarget(null) })
  }

  for (const query of [catalog, grants, membership]) {
    if (query.isError) {
      return <AdminErrorState error={query.error} onRetry={() => void query.refetch()} />
    }
  }
  if (!catalog.data || !grants.data || !membership.data) {
    return <AdminTableSkeleton cols={2} rows={2} />
  }
  const allPermissions = [...new Set([...catalog.data, ...permissions])]
  const restricted = permissions.some((perm) => !catalog.data.includes(perm))
  return (
    <div className="space-y-4">
      {group.is_builtin || restricted ? (
        <p className="text-fg-secondary text-sm">
          {t(group.is_builtin ? 'admin.groups.builtinReadOnly' : 'admin.groups.legacyGrants')}
        </p>
      ) : null}
      <div>
        <h4 className="text-fg-secondary mb-2 text-xs font-medium">
          {t('admin.groups.permissions')}
        </h4>
        <div className="flex flex-wrap gap-2">
          {allPermissions.map((perm) => (
            <label
              className="hover:bg-bg-secondary flex items-center gap-1.5 rounded px-2 py-1 text-xs"
              key={perm}
            >
              <ChoiceField
                checked={permissions.includes(perm)}
                disabled={group.is_builtin || updatePermissions.isPending}
                onChange={(e) => handleTogglePermission(perm, e.target.checked)}
                type="checkbox"
              />
              {perm}
            </label>
          ))}
          {allPermissions.length === 0 && (
            <span className="text-fg-muted text-xs">{t('admin.groups.noPermissions')}</span>
          )}
        </div>
      </div>

      <MemberEditor
        adding={addMember.isPending}
        canAdd={!group.is_builtin && !restricted}
        canRemove={!group.is_builtin}
        draft={newMember}
        empty={t('admin.groups.noMembers')}
        members={members}
        onAdd={handleAddMember}
        onChange={setNewMember}
        onRemove={setRemoveTarget}
      />

      {removeTarget && (
        <ConfirmAction
          confirmLabel={t(
            pendingLabel(removeMember.isPending, 'admin.removing', 'admin.removeMember')
          )}
          consequence={t('admin.groups.removeConsequence', {
            group: group.name,
            member: removeTarget,
          })}
          onCancel={() => setRemoveTarget(null)}
          onConfirm={() => handleRemove(removeTarget)}
          pending={removeMember.isPending}
          title={t('admin.removeFromTitle', { group: group.name, member: removeTarget })}
        />
      )}
    </div>
  )
}

function pendingLabel(pending: boolean, busy: Key, idle: Key): Key {
  if (pending) return busy
  return idle
}

function toggled(current: string[], perm: string, on: boolean): string[] {
  if (on) return [...current, perm]
  return current.filter((p) => p !== perm)
}
