import type { WireOpsAlert } from '@/wire/schemas/ops'

import { useAtomValue } from 'jotai'

import { AdminEmptyState, AdminSection, AdminTable, type Column } from '@/components/admin-page'
import { useIsMobile } from '@/hooks/use-is-mobile'
import { langAtom, useT } from '@/i18n'
import { formatFullDate } from '@/lib/format'

import { phaseKey, severityKey, stepOf, titleOf } from './texts'

/** Every alert not in `ok`, with the first step in the interface language. */
export function AlertsTable({ alerts }: { alerts: readonly WireOpsAlert[] }) {
  const t = useT()
  const lang = useAtomValue(langAtom)
  const mobile = useIsMobile()
  const active = alerts.filter((a) => a.phase !== 'ok')
  const columns: Column<WireOpsAlert>[] = [
    {
      header: t('admin.monitor.col.alert'),
      key: 'alert',
      cell: (a) => <span className="block min-w-24 font-medium">{titleOf(lang, a)}</span>,
    },
    {
      header: t('admin.monitor.col.state'),
      key: 'state',
      cell: (a) => <span className="whitespace-nowrap">{phaseText(a.phase, t)}</span>,
    },
    {
      header: t('admin.monitor.col.severity'),
      key: 'severity',
      cell: (a) => <span className="whitespace-nowrap">{t(severityKey(a.severity))}</span>,
    },
    {
      header: t('admin.monitor.col.object'),
      key: 'object',
      cell: (a) => <span className="block min-w-16 wrap-anywhere">{a.object}</span>,
    },
    {
      align: 'end',
      header: t('admin.monitor.col.since'),
      key: 'since',
      cell: (a) => <span className="whitespace-nowrap">{formatFullDate(a.since)}</span>,
    },
    {
      header: t('admin.monitor.col.value'),
      key: 'value',
      cell: (a) => <span className="block max-w-sm min-w-32 wrap-anywhere">{valueText(a)}</span>,
    },
    {
      header: t('admin.monitor.col.firstStep'),
      key: 'step',
      cell: (a) => (
        <span className="text-fg-secondary block min-w-40 text-xs">{stepOf(lang, a)}</span>
      ),
    },
  ]
  return (
    <AdminSection title={t('admin.monitor.alerts')}>
      {active.length === 0 && (
        <div className="p-4">
          <AdminEmptyState
            description={t('admin.monitor.noAlertsHelp')}
            title={t('admin.monitor.noAlerts')}
          />
        </div>
      )}
      {active.length > 0 && mobile && (
        <ul className="divide-border divide-y">
          {active.map((alert) => (
            <li className="space-y-2 px-4 py-3 text-sm" key={`${alert.rule}/${alert.object}`}>
              <h4 className="font-medium">{titleOf(lang, alert)}</h4>
              <p className="text-fg-secondary wrap-anywhere">{stepOf(lang, alert)}</p>
              <dl className="grid grid-cols-[auto_1fr] gap-x-3 gap-y-1 text-xs">
                {columns
                  .filter((c) => c.key !== 'alert' && c.key !== 'step')
                  .map((c) => (
                    <div className="contents" key={c.key}>
                      <dt className="text-fg-muted">{c.header}</dt>
                      <dd className="wrap-anywhere">{c.cell(alert)}</dd>
                    </div>
                  ))}
              </dl>
            </li>
          ))}
        </ul>
      )}
      {active.length > 0 && !mobile && (
        <AdminTable
          columns={columns}
          label={t('admin.monitor.alerts')}
          rowKey={(a) => `${a.rule}/${a.object}`}
          rows={active}
        />
      )}
    </AdminSection>
  )
}

function phaseText(phase: string, t: ReturnType<typeof useT>): string {
  const key = phaseKey(phase)
  if (key === null) return phase
  return t(key)
}

/** The value against its threshold; why it is unknown when it could not be read. */
function valueText(a: WireOpsAlert): string {
  if (a.value !== null && a.threshold !== null) return `${a.value} / ${a.threshold}`
  if (a.value !== null) return a.value
  return a.why ?? '—'
}
