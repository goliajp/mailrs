import type { ReactNode } from 'react'

import { useIsMobile } from '@/hooks/use-is-mobile'

import { AdminTable, type Column } from './admin-table'
import { MobileRecordList } from './mobile-record-list'

/** Wide screens show the columns together. On phones the summary stays
 * visible and each record expands to reveal its remaining fields. */
export function ResponsiveAdminTable<T>({
  columns,
  label,
  rowKey,
  rows,
  status,
  summary,
  summaryKeys,
}: {
  columns: Column<T>[]
  label: string
  rowKey: (row: T) => string
  rows: readonly T[]
  status: (row: T) => ReactNode
  summary: (row: T) => ReactNode
  summaryKeys: readonly string[]
}) {
  const mobile = useIsMobile()
  if (mobile)
    return (
      <MobileRecordList
        columns={columns.filter((c) => !summaryKeys.includes(c.key))}
        label={label}
        rowKey={rowKey}
        rows={rows}
        status={status}
        summary={summary}
      />
    )
  return <AdminTable columns={columns} label={label} rowKey={rowKey} rows={rows} />
}
