import type { WireAppPassword } from '@/wire/schemas/app-passwords'

import { toast } from '@goliapkg/gds'
import { useQuery } from '@tanstack/react-query'
import { useState } from 'react'

import { ActionButton, TextField } from '@/components/ui/form-controls'
import { Panel } from '@/components/ui/panel'
import { useDate, useDateTime, useT } from '@/i18n'
import { appPasswordsKey, grouped } from '@/lib/app-passwords'
import { queryClient } from '@/lib/query-client'
import {
  wireCreateAppPassword,
  wireListAppPasswords,
  wireRevokeAllAppPasswords,
  wireRevokeAppPassword,
} from '@/wire/endpoints/app-passwords'

import { SubsectionHeading } from './_shared'
import { copyText } from './api-keys/copy-text'
import { errorText } from './rules-shared'

/**
 * Passwords for mail apps (Apple Mail, Outlook, Thunderbird, a phone's
 * mail app). Each is made for one device, shown once, and can be revoked
 * on its own; the account's own password stays for the web.
 */
export function AppPasswordsCard() {
  const t = useT()
  const { data, isError, refetch } = useQuery({
    queryKey: appPasswordsKey,
    queryFn: ({ signal }) => wireListAppPasswords(signal),
  })
  const items = data ?? []
  const [name, setName] = useState('')
  const [creating, setCreating] = useState(false)
  const [made, setMade] = useState<null | { id: string; name: string; password: string }>(null)
  const refresh = () => queryClient.invalidateQueries({ queryKey: appPasswordsKey })
  const create = async () => {
    if (creating || made || !name.trim()) return
    setCreating(true)
    try {
      const m = await wireCreateAppPassword(name.trim())
      setMade(m)
      setName('')
    } catch (e) {
      toast.error(errorText(e))
    } finally {
      setCreating(false)
      void refresh()
    }
  }
  const revoke = async (id: string) => {
    try {
      await wireRevokeAppPassword(id)
      setMade((current) => (current?.id === id ? null : current))
      toast.success(t('appPasswords.revoked'))
    } finally {
      await refresh()
    }
  }
  return (
    <div className="space-y-3">
      <SubsectionHeading title={t('appPasswords.title')} />
      <p className="text-fg-muted text-sm">{t('appPasswords.intro')}</p>
      {made && <MadeNotice made={made} onDone={() => setMade(null)} />}
      {isError && (
        <div className="flex items-center gap-2 text-sm" role="alert">
          {t('appPasswords.loadFailed')}
          <ActionButton onClick={() => void refetch()} type="button" variant="secondary">
            {t('common.retry')}
          </ActionButton>
        </div>
      )}
      {items.length > 0 && (
        <Panel as="ul">
          {items.map((a) => (
            <AppPasswordRow item={a} key={a.id} onRevoke={() => revoke(a.id)} />
          ))}
        </Panel>
      )}
      <div className="flex gap-2">
        <TextField
          aria-label={t('appPasswords.deviceName')}
          className="w-full"
          disabled={creating}
          maxLength={100}
          onChange={(e) => setName(e.target.value)}
          placeholder={t('appPasswords.devicePlaceholder')}
          value={name}
        />
        <ActionButton
          className="shrink-0 whitespace-nowrap"
          disabled={creating || !!made || !name.trim()}
          onClick={create}
          type="button"
          variant="primary"
        >
          {t('appPasswords.create')}
        </ActionButton>
      </div>
    </div>
  )
}

/**
 * Shown where the password is changed: changing it leaves app passwords
 * working, so revoking them all is offered beside it.
 */
export function RevokeAllAppPasswords() {
  const t = useT()
  const [revoking, setRevoking] = useState(false)
  const { data } = useQuery({
    queryKey: appPasswordsKey,
    queryFn: ({ signal }) => wireListAppPasswords(signal),
  })
  const n = data?.length ?? 0
  if (n === 0) return null
  const revokeAll = async () => {
    if (revoking) return
    setRevoking(true)
    try {
      const { revoked } = await wireRevokeAllAppPasswords()
      toast.success(t('appPasswords.revokedAll', { n: revoked }))
    } catch (e) {
      toast.error(errorText(e))
    } finally {
      await queryClient.invalidateQueries({ queryKey: appPasswordsKey })
      setRevoking(false)
    }
  }
  return (
    <div className="text-fg-muted flex items-center justify-between gap-3 text-sm">
      <span>{t('appPasswords.changeNote', { n })}</span>
      <ActionButton disabled={revoking} onClick={revokeAll} type="button" variant="secondary">
        {t('appPasswords.revokeAll')}
      </ActionButton>
    </div>
  )
}

function AppPasswordRow({
  item,
  onRevoke,
}: {
  item: WireAppPassword
  onRevoke: () => Promise<void>
}) {
  const t = useT()
  const [revoking, setRevoking] = useState(false)
  const [failed, setFailed] = useState(false)
  const revoke = async () => {
    if (revoking) return
    setFailed(false)
    setRevoking(true)
    try {
      await onRevoke()
    } catch {
      setFailed(true)
    } finally {
      setRevoking(false)
    }
  }
  const dateTime = useDateTime()
  const date = useDate()
  let used = t('appPasswords.neverUsed')
  if (item.last_used_at !== null) {
    used = t('appPasswords.lastUsed', { when: dateTime(item.last_used_at) })
  }
  return (
    <li className="flex items-center justify-between gap-3 px-4 py-3 text-sm">
      <div className="min-w-0">
        <p className="font-medium break-words">{item.name}</p>
        <p className="text-fg-muted truncate text-xs">
          {t('appPasswords.made', { when: date(item.created_at) })} · {used}
        </p>
        {failed && <p role="alert">{t('appPasswords.revokeFailed')}</p>}
      </div>
      <ActionButton
        aria-label={t('appPasswords.revokeDevice', { name: item.name })}
        disabled={revoking}
        onClick={revoke}
        type="button"
        variant="secondary"
      >
        {t('appPasswords.revoke')}
      </ActionButton>
    </li>
  )
}

function MadeNotice({
  made,
  onDone,
}: {
  made: { name: string; password: string }
  onDone: () => void
}) {
  const t = useT()
  const copy = () => copyText(made.password, t('admin.protocol.appPassword'))
  return (
    <Panel className="space-y-2" role="status">
      <p className="text-sm">{t('appPasswords.shownOnce', { name: made.name })}</p>
      <p className="font-mono text-lg tracking-wider">{grouped(made.password)}</p>
      <div className="flex gap-2">
        <ActionButton onClick={copy} type="button" variant="secondary">
          {t('common.copy')}
        </ActionButton>
        <ActionButton onClick={onDone} type="button" variant="secondary">
          {t('common.done')}
        </ActionButton>
      </div>
    </Panel>
  )
}
