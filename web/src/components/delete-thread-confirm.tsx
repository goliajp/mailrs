import { BottomSheet } from '@/components/bottom-sheet'
import { ActionButton } from '@/components/ui/form-controls'
import { useT } from '@/i18n'

/**
 * The question asked before a thread is deleted for good.
 *
 * Deleting moves a thread to the Trash and is not asked; this is the
 * Trash's own delete, which unlinks the maildir files and cannot be
 * undone. `count` is in the question because agreeing to remove forty
 * conversations is a different thing from agreeing to remove one.
 */
export function DeleteThreadConfirm({
  count = 1,
  onCancel,
  onConfirm,
  open,
}: {
  count?: number
  onCancel: () => void
  onConfirm: () => void
  open: boolean
}) {
  const t = useT()
  if (!open) return null
  return (
    <BottomSheet onClose={onCancel} open>
      <h3 className="text-fg text-sm font-semibold">{deleteTitle(count)}</h3>
      <p className="text-fg-muted mt-1.5 text-sm">{t('deleteThread.body')}</p>
      <div className="mt-4 flex justify-end gap-2">
        <ActionButton onClick={onCancel} type="button" variant="outline">
          {t('common.cancel')}
        </ActionButton>
        <ActionButton onClick={onConfirm} type="button" variant="danger">
          {t('action.deleteForever')}
        </ActionButton>
      </div>
    </BottomSheet>
  )
}

/// The question, with the number in it when there is more than one.
function deleteTitle(count: number): string {
  if (count <= 1) return 'Delete this conversation forever?'
  return `Delete ${count} conversations forever?`
}
