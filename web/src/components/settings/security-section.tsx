import type { TotpSetup } from './_shared'
import type { Key } from '@/i18n'

import { toast } from '@goliapkg/gds'
import { useQuery } from '@tanstack/react-query'
import { QRCodeSVG } from 'qrcode.react'
import { useState } from 'react'

import { ActionButton, TextField } from '@/components/ui/form-controls'
import { Panel } from '@/components/ui/panel'
import { SectionHeader } from '@/components/ui/section-header'
import { useT } from '@/i18n'
import { errorText } from '@/lib/error-text'
import { queryClient } from '@/lib/query-client'
import { settingsKeys } from '@/lib/query-keys'
import {
  wireGetTotpStatus,
  wireTotpDisable,
  wireTotpEnable,
  wireTotpSetup,
} from '@/wire/endpoints/auth'

import { Field } from './_shared'
import { AppPasswordsCard } from './app-passwords-card'
import { SessionsCard } from './sessions-card'

export function SecuritySection() {
  const t = useT()
  return (
    <div className="space-y-6">
      <SectionHeader title={t('settings.cat.security')} />
      <h3 className="text-sm font-medium">{t('security.totp.title')}</h3>
      <TwoStepVerification />
      <AppPasswordsCard />
      <SessionsCard />
    </div>
  )
}

function pick(busy: boolean, busyKey: Key, idleKey: Key): Key {
  if (busy) return busyKey
  return idleKey
}

function statusClass(enabled: boolean): string {
  const base = 'rounded-full px-2 py-0.5 text-xs font-medium'
  if (enabled) return `${base} bg-success/10 text-success`
  return `${base} bg-surface text-fg-muted`
}

function TwoStepVerification() {
  const t = useT()
  const statusQuery = useQuery({
    queryKey: settingsKeys.totpStatus(),
    queryFn: () => wireGetTotpStatus(),
  })
  const [setup, setSetup] = useState<null | TotpSetup>(null)
  const [code, setCode] = useState('')
  const [submitting, setSubmitting] = useState(false)

  const invalidateStatus = () =>
    queryClient.invalidateQueries({ queryKey: settingsKeys.totpStatus() })

  const handleSetup = async () => {
    setSubmitting(true)
    try {
      const data = await wireTotpSetup()
      setSetup(data)
    } catch (e) {
      toast.error(errorText(e, t('security.totp.setupFailed')))
    } finally {
      setSubmitting(false)
    }
  }

  const handleEnable = async () => {
    if (!code.trim()) return
    setSubmitting(true)
    try {
      await wireTotpEnable(code.trim())
      toast.success(t('security.totp.enabledToast'))
      setSetup(null)
      setCode('')
      void invalidateStatus()
    } catch (e) {
      toast.error(errorText(e, t('security.totp.invalidCode')))
    } finally {
      setSubmitting(false)
    }
  }

  const handleDisable = async () => {
    if (!code.trim()) return
    setSubmitting(true)
    try {
      await wireTotpDisable(code.trim())
      toast.success(t('security.totp.disabledToast'))
      setCode('')
      void invalidateStatus()
    } catch (e) {
      toast.error(errorText(e, t('security.totp.invalidCode')))
    } finally {
      setSubmitting(false)
    }
  }

  if (statusQuery.isPending && statusQuery.fetchStatus === 'fetching') {
    return (
      <div className="text-fg-muted flex items-center gap-2 py-4 text-sm">
        <div className="h-4 w-4 animate-spin rounded-full border-2 border-current border-t-transparent" />
        {t('common.loading')}
      </div>
    )
  }

  if (statusQuery.isError || !statusQuery.data) {
    return (
      <div className="flex items-center gap-2 text-sm" role="alert">
        {t('security.totp.statusUnavailable')}
        <ActionButton onClick={() => void statusQuery.refetch()} type="button" variant="secondary">
          {t('common.retry')}
        </ActionButton>
      </div>
    )
  }
  const enabled = statusQuery.data.enabled
  return (
    <>
      <Panel>
        <Field label={t('security.totp.status')}>
          <span className={statusClass(enabled)}>
            {t(pick(enabled, 'security.totp.enabled', 'security.totp.disabled'))}
          </span>
        </Field>
      </Panel>

      {statusQuery.data.root_recovery && (
        <Panel>
          <SectionHeader title={t('login.rootTitle')} />
          <Field label={t('login.rootRemaining')}>{statusQuery.data.root_recovery.remaining}</Field>
          <Field label={t('login.rootKit')}>{statusQuery.data.root_recovery.generation}</Field>
          <p>{t('login.rootHelp')}</p>
        </Panel>
      )}

      {!enabled && !setup && (
        <ActionButton disabled={submitting} onClick={handleSetup} type="button" variant="primary">
          {t('security.totp.setUp')}
        </ActionButton>
      )}

      {setup && (
        <Panel className="space-y-4">
          <h3 className="text-sm font-medium">{t('security.totp.scan')}</h3>
          <QRCodeSVG
            aria-label={t('security.totp.scan')}
            className="h-auto max-w-full"
            marginSize={4}
            role="img"
            size={192}
            value={setup.otpauth_url}
          />
          <details className="text-sm">
            <summary className="cursor-pointer">{t('security.totp.manualKey')}</summary>
            <code className="mt-2 block break-all select-all">{setup.secret}</code>
          </details>

          {setup.recovery_codes.length > 0 && (
            <div className="border-warning bg-warning/10 rounded-lg border p-3">
              <p className="mb-2 text-sm font-semibold">{t('security.totp.recoveryCodes')}</p>
              <p className="text-fg-secondary mb-2 text-xs">
                {t('security.totp.recoveryCodesNote')}
              </p>
              <div className="grid grid-cols-2 gap-1">
                {setup.recovery_codes.map((rc) => (
                  <code className="bg-bg-secondary rounded px-2 py-1 font-mono text-xs" key={rc}>
                    {rc}
                  </code>
                ))}
              </div>
            </div>
          )}

          <div className="flex flex-col items-start gap-2 sm:flex-row sm:items-center">
            <TextField
              aria-label={t('security.totp.code')}
              autoComplete="one-time-code"
              className="w-full max-w-[200px]"
              inputMode="numeric"
              onChange={(e) => setCode(e.target.value)}
              placeholder={t('security.totp.codePlaceholder')}
              value={code}
            />
            <ActionButton
              disabled={submitting}
              onClick={handleEnable}
              type="button"
              variant="primary"
            >
              {t(pick(submitting, 'security.totp.verifying', 'security.totp.verifyEnable'))}
            </ActionButton>
          </div>
        </Panel>
      )}

      {enabled && (
        <Panel className="space-y-3">
          <h3 className="text-sm font-medium">{t('security.totp.disableTitle')}</h3>
          <div className="flex flex-col items-start gap-2 sm:flex-row sm:items-center">
            <TextField
              aria-label={t('security.totp.code')}
              autoComplete="one-time-code"
              className="w-full max-w-[200px]"
              inputMode="numeric"
              onChange={(e) => setCode(e.target.value)}
              placeholder={t('security.totp.codePlaceholder')}
              value={code}
            />
            <ActionButton
              disabled={submitting}
              onClick={handleDisable}
              type="button"
              variant="danger"
            >
              {t(pick(submitting, 'security.totp.disabling', 'security.totp.disableTitle'))}
            </ActionButton>
          </div>
        </Panel>
      )}
    </>
  )
}
