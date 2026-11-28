import type { AuthInfo } from '../auth'

import { createStore } from 'jotai/vanilla'
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'

import { queryClient } from '@/lib/query-client'

import { authAtom, signedInAtom } from '../auth'
import { composerWindowsAtom } from '../composer-windows'
import { lastUndoAtom, searchQueryAtom, selectedDomainsAtom } from '../ui'

const STORAGE_KEY = 'mailrs_auth'

const sampleAuth: AuthInfo = {
  accessible_domains: ['example.com'],
  address: 'user@example.com',
  display_name: 'Test User',
  is_admin: false,
  is_super: false,
  permissions: [],
}

// localStorage mock that supports all needed methods
function makeLocalStorageMock(): Storage {
  const store: Record<string, string> = {}
  return {
    clear: () => {
      for (const k in store) delete store[k]
    },
    getItem: (k: string) => store[k] ?? null,
    key: (n: number) => Object.keys(store)[n] ?? null,
    get length() {
      return Object.keys(store).length
    },
    removeItem: (k: string) => {
      delete store[k]
    },
    setItem: (k: string, v: string) => {
      store[k] = v
    },
  } as Storage
}

describe('authAtom', () => {
  let mockStorage: Storage

  beforeEach(() => {
    mockStorage = makeLocalStorageMock()
    vi.stubGlobal('localStorage', mockStorage)
  })

  afterEach(() => {
    vi.unstubAllGlobals()
  })

  it('reads null when localStorage is empty', () => {
    const store = createStore()
    expect(store.get(authAtom)).toBeNull()
  })

  it('makes the signed-in state available after login', () => {
    const store = createStore()
    store.set(authAtom, sampleAuth)
    const stored = JSON.parse(mockStorage.getItem(STORAGE_KEY) ?? 'null')
    expect(stored).toEqual(sampleAuth)
    expect(store.get(signedInAtom)).toBe(true)
  })

  it('writes AuthInfo to localStorage when set', () => {
    const store = createStore()
    store.set(authAtom, sampleAuth)
    const stored = JSON.parse(mockStorage.getItem(STORAGE_KEY) ?? 'null')
    expect(stored).toEqual(sampleAuth)
  })

  it('atom value is updated after set', () => {
    const store = createStore()
    store.set(authAtom, sampleAuth)
    expect(store.get(authAtom)).toEqual(sampleAuth)
  })

  it.each([null, { ...sampleAuth, address: 'other@example.test' }])(
    'clears mailbox selections and open composers on sign-out or account change',
    (next) => {
      const store = createStore()
      store.set(authAtom, sampleAuth)
      queryClient.setQueryData(['mailbox-probe'], 'private subject')
      store.set(searchQueryAtom, 'private search')
      store.set(selectedDomainsAtom, ['example.com'])
      store.set(composerWindowsAtom, [{ id: 'open', minimized: true, start: { kind: 'new' } }])
      store.set(lastUndoAtom, { action: 'archive', threadId: 'private-thread' })

      store.set(authAtom, { ...sampleAuth, display_name: 'Updated profile' })
      expect(store.get(searchQueryAtom)).toBe('private search')
      expect(store.get(composerWindowsAtom)).toHaveLength(1)
      store.set(authAtom, next)
      expect(store.get(searchQueryAtom)).toBe('')
      expect(store.get(selectedDomainsAtom)).toEqual([])
      expect(store.get(composerWindowsAtom)).toEqual([])
      expect(store.get(lastUndoAtom)).toBeNull()
      expect(queryClient.getQueryData(['mailbox-probe'])).toBeUndefined()
    }
  )

  it('removes localStorage key when set to null', () => {
    mockStorage.setItem(STORAGE_KEY, JSON.stringify(sampleAuth))
    const store = createStore()
    store.set(authAtom, null)
    expect(mockStorage.getItem(STORAGE_KEY)).toBeNull()
  })

  it('atom value is null after set to null', () => {
    const store = createStore()
    store.set(authAtom, sampleAuth)
    store.set(authAtom, null)
    expect(store.get(authAtom)).toBeNull()
  })
})

describe('restoring a stored profile', () => {
  let mockStorage: Storage

  beforeEach(() => {
    vi.resetModules()
    mockStorage = makeLocalStorageMock()
    vi.stubGlobal('localStorage', mockStorage)
  })

  afterEach(() => {
    vi.unstubAllGlobals()
  })

  it('is false when no profile is stored', async () => {
    expect(createStore().get((await import('../auth')).signedInAtom)).toBe(false)
  })

  it('is true when a profile is stored', async () => {
    mockStorage.setItem(STORAGE_KEY, JSON.stringify(sampleAuth))
    expect(createStore().get((await import('../auth')).signedInAtom)).toBe(true)
  })

  // the session moved to an HttpOnly cookie; a token an older build
  // stored must not stay readable by scripts
  it('drops a token an older build stored, keeping the profile', async () => {
    mockStorage.setItem(STORAGE_KEY, JSON.stringify({ ...sampleAuth, token: 'old-token' }))
    expect(createStore().get((await import('../auth')).signedInAtom)).toBe(true)
    const stored = JSON.parse(mockStorage.getItem(STORAGE_KEY) ?? 'null')
    expect(stored).toEqual(sampleAuth)
    expect(mockStorage.getItem(STORAGE_KEY)).not.toContain('old-token')
  })
})
