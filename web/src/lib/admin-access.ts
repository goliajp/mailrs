import type { AuthInfo } from '@/store/auth'

import { isManagementPage } from './management-pages'

/**
 * What each admin page needs, mirroring the server's route table
 * (`route_permissions.rs`): the permission its main route is guarded by.
 * The server still refuses whatever is not allowed; this only hides the
 * pages a person could not use.
 */
type Need = 'any-admin' | 'super' | `admin.${string}`

export const PAGE_NEED: Record<string, Need> = {
  '/admin/email-groups': 'admin.accounts',
  '/admin/groups': 'admin.groups',
  '/admin/mail-audit': 'super',
  '/admin/mock': 'admin.system_config',
  '/admin/reports': 'super',
}

type Who = Pick<AuthInfo, 'is_admin' | 'is_super' | 'permissions'>

/** Whether this person can use the admin page at `path`; unknown pages are super-only, as on the server. */
export function canOpenAdminPage(who: null | undefined | Who, path: string): boolean {
  if (!who || isManagementPage(path)) return false
  if (who.is_super) return true
  const need = PAGE_NEED[path] ?? 'super'
  if (need === 'super') return false
  if (need === 'any-admin') return who.is_admin
  return who.permissions.includes(need)
}

/** Whether the admin entry belongs in the navigation at all. */
export function showsAdmin(who: null | undefined | Who): boolean {
  return Boolean(who?.is_admin || who?.is_super)
}
