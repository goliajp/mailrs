import { createContext } from 'react'

import { z } from './zod'

const sessionAccess = z.object({
  csrf_token: z.string().min(1),
  id: z.string().min(1),
  scope: z.discriminatedUnion('kind', [
    z.object({ kind: z.literal('instance') }),
    z.object({ domains: z.array(z.string()), kind: z.literal('domains') }),
  ]),
})

export function managementSessionAccess(response: unknown) {
  const { csrf_token, id, scope } = sessionAccess.parse(response)
  // The proof rotates with the session. The server serializes delegated domains in sorted order.
  return { key: JSON.stringify([id, csrf_token, scope]), role: scope.kind }
}

let displayedSession: string | undefined

export function bindManagementSession(key: string) {
  displayedSession = key
  return () => {
    if (displayedSession === key) displayedSession = undefined
  }
}

export function displayedManagementSession() {
  return displayedSession
}

export const ManagementRoleContext = createContext<'domains' | 'instance' | null>(null)

export const managementPages = [
  '/admin/domains',
  '/admin/aliases',
  '/admin/administrators',
  '/admin/audit-log',
  '/admin/sign-ins',
  '/admin/protocol-sign-ins',
  '/admin/overview',
  '/admin/monitor',
  '/admin/dmarc',
  '/admin/queues',
  '/protocol',
] as const

export function isDelegatedManagementPage(path: string) {
  return path === '/admin/domains' || path === '/admin/aliases'
}

export function isManagementPage(path: string) {
  return managementPages.some((page) => page === path)
}

export function managementLoginFor(path: string) {
  const target = managementPages.find((page) => page === path)
  return target && target !== '/admin/domains'
    ? `/admin/login?reauth&${target.split('/').pop()}`
    : '/admin/login?reauth'
}

export function managementPageAfterLogin(search: URLSearchParams) {
  if (search.has('sessions')) return '/admin/login'
  return managementPages.find((page) => search.has(page.split('/').pop()!)) ?? '/admin/domains'
}

export function usesManagementSession(url: string): boolean {
  const path = url.split('?', 1)[0]
  return (
    path === '/api/queue' ||
    /^\/api\/queue\/\d+\/retry$/.test(path) ||
    /^\/api\/admin\/outbound\/paused(?:\/[^/]+\/resume)?$/.test(path) ||
    /^\/api\/management\/administrators(?:\/[^/]+\/domains)?$/.test(path) ||
    /^\/api\/admin\/accounts\/[^/]+\/protocol-password$/.test(path) ||
    /^\/api\/admin\/(?:domains|aliases|audit-log|auth-events|protocol-logins|ops|dmarc|flow|push-stats|queues)(?:\/|$)/.test(
      path
    )
  )
}
