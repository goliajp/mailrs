import { Alert, Button } from '@goliapkg/gds'
import { useRef, useState } from 'react'

import { AuthCard } from '@/components/auth/auth-card'
import { AuthField } from '@/components/auth/auth-field'
import { BrandHeader } from '@/components/auth/brand-header'
import { ActionButton } from '@/components/ui/form-controls'
import { type Key, useT } from '@/i18n'
import { wireForgotPassword } from '@/wire/endpoints/auth'

export function ForgotPassword({
  initialAddress,
  onBack,
}: {
  initialAddress: string
  onBack: () => void
}) {
  const t = useT()
  const [forgotAddress, setForgotAddress] = useState(initialAddress)
  const [forgotRecoveryEmail, setForgotRecoveryEmail] = useState('')
  const recoveryRequest = useRef(0)
  const [recoveryStatus, setRecoveryStatus] = useState<'accepted' | 'failed' | 'idle' | 'sending'>(
    'idle'
  )
  const forgotLoading = recoveryStatus === 'sending'
  const clearRecoveryStatus = () => {
    recoveryRequest.current += 1
    setRecoveryStatus('idle')
  }
  const handleForgotPassword = async (e: React.FormEvent) => {
    e.preventDefault()
    const request = ++recoveryRequest.current
    setRecoveryStatus('sending')
    try {
      await wireForgotPassword(forgotAddress, forgotRecoveryEmail)
      if (request === recoveryRequest.current) setRecoveryStatus('accepted')
    } catch {
      if (request === recoveryRequest.current) setRecoveryStatus('failed')
    }
  }

  return (
    <AuthCard onSubmit={handleForgotPassword}>
      <BrandHeader subtitle={t('login.resetTitle')} />

      {(recoveryStatus === 'accepted' || recoveryStatus === 'failed') && (
        <Alert
          role={recoveryStatus === 'failed' ? 'alert' : 'status'}
          variant={recoveryStatus === 'failed' ? 'danger' : 'success'}
        >
          {t(recoveryStatus === 'failed' ? 'login.resetRequestFailed' : 'login.resetLinkSent')}
        </Alert>
      )}

      <AuthField
        autoComplete="section-account email"
        autoFocus={!forgotAddress}
        id="forgot-email"
        label={t('login.accountEmail')}
        onChange={(value) => {
          clearRecoveryStatus()
          setForgotAddress(value)
        }}
        placeholder="you@example.com"
        required
        type="email"
        value={forgotAddress}
      />

      <AuthField
        autoComplete="section-recovery email"
        autoFocus={!!forgotAddress}
        helperText={t('login.recoveryHelp')}
        id="forgot-recovery"
        label={t('login.recoveryEmail')}
        onChange={(value) => {
          clearRecoveryStatus()
          setForgotRecoveryEmail(value)
        }}
        placeholder={t('login.recoveryPlaceholder')}
        required
        type="email"
        value={forgotRecoveryEmail}
      />

      <Button
        disabled={forgotLoading || !forgotAddress || !forgotRecoveryEmail}
        fullWidth
        loading={forgotLoading}
        type="submit"
        variant="primary"
      >
        {t(resetButtonLabel(forgotLoading))}
      </Button>

      <div className="text-center">
        <ActionButton className="text-sm" onClick={onBack} type="button" variant="link">
          {t('login.backToLogin')}
        </ActionButton>
      </div>
    </AuthCard>
  )
}

function resetButtonLabel(sending: boolean): Key {
  if (sending) return 'compose.sending'
  return 'login.sendResetLink'
}
