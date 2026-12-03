import { AppShell, themeAtom, themePresets, useResolvedMode, useThemeEffect } from '@goliapkg/gds'
import { QueryClient, QueryClientProvider } from '@tanstack/react-query'
import { useAtomValue, useSetAtom } from 'jotai'
import { getDefaultStore } from 'jotai'
import { lazy, Suspense, useCallback, useEffect, useLayoutEffect, useState } from 'react'
import {
  createBrowserRouter,
  Outlet,
  redirect,
  RouterProvider,
  useLoaderData,
  useLocation,
  useMatch,
  useNavigate,
  useRevalidator,
} from 'react-router'

import { AccountDraftProvider } from '@/components/admin-accounts/account-draft-provider'
import { AppSidebar } from '@/components/app-sidebar'
import { CommandPalette } from '@/components/command-palette'
import { FloatingComposers } from '@/components/composer/floating-composers'
import { ConfirmPasswordHost } from '@/components/confirm-password-dialog'
import { DashboardShellSkeleton } from '@/components/dashboard-skeleton'
import { ShortcutsHost } from '@/components/keyboard-shortcuts-dialog'
import { LiveAnnouncer } from '@/components/live-announcer'
import { LoadingFallback } from '@/components/loading-fallback'
import { MobileShell } from '@/components/mobile-shell'
import { PageComposerHost } from '@/components/new-conversation/page-composer-host'
import { RequireAuth } from '@/components/require-auth'
import { RouteErrorFallback } from '@/components/route-error-fallback'
import { type StatusBarHealth, StatusBarView } from '@/components/status-bar'
import { sectionForPath } from '@/components/status-bar-model'
import { Notifications } from '@/components/ui/notifications'
import { useCurrentUnreadCount } from '@/hooks/use-current-mail-filters'
import { useIsMobile } from '@/hooks/use-is-mobile'
import { useMailEvents } from '@/hooks/use-mail-events'
import { useReloadOnNewBuild } from '@/hooks/use-reload-on-new-build'
import { syncDocumentLang, useT } from '@/i18n'
import { PagePane } from '@/layouts/page-pane'
import { http } from '@/lib/http'
import {
  bindManagementSession,
  isDelegatedManagementPage,
  managementLoginFor,
  managementPages,
  ManagementRoleContext,
  managementSessionAccess,
} from '@/lib/management-pages'
import { dashboardLoader, mailListLoader } from '@/lib/route-loaders'
import { Login } from '@/pages/login'
import { ResetPassword } from '@/pages/reset-password'
import { authAtom } from '@/store/auth'
import { connectionStatusAtom, openThreadAtom } from '@/store/ui'

const Admin = lazy(() => import('@/pages/admin').then((m) => ({ default: m.Admin })))
const Calendar = lazy(() => import('@/pages/calendar').then((m) => ({ default: m.Calendar })))
const Chat = lazy(() => import('@/pages/chat').then((m) => ({ default: m.Chat })))
const MockMail = lazy(() => import('@/pages/mock').then((m) => ({ default: m.MockMail })))
const Dashboard = lazy(() => import('@/pages/dashboard').then((m) => ({ default: m.Dashboard })))
const Settings = lazy(() => import('@/pages/settings').then((m) => ({ default: m.Settings })))

// The preset's muted text and accent fall short of 4.5:1 (WCAG AA): muted
// #71717a on #f4f4f5 is 4.39, white on accent #3b7ddd is 4.06, accent text
// on its own 10% tint (badges, the active item) is 3.6, and dark muted on
// #18181b is 3.67. Each is moved only as far as it takes; hover stays the
// darker of the pair.
const CONTRAST_LIGHT = {
  '--gds-accent': '#336cbf',
  '--gds-accent-hover': '#2a5a9e',
  // dividers inside a white pane: zinc-200 on white is 1.26:1 and vanishes,
  // where dark mode's read clearly. border-strong stays: badges, the chosen
  // chip and placeholders are painted with it and turn heavy when darker
  '--gds-border': '#d4d4d8',
  '--gds-fg-muted': '#6f6f78',
  '--gds-info': '#336cbf',
}
// white on the dark blue accent is 3.68:1; near-black text is 5.38:1 and
// leaves the accent itself, and the links drawn in it, as they are
const CONTRAST_DARK = { '--gds-accent-fg': '#0a0a0a', '--gds-fg-muted': '#8d8d98' }

