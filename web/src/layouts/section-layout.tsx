import type { ComponentProps, ReactNode } from 'react'

export function SectionContent(props: Omit<ComponentProps<'div'>, 'className'>) {
  return (
    <div className="min-h-0 min-w-0 flex-1 [scrollbar-gutter:stable] overflow-y-auto" {...props} />
  )
}

export function SectionLayout({ children, title }: { children: ReactNode; title: string }) {
  return (
    <div className="flex h-full min-h-0 flex-1 flex-col overflow-hidden">
      <header className="border-border flex h-14 shrink-0 items-center border-b px-4 md:px-7">
        <h1 className="text-lg font-semibold">{title}</h1>
      </header>
      <div className="flex min-h-0 flex-1 flex-col md:flex-row">{children}</div>
    </div>
  )
}
