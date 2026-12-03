import type { EmailGroupInfo } from './email-group-info'

import { useQuery } from '@tanstack/react-query'
import { useContext, useState } from 'react'

import { MemberEditor } from '@/components/admin-groups/member-editor'
import { AdminErrorState, AdminTableSkeleton, ConfirmAction } from '@/components/admin-page'
import { ChoiceField } from '@/components/ui/form-controls'
import { useAdminMutation } from '@/hooks/use-admin-mutations'
import { type Key, useT } from '@/i18n'
import { ManagementRoleContext } from '@/lib/management-pages'
import { adminKeys } from '@/lib/query-keys'
import { adminDelete, adminPost, adminStringListGet } from '@/wire/endpoints/admin'
import { wireSetGroupShared } from '@/wire/endpoints/shared'

export function EmailGroupMembers({ group }: { group: EmailGroupInfo }) {
  const t = useT()
  const [newMember, setNewMember] = useState('')
  const [removeTarget, setRemoveTarget] = useState<null | string>(null)

  const { data, error, refetch } = useQuery({
    queryKey: adminKeys.emailGroupMembers(group.id),
    queryFn: ({ signal }) => adminStringListGet(`/admin/email-groups/${group.id}/members`, signal),
  })

  const addMember = useAdminMutation({
    invalidateKey: adminKeys.emailGroupMembers(group.id),
    mutationFn: (address: string) =>
      adminPost(`/admin/email-groups/${group.id}/members`, { address }),
    successMsg: (address) => t('admin.memberAdded', { address }),
  })

  const removeMember = useAdminMutation({
    invalidateKey: adminKeys.emailGroupMembers(group.id),
    mutationFn: (address: string) =>
      adminDelete(`/admin/email-groups/${group.id}/members/${encodeURIComponent(address)}`),
    successMsg: (address) => t('admin.memberRemoved', { address }),
  })

  const handleAddMember = () => {
    const address = newMember.trim()
    if (!address) return
    addMember.mutate(address, { onSuccess: () => setNewMember('') })
  }

  const handleRemove = (address: string) => {
    removeMember.mutate(address, { onSettled: () => setRemoveTarget(null) })
  }

  if (error)
    return (
      <AdminErrorState error={error} onRetry={() => void refetch()} what={t('admin.members')} />
    )
  if (!data) return <AdminTableSkeleton cols={2} rows={2} />

  return (
    <div>
      <SharedToggle group={group} />
      <MemberEditor
        adding={addMember.isPending}
        draft={newMember}
        empty={t('admin.emailGroups.noMembers', { address: group.address })}
        members={data}
        onAdd={handleAddMember}
        onChange={setNewMember}
        onRemove={setRemoveTarget}
      />
      {removeTarget && (
        <ConfirmAction
          confirmLabel={t(
            pendingLabel(removeMember.isPending, 'admin.removing', 'admin.removeMember')
          )}
          consequence={t('admin.emailGroups.removeConsequence', {
            address: group.address,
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

function sharedLabel(on: boolean): Key {
  if (on) return 'admin.emailGroups.sharedOn'
  return 'admin.emailGroups.sharedOff'
}

/** Whether the group is a team inbox rather than only a distribution list. */
function SharedToggle({ group }: { group: EmailGroupInfo }) {
  const t = useT()
  const instance = useContext(ManagementRoleContext) === 'instance'
  const setShared = useAdminMutation({
    invalidateKey: adminKeys.emailGroups(),
    mutationFn: (on: boolean) => wireSetGroupShared(group.id, on),
    successMsg: (on) => t(sharedLabel(on)),
  })
  return (
    <label className="mb-3 flex items-start gap-2 text-sm">
      <ChoiceField
        checked={group.shared ?? false}
        className="mt-0.5"
        disabled={!instance || setShared.isPending}
        onChange={(e) => setShared.mutate(e.target.checked)}
        type="checkbox"
      />
      <span>
        <span className="text-fg font-medium">{t('admin.emailGroups.shared')}</span>
        <span className="text-fg-muted block text-xs">{t('admin.emailGroups.sharedHelp')}</span>
      </span>
    </label>
  )
}
