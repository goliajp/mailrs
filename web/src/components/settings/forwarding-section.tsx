import { useT } from '@/i18n'
import { SectionPage } from '@/layouts/section-page'

import { ForwardingCard } from './forwarding-card'
import { VacationCard } from './vacation-card'

/** Forwarding and the vacation reply: both act on mail as it arrives. */
export function ForwardingSection() {
  const t = useT()
  return (
    <SectionPage title={t('settings.forwarding.title')}>
      <ForwardingCard />
      <VacationCard />
    </SectionPage>
  )
}
