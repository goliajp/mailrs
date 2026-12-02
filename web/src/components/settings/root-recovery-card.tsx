import type { WireTotpStatus } from '@/wire/schemas/auth'

import { useAtomValue } from 'jotai'

import { Copyable } from '@/components/copy-button'
import { ActionButton } from '@/components/ui/form-controls'
import { Panel } from '@/components/ui/panel'
import { SectionHeader } from '@/components/ui/section-header'
import { useT } from '@/i18n'
import { authAtom } from '@/store/auth'

import { Field } from './_shared'

export function RootRecoveryCard({
  kit,
  onRefresh,
  refreshing,
}: {
  kit: WireTotpStatus['root_recovery']
  onRefresh: () => void
  refreshing: boolean
}) {
  const t = useT()
  const account = useAtomValue(authAtom)
  if (!account?.is_super) return null
  return (
    <Panel>
      <SectionHeader title={t('login.rootTitle')} />
      <Field label={t('login.accountEmail')}>{account.address}</Field>
      {kit ? (
        <>
          <Field label={t('login.rootRemaining')}>{kit.remaining}</Field>
          <Field label={t('login.rootKit')}>
            <Copyable value={kit.generation}>{kit.generation}</Copyable>
          </Field>
          <p>{t('login.rootHelp')}</p>
        </>
      ) : (
        <p>{t('login.rootSetup')}</p>
      )}
      <ActionButton disabled={refreshing} onClick={onRefresh} type="button" variant="secondary">
        {t('login.rootRefresh')}
      </ActionButton>
    </Panel>
  )
}
