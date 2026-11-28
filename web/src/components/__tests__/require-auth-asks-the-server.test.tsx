// A browser with a live session cookie and no stored profile is signed in.
// It used to be sent to the login page before the server was asked.

import { act, cleanup, render, screen } from '@testing-library/react'
import { createStore, Provider } from 'jotai'
import { MemoryRouter, Route, Routes } from 'react-router'
import { afterEach, describe, expect, it, vi } from 'vitest'

const me = { answer: null as null | Promise<Record<string, unknown>> | Record<string, unknown> }
vi.mock('@/wire/endpoints/auth', () => ({
  wireGetMe: () => {
    if (me.answer) return Promise.resolve(me.answer)
    return Promise.reject(new Error('401'))
  },
}))

import { RequireAuth } from '@/components/require-auth'
import { authAtom } from '@/store/auth'

afterEach(cleanup)

function show(store = createStore()) {
  return render(
    <Provider store={store}>
      <MemoryRouter initialEntries={['/mail']}>
        <Routes>
          <Route element={<p>login page</p>} path="/login" />
          <Route
            element={
              <RequireAuth>
                <p>mail page</p>
              </RequireAuth>
            }
            path="/mail"
          />
        </Routes>
      </MemoryRouter>
    </Provider>
  )
}

describe('signed-in check', () => {
  it('lets a live session in with no stored profile', async () => {
    me.answer = {
      accessible_domains: [],
      address: 'qa@golia.jp',
      display_name: 'QA',
      is_admin: false,
      is_reset_issuer: false,
      is_super: false,
      permissions: [],
    }
    show()
    expect(screen.queryByText('login page')).toBeNull()
    expect(await screen.findByText('mail page')).toBeDefined()
  })

  it('sends a browser with no session to the login page', async () => {
    me.answer = null
    show()
    expect(await screen.findByText('login page')).toBeDefined()
  })
})

it.each(['sign-out', 'account change'])(
  'ignores a profile response that arrives after %s',
  async (change) => {
    const store = createStore()
    const first = {
      accessible_domains: [],
      address: 'first@example.test',
      display_name: 'First',
      is_admin: false,
      is_super: false,
      permissions: [],
    }
    store.set(authAtom, first)
    let finish!: () => void
    me.answer = new Promise<Record<string, unknown>>((resolve) => {
      finish = () => resolve(first)
    })
    const page = show(store)
    const next = change === 'sign-out' ? null : { ...first, address: 'second@example.test' }
    if (!next) page.unmount()
    act(() => store.set(authAtom, next))
    await act(async () => finish())
    expect(store.get(authAtom)).toEqual(next)
  }
)
