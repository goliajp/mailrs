import type { QueueRow, QueueStatus } from './queue-row'

import { ActionButton } from '@/components/ui/form-controls'
import { useT } from '@/i18n'

import { ALL_STATUSES, statusLabels } from './queue-row'

export function QueuePager({
  onPage,
  page,
  pageSize,
  total,
  totalPages,
}: {
  onPage: (page: number) => void
  page: number
  pageSize: number
  total: number
  totalPages: number
}) {
  const t = useT()
  if (total <= pageSize) return null
  return (
    <div className="mt-4 flex items-center justify-between text-sm">
      <span className="text-fg-secondary tabular-nums">
        {t('admin.queuePager', { page, pages: totalPages, total })}
      </span>
      <div className="flex gap-2">
        <ActionButton
          disabled={page <= 1}
          onClick={() => onPage(page - 1)}
          type="button"
          variant="outline"
        >
          {t('admin.previous')}
        </ActionButton>
        <ActionButton
          disabled={page >= totalPages}
          onClick={() => onPage(page + 1)}
          type="button"
          variant="outline"
        >
          {t('admin.next')}
        </ActionButton>
      </div>
    </div>
  )
}

export function QueueStatusFilter({
  onChange,
  queue,
  value,
}: {
  onChange: (next: null | QueueStatus) => void
  queue: readonly QueueRow[]
  value: null | QueueStatus
}) {
  const t = useT()
  return (
    <div className="mb-4 flex flex-wrap gap-2">
      <ActionButton
        aria-pressed={value === null}
        density="compact"
        onClick={() => onChange(null)}
        type="button"
        variant="tab"
      >
        {t('admin.allCount', { n: queue.length })}
      </ActionButton>
      {ALL_STATUSES.map((status) => (
        <ActionButton
          aria-pressed={value === status}
          density="compact"
          key={status}
          onClick={() => onChange(toggled(value, status))}
          type="button"
          variant="tab"
        >
          <span className="capitalize">{t(statusLabels[status])}</span> ({countOf(queue, status)})
        </ActionButton>
      ))}
    </div>
  )
}

function countOf(queue: readonly QueueRow[], status: QueueStatus): number {
  return queue.filter((q) => q.status === status).length
}

function toggled(current: null | QueueStatus, status: QueueStatus): null | QueueStatus {
  if (current === status) return null
  return status
}
