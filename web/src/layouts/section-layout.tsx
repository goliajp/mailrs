import type { ComponentProps, ReactNode } from 'react'

import { cn } from '@/lib/cn'

export function SectionContent({
  padded = false,
  ...props
}: Omit<ComponentProps<'div'>, 'className'> & { padded?: boolean }) {
  return (
    <div
      className={cn(
        'min-h-0 min-w-0 flex-1 [scrollbar-gutter:stable] overflow-y-auto',
        padded && 'px-4 py-5 md:p-6'
      )}
      {...props}
    />
  )
}

export function SectionLayout({ children }: { children: ReactNode }) {
  return (
    <div className="flex h-full min-h-0 flex-1 flex-col overflow-hidden md:flex-row">
      {children}
    </div>
  )
}
