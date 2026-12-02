import { MobileModal } from '@/components/mobile-modal'
import { ActionButton } from '@/components/ui/form-controls'
import { useT } from '@/i18n'

type PreviewDialogProps = {
  html: string
  onClose: () => void
  onSend: () => void
  sendDisabled: boolean
}

export function PreviewDialog({ html, onClose, onSend, sendDisabled }: PreviewDialogProps) {
  const t = useT()
  return (
    <MobileModal ariaLabel={t('compose.previewHeading')} className="p-4" onClose={onClose} open>
      <div
        className="border-border bg-bg flex max-h-[85vh] w-full max-w-3xl flex-col rounded-lg border shadow-xl"
        onClick={(e) => e.stopPropagation()}
      >
        <div className="border-border flex items-center justify-between border-b px-4 py-2">
          <div className="text-fg text-sm font-medium">{t('compose.previewHeading')}</div>
          <ActionButton className="text-xs" onClick={onClose} type="button" variant="mutedLink">
            {t('common.close')}
          </ActionButton>
        </div>
        {html ? (
          <iframe
            className="min-h-[60vh] w-full flex-1 border-0 bg-white"
            sandbox=""
            srcDoc={html}
            title={t('compose.previewFrame')}
          />
        ) : (
          <p className="text-fg-muted flex min-h-[240px] items-center justify-center text-sm">
            {t('composer.nothingToPreview')}
          </p>
        )}
        <div className="border-border flex items-center justify-end gap-2 border-t px-4 py-2">
          <ActionButton density="compact" onClick={onClose} type="button" variant="outline">
            {t('compose.backToEdit')}
          </ActionButton>
          <ActionButton disabled={sendDisabled} onClick={onSend} type="button" variant="primary">
            {t('compose.send')}
          </ActionButton>
        </div>
      </div>
    </MobileModal>
  )
}
