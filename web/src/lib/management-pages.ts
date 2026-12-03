import { createContext } from 'react'

export const ManagementRoleContext = createContext<'domains' | 'instance' | null>(null)

export const managementPages = ['/admin/domains', '/admin/administrators'] as const

export function isManagementPage(path: string) {
  return managementPages.some((page) => page === path)
}

export function managementLoginFor(path: string) {
  return path === '/admin/administrators'
    ? '/admin/login?reauth&administrators'
    : '/admin/login?reauth'
}
