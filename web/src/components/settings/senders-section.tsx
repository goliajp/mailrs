import { toast } from '@goliapkg/gds'
import { useQuery } from '@tanstack/react-query'
import { useState } from 'react'

import { ActionButton, TextField } from '@/components/ui/form-controls'
import { Panel } from '@/components/ui/panel'
import { SectionHeader } from '@/components/ui/section-header'
import { type Key, useT } from '@/i18n'
import { errorText } from '@/lib/error-text'
import { invalidateSenderLists, sendersQuery } from '@/lib/sender-lists'
import { type SenderListName, wireAddSender, wireRemoveSender } from '@/wire/endpoints/settings'

import { SenderRulesCard } from './sender-rules-card'

const LISTS: { blurb: Key; name: SenderListName; title: Key }[] = [
  { blurb: 'settings.senders.allowedBlurb', name: 'whitelist', title: 'settings.senders.allowed' },
  { blurb: 'settings.senders.blockedBlurb', name: 'blacklist', title: 'settings.senders.blocked' },
]

/**
 * The senders this account always allows, and always blocks.
 *
 * `spam:{user}:whitelist` is consequential and was invisible: marking
 * a conversation *not junk* adds its sender, the inbound pipeline
 * reads the set on every delivery, and the four routes that show and
 * edit it had no caller on any platform. The list could only grow, and
 * one mistaken tap kept a sender bypassing the filter forever with
 * nothing able to show that it was there.
 */
export function SendersSection() {
  const t = useT()
  return (
    <div className="space-y-6">
      <SectionHeader title={t('settings.cat.senders')} />
      <SenderRulesCard />
      {LISTS.map((list) => (
        <SenderList key={list.name} {...list} />
      ))}
    </div>
  )
}

function SenderList({ blurb, name, title }: { blurb: Key; name: SenderListName; title: Key }) {
  const t = useT()
  const { data: entries = [] } = useQuery(sendersQuery(name))
  const [adding, setAdding] = useState('')
  const [busy, setBusy] = useState(false)

  // both: adding to one list takes the address off the other
  const invalidate = invalidateSenderLists

  const add = async () => {
    const address = adding.trim()
    if (!address) return
    setBusy(true)
    try {
      await wireAddSender(name, address)
      setAdding('')
      void invalidate()
    } catch (e) {
      toast.error(errorText(e, t('settings.senders.addFailed')))
    } finally {
      setBusy(false)
    }
  }

  const remove = async (address: string) => {
    try {
      await wireRemoveSender(name, address)
      void invalidate()
    } catch (e) {
      toast.error(errorText(e, t('settings.senders.removeFailed')))
    }
  }

  return (
    <Panel as="section">
      <h3 className="mb-3 text-sm font-medium">{t(title)}</h3>
      <p className="text-fg-muted mb-3 text-sm">{t(blurb)}</p>
      <div className="mb-3 flex gap-2">
        <TextField
          aria-label={t('settings.senders.addTo', { list: t(title) })}
          className="w-full"
          onChange={(e) => setAdding(e.target.value)}
          placeholder="someone@example.com"
          value={adding}
        />
        <ActionButton
          disabled={busy || !adding.trim()}
          onClick={() => void add()}
          variant="primary"
        >
          {t('settings.senders.add')}
        </ActionButton>
      </div>
      {entries.length === 0 ? (
        <p className="text-fg-muted text-sm">{t('settings.senders.empty')}</p>
      ) : (
        <ul className="divide-border divide-y">
          {entries.map((address) => (
            <li className="flex items-center justify-between py-2" key={address}>
              <span className="text-fg text-sm">{address}</span>
              <ActionButton onClick={() => void remove(address)} variant="secondary">
                {t('settings.senders.remove')}
              </ActionButton>
            </li>
          ))}
        </ul>
      )}
    </Panel>
  )
}
