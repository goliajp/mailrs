import { useAtomValue } from 'jotai'
import { KeyRound } from 'lucide-react'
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
import { isManagementPage } from '@/lib/management-pages'
import { authAtom } from '@/store/auth'

import { navGroups } from './admin-nav'

export function AdminSidebar() {
  const t = useT()
  const who = useAtomValue(authAtom)
  const { pathname } = useLocation()
  const groups = navGroups
    .map((g) => ({
      ...g,
      items: g.items.filter(
        (i) => (isManagementPage(pathname) && isManagementPage(i.to)) || canOpenAdminPage(who, i.to)
      ),
    }))
    .filter((g) => g.items.length > 0)
  const id = useId()
  const itemCount = groups.reduce((n, g) => n + g.items.length, isManagementPage(pathname) ? 1 : 0)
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
      {isManagementPage(pathname) && (
        <SectionMenuGroup id={id + '-management-session'} label={t('adminLogin.title')}>
          <SectionMenuLink to="/admin/login">
            <SectionMenuItemLabel icon={<KeyRound size={16} />} label={t('adminLogin.logout')} />
          </SectionMenuLink>
        </SectionMenuGroup>
      )}
    </SectionMenu>
  )
}
