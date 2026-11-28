import { act, cleanup, fireEvent, render, screen } from '@testing-library/react'
import { MemoryRouter, Route, Routes } from 'react-router'
import { afterEach, expect, it, vi } from 'vitest'

import { Login } from '@/pages/login'
import { wireForgotPassword, wireLogin } from '@/wire/endpoints/auth'

vi.mock('@/wire/endpoints/auth', () => ({
  wireForgotPassword: vi.fn(),
  wireLogin: vi.fn(),
  wireExternalProviders: async () => [],
  wireGetOidcConfig: async () => ({ enabled: false }),
}))

afterEach(() => {
  cleanup()
  vi.resetAllMocks()
})

function openRecovery(address: string) {
  fireEvent.change(screen.getByLabelText('Email'), { target: { value: address } })
  fireEvent.click(screen.getByRole('button', { name: 'Forgot password?' }))
  expect(screen.getByLabelText<HTMLInputElement>('Account Email').value).toBe(address)
  expect(screen.getByLabelText<HTMLInputElement>('Recovery Email').value).toBe('')
}

function sendTo(address: string) {
  fireEvent.change(screen.getByLabelText('Recovery Email'), { target: { value: address } })
  fireEvent.click(screen.getByRole('button', { name: 'Send Reset Link' }))
}

it.each(['accepted', 'failed'])(
  'ignores a late %s response for the previous account',
  async (result) => {
    let finishFirst!: () => void
    let finishSecond!: () => void
    vi.mocked(wireForgotPassword)
      .mockImplementationOnce(
        () =>
          new Promise<void>((resolve, reject) => {
            finishFirst = result === 'accepted' ? resolve : () => reject(new Error('offline'))
          })
      )
      .mockImplementationOnce(
        () =>
          new Promise<void>((resolve) => {
            finishSecond = resolve
          })
      )
      .mockResolvedValue(undefined)
    render(
      <MemoryRouter>
        <Login />
      </MemoryRouter>
    )
    openRecovery('first@example.test')
    sendTo('one@backup.test')
    fireEvent.click(screen.getByRole('button', { name: 'Back to login' }))
    openRecovery('second@example.test')
    sendTo('two@backup.test')
    await act(async () => finishFirst())
    expect(screen.queryByRole('status')).toBeNull()
    expect(screen.queryByRole('alert')).toBeNull()
    expect(screen.getByRole<HTMLButtonElement>('button', { name: /sending/i }).disabled).toBe(true)
    await act(async () => finishSecond())
    expect(screen.getByRole('status')).toBeDefined()
    fireEvent.change(screen.getByLabelText('Recovery Email'), {
      target: { value: 'updated@backup.test' },
    })
    expect(screen.queryByRole('status')).toBeNull()
    fireEvent.click(screen.getByRole('button', { name: 'Send Reset Link' }))
    expect(await screen.findByRole('status')).toBeDefined()
    expect(vi.mocked(wireForgotPassword).mock.calls).toEqual([
      ['first@example.test', 'one@backup.test'],
      ['second@example.test', 'two@backup.test'],
      ['second@example.test', 'updated@backup.test'],
    ])
  }
)

it('opens the mailbox when the browser cannot save the remembered email', async () => {
  const address = 'member@example.test'
  vi.mocked(wireLogin).mockResolvedValue({
    accessible_domains: [],
    address,
    display_name: '',
    is_admin: false,
    is_super: false,
    permissions: [],
    token: 'test-token',
  })
  const storage = localStorage
  vi.stubGlobal('localStorage', {
    ...storage,
    setItem(key: string, value: string) {
      if (key === 'mailrs_saved_email') throw new DOMException('Storage full', 'QuotaExceededError')
      storage.setItem(key, value)
    },
  })
  try {
    render(
      <MemoryRouter initialEntries={['/login']}>
        <Routes>
          <Route element={<Login />} path="/login" />
          <Route element={<h1>Mailbox</h1>} path="/" />
        </Routes>
      </MemoryRouter>
    )
    fireEvent.change(screen.getByLabelText('Email'), { target: { value: address } })
    fireEvent.change(screen.getByLabelText('Password'), { target: { value: 'test-password' } })
    fireEvent.click(screen.getByRole('checkbox', { name: 'Remember email' }))
    fireEvent.click(screen.getByRole('button', { name: 'Sign in' }))
    expect(await screen.findByRole('heading', { name: 'Mailbox' })).toBeDefined()
    expect(JSON.parse(storage.getItem('mailrs_auth') ?? '{}').address).toBe(address)
  } finally {
    storage.removeItem('mailrs_auth')
    vi.unstubAllGlobals()
  }
})
