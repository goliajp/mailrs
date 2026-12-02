import { ActionButton } from '@/components/ui/form-controls'
/** The way back up one level of the mail audit; the level lives in the URL. */
export function BackButton({ label, onBack }: { label: string; onBack: () => void }) {
  return (
    <ActionButton onClick={onBack} type="button" variant="secondary">
      {label}
    </ActionButton>
  )
}
