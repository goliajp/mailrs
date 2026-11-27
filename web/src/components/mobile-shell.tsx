import { useAtomValue } from 'jotai'
import { CalendarDays, Home, Inbox, Server, Settings } from 'lucide-react'
import { Link, useLocation } from 'react-router'

import { useCurrentUnreadCount } from '@/hooks/use-current-mail-filters'
import { useVisualViewport } from '@/hooks/use-visual-viewport'
import { useT } from '@/i18n'
import { showsAdmin } from '@/lib/admin-access'
import { authAtom } from '@/store/auth'

/**
 * Independent mobile app shell — no AppShell/Pane dependency.
 *
 * The height is the visual viewport while a keyboard is up, and `100dvh`
 * otherwise. Not a refinement: iOS Safari does not shrink the layout
 * viewport for the keyboard — `100dvh` stays the full screen and the
 * keyboard is drawn over the bottom of it. Everything anchored to the
 * bottom of this column goes under it, and `html, body, #root` are
 * `overflow: hidden` on phones, so there is nothing to scroll to reach
 * them again. On the reply screen that is the Send button.
 *
 * Here rather than on the reply screen because this is the element that
 * claims the height; fixing it here fixes composing, replying and
 * searching at once. `MobileModal` has done the same thing with the same
 * hook since it was written — this shell just never asked.
 */
export function MobileShell({ children }: { children: React.ReactNode }) {
  const { isKeyboardOpen, viewportHeight } = useVisualViewport()
  return (
    <div
      className="flex flex-col"
      style={{ height: isKeyboardOpen ? `${viewportHeight}px` : '100dvh' }}
    >
      <main className="min-h-0 flex-1 overflow-hidden">{children}</main>
      <MobileNav />
    </div>
  )
}

const NAV_ITEMS = [
  { adminOnly: false, href: '/', icon: Home, label: 'nav.home' },
  { adminOnly: false, href: '/mail', icon: Inbox, label: 'nav.mail' },
  { adminOnly: false, href: '/calendar', icon: CalendarDays, label: 'nav.calendar' },
  { adminOnly: true, href: '/admin', icon: Server, label: 'nav.admin' },
  { adminOnly: false, href: '/settings', icon: Settings, label: 'nav.settings' },
] as const

function MobileNav() {
  const t = useT()
  const { pathname } = useLocation()
  const unreadCount = useCurrentUnreadCount()
  const admin = showsAdmin(useAtomValue(authAtom))
  const items = NAV_ITEMS.filter((item) => admin || !item.adminOnly)

  const activeSection =
    pathname === '/protocol'
      ? '/admin'
      : (NAV_ITEMS.find((item) => item.href !== '/' && pathname.startsWith(item.href))?.href ?? '/')

  return (
    <nav
      className="border-border bg-surface flex shrink-0 items-stretch border-t"
      style={{ paddingBottom: 'var(--safe-area-bottom)' }}
    >
      {items.map((item) => {
        const active = activeSection === item.href
        return (
          <Link
            aria-current={active ? 'page' : undefined}
            className={`text-mini relative flex flex-1 flex-col items-center gap-0.5 py-2 transition-colors ${
              active ? 'text-accent' : 'text-fg-muted'
            }`}
            key={item.href}
            to={item.href}
          >
            <item.icon className="h-5 w-5" />
            <span>{t(item.label)}</span>
            {item.href === '/mail' && unreadCount > 0 && (
              <span className="bg-danger text-tiny absolute top-1 left-1/2 ml-2 grid h-4 min-w-4 place-items-center rounded-full px-0.5 leading-none font-bold text-white">
                {unreadCount > 99 ? '99+' : unreadCount}
              </span>
            )}
          </Link>
        )
      })}
    </nav>
  )
}
