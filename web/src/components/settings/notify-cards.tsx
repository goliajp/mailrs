import { toast } from '@goliapkg/gds'
import { useQuery } from '@tanstack/react-query'
import { useState } from 'react'

import { ActionButton, TextField } from '@/components/ui/form-controls'
import { Panel } from '@/components/ui/panel'
import { type Key, useT } from '@/i18n'
import { errorText } from '@/lib/error-text'
import { queryClient } from '@/lib/query-client'
import { disableWebPush, enableWebPush, pushHere, webPushSupported } from '@/lib/web-push'
import {
  wireImportantContacts,
  wireNotifyOverrides,
  wireNotifySender,
  wireNotifyThread,
  wireSetImportant,
} from '@/wire/endpoints/notify'
import { wireWebPushState } from '@/wire/endpoints/web-push'

import { SubsectionHeading } from './_shared'
import { WEB_PUSH_KEY } from './notify-shared'

const SUBSCRIBED_KEY = ['settings', 'web-push-here'] as const
const IMPORTANT_KEY = ['settings', 'important'] as const
const OVERRIDES_KEY = ['settings', 'notify-overrides'] as const
const NONE: string[] = []

/** The contacts whose mail always rings. */
export function ImportantCard() {
  const t = useT()
  const { data: list = [] } = useQuery({ queryFn: wireImportantContacts, queryKey: IMPORTANT_KEY })
  const [adding, setAdding] = useState('')

  const set = async (address: string, important: boolean) => {
    try {
      await wireSetImportant(address, important)
      if (important) setAdding('')
      void queryClient.invalidateQueries({ queryKey: IMPORTANT_KEY })
    } catch (e) {
      toast.error(errorText(e, t('settings.notify.failed')))
    }
  }

  return (
    <Panel as="section">
      <SubsectionHeading title={t('settings.notify.important')} />
      <p className="text-fg-muted mb-3 text-sm">{t('settings.notify.importantBlurb')}</p>
      <div className="mb-3 flex gap-2">
        <TextField
          aria-label={t('settings.notify.address')}
          className="w-full"
          onChange={(e) => setAdding(e.target.value)}
          placeholder="someone@example.com"
          value={adding}
        />
        <ActionButton
          disabled={!adding.includes('@')}
          onClick={() => void set(adding.trim(), true)}
          variant="primary"
        >
          {t('settings.notify.importantAdd')}
        </ActionButton>
      </div>
      {list.length === 0 && (
        <p className="text-fg-muted text-sm">{t('settings.notify.importantNone')}</p>
      )}
      <ul className="divide-border divide-y">
        {list.map((address) => (
          <li className="flex items-center justify-between py-2" key={address}>
            <span className="text-fg text-sm">{address}</span>
            <ActionButton onClick={() => void set(address, false)} variant="secondary">
              {t('settings.notify.remove')}
            </ActionButton>
          </li>
        ))}
      </ul>
    </Panel>
  )
}