// apply zinc-neutral preset before first render — no effect race conditions
initMailrsTheme()
syncDocumentLang()

// v2.1 phase-8: routes expressed as a data-router config
// (RFC decision #2). `createBrowserRouter` + `<RouterProvider>`
// replaces the old v6-style `<BrowserRouter><Routes>` tree. Route
// definitions move from JSX children in `<Routes>` to plain
// objects here — one entry per route, `element` is the rendered
// tree, `children` nests under layout routes.
// v2.1 §13.4 (2026-07-08): every route branch declares an
// `errorElement`, so a thrown wire error, render crash, or 401 in a
// child page renders the fallback instead of the browser default
// grey unstyled reload prompt.
const router = createBrowserRouter([
  {
    children: [
      {
        errorElement: <RouteErrorFallback />,
        path: '/admin/enroll',
        lazy: async () => ({
          Component: (await import('@/pages/admin-enrollment')).AdminEnrollment,
        }),
      },
      {
        errorElement: <RouteErrorFallback />,
        path: '/admin/login',
        lazy: async () => ({ Component: (await import('@/pages/admin-login')).AdminLogin }),
      },
      {
        children: managementPages.map((path) => ({
          element: <ManagementPage />,
          errorElement: <RouteErrorFallback />,
          path,
          loader: async ({ request }: { request: Request }) => {
            const res = await http('/api/management/session', {
              cache: 'no-store',
              signal: request.signal,
            })
            if (res.status === 401) return redirect(managementLoginFor(path))
            if (!res.ok) throw res
            const access = managementSessionAccess(await res.json())
            if (access.role !== 'instance' && !isDelegatedManagementPage(path))
              return redirect('/admin/domains')
            return access
          },
        })),
      },
      { element: <Login />, errorElement: <RouteErrorFallback />, path: '/login' },
      {
        element: <ResetPassword />,
        errorElement: <RouteErrorFallback />,
        path: '/reset-password',
      },
      ...(import.meta.env.DEV
        ? [
            {
              errorElement: <RouteErrorFallback />,
              path: '/playground',
              lazy: async () => ({ Component: (await import('@/pages/playground')).Playground }),
            },
          ]
        : []),
      {
        children: [
          {
            element: <MailboxAdminPage />,
            errorElement: <RouteErrorFallback />,
            path: '/admin/*',
            loader: async ({ request }) => {
              const response = await http('/api/management/session', {
                cache: 'no-store',
                signal: request.signal,
              })
              return response.ok ? managementSessionAccess(await response.json()).role : null
            },
          },
          { element: <PageSettings />, errorElement: <RouteErrorFallback />, path: '/settings' },
          { element: <PageCalendar />, errorElement: <RouteErrorFallback />, path: '/calendar' },
          { element: <PageMock />, errorElement: <RouteErrorFallback />, path: '/mock' },
          {
            element: <PageChat />,
            errorElement: <RouteErrorFallback />,
            loader: mailListLoader,
            path: '/mail/*',
          },
          {
            element: <PageDashboard />,
            errorElement: <RouteErrorFallback />,
            loader: dashboardLoader,
            path: '/*',
          },
        ],
        Component: AuthShellLayout,
        errorElement: <RouteErrorFallback />,
      },
    ],
    Component: RootLayout,
    errorElement: <RouteErrorFallback />,
  },
])

export function App() {
  return <RouterProvider router={router} />
}

/**
 * `AuthShell` as a route layout — checks auth, then renders the
 * shell (desktop `AppShell` + mobile `MobileShell`). Both call sites
 * used to receive `children` explicitly; here the child page comes
 * from `<Outlet />`.
 */
function AuthShellLayout() {
  const auth = useAtomValue(authAtom)
  return (
    <RequireAuth>
      <MailboxControls />
      <LiveAnnouncer />
      <PageComposerHost key={auth?.address}>
        <ResponsiveShell />
      </PageComposerHost>
    </RequireAuth>
  )
}

