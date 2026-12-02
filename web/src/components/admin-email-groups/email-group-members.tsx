import type { EmailGroupInfo } from './email-group-info'

import { useQuery } from '@tanstack/react-query'
import { useState } from 'react'

import { ConfirmAction } from '@/components/admin-page'
import { ActionButton, ChoiceField, TextField } from '@/components/ui/form-controls'
import { useAdminMutation } from '@/hooks/use-admin-mutations'
import { type Key, useT } from '@/i18n'
import { adminKeys } from '@/lib/query-keys'
import { adminDelete, adminPost, adminStringListGet } from '@/wire/endpoints/admin'
import { wireSetGroupShared } from '@/wire/endpoints/shared'

export function EmailGroupMembers({ group }: { group: EmailGroupInfo }) {
  const t = useT()
  const [newMember, setNewMember] = useState('')
  const [removeTarget, setRemoveTarget] = useState<null | string>(null)

  const { data } = useQuery({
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

  if (!data) {
    return <div className="text-fg-muted text-sm">{t('admin.loading')}</div>
  }

  return (
    <div>
      <SharedToggle group={group} />
      <h4 className="text-fg-secondary mb-2 text-xs font-medium">{t('admin.members')}</h4>
      <div className="mb-2 flex gap-2">
        <TextField
          aria-label={t('admin.newMemberAddress')}
          className="flex-1"
          onChange={(e) => setNewMember(e.target.value)}
          onKeyDown={(e) => {
            if (e.key === 'Enter') handleAddMember()
          }}
          placeholder="user@example.com"
          value={newMember}
        />
        <ActionButton
          disabled={!newMember.trim() || addMember.isPending}
          onClick={handleAddMember}
          variant="primary"
        >
          {t(pendingLabel(addMember.isPending, 'admin.adding', 'admin.addMember'))}
        </ActionButton>
      </div>
      <MemberList address={group.address} members={data} onRemove={setRemoveTarget} />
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

function MemberList({
  address,
  members,
  onRemove,
}: {
  address: string
  members: string[]
  onRemove: (address: string) => void
}) {
  const t = useT()
  if (members.length === 0) {
    return (
      <span className="text-fg-muted text-xs">{t('admin.emailGroups.noMembers', { address })}</span>
    )
  }
  return (
    <ul className="divide-border divide-y text-sm">
      {members.map((addr) => (
        <li className="flex items-center justify-between py-1.5" key={addr}>
          <span className="text-fg-secondary">{addr}</span>
          <ActionButton
            className="text-xs"
            onClick={() => onRemove(addr)}
            type="button"
            variant="destructiveLink"
          >
            {t('admin.remove')}
          </ActionButton>
        </li>
      ))}
    </ul>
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
        disabled={setShared.isPending}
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
