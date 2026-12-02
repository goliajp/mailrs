import { act, cleanup, fireEvent, render, screen } from '@testing-library/react'
import { MemoryRouter, Route, Routes } from 'react-router'
import { afterEach, expect, it, vi } from 'vitest'

import { Login } from '@/pages/login'
import {
  wireForgotPassword,
  wireGetMe,
  wireLogin,
  wireResetPasswordWithCode,
} from '@/wire/endpoints/auth'
import { WireErrorException } from '@/wire/errors'

vi.mock('@/wire/endpoints/auth', () => ({
  wireForgotPassword: vi.fn(),
  wireGetMe: vi.fn(),
  wireLogin: vi.fn(),
  wireResetPasswordWithCode: vi.fn(),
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

it('keeps a new reset form open when the previous account finishes resetting its password', async () => {
  let finish!: () => void
  vi.mocked(wireResetPasswordWithCode).mockImplementationOnce(
    () =>
      new Promise<void>((resolve) => {
        finish = resolve
      })
  )
  render(
    <MemoryRouter>
      <Login />
    </MemoryRouter>
  )
  function openCodeForm(address: string) {
    fireEvent.change(screen.getByLabelText('Email'), { target: { value: address } })
    fireEvent.click(screen.getByRole('button', { name: 'I have a reset code' }))
  }
  openCodeForm('first@example.test')
  fireEvent.change(screen.getByLabelText('Reset code'), { target: { value: 'ABCDE23456' } })
  for (const label of ['New password', 'New password again']) {
    fireEvent.change(screen.getByLabelText(label), { target: { value: 'a sound new passphrase' } })
  }
  fireEvent.click(screen.getByRole('button', { name: 'Set new password' }))
  expect(wireResetPasswordWithCode).toHaveBeenCalledOnce()
  fireEvent.click(screen.getByRole('button', { name: 'Back to sign in' }))
  openCodeForm('second@example.test')
  fireEvent.change(screen.getByLabelText('Reset code'), { target: { value: 'SECOND2345' } })
  await act(async () => finish())
  expect(screen.getByLabelText<HTMLInputElement>('Reset code').value).toBe('SECOND2345')
  expect(screen.getByLabelText<HTMLInputElement>('Email').value).toBe('second@example.test')
})

it('keeps email recovery open when an earlier sign-in returns a reset contact', async () => {
  let rejectLogin!: (error: Error) => void
  vi.mocked(wireLogin).mockImplementationOnce(
    () =>
      new Promise((_, reject) => {
        rejectLogin = reject
      })
  )
  render(
    <MemoryRouter>
      <Login />
    </MemoryRouter>
  )
  fireEvent.change(screen.getByLabelText('Email'), { target: { value: 'first@example.test' } })
  fireEvent.change(screen.getByLabelText('Password'), { target: { value: 'test-password' } })
  fireEvent.click(screen.getByRole('button', { name: 'Sign in' }))
  expect(wireLogin).toHaveBeenCalledOnce()
  fireEvent.click(screen.getByRole('button', { name: 'Forgot password?' }))
  fireEvent.change(screen.getByLabelText('Recovery Email'), {
    target: { value: 'backup@example.test' },
  })
  await act(async () =>
    rejectLogin(
      new WireErrorException({
        contact: { address: 'admin@example.test', name: 'First Administrator' },
        kind: 'password-cleared',
      })
    )
  )
  expect(screen.getByLabelText<HTMLInputElement>('Recovery Email').value).toBe(
    'backup@example.test'
  )
})

it('discards the previous account’s reset contact when entering a code manually', async () => {
  vi.mocked(wireLogin).mockRejectedValue(
    new WireErrorException({
      contact: { address: 'admin@example.test', name: 'First Administrator' },
      kind: 'password-cleared',
    })
  )
  render(
    <MemoryRouter>
      <Login />
    </MemoryRouter>
  )
  fireEvent.change(screen.getByLabelText('Email'), { target: { value: 'first@example.test' } })
  fireEvent.change(screen.getByLabelText('Password'), { target: { value: 'test-password' } })
  fireEvent.click(screen.getByRole('button', { name: 'Sign in' }))
  expect(await screen.findByText(/Ask First Administrator/)).toBeDefined()
  fireEvent.click(screen.getByRole('button', { name: 'Back to sign in' }))
  fireEvent.change(screen.getByLabelText('Email'), { target: { value: 'second@example.test' } })
  fireEvent.click(screen.getByRole('button', { name: 'I have a reset code' }))
  expect(screen.getByLabelText('Reset code')).toBeDefined()
  expect(screen.queryByText(/First Administrator/)).toBeNull()
})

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

it.each(['accepted', 'failed'])(
  'keeps recovery open after a late %s external profile',
  async (outcome) => {
    let finish!: () => void
    vi.mocked(wireGetMe).mockImplementationOnce(
      () =>
        new Promise((resolve, reject) => {
          finish = () =>
            outcome === 'accepted'
              ? resolve({
                  accessible_domains: [],
                  address: 'first@example.test',
                  display_name: '',
                  is_admin: false,
                  is_reset_issuer: false,
                  is_super: false,
                  mock_mail_enabled: false,
                  permissions: [],
                  send_as: [],
                })
              : reject(new Error('offline'))
        })
    )
    render(
      <MemoryRouter initialEntries={['/login?external=ok']}>
        <Routes>
          <Route element={<Login />} path="/login" />
          <Route element={<p>First mailbox</p>} path="/" />
        </Routes>
      </MemoryRouter>
    )
    openRecovery('second@example.test')
    await act(async () => finish())
    expect(screen.getByLabelText<HTMLInputElement>('Account Email').value).toBe(
      'second@example.test'
    )
  }
)

it('retains administrator approval while asking for the enrolled authenticator', async () => {
  vi.mocked(wireLogin)
    .mockResolvedValueOnce({ factor: 'administrator', requires_totp: true })
    .mockResolvedValue({ requires_totp: true })
  render(
    <MemoryRouter>
      <Login />
    </MemoryRouter>
  )
  fireEvent.change(screen.getByLabelText('Email'), { target: { value: 'user@example.test' } })
  fireEvent.change(screen.getByLabelText('Password'), { target: { value: 'fixture' } })
  fireEvent.click(screen.getByRole('button', { name: 'Sign in' }))
  const field = await screen.findByLabelText('Administrator approval code')
  fireEvent.change(field, { target: { value: 'ADMIN-CODE' } })
  fireEvent.submit(field.closest('form')!)
  const authenticator = await screen.findByLabelText('Verification Code', { exact: false })
  fireEvent.change(authenticator, { target: { value: '123456' } })
  fireEvent.submit(authenticator.closest('form')!)
  expect(wireLogin).toHaveBeenLastCalledWith(
    'user@example.test',
    'fixture',
    '123456',
    expect.any(AbortSignal),
    'ADMIN-CODE'
  )
})
