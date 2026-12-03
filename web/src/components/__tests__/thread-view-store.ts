import { createStore } from 'jotai'

import { authAtom } from '@/store/auth'

export function makeStore() {
  const store = createStore()
  store.set(authAtom, {
    accessible_domains: [],
    address: 'user@example.com',
    display_name: 'Test User',
    is_admin: false,
    is_super: false,
    permissions: [],
  })
  return store
}
