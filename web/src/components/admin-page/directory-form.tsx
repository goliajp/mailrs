import type { ComponentProps, ReactNode } from 'react'

import { Panel } from '@/components/ui/panel'

export function DirectoryField({ children, label }: { children: ReactNode; label: string }) {
  return (
    <label className="text-fg-secondary grid min-w-0 gap-1 text-sm">
      {label}
      {children}
    </label>
  )
}

export function DirectoryFields({ children }: { children: ReactNode }) {
  return <div className="grid gap-3 sm:grid-cols-2">{children}</div>
}

export function DirectoryForm({
  children,
  onSubmit,
}: Pick<ComponentProps<'form'>, 'children' | 'onSubmit'>) {
  return (
    <Panel as="form" className="mb-4 space-y-3" onSubmit={onSubmit}>
      {children}
    </Panel>
  )
}
