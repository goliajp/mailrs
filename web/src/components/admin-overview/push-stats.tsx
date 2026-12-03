import type { Key } from '@/i18n'
import type { AdminPushStats, ChannelTotals } from '@/wire/schemas/admin-push-stats'

import { useQuery } from '@tanstack/react-query'
import { ChevronRight } from 'lucide-react'
import { useState } from 'react'

import { AdminTable, AdminTableSkeleton } from '@/components/admin-page'
import { MobileRecordList } from '@/components/admin-page/mobile-record-list'
import { ActionButton } from '@/components/ui/form-controls'
import { useIsMobile } from '@/hooks/use-is-mobile'
import { useT } from '@/i18n'
import { adminKeys } from '@/lib/query-keys'
import { wireAdminPushStats } from '@/wire/endpoints/admin-push-stats'

import { count } from './format'

const DAYS = 14

type Channel = 'apns' | 'unifiedpush' | 'web'

const CHANNELS: { key: Channel; label: Key }[] = [
  { key: 'apns', label: 'admin.push.apns' },
  { key: 'web', label: 'admin.push.web' },
  { key: 'unifiedpush', label: 'admin.push.unifiedpush' },
]

const COLUMNS: { key: keyof ChannelTotals; label: Key }[] = [
  { key: 'sent', label: 'admin.push.sent' },
  { key: 'failed', label: 'admin.push.failed' },
  { key: 'suppressed_policy', label: 'admin.push.policy' },
  { key: 'suppressed_quiet', label: 'admin.push.quiet' },
]

/** Pushes per channel per day over the last two weeks, summed over every account. */
export function PushStats() {
  const t = useT()
  const stats = useQuery({
    queryKey: adminKeys.overviewPushStats(),
    refetchInterval: 60_000,
    queryFn: ({ signal }) => wireAdminPushStats(DAYS, signal),
  })
  return (
    <section aria-label={t('admin.push.title', { n: DAYS })}>
      <h3 className="text-fg mb-1 text-sm font-medium">{t('admin.push.title', { n: DAYS })}</h3>
      <Body error={stats.error} stats={stats.data ?? null} />
    </section>
  )
}

function Body({ error, stats }: { error: Error | null; stats: AdminPushStats | null }) {
  const t = useT()
  const mobile = useIsMobile()
  const [expanded, setExpanded] = useState<Channel | null>(null)
  if (error)
    return (
      <p className="text-danger text-sm">{t('admin.push.unreadable', { reason: error.message })}</p>
    )
  if (stats === null) return <AdminTableSkeleton cols={5} rows={3} />
  const rows = CHANNELS.map((c) => ({ ...c, total: sum(stats.days.map((d) => d[c.key])) }))
  const counts = totalColumns(t)
  const detailCounts = counts.filter((column) => column.key !== 'sent')
  const sentLabel = (row: { total: ChannelTotals }) => (
    <span className="text-fg-muted text-xs">
      {t('admin.push.sent')} {count(row.total.sent)}
    </span>
  )
  return (
    <>
      <p className="text-fg-muted mb-2 text-xs">{t('admin.push.note', { n: stats.accounts })}</p>
      {mobile ? (
        <MobileRecordList
          columns={detailCounts}
          detail={(row) => (
            <MobileRecordList
              columns={detailCounts}
              label={t(row.label)}
              rowKey={(day) => day.day}
              rows={stats.days.map((d) => ({ day: d.day, total: d[row.key] }))}
              status={sentLabel}
              summary={(day) => dayLabel(day.day)}
            />
          )}
          label={t('admin.push.title', { n: DAYS })}
          rowKey={(row) => row.key}
          rows={rows}
          status={sentLabel}
          summary={(row) => t(row.label)}
        />
      ) : (
        <AdminTable
          columns={[
            {
              header: t('admin.push.channel'),
              key: 'channel',
              cell: (row) => (
                <ActionButton
                  aria-expanded={expanded === row.key}
                  onClick={() => setExpanded(expanded === row.key ? null : row.key)}
                  type="button"
                  variant="disclosure"
                >
                  <ChevronRight
                    aria-hidden
                    className={expanded === row.key ? 'size-4 rotate-90' : 'size-4'}
                  />
                  {t(row.label)}
                </ActionButton>
              ),
            },
            ...counts,
          ]}
          detail={(row) =>
            expanded === row.key ? (
              <ChannelTable channel={row.key} label={t(row.label)} stats={stats} />
            ) : null
          }
          label={t('admin.push.title', { n: DAYS })}
          rowKey={(row) => row.key}
          rows={rows}
        />
      )}
    </>
  )
}

function ChannelTable({
  channel,
  label,
  stats,
}: {
  channel: Channel
  label: string
  stats: AdminPushStats
}) {
  const t = useT()

  return (
    <AdminTable
      columns={[
        {
          header: t('admin.push.day'),
          key: 'day',
          rowHeader: true,
          cell: (row) => dayLabel(row.day),
        },
        ...totalColumns(t),
      ]}
      embedded
      label={label}
      rowKey={(row) => row.day}
      rows={stats.days.map((d) => ({ day: d.day, total: d[channel] }))}
    />
  )
}

/** `20261107` as `11-07`; the days are UTC days. */
function dayLabel(day: string): string {
  return `${day.slice(4, 6)}-${day.slice(6, 8)}`
}

function sum(rows: ChannelTotals[]): ChannelTotals {
  const out: ChannelTotals = { failed: 0, sent: 0, suppressed_policy: 0, suppressed_quiet: 0 }
  for (const r of rows) {
    out.sent += r.sent
    out.failed += r.failed
    out.suppressed_policy += r.suppressed_policy
    out.suppressed_quiet += r.suppressed_quiet
  }
  return out
}

function totalColumns(t: ReturnType<typeof useT>) {
  return COLUMNS.map((col) => ({
    align: 'end' as const,
    header: t(col.label),
    key: col.key,
    cell: (row: { total: ChannelTotals }) => count(row.total[col.key]),
  }))
}
