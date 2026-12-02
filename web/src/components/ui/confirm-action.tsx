import { MobileModal } from '@/components/mobile-modal'
import { ActionButton } from '@/components/ui/form-controls'
import { useT } from '@/i18n'

/**
 * A confirmation that says what will happen. The confirm button carries
 * the action's own verb ("Delete domain"), never a bare "Confirm".
 */
export function ConfirmAction({
  confirmLabel,
  consequence,
  onCancel,
  onConfirm,
  pending,
  title,
}: {
  confirmLabel: string
  /** what is lost or changed, in one or two sentences */
  consequence?: string
  onCancel: () => void
  onConfirm: () => void
  pending?: boolean
  title: string
}) {
  const t = useT()
  return (
    <MobileModal ariaLabel={title} onClose={onCancel} open role="alertdialog">
      <div className="bg-surface mx-4 max-h-full w-full max-w-sm overflow-y-auto rounded-lg p-6 shadow-lg">
        <h3 className="text-fg text-sm font-medium">{title}</h3>
        {consequence && <p className="text-fg-secondary mt-2 text-sm">{consequence}</p>}
        <div className="mt-5 flex justify-end gap-2">
          <ActionButton onClick={onCancel} type="button" variant="secondary">
            {t('common.cancel')}
          </ActionButton>
          <ActionButton disabled={pending} onClick={onConfirm} type="button" variant="danger">
            {confirmLabel}
          </ActionButton>
        </div>
      </div>
    </MobileModal>
  )
}
