import type { Column } from '@/components/admin-page'
import type { AccountInfo } from '@/lib/types'

import { MobileRecordList } from '@/components/admin-page/mobile-record-list'
import { useT } from '@/i18n'

import { AccountStatus } from './account-status'

export function MobileAccountList({
  accounts,
  columns,
  detail,
}: {
  accounts: AccountInfo[]
  columns: Column<AccountInfo>[]
  detail: (account: AccountInfo) => React.ReactNode
}) {
  const t = useT()
  return (
    <MobileRecordList
      columns={columns.filter((column) => column.key !== 'status')}
      detail={detail}
      label={t('admin.accounts.title')}
      rowKey={(account) => account.address}
      rows={accounts}
      status={(account) => <AccountStatus active={account.active} />}
      summary={(account) => (
        <>
          <span className="block text-sm font-medium break-all">{account.address}</span>
          {account.display_name && (
            <span className="text-fg-secondary block text-xs">{account.display_name}</span>
          )}
        </>
      )}
    />
  )
}
