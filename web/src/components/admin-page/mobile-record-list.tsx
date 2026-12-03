import type { Column } from './admin-table'
import type { ReactNode } from 'react'

import { ChevronDown } from 'lucide-react'

export function MobileRecordList<T>({
  columns,
  detail,
  label,
  rowKey,
  rows,
  status,
  summary,
}: {
  columns: Column<T>[]
  detail?: (row: T) => ReactNode
  label: string
  rowKey: (row: T) => string
  rows: readonly T[]
  status: (row: T) => ReactNode
  summary: (row: T) => ReactNode
}) {
  return (
    <ul aria-label={label} className="border-border divide-border divide-y rounded-lg border">
      {rows.map((row) => (
        <li key={rowKey(row)}>
          <details className="group">
            <summary className="flex cursor-pointer list-none items-center gap-3 px-3 py-3.5 [&::-webkit-details-marker]:hidden">
              <span className="min-w-0 flex-1">{summary(row)}</span>
              {status(row)}
              <ChevronDown
                aria-hidden="true"
                className="text-fg-muted size-4 shrink-0 group-open:rotate-180"
              />
            </summary>
            <dl className="space-y-3 px-3 pb-4">
              {columns.map((column) => (
                <div
                  className="flex flex-wrap items-baseline justify-between gap-x-2 gap-y-1 text-sm"
                  key={column.key}
                >
                  <dt className="text-fg-muted text-xs">{column.header}</dt>
                  <dd className="max-w-full min-w-0 break-words">{column.cell(row)}</dd>
                </div>
              ))}
            </dl>
            {detail?.(row)}
          </details>
        </li>
      ))}
    </ul>
  )
}