// apply zinc-neutral preset synchronously at module load time
// checks atom state (not localStorage) to ensure override fields are populated
function initMailrsTheme() {
  const store = getDefaultStore()
  const current = store.get(themeAtom)

  const applied =
    current.presetId === 'zinc-neutral' &&
    current.colorOverridesLight?.['--gds-accent'] === CONTRAST_LIGHT['--gds-accent'] &&
    current.colorOverridesLight?.['--gds-border'] === CONTRAST_LIGHT['--gds-border'] &&
    current.colorOverridesDark?.['--gds-fg-muted'] === CONTRAST_DARK['--gds-fg-muted'] &&
    current.colorOverridesDark?.['--gds-accent-fg'] === CONTRAST_DARK['--gds-accent-fg']
  if (applied) return

  const preset = themePresets['zinc-neutral']
  store.set(themeAtom, {
    ...current,
    ...preset,
    colorOverrides: null,
    colorOverridesDark: { ...preset.colorOverridesDark, ...CONTRAST_DARK },
    colorOverridesLight: { ...preset.colorOverridesLight, ...CONTRAST_LIGHT },
    presetId: 'zinc-neutral',
  })
}

function MailboxAdminPage() {
  const role = useLoaderData() as null | ReturnType<typeof managementSessionAccess>['role']
  return (
    <ManagementRoleContext.Provider value={role}>
      <PageAdmin />
    </ManagementRoleContext.Provider>
  )
}

// Each `PageX` is `PagePane` + `Suspense` + the lazy-loaded page —
// hoisted out of the JSX-in-a-Route form so the router config stays
// declarative.

/**
 * The realtime connection, held for every signed-in page. It lived in the
 * mail page alone, so the status bar showed "connecting" forever on admin,
 * settings and mock mail, and new mail did not refresh anything there.
 */
function MailboxControls() {
  useDocumentTitle()
  const auth = useAtomValue(authAtom)
  const openThread = useSetAtom(openThreadAtom)
  const navigate = useNavigate()
  const open = useCallback(
    (threadId: string) => {
      openThread({ list: 'inbox', threadId, uid: null })
      navigate('/mail')
    },
    [openThread, navigate]
  )
  useMailEvents(auth?.address ?? '', open)
  return (
    <>
      <CommandPalette />
      <ShortcutsHost />
      <ConfirmPasswordHost />
    </>
  )
}

function ManagementPage() {
  const access = useLoaderData() as ReturnType<typeof managementSessionAccess>
  useLayoutEffect(() => bindManagementSession(access.key), [access.key])
  const { revalidate } = useRevalidator()
  useEffect(() => {
    const onVisible = () => {
      if (document.visibilityState === 'visible') void revalidate()
    }
    document.addEventListener('visibilitychange', onVisible)
    return () => document.removeEventListener('visibilitychange', onVisible)
  }, [revalidate])
  const mailbox = useAtomValue(authAtom)
  return (
    <ManagementSessionPage
      key={JSON.stringify([access.key, mailbox?.address])}
      role={access.role}
    />
  )
}

function ManagementSessionPage({ role }: { role: 'domains' | 'instance' }) {
  const [client] = useState(
    () => new QueryClient({ defaultOptions: { queries: { retry: false } } })
  )
  const mailbox = useAtomValue(authAtom)
  const accounts = useMatch('/admin/accounts')
  const page = mailbox ? (
    <ResponsiveShell>
      <PageAdmin />
    </ResponsiveShell>
  ) : (
    <div className="flex h-dvh min-w-0 flex-col">
      <PageAdmin />
    </div>
  )
  return (
    <QueryClientProvider client={client}>
      <ManagementRoleContext.Provider value={role}>
        {accounts ? <AccountDraftProvider>{page}</AccountDraftProvider> : page}
      </ManagementRoleContext.Provider>
    </QueryClientProvider>
  )
}

function PageAdmin() {
  return (
    <PagePane>
      <Suspense fallback={<LoadingFallback />}>
        <Admin />
      </Suspense>
    </PagePane>
  )
}

function PageCalendar() {
  return (
    <PagePane>
      <Suspense fallback={<LoadingFallback />}>
        <Calendar />
      </Suspense>
    </PagePane>
  )
}

function PageChat() {
  return (
    <Suspense fallback={<LoadingFallback />}>
      <Chat />
    </Suspense>
  )
}

