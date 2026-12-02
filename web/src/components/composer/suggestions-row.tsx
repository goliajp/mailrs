import { ActionButton } from '@/components/ui/form-controls'
import { useT } from '@/i18n'
type SuggestionsRowProps = {
  onApply: (suggestion: string) => void
  onDismiss: () => void
  suggestions: string[]
}

export function SuggestionsRow({ onApply, onDismiss, suggestions }: SuggestionsRowProps) {
  const t = useT()
  if (suggestions.length === 0) return null
  return (
    <div className="border-border flex shrink-0 flex-wrap gap-1.5 border-b px-4 py-2">
      {suggestions.map((s, i) => (
        <ActionButton
          className="block max-w-xs truncate"
          density="compact"
          key={i}
          onClick={() => onApply(s)}
          title={s}
          type="button"
          variant="outline"
        >
          {s}
        </ActionButton>
      ))}
      <ActionButton density="compact" onClick={onDismiss} type="button" variant="secondary">
        {t('compose.dismiss')}
      </ActionButton>
    </div>
  )
}
