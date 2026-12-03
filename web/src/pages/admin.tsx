import { lazy, Suspense } from 'react'
import { Navigate, Route, Routes, useLocation } from 'react-router'

import { navGroups } from '@/components/admin-nav'
import { AdminSidebar } from '@/components/admin-sidebar'
import { useT } from '@/i18n'
import { SectionContent, SectionLayout } from '@/layouts/section-layout'
import { SectionPageLoading } from '@/layouts/section-page'

// admin sub-pages are lazy: an admin landing on /admin/overview shouldn't
// pay the bytes for system-config + mail-audit + audit-log etc. each sub-
// page is independent (no cross-imports), so per-route chunking lets the
// browser fetch only what's actually rendered. lighthouse "JavaScript
// execution time" on the overview tab drops correspondingly.
const AdminAdministrators = lazy(() =>
  import('@/pages/admin-administrators').then((m) => ({ default: m.AdminAdministrators }))
)
const AdminAccounts = lazy(() =>
  import('@/pages/admin-accounts').then((m) => ({ default: m.AdminAccounts }))
)
const AdminAliases = lazy(() =>
  import('@/pages/admin-aliases').then((m) => ({ default: m.AdminAliases }))
)
const AdminAuditLog = lazy(() =>
  import('@/pages/admin-audit-log').then((m) => ({ default: m.AdminAuditLog }))
)
const AdminPasswordClear = lazy(() =>
  import('@/pages/admin-password-clear').then((m) => ({ default: m.AdminPasswordClear }))
)
const AdminProtocolLogins = lazy(() =>
  import('@/pages/admin-protocol-logins').then((m) => ({ default: m.AdminProtocolLogins }))
)
const AdminRecallBatches = lazy(() =>
  import('@/pages/admin-recall-batches').then((m) => ({ default: m.AdminRecallBatches }))
)
const AdminReports = lazy(() =>
  import('@/pages/admin-reports').then((m) => ({ default: m.AdminReports }))
)
const AdminScreening = lazy(() =>
  import('@/pages/admin-screening').then((m) => ({ default: m.AdminScreening }))
)
const AdminSignIns = lazy(() =>
  import('@/pages/admin-sign-ins').then((m) => ({ default: m.AdminSignIns }))
)
const AdminDmarc = lazy(() =>
  import('@/pages/admin-dmarc').then((m) => ({ default: m.AdminDmarc }))
)
const AdminDomains = lazy(() =>
  import('@/pages/admin-domains').then((m) => ({ default: m.AdminDomains }))
)
const AdminEmailGroups = lazy(() =>
  import('@/pages/admin-email-groups').then((m) => ({ default: m.AdminEmailGroups }))
)
const AdminMock = lazy(() => import('@/pages/admin-mock').then((m) => ({ default: m.AdminMock })))
const AdminGreylist = lazy(() =>
  import('@/pages/admin-greylist').then((m) => ({ default: m.AdminGreylist }))
)
const AdminGroups = lazy(() =>
  import('@/pages/admin-groups').then((m) => ({ default: m.AdminGroups }))
)
const AdminMailAudit = lazy(() =>
  import('@/pages/admin-mail-audit').then((m) => ({ default: m.AdminMailAudit }))
)
const AdminMonitor = lazy(() =>
  import('@/pages/admin-monitor').then((m) => ({ default: m.AdminMonitor }))
)
const AdminOverview = lazy(() =>
  import('@/pages/admin-overview').then((m) => ({ default: m.AdminOverview }))
)
const AdminQueues = lazy(() =>
  import('@/pages/admin-queues').then((m) => ({ default: m.AdminQueues }))
)
const AdminSystemConfig = lazy(() =>
  import('@/pages/admin-system-config').then((m) => ({ default: m.AdminSystemConfig }))
)

export function Admin() {
  const { pathname } = useLocation()
  const t = useT()
  const label =
    navGroups.flatMap((group) => group.items).find((item) => item.to === pathname)?.label ??
    'nav.admin'
  return (
    <SectionLayout title={t('nav.admin')}>
      <AdminSidebar />
      <SectionContent key={pathname}>
        <Suspense fallback={<SectionPageLoading title={t(label)} />}>
          {pathname === '/admin/administrators' ? (
            <AdminAdministrators />
          ) : pathname === '/admin/domains' ? (
            <AdminDomains />
          ) : (
            <Routes>
              <Route element={<AdminOverview />} path="overview" />
              <Route element={<AdminDmarc />} path="dmarc" />
              <Route element={<AdminAccounts />} path="accounts" />
              <Route element={<AdminPasswordClear />} path="password-clear" />
              <Route element={<AdminAliases />} path="aliases" />
              <Route element={<AdminGroups />} path="groups" />
              <Route element={<AdminEmailGroups />} path="email-groups" />
              <Route element={<AdminQueues />} path="queues" />
              <Route element={<AdminMonitor />} path="monitor" />
              <Route element={<AdminGreylist />} path="greylist" />
              <Route element={<AdminMock />} path="mock" />
              <Route element={<AdminAuditLog />} path="audit-log" />
              <Route element={<AdminSignIns />} path="sign-ins" />
              <Route element={<AdminScreening />} path="screening" />
              <Route element={<AdminReports />} path="reports" />
              <Route element={<AdminRecallBatches />} path="recall-batches" />
              <Route element={<AdminProtocolLogins />} path="protocol-sign-ins" />
              <Route element={<AdminMailAudit />} path="mail-audit" />
              <Route element={<AdminSystemConfig />} path="system-config" />
              <Route element={<Navigate replace to="overview" />} path="*" />
            </Routes>
          )}
        </Suspense>
      </SectionContent>
    </SectionLayout>
  )
}
