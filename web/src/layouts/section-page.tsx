import type { ReactNode } from 'react'

import { useId } from 'react'

import { SectionHeader } from '@/components/ui/section-header'
import { useT } from '@/i18n'
import { cn } from '@/lib/cn'

type SectionPageProps = {
  actions?: ReactNode
  children: ReactNode
  fill?: boolean
  subtitle?: string
  title: string
}

export function SectionPage({ actions, children, fill, subtitle, title }: SectionPageProps) {
  const titleId = useId()
  return (
    <main
      aria-labelledby={titleId}
      className={cn(
        '@container w-full min-w-0 px-4 py-5 md:p-6 xl:p-8',
        fill && 'flex h-full min-h-[26rem] flex-col'
      )}
      role="region"
    >
      <SectionHeader actions={actions} id={titleId} subtitle={subtitle} title={title} />
      <div className={cn('min-w-0 space-y-4', fill && 'flex min-h-0 flex-1 flex-col')}>
        {children}
      </div>
    </main>
  )
}

export function SectionPageLoading({ title }: { title: string }) {
  const t = useT()
  return (
    <SectionPage title={title}>
      <div aria-busy="true" className="text-fg-muted text-sm" role="status">
        {t('common.loading')}
      </div>
    </SectionPage>
  )
}
