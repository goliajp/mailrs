import { useT } from '@/i18n'
import { activeLabel, stateDotClass } from '@/lib/status-label'

export function AccountStatus({ active }: { active: boolean }) {
  const t = useT()
  return (
    <span className="text-fg-secondary inline-flex items-center gap-1.5 text-xs whitespace-nowrap">
      <span aria-hidden className={stateDotClass(active, 'bg-border')} />
      {t(activeLabel(active))}
    </span>
  )
}
