import { toast } from '@goliapkg/gds'
import { useQuery } from '@tanstack/react-query'
import { useState } from 'react'

import { ActionButton, ChoiceField, TextField } from '@/components/ui/form-controls'
import { Panel } from '@/components/ui/panel'
import { useT } from '@/i18n'
import { queryClient } from '@/lib/query-client'
import {
  wireGetForwarding,
  wireRequestForwarding,
  wireStopForwarding,
  wireVerifyForwarding,
} from '@/wire/endpoints/mail-settings'

import { errorText } from './rules-shared'

const forwardingKey = ['settings', 'forwarding'] as const

/**
 * Forwarding to an address elsewhere. A new address asks for the password,
 * then for the code mailed to it: nothing is forwarded until the owner of
 * that address has typed it back.
 */
export function ForwardingCard() {
  const t = useT()
  const { data } = useQuery({
    queryKey: forwardingKey,
    queryFn: ({ signal }) => wireGetForwarding(signal),
  })
  const [address, setAddress] = useState('')
  const [keepCopy, setKeepCopy] = useState(true)
  const [code, setCode] = useState('')
  const refresh = () => queryClient.invalidateQueries({ queryKey: forwardingKey })
  const run = async (work: () => Promise<unknown>, done: string) => {
    try {
      await work()
      toast.success(done)
    } catch (e) {
      toast.error(errorText(e))
    } finally {
      void refresh()
    }
  }
  const on = data?.address ?? ''
  const pending = data?.pending_address ?? ''
  return (
    <Panel className="space-y-3">
      <h3 className="text-sm font-medium">{t('settings.cat.forwarding')}</h3>
      {on && (
        <div className="flex items-center justify-between gap-3 text-sm">
          <span>
            <WithAddress address={on} text={t('settings.forwarding.to')} />
            {!data?.keep_copy && t('settings.forwarding.noCopy')}
          </span>
          <ActionButton
            onClick={() => run(wireStopForwarding, t('settings.forwarding.stopped'))}
            type="button"
            variant="secondary"
          >
            {t('settings.forwarding.stop')}
          </ActionButton>
        </div>
      )}
      {pending && (
        <form
          className="space-y-2 text-sm"
          onSubmit={(e) => {
            e.preventDefault()
            void run(() => wireVerifyForwarding(code.trim()), t('settings.forwarding.on'))
            setCode('')
          }}
        >
          <p>
            <WithAddress address={pending} text={t('settings.forwarding.codeSentEnter')} />
          </p>
          <div className="flex gap-2">
            <TextField
              aria-label={t('settings.forwarding.code')}
              className="w-full"
              inputMode="numeric"
              onChange={(e) => setCode(e.target.value)}
              value={code}
            />
            <ActionButton disabled={code.trim().length === 0} type="submit" variant="primary">
              {t('common.confirm')}
            </ActionButton>
          </div>
        </form>
      )}
      <form
        className="space-y-2 text-sm"
        onSubmit={(e) => {
          e.preventDefault()
          void run(
            () => wireRequestForwarding(address.trim(), keepCopy),
            t('settings.forwarding.codeSent', { address: address.trim() })
          )
          setAddress('')
        }}
      >
        <label className="block space-y-1">
          <span className="text-fg-secondary">{t('settings.forwarding.forwardTo')}</span>
          <TextField
            className="w-full"
            onChange={(e) => setAddress(e.target.value)}
            placeholder="me@elsewhere.example"
            type="email"
            value={address}
          />
        </label>
        <label className="inline-flex items-center gap-1.5">
          <ChoiceField
            checked={keepCopy}
            onChange={(e) => setKeepCopy(e.target.checked)}
            type="checkbox"
          />
          {t('settings.forwarding.keepCopy')}
        </label>
        <div className="flex justify-end">
          <ActionButton disabled={!address.includes('@')} type="submit" variant="primary">
            {t('settings.forwarding.sendCode')}
          </ActionButton>
        </div>
      </form>
      <p className="text-fg-muted text-xs">{t('settings.forwarding.note')}</p>
    </Panel>
  )
}

/** `text` with its `{address}` placeholder shown in bold. */
function WithAddress({ address, text }: { address: string; text: string }) {
  const [before, after] = text.split('{address}')
  return (
    <>
      {before}
      <b>{address}</b>
      {after}
    </>
  )
}
