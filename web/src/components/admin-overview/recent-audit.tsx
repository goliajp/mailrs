import { useQuery } from '@tanstack/react-query'

import { AdminTableSkeleton } from '@/components/admin-page'
import { ResponsiveAdminTable } from '@/components/admin-page/responsive-admin-table'
import { TextLink } from '@/components/ui/form-controls'
import { useT } from '@/i18n'
import { adminKeys } from '@/lib/query-keys'
import { adminListGet } from '@/wire/endpoints/admin'
import { WireErrorException } from '@/wire/errors'

type AuditEntry = {
  action: string
  actor: string
  id: number
  target: string
  timestamp: number
}

const EMPTY: AuditEntry[] = []

/** The last few things an admin or the system changed. */
export function RecentAudit() {
  const t = useT()
  const audit = useQuery({
    queryKey: adminKeys.overviewAuditLog(),
    refetchInterval: 30_000,
    queryFn: ({ signal }) => adminListGet<AuditEntry>('/admin/audit-log?limit=8', signal),
  })
  const rows = audit.data ?? EMPTY
  return (
    <section aria-label={t('admin.recent.title')}>
      <div className="mb-2 flex items-baseline justify-between">
        <h3 className="text-fg text-sm font-medium">{t('admin.recent.title')}</h3>
        <TextLink className="text-xs" to="/admin/audit-log" variant="mutedLink">
          {t('admin.auditLog')}
        </TextLink>
      </div>
      {audit.isPending ? (
        <AdminTableSkeleton cols={4} rows={2} />
      ) : (
        <Rows error={audit.error} rows={rows} />
      )}
    </section>
  )
}

function ago(epochSecs: number, t: ReturnType<typeof useT>): string {
  const diff = Math.floor(Date.now() / 1000) - epochSecs
  if (diff < 60) return t('admin.ago.now')
  if (diff < 3600) return t('admin.ago.minutes', { n: Math.floor(diff / 60) })
  if (diff < 86400) return t('admin.ago.hours', { n: Math.floor(diff / 3600) })
  return t('admin.ago.days', { n: Math.floor(diff / 86400) })
}

function Rows({ error, rows }: { error: Error | null; rows: AuditEntry[] }) {
  const t = useT()
  if (error instanceof WireErrorException && error.detail.kind === 'auth')
    return <TextLink to="/admin/audit-log">{t('adminLogin.title')}</TextLink>
  if (error)
    return (
      <p className="text-danger text-sm">
        {t('admin.recent.unreadable', { reason: error.message })}
      </p>
    )
  if (rows.length === 0) return <p className="text-fg-muted text-sm">{t('admin.recent.empty')}</p>
  return (
    <ResponsiveAdminTable
      columns={[
        { header: t('admin.audit.action'), key: 'action', cell: (e) => e.action },
        { header: t('admin.aliases.target'), key: 'target', cell: (e) => e.target },
        { header: t('admin.audit.actor'), key: 'actor', cell: (e) => e.actor },
        {
          align: 'end',
          header: t('admin.time'),
          key: 'time',
          cell: (e) => (
            <time dateTime={new Date(e.timestamp * 1000).toISOString()}>{ago(e.timestamp, t)}</time>
          ),
        },
      ]}
      label={t('admin.recent.title')}
      rowKey={(e) => String(e.id)}
      rows={rows}
      status={(row) => ago(row.timestamp, t)}
      summary={(row) => <span className="break-all">{row.action}</span>}
      summaryKeys={['action', 'time']}
    />
  )
}
