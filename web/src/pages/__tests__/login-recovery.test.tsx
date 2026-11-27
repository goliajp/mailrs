import { act, cleanup, fireEvent, render, screen } from '@testing-library/react'
import { MemoryRouter } from 'react-router'
import { afterEach, expect, it, vi } from 'vitest'

import { Login } from '@/pages/login'
import { wireForgotPassword } from '@/wire/endpoints/auth'

vi.mock('@/wire/endpoints/auth', () => ({
  wireForgotPassword: vi.fn(),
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
