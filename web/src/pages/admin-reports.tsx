import type { WirePendingReport } from '@/wire/schemas/report'

import { toast } from '@goliapkg/gds'
import { useMutation, useQuery } from '@tanstack/react-query'

import {
  AdminEmptyState,
  AdminErrorState,
  AdminPageShell,
  AdminTableSkeleton,
} from '@/components/admin-page'
import { ActionButton } from '@/components/ui/form-controls'
import { Panel } from '@/components/ui/panel'
import { type Key, useT } from '@/i18n'
import { formatFullDate } from '@/lib/format'
import { adminKeys } from '@/lib/query-keys'
import { fetchPendingReports, wireConfirmReport, wireDismissReport } from '@/wire/endpoints/report'

const EMPTY: WirePendingReport[] = []

/** Why a report waits, as the administrator reads it. */
const WAIT_LABEL: Record<string, Key> = {
  allow_listed: 'admin.reports.wait.allowListed',
  long_history: 'admin.reports.wait.longHistory',
  many_inboxes: 'admin.reports.wait.manyInboxes',
  no_ground: 'admin.reports.wait.noGround',
}

/**
 * Reports whose other copies wait: the reported message, how many inboxes
 * hold it, its sender's domain and why it waits, with up to ten of the
 * copies, so a confirmation is not made blind. Confirming takes them back
 * into Review as one batch that can be put back whole; dismissing leaves
 * them.
 */
export function AdminReports() {
  const t = useT()
  const { data, error, isFetching, isPending, refetch } = useQuery({
    queryKey: [...adminKeys.all(), 'reports-pending'],
    queryFn: ({ signal }) => fetchPendingReports(signal),
  })
  const items = data ?? EMPTY
  const reload = () => void refetch()
  const decision = useMutation({
    mutationFn: ({ confirm, id }: { confirm: boolean; id: string }) => waitFor(confirm, id),
    onError: () => toast.error(t('admin.reports.failed')),
    onSettled: () => refetch(),
    onSuccess: (outcome) => {
      toast.success(decidedText(outcome.state === 'taken_back', outcome.taken_back, t))
    },
  })
  return (
    <AdminPageShell subtitle={t('admin.reports.description')} title={t('admin.reports.title')}>
      {isPending && <AdminTableSkeleton cols={3} />}
      {error && (
        <AdminErrorState
          error={error}
          onRetry={reload}
          retryDisabled={isFetching}
          what={t('admin.reports.title')}
        />
      )}
      {!isPending && !error && items.length === 0 && (
        <AdminEmptyState title={t('admin.reports.empty')} />
      )}
      <ul className="flex flex-col gap-3">
        {items.map((r) => (
          <Panel as="li" key={r.outcome.report_id}>
            <p className="text-sm font-medium">{r.subject}</p>
            <p className="text-fg-muted text-xs">
              {r.from} · {r.sender_domain} · {formatFullDate(r.outcome.at)}
            </p>
            <p className="mt-1 text-xs">
              {t('admin.reports.summary', { count: r.outcome.inboxes, reporter: r.reporter })}
            </p>
            <p className="text-fg-muted flex flex-wrap gap-2 text-xs">
              {r.outcome.waits.map((w) => (
                <span className="bg-bg-secondary rounded px-1.5 py-0.5" key={w}>
                  {t(WAIT_LABEL[w] ?? 'admin.reports.wait.noGround')}
                </span>
              ))}
            </p>
            <ul className="text-fg-secondary mt-2 text-xs">
              {r.samples.map((s) => (
                <li key={s.user}>
                  {s.user}: {s.subject} ({s.from})
                </li>
              ))}
            </ul>
            <div className="mt-2 flex gap-2">
              <ActionButton
                disabled={decision.isPending}
                onClick={() => decision.mutate({ confirm: true, id: r.outcome.report_id })}
                type="button"
                variant="danger"
              >
                {t('admin.reports.confirm')}
              </ActionButton>
              <ActionButton
                disabled={decision.isPending}
                onClick={() => decision.mutate({ confirm: false, id: r.outcome.report_id })}
                type="button"
                variant="outline"
              >
                {t('admin.reports.dismiss')}
              </ActionButton>
            </div>
          </Panel>
        ))}
      </ul>
    </AdminPageShell>
  )
}

function decidedText(confirm: boolean, takenBack: number, t: ReturnType<typeof useT>): string {
  if (confirm) return t('admin.reports.confirmed', { count: takenBack })
  return t('admin.reports.dismissed')
}

function waitFor(confirm: boolean, id: string) {
  if (confirm) return wireConfirmReport(id)
  return wireDismissReport(id)
}
