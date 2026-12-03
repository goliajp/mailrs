import { describe, expect, it } from 'vitest'

import { ADMIN_PAGES } from '@/components/admin-nav'

import { canOpenAdminPage, PAGE_NEED, showsAdmin } from '../admin-access'
import { isManagementPage, managementPages } from '../management-pages'

const plain = { is_admin: false, is_super: false, permissions: [] }
const aliasesOnly = { is_admin: true, is_super: false, permissions: ['admin.aliases'] }
const root = { is_admin: true, is_super: true, permissions: [] }

describe('admin access', () => {
  it('shows the admin entry to anyone with an admin permission, not only to super administrators', () => {
    expect(showsAdmin(plain)).toBe(false)
    expect(showsAdmin(aliasesOnly)).toBe(true)
    expect(showsAdmin(root)).toBe(true)
    expect(showsAdmin(null)).toBe(false)
  })

  it('keeps migrated pages out of a mailbox administrator’s menu', () => {
    expect(canOpenAdminPage(aliasesOnly, '/admin/aliases')).toBe(false)
    expect(canOpenAdminPage(aliasesOnly, '/admin/overview')).toBe(false)
    expect(canOpenAdminPage(aliasesOnly, '/admin/accounts')).toBe(false)
    expect(canOpenAdminPage(aliasesOnly, '/admin/queues')).toBe(false)
  })

  it('treats a page missing from the table as super-only, like the server', () => {
    expect(canOpenAdminPage(aliasesOnly, '/admin/not-yet-listed')).toBe(false)
    expect(canOpenAdminPage(root, '/admin/not-yet-listed')).toBe(true)
  })

  it('keeps the administrator directory out of mailbox-only menus', () => {
    for (const path of managementPages) expect(canOpenAdminPage(root, path)).toBe(false)
    expect(canOpenAdminPage(aliasesOnly, '/admin/administrators')).toBe(false)
  })

  it('has a permission for every page the admin sidebar offers', () => {
    expect(ADMIN_PAGES.filter((p) => !isManagementPage(p) && !(p in PAGE_NEED))).toEqual([])
  })
})
