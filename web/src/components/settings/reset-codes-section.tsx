import { useState } from 'react'

import { ResetCodePanel } from '@/components/reset-code-panel'
import { ActionButton, TextField } from '@/components/ui/form-controls'
import { Panel } from '@/components/ui/panel'
import { SectionHeader } from '@/components/ui/section-header'
import { useT } from '@/i18n'

/**
 * Handing out reset codes: for the accounts whose password an
 * administrator cleared.
 */
export function ResetCodesSection() {
  const t = useT()
  const [draft, setDraft] = useState('')
  const [address, setAddress] = useState('')

  const lookUp = (e: React.FormEvent) => {
    e.preventDefault()
    setAddress(draft.trim().toLowerCase())
  }

  return (
    <div className="space-y-4">
      <SectionHeader
        subtitle={t('settings.resetCodes.help')}
        title={t('settings.cat.reset-codes')}
      />

      <form className="flex gap-2" onSubmit={lookUp}>
        <TextField
          aria-label={t('settings.resetCodes.account')}
          className="w-full"
          onChange={(e) => setDraft(e.target.value)}
          placeholder="user@example.com"
          type="email"
          value={draft}
        />
        <ActionButton
          className="shrink-0 whitespace-nowrap"
          disabled={!draft.trim()}
          type="submit"
          variant="secondary"
        >
          {t('settings.resetCodes.lookUp')}
        </ActionButton>
      </form>

      {address !== '' && (
        <Panel>
          <p className="mb-2 text-sm font-medium break-all">{address}</p>
          {/* keyed: a code issued for one account is not shown under another */}
          <ResetCodePanel address={address} key={address} />
        </Panel>
      )}
    </div>
  )
}
