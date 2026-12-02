import { useId } from 'react'

import { SectionHeader } from '@/components/ui/section-header'

type AdminPageShellProps = {
  actions?: React.ReactNode
  children: React.ReactNode
  subtitle?: string
  title: string
}

export function AdminPageShell({ actions, children, subtitle, title }: AdminPageShellProps) {
  const titleId = useId()
  return (
    <main
      aria-labelledby={titleId}
      className="@container w-full min-w-0 px-4 py-5 md:px-6 md:py-6"
      role="region"
    >
      <SectionHeader actions={actions} id={titleId} subtitle={subtitle} title={title} />
      {children}
    </main>
  )
}
