import { toast } from '@goliapkg/gds'
import { useRef, useState } from 'react'

import { ActionButton, FilePickerInput } from '@/components/ui/form-controls'
import { Panel } from '@/components/ui/panel'
import { useT } from '@/i18n'
import { errorText } from '@/lib/error-text'
import { invalidateMail } from '@/lib/mail-cache'
import { wireImportMbox } from '@/wire/endpoints/mail-import'
import { type WireMailImportReport } from '@/wire/schemas/mail-import'

/** Upload an mbox (a Gmail Takeout, another client's export, or ours). */
export function MboxImportCard() {
  const t = useT()
  const input = useRef<HTMLInputElement>(null)
  const [busy, setBusy] = useState(false)
  const [report, setReport] = useState<null | WireMailImportReport>(null)

  const upload = async (file: File) => {
    setBusy(true)
    setReport(null)
    try {
      const r = await wireImportMbox(file)
      setReport(r)
      invalidateMail()
    } catch (e) {
      toast.error(errorText(e, t('settings.account.importUploadFailed')))
    } finally {
      setBusy(false)
      if (input.current) input.current.value = ''
    }
  }

  return (
    <Panel>
      <h3 className="mb-2 text-sm font-medium">{t('settings.account.import')}</h3>
      <p className="text-fg-muted mb-3 text-xs">{t('settings.account.importHelp')}</p>
      <FilePickerInput
        accept=".mbox,application/mbox,text/plain"
        aria-label={t('settings.account.importFile')}

        onChange={(e) => {
          const file = e.target.files?.[0]
          if (file) void upload(file)
        }}
        ref={input}
      />
      <ActionButton disabled={busy} onClick={() => input.current?.click()} variant="primary">
        {t(buttonLabel(busy))}
      </ActionButton>
      {report && <ImportReport report={report} />}
    </Panel>
  )
}

function buttonLabel(busy: boolean) {
  if (busy) return 'settings.account.importing' as const
  return 'settings.account.importMbox' as const
}

function ImportReport({ report }: { report: WireMailImportReport }) {
  const t = useT()
  return (
    <div className="text-fg-secondary mt-3 space-y-1 text-xs" role="status">
      <p>
        {t('settings.account.importDone', {
          archived: report.archived,
          imported: report.imported,
          sent: report.sent,
        })}
      </p>
      <p>
        {t('settings.account.importSkipped', {
          duplicate: report.skipped_duplicate,
          junk: report.skipped_junk_or_trash,
        })}
      </p>
      {report.held > 0 && <p>{t('settings.account.importHeld', { held: report.held })}</p>}
      {report.too_large + report.failed > 0 && (
        <p className="text-red-400">
          {t('settings.account.importFailed', {
            failed: report.failed,
            tooLarge: report.too_large,
          })}
        </p>
      )}
      {report.over_quota && <p className="text-red-400">{t('settings.account.importOverQuota')}</p>}
      {!report.complete && <p className="text-red-400">{t('settings.account.importIncomplete')}</p>}
    </div>
  )
}
