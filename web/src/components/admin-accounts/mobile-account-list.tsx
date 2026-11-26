import type { Column } from '@/components/admin-page'
import type { AccountInfo } from '@/lib/types'

import { ChevronDown } from 'lucide-react'

import { useT } from '@/i18n'
import { activeLabel, stateDotClass } from '@/lib/status-label'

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
    <ul
      aria-label={t('admin.accounts.title')}
      className="border-border divide-border divide-y rounded-lg border"
    >
      {accounts.map((account) => (
        <li key={account.address}>
          <details className="group">
            <summary className="flex cursor-pointer list-none items-center gap-3 px-3 py-3.5 [&::-webkit-details-marker]:hidden">
              <span className="min-w-0 flex-1">
                <span className="block text-sm font-medium break-all">{account.address}</span>
                {account.display_name && (
                  <span className="text-fg-secondary block text-xs">{account.display_name}</span>
                )}
              </span>
              <span className="text-fg-secondary flex items-center gap-1.5 text-xs">
                <span className={stateDotClass(account.active, 'bg-border')} />
                {t(activeLabel(account.active))}
              </span>
              <ChevronDown
                aria-hidden="true"
                className="text-fg-muted size-4 shrink-0 group-open:rotate-180"
              />
            </summary>
            <dl className="space-y-3 px-3 pb-4">
              {columns
                .filter((column) => column.key !== 'status')
                .map((column) => (
                  <div
                    className="flex flex-wrap items-baseline justify-between gap-x-2 gap-y-1 text-sm"
                    key={column.key}
                  >
                    <dt className="text-fg-muted text-xs">{column.header}</dt>
                    <dd className="max-w-full min-w-0 break-words">{column.cell(account)}</dd>
                  </div>
                ))}
            </dl>
            {detail(account)}
          </details>
        </li>
      ))}
    </ul>
  )
}
