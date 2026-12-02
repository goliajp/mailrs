import { useAtomValue } from 'jotai'
import { useId } from 'react'
import { useLocation } from 'react-router'

import {
  SectionMenu,
  SectionMenuGroup,
  SectionMenuItemLabel,
  SectionMenuLink,
} from '@/components/ui/section-menu'
import { useActiveMenuItem } from '@/hooks/use-active-menu-item'
import { useT } from '@/i18n'
import { canOpenAdminPage } from '@/lib/admin-access'
import { authAtom } from '@/store/auth'

import { navGroups } from './admin-nav'

export function AdminSidebar() {
  const t = useT()
  const who = useAtomValue(authAtom)
  const groups = navGroups
    .map((g) => ({ ...g, items: g.items.filter((i) => canOpenAdminPage(who, i.to)) }))
    .filter((g) => g.items.length > 0)
  const { pathname } = useLocation()
  const id = useId()
  const itemCount = groups.reduce((n, g) => n + g.items.length, 0)
  const nav = useActiveMenuItem(pathname, itemCount)
  return (
    <SectionMenu aria-label={t('nav.admin')} ref={nav}>
      {groups.map((group) => (
        <SectionMenuGroup id={id + group.label} key={group.label} label={t(group.label)}>
          {group.items.map((item) => (
            <SectionMenuLink key={item.to} to={item.to}>
              <SectionMenuItemLabel icon={item.icon} label={t(item.label)} />
            </SectionMenuLink>
          ))}
        </SectionMenuGroup>
      ))}
    </SectionMenu>
  )
}
