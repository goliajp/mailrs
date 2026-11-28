// App passwords in settings: made with a device name and shown once in
// groups of four, listed without the password, revoked one at a time; and,
// where the password is changed, all revoked at once.

import { QueryClient, QueryClientProvider } from '@tanstack/react-query'
import { cleanup, fireEvent, render, screen } from '@testing-library/react'
import { afterEach, describe, expect, it, vi } from 'vitest'

vi.mock('@/wire/endpoints/app-passwords', () => ({
  wireCreateAppPassword: vi.fn(),
  wireListAppPasswords: vi.fn(),
  wireRevokeAllAppPasswords: vi.fn(),
  wireRevokeAppPassword: vi.fn(),
}))
vi.mock('@/lib/query-client', () => ({ queryClient: { invalidateQueries: vi.fn() } }))

import { AppPasswordsCard, RevokeAllAppPasswords } from '@/components/settings/app-passwords-card'
import { grouped } from '@/lib/app-passwords'
import {
  wireCreateAppPassword,
  wireListAppPasswords,
  wireRevokeAllAppPasswords,
  wireRevokeAppPassword,
} from '@/wire/endpoints/app-passwords'

afterEach(() => {
  cleanup()
  vi.clearAllMocks()
})

const PHONE = { created_at: 1, id: 'k1', last_used_at: null, name: 'iPhone Mail' }

function wrap(node: React.ReactNode) {
  return render(<QueryClientProvider client={new QueryClient()}>{node}</QueryClientProvider>)
}

describe('app passwords', () => {
  it('groups a password in fours', () => {
    expect(grouped('abcdefghijkmnpqr')).toBe('abcd efgh ijkm npqr')
  })

  it('makes one, shows it once, and revokes', async () => {
    vi.mocked(wireListAppPasswords).mockResolvedValue([PHONE])
    vi.mocked(wireCreateAppPassword).mockResolvedValue({
      id: 'k2',
      name: 'Laptop',
      password: 'abcdefghijkmnpqr',
    })
    vi.mocked(wireRevokeAppPassword).mockResolvedValue()
    wrap(<AppPasswordsCard />)
    expect(await screen.findByText('iPhone Mail')).toBeDefined()
    expect(screen.getByText(/never used/)).toBeDefined()
    const create = screen.getByText('Create') as HTMLButtonElement
    expect(create.disabled).toBe(true)
    fireEvent.change(screen.getByLabelText('Device name'), { target: { value: ' Laptop ' } })
    fireEvent.click(create)
    await vi.waitFor(() => expect(wireCreateAppPassword).toHaveBeenCalledWith('Laptop'))
    expect(await screen.findByText('abcd efgh ijkm npqr')).toBeDefined()
    fireEvent.click(screen.getByText('Done'))
    expect(screen.queryByText('abcd efgh ijkm npqr')).toBeNull()
    fireEvent.click(screen.getByText('Revoke'))
    await vi.waitFor(() => expect(wireRevokeAppPassword).toHaveBeenCalledWith('k1'))
  })

  it('keeps a slow create and the one-time password from being submitted over', async () => {
    const response = Promise.withResolvers<{ id: string; name: string; password: string }>()
    vi.mocked(wireListAppPasswords).mockResolvedValue([])
    vi.mocked(wireCreateAppPassword).mockReturnValue(response.promise)
    wrap(<AppPasswordsCard />)
    const name = screen.getByLabelText('Device name')
    const create = screen.getByRole('button', { name: 'Create' })
    fireEvent.change(name, { target: { value: 'Phone' } })
    fireEvent.click(create)
    expect(create).toBeDisabled()
    fireEvent.click(create)
    expect(wireCreateAppPassword).toHaveBeenCalledTimes(1)
    response.resolve({ id: 'k1', name: 'Phone', password: 'abcdefghijkmnpqr' })
    await screen.findByText('abcd efgh ijkm npqr')
    fireEvent.change(name, { target: { value: 'Laptop' } })
    expect(create).toBeDisabled()
    fireEvent.click(screen.getByRole('button', { name: 'Done' }))
    expect(create).toBeEnabled()
  })

  it('identifies each device and allows retry after a failed revocation', async () => {
    const response = Promise.withResolvers<void>()
    vi.mocked(wireListAppPasswords).mockResolvedValue([
      PHONE,
      { ...PHONE, id: 'k2', name: 'Tablet' },
    ])
    vi.mocked(wireRevokeAppPassword).mockReturnValueOnce(response.promise).mockResolvedValue()
    wrap(<AppPasswordsCard />)
    const phone = await screen.findByRole('button', { name: 'Revoke app password for iPhone Mail' })
    const tablet = screen.getByRole('button', { name: 'Revoke app password for Tablet' })
    fireEvent.click(tablet)
    expect(tablet).toBeDisabled()
    expect(phone).toBeEnabled()
    fireEvent.click(tablet)
    expect(vi.mocked(wireRevokeAppPassword).mock.calls).toEqual([['k2']])
    response.reject(new Error('Offline'))
    expect(await screen.findByRole('alert')).toHaveTextContent('Could not confirm revocation')
    await vi.waitFor(() => expect(tablet).toBeEnabled())
    fireEvent.click(tablet)
    await vi.waitFor(() => expect(wireRevokeAppPassword).toHaveBeenCalledTimes(2))
  })

  it('offers to revoke all where the password is changed, only when there are some', async () => {
    vi.mocked(wireListAppPasswords).mockResolvedValue([PHONE])
    vi.mocked(wireRevokeAllAppPasswords).mockResolvedValue({ revoked: 1 })
    wrap(<RevokeAllAppPasswords />)
    fireEvent.click(await screen.findByText('Revoke all app passwords'))
    await vi.waitFor(() => expect(wireRevokeAllAppPasswords).toHaveBeenCalled())
    cleanup()
    vi.mocked(wireListAppPasswords).mockResolvedValue([])
    const { container } = wrap(<RevokeAllAppPasswords />)
    await vi.waitFor(() => expect(wireListAppPasswords).toHaveBeenCalled())
    expect(container.textContent).toBe('')
  })
})