function PageDashboard() {
  return (
    <PagePane>
      <Suspense fallback={<DashboardShellSkeleton />}>
        <Dashboard />
      </Suspense>
    </PagePane>
  )
}

function PageMock() {
  return (
    <PagePane>
      <Suspense fallback={<LoadingFallback />}>
        <MockMail />
      </Suspense>
    </PagePane>
  )
}

function PageSettings() {
  return (
    <PagePane>
      <Suspense fallback={<LoadingFallback />}>
        <Settings />
      </Suspense>
    </PagePane>
  )
}

function ResponsiveShell({ children = <Outlet /> }: { children?: React.ReactNode }) {
  // One shell, not both hidden behind CSS. `hidden md:contents` mounted
  // the desktop tree on phones and the mobile tree on desktops: 83% of a
  // phone's DOM was the copy nobody could see, and opening a thread sent
  // two `mark read` writes because both trees ran the effect. Measured
  // in a production build, so not a StrictMode artifact.
  const isMobile = useIsMobile()
  return (
    <>
      {isMobile ? (
        <MobileShell>{children}</MobileShell>
      ) : (
        <AppShell
          className="bg-bg-secondary"
          sidebar={<AppSidebar />}
          sidebarWidth={56}
          statusBar={<StatusBar />}
        >
          {children}
        </AppShell>
      )}
      <FloatingComposers />
    </>
  )
}

/**
 * Root-layout route element. Owns the global side-effect hooks
 * (theme and `<meta name="theme-color">`) plus
 * the toast provider that
 * every route sees. `<Outlet />` renders the child route.
 */
function RootLayout() {
  useReloadOnNewBuild()
  useThemeEffect()
  // no `useFonts()`: it loads CJK fonts from Google, which hands every
  // reader's address to a third party on each page load and is outside the
  // content security policy; the font stacks name the system's own first
  useThemeColor()

  return (
    <>
      <Notifications />
      <Outlet />
    </>
  )
}

declare const __WEB_VERSION__: string | undefined

/**
 * Thin wrapper that reads live app state (auth atom, ws atom, react-router
 * location) and drives the pure {@link StatusBarView}. Everything ephemeral
 * lives here; anything visible lives in the presentational component.
 */
function StatusBar() {
  const t = useT()
  const auth = useAtomValue(authAtom)
  const wsStatus = useAtomValue(connectionStatusAtom)
  const location = useLocation()
  const [health, setHealth] = useState<null | StatusBarHealth>(null)

  useEffect(() => {
    const controller = new AbortController()
    let timer: ReturnType<typeof setTimeout>
    async function refresh() {
      let result: StatusBarHealth = {}
      try {
        const signal = AbortSignal.any([controller.signal, AbortSignal.timeout(10000)])
        const res = await http('/api/health', { signal })
        if (res.ok) result = (await res.json()) ?? {}
      } catch {
        // A failed check invalidates the previous reading.
      }
      if (controller.signal.aborted) return
      setHealth(result)
      timer = setTimeout(refresh, 30000)
    }
    void refresh()
    return () => {
      controller.abort()
      clearTimeout(timer)
    }
  }, [])

  const webVersion =
    typeof __WEB_VERSION__ !== 'undefined' && __WEB_VERSION__ !== '0.0.0' ? __WEB_VERSION__ : 'dev'

  return (
    <StatusBarView
      backend={health}
      diagnostics={/^\/(admin|protocol)(\/|$)/.test(location.pathname)}
      identity={auth?.address}
      realtime={wsStatus}
      section={sectionForPath(location.pathname, t)}
      webVersion={webVersion}
    />
  )
}

function useDocumentTitle() {
  const unreadCount = useCurrentUnreadCount()
  useEffect(() => {
    document.title = unreadCount > 0 ? `(${unreadCount}) Mailrs` : 'Mailrs'
    return () => {
      document.title = 'Mailrs'
    }
  }, [unreadCount])
}

// sync <meta name="theme-color"> with dark/light mode
function useThemeColor() {
  const mode = useResolvedMode()
  useEffect(() => {
    const meta = document.querySelector('meta[name="theme-color"]')
    if (meta) {
      meta.setAttribute('content', mode === 'dark' ? '#09090b' : '#dc2626')
    }
  }, [mode])
}
