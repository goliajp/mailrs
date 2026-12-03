import type { Column } from '@/components/admin-page'
import type { AccountInfo } from '@/lib/types'

import { Copyable } from '@/components/copy-button'
import { ActionButton } from '@/components/ui/form-controls'
import { type Key, useT } from '@/i18n'

import { AccountStatus } from './account-status'
import { DisplayNameCell } from './display-name-cell'
import { PasswordCell } from './password-cell'
import { QuotaCell } from './quota-cell'

export type AccountPanel = 'forwards' | 'groups' | 'send-as' | 'sieve'

export type OpenPanel = null | { address: string; panel: AccountPanel }

export function accountColumns({
  instance,
  onDelete,
  onToggle,
  open,
  t,
}: {
  instance: boolean
  onDelete: (address: string) => void
  onToggle: (address: string, panel: AccountPanel) => void
  open: OpenPanel
  t: ReturnType<typeof useT>
}): Column<AccountInfo>[] {
  const toggleLabel = (address: string, panel: AccountPanel, idle: Key) => {
    if (open?.address === address && open.panel === panel) return t('admin.hide')
    return t(idle)
  }
  const columns: Column<AccountInfo>[] = [
    {
      header: t('admin.col.address'),
      key: 'address',
      cell: (a) => (
        <Copyable value={a.address}>
          <span className="font-medium">{a.address}</span>
        </Copyable>
      ),
    },
    { header: t('admin.displayName'), key: 'name', cell: (a) => <DisplayNameCell account={a} /> },
    {
      header: t('admin.col.domain'),
      key: 'domain',
      cell: (a) => <span className="text-fg-secondary">{a.domain}</span>,
    },
    {
      align: 'end',
      header: t('admin.col.quota'),
      key: 'quota',
      cell: (a) => <QuotaCell bytes={a.quota_bytes} />,
    },
    {
      header: t('admin.col.status'),
      key: 'status',
      // the word next to the dot: colour alone does not say whether it is on
      cell: (a) => <AccountStatus active={a.active} />,
    },
  ]
  if (!instance) return columns
  return [
    ...columns,
    { header: t('admin.password'), key: 'password', cell: (a) => <PasswordCell account={a} /> },
    {
      align: 'end',
      header: t('admin.col.actions'),
      hideHeader: true,
      key: 'actions',
      cell: (a) => (
        <div className="flex flex-wrap justify-end gap-3 text-xs">
          <ActionButton onClick={() => onToggle(a.address, 'groups')} type="button" variant="link">
            {toggleLabel(a.address, 'groups', 'admin.accounts.groups')}
          </ActionButton>
          <ActionButton
            onClick={() => onToggle(a.address, 'forwards')}
            type="button"
            variant="link"
          >
            {toggleLabel(a.address, 'forwards', 'admin.accounts.forwards')}
          </ActionButton>
          <ActionButton onClick={() => onToggle(a.address, 'send-as')} type="button" variant="link">
            {toggleLabel(a.address, 'send-as', 'admin.accounts.sendAs')}
          </ActionButton>
          <ActionButton onClick={() => onToggle(a.address, 'sieve')} type="button" variant="link">
            {toggleLabel(a.address, 'sieve', 'admin.accounts.sieve')}
          </ActionButton>
          <ActionButton onClick={() => onDelete(a.address)} type="button" variant="destructiveLink">
            {t('admin.delete')}
          </ActionButton>
        </div>
      ),
    },
  ]
}