/** Web Push in this browser: off on the server, unsupported here, or on / off. */
export function WebPushCard() {
  const t = useT()
  const { data: server } = useQuery({ queryFn: wireWebPushState, queryKey: WEB_PUSH_KEY })
  const supported = webPushSupported()
  const { data } = useQuery({
    enabled: supported && server?.enabled === true,
    queryKey: [...SUBSCRIBED_KEY, server?.removed ?? NONE],
    queryFn: () => pushHere(server?.removed ?? NONE),
  })
  const here = data ?? 'off'
  const [busy, setBusy] = useState(false)
  if (!server) return null

  const run = async (work: () => Promise<unknown>) => {
    setBusy(true)
    try {
      await work()
      void queryClient.invalidateQueries({ queryKey: SUBSCRIBED_KEY })
    } catch (e) {
      toast.error(errorText(e, t('settings.notify.failed')))
    } finally {
      setBusy(false)
    }
  }

  const enable = () =>
    run(async () => {
      const result = await enableWebPush(server.public_key ?? '')
      if (result === 'unavailable') toast.error(t('settings.notify.webUnavailable'))
      if (result === 'denied') toast.error(t('settings.notify.webDenied'))
    })

  return (
    <Panel as="section">
      <SubsectionHeading title={t('settings.notify.web')} />
      {!server.enabled && <p className="text-fg-muted text-sm">{t('settings.notify.webOff')}</p>}
      {server.enabled && !supported && (
        <p className="text-fg-muted text-sm">{t('settings.notify.webUnsupported')}</p>
      )}
      {server.enabled && supported && here === 'on' && (
        <div className="flex items-center justify-between gap-2">
          <span className="text-sm">{t('settings.notify.webOn')}</span>
          <ActionButton
            disabled={busy}
            onClick={() => void run(disableWebPush)}
            variant="secondary"
          >
            {t('settings.notify.webDisable')}
          </ActionButton>
        </div>
      )}
      {server.enabled && supported && here === 'removed' && (
        <p className="text-fg-muted mb-2 text-sm" data-testid="web-push-removed">
          {t('settings.notify.webRemoved')}
        </p>
      )}
      {server.enabled && supported && here !== 'on' && (
        <ActionButton disabled={busy} onClick={() => void enable()} variant="primary">
          {t('settings.notify.webEnable')}
        </ActionButton>
      )}
    </Panel>
  )
}

const CHOICE_LABEL: Record<string, Key> = {
  always: 'settings.notify.always',
  follow: 'settings.notify.follow',
  mute: 'settings.notify.mute',
  never: 'settings.notify.never',
}

/** The per-sender and per-conversation choices, each removable. */
export function OverridesCard() {
  const t = useT()
  const { data } = useQuery({ queryFn: wireNotifyOverrides, queryKey: OVERRIDES_KEY })
  const subjects = new Map((data?.thread_details ?? []).map((d) => [d.thread_id, d.subject]))
  const rows = [
    ...(data?.senders ?? []).map(([field, value]) => ({
      field,
      kind: 'sender' as const,
      name: field,
      value,
    })),
    ...(data?.threads ?? []).map(([field, value]) => ({
      field,
      kind: 'thread' as const,
      name: threadName(field, subjects, t),
      value,
    })),
  ]

  const clear = async (kind: 'sender' | 'thread', field: string) => {
    try {
      if (kind === 'sender') await wireNotifySender(field, null)
      if (kind === 'thread') await wireNotifyThread(field, null)
      void queryClient.invalidateQueries({ queryKey: OVERRIDES_KEY })
    } catch (e) {
      toast.error(errorText(e, t('settings.notify.failed')))
    }
  }

  return (
    <Panel as="section">
      <SubsectionHeading title={t('settings.notify.overrides')} />
      {rows.length === 0 && (
        <p className="text-fg-muted text-sm">{t('settings.notify.overridesNone')}</p>
      )}
      <ul className="divide-border divide-y">
        {rows.map((r) => (
          <li className="flex items-center justify-between gap-2 py-2" key={`${r.kind}:${r.field}`}>
            <span className="min-w-0 text-sm">
              <span className="text-fg block truncate">{r.name}</span>
              <span className="text-fg-muted block text-xs">{t(CHOICE_LABEL[r.value])}</span>
            </span>
            <ActionButton onClick={() => void clear(r.kind, r.field)} variant="secondary">
              {t('settings.notify.remove')}
            </ActionButton>
          </li>
        ))}
      </ul>
    </Panel>
  )
}

/// What the reader knows a conversation by: its subject. Its id only when
/// the server sent no subjects (one older than them); a reader who no
/// longer has the conversation is told so.
function threadName(
  id: string,
  subjects: Map<string, null | string>,
  t: ReturnType<typeof useT>
): string {
  const subject = subjects.get(id)
  if (subject === undefined) return id
  if (subject === null) return t('settings.notify.threadGone')
  if (subject.trim() === '') return t('settings.notify.noSubject')
  return subject
}
