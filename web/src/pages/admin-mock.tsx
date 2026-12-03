import type { MockAdminOverview } from '@/wire/schemas/mock'

import { Button } from '@goliapkg/gds'
import { useQuery } from '@tanstack/react-query'
import { useAtomValue } from 'jotai'
import { FlaskConical } from 'lucide-react'
import { useNavigate } from 'react-router'

import { bytes } from '@/components/admin-overview/flow-model'
import {
  AdminEmptyState,
  AdminErrorState,
  AdminPageShell,
  AdminSection,
  AdminTableSkeleton,
} from '@/components/admin-page'
import { MockSettingsForm } from '@/components/mock/settings-form'
import { UsageMeter } from '@/components/ui/usage-meter'
import { useT } from '@/i18n'
import { adminKeys } from '@/lib/query-keys'
import { authAtom } from '@/store/auth'
import { wireAdminMockOverview } from '@/wire/endpoints/mock'

/** How much mock mail the server holds, and the rules it keeps it by. */
export function AdminMock() {
  const t = useT()
  const navigate = useNavigate()
  const mailboxAdmin = useAtomValue(authAtom)?.is_admin
  const overview = useQuery({
    queryKey: adminKeys.mock(),
    refetchInterval: 30_000,
    queryFn: ({ signal }) => wireAdminMockOverview(signal),
  })
  return (
    <AdminPageShell
      actions={
        mailboxAdmin && (
          <Button onClick={() => navigate('/mock?scope=all')} size="sm" variant="secondary">
            {t('admin.mock.open')}
          </Button>
        )
      }
      subtitle={t('admin.mock.subtitle')}
      title={t('admin.audit.group.mock')}
    >
      <Body
        data={overview.data ?? null}
        error={overview.error}
        onRetry={() => void overview.refetch()}
      />
    </AdminPageShell>
  )
}

function Body({
  data,
  error,
  onRetry,
}: {
  data: MockAdminOverview | null
  error: Error | null
  onRetry: () => void
}) {
  const t = useT()
  if (error) {
    return <AdminErrorState error={error} onRetry={onRetry} what={t('admin.mock.listName')} />
  }
  if (data === null) return <AdminTableSkeleton cols={3} rows={2} />
  if (data.domain === '') {
    return (
      <AdminEmptyState
        description={t('admin.mock.noDomainHelp')}
        icon={<FlaskConical className="h-10 w-10" />}
        title={t('admin.mock.noDomain')}
      />
    )
  }
  return (
    <div className="space-y-6">
      <AdminSection title={t('admin.mock.usage')}>
        <Usage data={data} />
      </AdminSection>
      <AdminSection title={t('admin.mock.settings')}>
        <div className="px-4 py-4">
          <MockSettingsForm saved={data.settings} />
        </div>
      </AdminSection>
    </div>
  )
}

function Figure({ detail, label, value }: { detail?: string; label: string; value: string }) {
  return (
    <div>
      <dt className="text-fg-muted text-xs">{label}</dt>
      <dd className="text-fg text-lg font-semibold tabular-nums">{value}</dd>
      {detail && <dd className="text-fg-muted text-xs">{detail}</dd>}
    </div>
  )
}

function Usage({ data }: { data: MockAdminOverview }) {
  const t = useT()
  const max = data.settings.max_total_mb * 1024 * 1024
  const u = data.usage
  return (
    <div className="space-y-4 px-4 py-4">
      <div>
        <div className="flex items-baseline justify-between text-sm">
          <span className="text-fg">
            {t('admin.mock.storageOn')}
            <span className="font-mono">{data.domain}</span>
          </span>
          <span className="text-fg-secondary tabular-nums">
            {t('admin.mock.usedOf', { max: bytes(max), used: bytes(u.bytes) })}
          </span>
        </div>
        <UsageMeter capacity={max} label={t('admin.mock.storageUsed')} used={u.bytes} />
      </div>
      <dl className="grid grid-cols-2 gap-x-6 gap-y-3 text-sm sm:grid-cols-4">
        <Figure
          detail={t('admin.mock.owners', { n: u.owners })}
          label={t('admin.mock.namespaces')}
          value={`${u.namespaces}`}
        />
        <Figure
          detail={t('admin.mock.storedDetail')}
          label={t('admin.mock.stored')}
          value={`${u.received}`}
        />
        <Figure label={t('admin.mock.dropped')} value={`${u.dropped}`} />
        <Figure label={t('admin.mock.refused')} value={`${u.rejected_unknown_ns}`} />
      </dl>
    </div>
  )
}
