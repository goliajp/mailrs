import type { ComponentProps, ReactNode } from 'react'

import { NavLink } from 'react-router'

export function SectionMenu(props: Omit<ComponentProps<'nav'>, 'className'>) {
  return <nav className="section-menu" {...props} />
}

export function SectionMenuGroup({
  children,
  id,
  label,
  orientation,
}: {
  children: React.ReactNode
  id: string
  label: string
  orientation?: 'horizontal' | 'vertical'
}) {
  return (
    <div className="flex shrink-0 md:mb-4 md:flex-col">
      <p className="section-menu-label hidden md:block" id={id}>
        {label}
      </p>
      <div
        aria-labelledby={id}
        aria-orientation={orientation}
        className="flex md:flex-col"
        role={orientation ? 'tablist' : 'group'}
      >
        {children}
      </div>
    </div>
  )
}

export function SectionMenuItemLabel({ icon, label }: { icon: ReactNode; label: string }) {
  return (
    <>
      <span aria-hidden className="flex size-4 shrink-0 items-center justify-center">
        {icon}
      </span>
      <span>{label}</span>
    </>
  )
}

export function SectionMenuLink(props: ComponentProps<typeof NavLink>) {
  return <NavLink className="section-menu-item" {...props} />
}

export function SectionMenuTab(props: ComponentProps<'button'>) {
  return <button className="section-menu-item" {...props} />
}
