import type { WireOutboundPaused } from '@/wire/schemas/admin'

import { Alert, Button } from '@goliapkg/gds'
import { useMutation, useQuery, useQueryClient } from '@tanstack/react-query'
import { useState } from 'react'

import { ConfirmAction } from '@/components/admin-page'
import { type Key, type Translate, useT } from '@/i18n'
import { formatFullDate } from '@/lib/format'
import { adminKeys } from '@/lib/query-keys'
import { wireOutboundPaused, wireResumeOutbound } from '@/wire/endpoints/admin'

type Choice = 'discard' | 'send'
type Paused = WireOutboundPaused['items'][number]

/**
 * Accounts whose outbound mail is paused: each sent far past its hourly
 * limit or kept failing, and its mail is held. Releasing one sends or
 * discards what it held. Nothing shows while no account is paused.
 */
export function PausedSenders() {
  const t = useT()
  const queryClient = useQueryClient()
  const [target, setTarget] = useState<null | { account: Paused; choice: Choice }>(null)
  const paused = useQuery({
    queryKey: adminKeys.outboundPaused(),
    refetchInterval: 30_000,
    queryFn: ({ signal }) => wireOutboundPaused(signal),
  })
  const resume = useMutation({
    mutationFn: (t: { account: Paused; choice: Choice }) =>
      wireResumeOutbound(t.account.address, t.choice),
    onSettled: () => {
      setTarget(null)
      queryClient.invalidateQueries({ queryKey: adminKeys.outboundPaused() })
      queryClient.invalidateQueries({ queryKey: adminKeys.queues() })
    },
  })

  const items = paused.data?.items ?? []
  if (items.length === 0 && !paused.isError && !resume.isError && !resume.data) return null

  return (
    <section aria-label={t('admin.paused.label')} className="mb-4 flex flex-col gap-2">
      {paused.isError && (
        <Alert role="alert" variant="danger">
          <span className="text-fg">{t('admin.paused.loadFailed')}</span>
        </Alert>
      )}
      {resume.isError && (
        <Alert role="alert" variant="danger">
          <span className="text-fg">{t('admin.paused.releaseFailed')}</span>
        </Alert>
      )}
      {resume.data && (
        <Alert role="status" variant="success">
          {t('admin.paused.released', {
            discarded: resume.data.discarded,
            sent: resume.data.sent,
          })}
        </Alert>
      )}
      {items.map((p) => (
        <Alert key={p.address} role="alert" variant="warning">
          <div className="flex flex-wrap items-center justify-between gap-3">
            <div className="min-w-0">
              <p className="text-fg font-medium break-all">
                {t('admin.paused.title', { address: p.address })}
              </p>
              <p className="text-fg-secondary text-sm">
                {t('admin.paused.detail', {
                  held: p.held,
                  reason: pauseReason(t, p.reason),
                  since: formatFullDate(p.since),
                })}
              </p>
            </div>
            <div className="flex gap-2">
              <Button
                onClick={() => setTarget({ account: p, choice: 'send' })}
                size="sm"
                variant="secondary"
              >
                {t('admin.paused.send')}
              </Button>
              <Button
                onClick={() => setTarget({ account: p, choice: 'discard' })}
                size="sm"
                variant="danger"
              >
                {t('admin.paused.discard')}
              </Button>
            </div>
          </div>
        </Alert>
      ))}
      {target && (
        <ConfirmAction
          confirmLabel={t(confirmLabel(target.choice, resume.isPending))}
          consequence={t(consequence(target.choice), { held: target.account.held })}
          onCancel={() => setTarget(null)}
          onConfirm={() => resume.mutate(target)}
          pending={resume.isPending}
          title={t('admin.paused.confirmTitle', { address: target.account.address })}
        />
      )}
    </section>
  )
}

function confirmLabel(choice: Choice, pending: boolean): Key {
  if (pending) return 'admin.paused.releasing'
  if (choice === 'send') return 'admin.paused.send'
  return 'admin.paused.discard'
}

function consequence(choice: Choice): Key {
  if (choice === 'send') return 'admin.paused.sendConsequence'
  return 'admin.paused.discardConsequence'
}

// Stored pauses from earlier releases carry a sentence as their reason.
const limitReasons: [RegExp, Key][] = [
  [
    /^(?<count>\d+) recipients in an hour, over its limit of (?<limit>\d+)$/,
    'admin.paused.hourLimit',
  ],
  [
    /^(?<count>\d+) recipients in a day \(UTC\), over its limit of (?<limit>\d+)$/,
    'admin.paused.dayLimit',
  ],
  [
    /^(?<count>\d+) permanent failures in an hour, over its limit of (?<limit>\d+)$/,
    'admin.paused.failureLimit',
  ],
  [
    /^(?<count>\d+) of (?<total>\d+) recipients bounced today, over its limit of (?<limit>\d+)%$/,
    'admin.paused.bounceLimit',
  ],
]

function pauseReason(t: Translate, reason: string) {
  for (const [pattern, key] of limitReasons) {
    const groups = pattern.exec(reason)?.groups
    if (groups) return t(key, groups)
  }
  return reason
}
