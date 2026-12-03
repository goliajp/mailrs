import { toast } from '@goliapkg/gds'
import { useQuery } from '@tanstack/react-query'
import { useAtomValue } from 'jotai'
import { useState } from 'react'

import { ActionButton, ActionLink, TextField } from '@/components/ui/form-controls'
import { Panel } from '@/components/ui/panel'
import { useSignOut } from '@/hooks/use-sign-out'
import { type Key, useT } from '@/i18n'
import { SectionPage } from '@/layouts/section-page'
import { ensureConfirmed } from '@/lib/ensure-confirmed'
import { errorText } from '@/lib/error-text'
import { queryClient } from '@/lib/query-client'
import { settingsKeys } from '@/lib/query-keys'
import { authAtom } from '@/store/auth'
import {
  wireChangePassword,
  wireGetRecoveryEmail,
  wireSetRecoveryEmail,
} from '@/wire/endpoints/auth'
import { consoleUrlSchema } from '@/wire/schemas/auth'

import { ConfirmDialog, Field } from './_shared'
import { RevokeAllAppPasswords } from './app-passwords-card'
import { ImapImportCard } from './imap-import-card'
import { MboxImportCard } from './mbox-import-card'

export function AccountSection() {
  const t = useT()
  const auth = useAtomValue(authAtom)
  const consoleUrl = consoleUrlSchema.parse(auth?.management_console_url)
  const [pw, setPw] = useState({ confirm: '', current: '', next: '' })
  const [saving, setSaving] = useState(false)
  const [editedRecovery, setEditedRecovery] = useState<string>()
  const [savingRecovery, setSavingRecovery] = useState(false)
  const [showLogoutConfirm, setShowLogoutConfirm] = useState(false)

  const recoveryQuery = useQuery({
    queryFn: wireGetRecoveryEmail,
    queryKey: settingsKeys.recoveryEmail(),
  })
  const recoveryEmail = editedRecovery ?? recoveryQuery.data?.recovery_email ?? ''

  const handleRecoveryEmailSave = async () => {
    setSavingRecovery(true)
    try {
      await wireSetRecoveryEmail(recoveryEmail)
      queryClient.setQueryData(settingsKeys.recoveryEmail(), { recovery_email: recoveryEmail })
      setEditedRecovery(undefined)
      toast.success(t('settings.account.recoveryUpdated'))
      void queryClient.invalidateQueries({ queryKey: settingsKeys.recoveryEmail() })
    } catch (e) {
      toast.error(errorText(e, t('settings.account.recoveryFailed')))
    } finally {
      setSavingRecovery(false)
    }
  }

  const handlePasswordChange = async () => {
    if (!pw.current || !pw.next) return
    if (pw.next !== pw.confirm) {
      toast.error(t('settings.account.mismatch'))
      return
    }
    if (Array.from(pw.next).length < 12) {
      toast.error(t('reset.tooShort'))
      return
    }
    setSaving(true)
    try {
      await wireChangePassword(pw.current, pw.next)
      toast.success(t('settings.account.passwordUpdated'))
      setPw({ confirm: '', current: '', next: '' })
    } catch (e) {
      toast.error(errorText(e, t('settings.account.passwordFailed')))
    } finally {
      setSaving(false)
    }
  }

  const doLogout = useSignOut()

  // the export is a download, which never passes through `http`, so the
  // confirmation it needs is asked for first; an attachment leaves the page
  // where it is, and a new tab opened after the await would be blocked
  const exportMailbox = async () => {
    if (await ensureConfirmed()) window.location.assign('/api/mail/export')
  }

  return (
    <SectionPage
      actions={consoleUrl && <ActionLink href={consoleUrl}>{t('adminLogin.title')}</ActionLink>}
      title={t('settings.cat.account')}
    >
      <Panel>
        <div className="space-y-3">
          <Field label={t('login.email')}>
            <span className="text-fg-secondary text-sm">{auth?.address ?? '-'}</span>
          </Field>
          <Field label={t('settings.account.displayName')}>
            <span className="text-fg-secondary text-sm">{auth?.display_name || '-'}</span>
          </Field>
          <Field label={t('settings.account.permissions')}>
            <span className="text-fg-secondary text-sm break-all">
              {auth?.permissions?.join(', ') || '-'}
            </span>
          </Field>
          <Field label={t('settings.account.domains')}>
            <span className="text-fg-secondary text-sm break-all">
              {auth?.accessible_domains?.join(', ') || '-'}
            </span>
          </Field>
        </div>
      </Panel>

      <Panel>
        <h3 className="mb-3 text-sm font-medium">{t('login.recoveryEmail')}</h3>
        <p className="text-fg-muted mb-2 text-xs">{t('settings.account.recoveryHelp')}</p>
        {recoveryQuery.isError && (
          <div className="mb-2 flex items-center gap-2 text-sm">
            <span role="alert">{t('settings.account.recoveryLoadFailed')}</span>
            <ActionButton
              disabled={recoveryQuery.isFetching}
              onClick={() => void recoveryQuery.refetch()}
              variant="secondary"
            >
              {t('common.retry')}
            </ActionButton>
          </div>
        )}
        <div className="flex gap-2">
          <TextField
            aria-label={t('login.recoveryEmail')}
            className="w-full flex-1"
            disabled={!recoveryQuery.isSuccess || savingRecovery}
            onChange={(e) => setEditedRecovery(e.target.value)}
            placeholder={
              recoveryQuery.isError ? '' : t(recoveryPlaceholder(recoveryQuery.isSuccess))
            }
            type="email"
            value={recoveryEmail}
          />
          <ActionButton
            disabled={savingRecovery || !recoveryQuery.isSuccess}
            onClick={handleRecoveryEmailSave}
            variant="primary"
          >
            {t(saveLabel(savingRecovery, 'settings.save'))}
          </ActionButton>
        </div>
      </Panel>

      <Panel>
        <h3 className="mb-3 text-sm font-medium">{t('settings.account.changePassword')}</h3>
        <div className="space-y-2">
          <div>
            <label
              className="text-fg-secondary mb-1 block text-xs font-medium"
              htmlFor="settings-current-pw"
            >
              {t('settings.account.currentPassword')}
            </label>
            <TextField
              autoComplete="current-password"
              className="w-full"
              id="settings-current-pw"
              onChange={(e) => setPw({ ...pw, current: e.target.value })}
              placeholder={t('settings.account.currentPassword')}
              type="password"
              value={pw.current}
            />
          </div>
          <div>
            <label
              className="text-fg-secondary mb-1 block text-xs font-medium"
              htmlFor="settings-new-pw"
            >
              {t('reset.newPassword')}
            </label>
            <TextField
              autoComplete="new-password"
              className="w-full"
              id="settings-new-pw"
              onChange={(e) => setPw({ ...pw, next: e.target.value })}
              placeholder={t('reset.newPassword')}
              type="password"
              value={pw.next}
            />
          </div>
          <div>
            <label
              className="text-fg-secondary mb-1 block text-xs font-medium"
              htmlFor="settings-confirm-pw"
            >
              {t('settings.account.confirmNew')}
            </label>
            <TextField
              autoComplete="new-password"
              className="w-full"
              id="settings-confirm-pw"
              onChange={(e) => setPw({ ...pw, confirm: e.target.value })}
              placeholder={t('settings.account.confirmNew')}
              type="password"
              value={pw.confirm}
            />
          </div>
          <ActionButton disabled={saving} onClick={handlePasswordChange} variant="primary">
            {t(saveLabel(saving, 'settings.account.updatePassword'))}
          </ActionButton>
          <RevokeAllAppPasswords />
        </div>
      </Panel>

      <Panel>
        <h3 className="mb-2 text-sm font-medium">{t('settings.account.export')}</h3>
        <p className="text-fg-muted mb-3 text-xs">{t('settings.account.exportHelp')}</p>
        <ActionButton onClick={() => void exportMailbox()} variant="primary">
          {t('settings.account.exportMbox')}
        </ActionButton>
      </Panel>

      <MboxImportCard />

      <ImapImportCard />

      <div className="border-border border-t pt-4">
        <ActionButton onClick={() => setShowLogoutConfirm(true)} variant="danger">
          {t('settings.account.signOut')}
        </ActionButton>
        {auth?.address && (
          <p className="text-fg-muted mt-2 text-xs">
            {t('settings.account.signedInAs', { address: auth.address })}
          </p>
        )}
      </div>

      {showLogoutConfirm && (
        <ConfirmDialog
          message={t('settings.account.signOutConfirm')}
          onCancel={() => setShowLogoutConfirm(false)}
          onConfirm={doLogout}
        />
      )}
    </SectionPage>
  )
}

function recoveryPlaceholder(loaded: boolean): Key {
  if (loaded) return 'settings.account.notConfigured'
  return 'settings.loadingDots'
}

function saveLabel(saving: boolean, idle: Key): Key {
  if (saving) return 'settings.saving'
  return idle
}
