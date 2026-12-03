import { createContext } from 'react'

export const ManagementRoleContext = createContext<'domains' | 'instance' | null>(null)

export const managementPages = [
  '/admin/domains',
  '/admin/administrators',
  '/admin/audit-log',
] as const

export function isManagementPage(path: string) {
  return managementPages.some((page) => page === path)
}

export function managementLoginFor(path: string) {
  if (path === '/admin/audit-log') return '/admin/login?reauth&audit-log'
  return path === '/admin/administrators'
    ? '/admin/login?reauth&administrators'
    : '/admin/login?reauth'
}
