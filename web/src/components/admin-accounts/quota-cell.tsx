import { useT } from '@/i18n'

import { quotaLabel } from './quota-label'

export function QuotaCell({ bytes }: { bytes: null | number | undefined }) {
  const t = useT()
  return (
    <span className="text-fg-secondary text-xs">{quotaLabel(bytes, t('admin.unlimited'))}</span>
  )
}
