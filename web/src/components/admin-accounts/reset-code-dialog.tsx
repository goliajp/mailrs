import { useAtomValue } from 'jotai'
import { useState } from 'react'

import { MobileModal } from '@/components/mobile-modal'
import { ResetCodePanel } from '@/components/reset-code-panel'
import { ActionButton } from '@/components/ui/form-controls'
import { useT } from '@/i18n'
import { authAtom } from '@/store/auth'

/**
 * The way to a reset code from where an administrator meets a cleared
 * account. Shown to issuers only: the server refuses anyone else.
 */
export function ResetCodeButton({ address }: { address: string }) {
  const t = useT()
  const issuer = useAtomValue(authAtom)?.is_reset_issuer === true
  const [open, setOpen] = useState(false)
  if (!issuer) return null
  return (
    <>
      <ActionButton density="compact" onClick={() => setOpen(true)} type="button" variant="link">
        {t('settings.resetCodes.issue')}
      </ActionButton>
      {open && <ResetCodeDialog address={address} onClose={() => setOpen(false)} />}
    </>
  )
}

/** A reset code for an account whose password was cleared. */
export function ResetCodeDialog({ address, onClose }: { address: string; onClose: () => void }) {
  const t = useT()
  return (
    <MobileModal onClose={onClose} open>
      <div className="bg-surface flex w-full max-w-lg flex-col gap-4 rounded-lg p-6 shadow-lg">
        <h2 className="text-base font-semibold break-all">
          {t('admin.resetCode.title', { address })}
        </h2>
        <p className="text-fg-secondary text-sm">{t('settings.resetCodes.help')}</p>
        <ResetCodePanel address={address} />
        <div className="flex justify-end">
          <ActionButton onClick={onClose} type="button" variant="secondary">
            {t('common.close')}
          </ActionButton>
        </div>
      </div>
    </MobileModal>
  )
}
