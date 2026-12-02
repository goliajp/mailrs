import { useAtomValue, useSetAtom } from 'jotai'

import { LabelDot } from '@/components/label-chip'
import { ActionButton } from '@/components/ui/form-controls'
import { useLabels } from '@/hooks/use-labels'
import { useT } from '@/i18n'
import { activeLabelAtom, activeListAtom, selectLabelAtom } from '@/store/ui'

/** The user's labels under the tabs; each opens that label's conversations. */
export function LabelBar() {
  const t = useT()
  const { data } = useLabels()
  const activeList = useAtomValue(activeListAtom)
  const activeLabel = useAtomValue(activeLabelAtom)
  const select = useSetAtom(selectLabelAtom)
  if (!data || data.length === 0) return null
  return (
    <div
      aria-label={t('labels.title')}
      className="border-border folders:hidden flex gap-1 overflow-x-auto border-b px-3 py-1.5 text-xs pointer-coarse:py-0"
      role="toolbar"
    >
      {data.map((l) => (
        <ActionButton
          aria-pressed={activeList === 'label' && activeLabel === l.id}
          density="compact"
          key={l.id}
          onClick={() => select(l.id)}
          type="button"
          variant="tab"
        >
          <LabelDot color={l.color} />
          <span className="max-w-32 truncate">{l.name}</span>
        </ActionButton>
      ))}
    </div>
  )
}
