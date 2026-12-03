import { createContext } from 'react'

import routes from './management-routes.json'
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
  '/admin/accounts',
  '/admin/email-groups',
  '/admin/groups',
  '/admin/domains',
  '/admin/aliases',
  '/admin/administrators',
  '/admin/audit-log',
  '/admin/mail-audit',
  '/admin/sign-ins',
  '/admin/protocol-sign-ins',
  '/admin/overview',
  '/admin/monitor',
  '/admin/mock',
  '/admin/greylist',
  '/admin/system-config',
  '/admin/screening',
  '/admin/recall-batches',
  '/admin/reports',
  '/admin/dmarc',
  '/admin/passkeys',
  '/admin/password-clear',
  '/admin/services',
  '/admin/queues',
  '/admin/suppressions',
  '/protocol',
] as const

export function isDelegatedManagementPage(path: string) {
  return (
    path === '/admin/accounts' ||
    path === '/admin/domains' ||
    path === '/admin/aliases' ||
    path === '/admin/passkeys'
  )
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

const managementOperations = routes.map((operation) => {
  const [method, template] = operation.split(' ')
  return { method, segments: template.split('/') }
})

export function usesManagementSession(url: string, method = 'GET'): boolean {
  const verb = method.toUpperCase()
  const segments = url.split('?', 1)[0].split('/')
  return managementOperations.some(
    (route) =>
      route.method === (verb === 'HEAD' ? 'GET' : verb) &&
      route.segments.length === segments.length &&
      route.segments.every((part, i) =>
        part.startsWith('{') ? segments[i].length > 0 : segments[i] === part
      )
  )
}
