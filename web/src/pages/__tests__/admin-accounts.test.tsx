import { QueryClient, QueryClientProvider } from '@tanstack/react-query'
import { fireEvent, render, screen } from '@testing-library/react'
import { MemoryRouter } from 'react-router'
import { afterEach, describe, expect, it, vi } from 'vitest'

import { AccountDraftProvider } from '@/components/admin-accounts/account-draft-provider'
import { ManagementRoleContext } from '@/lib/management-pages'

import { AdminAccounts } from '../admin-accounts'

const QA = {
  active: true,
  address: 'qa@golia.jp',
  created_at: 1_772_571_432,
  display_name: 'QA',
  domain: 'golia.jp',
  quota_bytes: 10_737_418_240,
  recovery_email: '',
}

function renderPage(role: 'domains' | 'instance' = 'instance') {
  const client = new QueryClient({ defaultOptions: { queries: { gcTime: 0, retry: false } } })
  return render(
    <QueryClientProvider client={client}>
      <MemoryRouter>
        <AccountDraftProvider>
          <ManagementRoleContext.Provider value={role}>
            <AdminAccounts />
          </ManagementRoleContext.Provider>
        </AccountDraftProvider>
      </MemoryRouter>
    </QueryClientProvider>
  )
}

/** `null` answers 204 with no body, as the admin writes do. */
function stub(routes: Record<string, unknown>) {
  const calls: { body: unknown; method: string; path: string }[] = []
  vi.stubGlobal(
    'fetch',
    vi.fn(async (input: RequestInfo | URL, init?: RequestInit) => {
      const path = String(input)
      const method = init?.method ?? 'GET'
      calls.push({ body: init?.body && JSON.parse(String(init.body)), method, path })
      const body = routes[`${method} ${path}`]
      if (body === null) return new Response(null, { status: 204 })
      if (body === undefined) return new Response('{}', { status: 500 })
      return new Response(JSON.stringify(body), {
        headers: { 'content-type': 'application/json' },
        status: 200,
      })
    })
  )
  return calls
}

afterEach(() => {
  vi.unstubAllGlobals()
})

describe('<AdminAccounts />', () => {
  it('offers a domain administrator mailbox creation and profile editing without credential or deletion controls', async () => {
    stub({ 'GET /api/admin/accounts': { items: [QA] } })
    renderPage('domains')
    await screen.findByText(QA.address)
    expect(screen.getByRole('button', { name: 'Add account' })).toBeInTheDocument()
    for (const name of [
      'Delete',
      'Mailbox access',
      'Local forwards',
      'Send as',
      'Sieve',
      'Account compromised',
    ]) {
      expect(screen.queryByRole('button', { name })).toBeNull()
    }
  })
  it('shows explicit sender grants and clears them from the selected mailbox', async () => {
    const path = '/api/admin/accounts/qa%40golia.jp/send-as'
    const calls = stub({
      [`GET ${path}`]: { send_as: ['ada@golia.jp'] },
      [`PUT ${path}`]: null,
      'GET /api/admin/accounts': { items: [QA] },
      'GET /api/management/session': { csrf_token: 'operator-proof' },
    })
    renderPage()
    fireEvent.click(await screen.findByRole('button', { name: 'Send as' }))
    const field = await screen.findByDisplayValue('ada@golia.jp')
    fireEvent.change(field, { target: { value: '' } })
    fireEvent.click(screen.getByRole('button', { name: 'Save' }))
    await vi.waitFor(() =>
      expect(calls).toContainEqual({ body: { send_as: [] }, method: 'PUT', path })
    )
  })
  it('edits local delivery copies separately from sender permissions', async () => {
    const path = '/api/admin/accounts/qa%40golia.jp/forwards'
    const calls = stub({
      [`GET ${path}`]: { forward_to: ['ada@golia.jp'] },
      [`PUT ${path}`]: null,
      'GET /api/admin/accounts': { items: [QA] },
      'GET /api/management/session': { csrf_token: 'operator-proof' },
    })
    renderPage()
    fireEvent.click(await screen.findByRole('button', { name: 'Local forwards' }))
    const field = await screen.findByDisplayValue('ada@golia.jp')
    fireEvent.change(field, { target: { value: 'mailroom@golia.jp' } })
    fireEvent.click(screen.getByRole('button', { name: 'Save' }))
    await vi.waitFor(() =>
      expect(calls).toContainEqual({
        body: { forward_to: ['mailroom@golia.jp'] },
        method: 'PUT',
        path,
      })
    )
  })
  it('says what deleting keeps, then deletes by address', async () => {
    const calls = stub({
      'DELETE /api/admin/accounts/qa%40golia.jp': null,
      'GET /api/admin/accounts': { items: [QA] },
      'GET /api/management/session': { csrf_token: 'operator-proof' },
    })
    renderPage()
    expect(await screen.findByText('qa@golia.jp')).toBeInTheDocument()
    expect(screen.getByText('10.00 GB')).toBeInTheDocument()
    expect(calls.some((c) => c.path.endsWith('/quota'))).toBe(false)

    fireEvent.click(screen.getByRole('button', { name: 'Delete' }))
    expect(
      await screen.findByRole('alertdialog', { name: 'Delete qa@golia.jp?' })
    ).toHaveTextContent(
      'qa@golia.jp can no longer sign in, and its open sessions and agent keys stop working. Its stored mail is moved aside on disk, kept but no longer visible. New mail to the address is refused unless an alias or catch-all takes it. Its aliases and group memberships are kept'
    )
    fireEvent.click(screen.getByRole('button', { name: 'Delete account' }))
    await vi.waitFor(() => expect(calls.some((c) => c.method === 'DELETE')).toBe(true))
    expect(calls.find((c) => c.method === 'DELETE')?.path).toBe('/api/admin/accounts/qa%40golia.jp')
  })

  it('opens groups and sieve under the row, one at a time', async () => {
    stub({
      'GET /api/admin/accounts': { items: [QA] },
      'GET /api/admin/accounts/qa%40golia.jp/groups': { groups: ['ops'] },
      'GET /api/admin/accounts/qa%40golia.jp/overrides': { overrides: [], revision: 'initial' },
      'GET /api/admin/accounts/qa%40golia.jp/sieve': { script: 'keep;' },
    })
    renderPage()
    fireEvent.click(await screen.findByRole('button', { name: 'Mailbox access' }))
    expect(await screen.findByText('ops')).toBeInTheDocument()

    fireEvent.click(screen.getByRole('button', { name: 'Sieve' }))
    expect(await screen.findByLabelText('Sieve script')).toHaveValue('keep;')
    expect(screen.queryByText('ops')).toBeNull()
  })

  it('allows retry without showing an empty editor when reading Sieve fails', async () => {
    stub({
      'GET /api/admin/accounts': { items: [QA] },
    })
    renderPage()
    fireEvent.click(await screen.findByRole('button', { name: 'Sieve' }))
    expect(await screen.findByRole('button', { name: /try again/i })).toBeInTheDocument()
    expect(screen.queryByLabelText('Sieve script')).toBeNull()
  })

  it('confirms before deleting a sieve script', async () => {
    const calls = stub({
      'DELETE /api/admin/accounts/qa%40golia.jp/sieve': null,
      'GET /api/admin/accounts': { items: [QA] },
      'GET /api/admin/accounts/qa%40golia.jp/sieve': { script: 'keep;' },
      'GET /api/management/session': { csrf_token: 'operator-proof' },
    })
    renderPage()
    fireEvent.click(await screen.findByRole('button', { name: 'Sieve' }))
    fireEvent.click(await screen.findByRole('button', { name: 'Delete script' }))
    const dialog = await screen.findByRole('alertdialog')
    expect(dialog).toHaveTextContent(
      'New mail to qa@golia.jp is no longer run through this script. Mail it already filed stays where it is'
    )
    const buttons = screen.getAllByRole('button', { name: 'Delete script' })
    fireEvent.click(buttons[buttons.length - 1])
    await vi.waitFor(() => expect(calls.some((c) => c.method === 'DELETE')).toBe(true))
    expect(calls.find((c) => c.method === 'DELETE')?.path).toBe(
      '/api/admin/accounts/qa%40golia.jp/sieve'
    )
  })

  it('invites the first account and names a failed load', async () => {
    stub({ 'GET /api/admin/accounts': { items: [] } })
    const { unmount } = renderPage()
    expect(await screen.findByText('No accounts yet')).toBeInTheDocument()
    unmount()

    stub({})
    renderPage()
    expect(await screen.findByText('Could not load the account list')).toBeInTheDocument()
  })

  it('creates an account from username and domain', async () => {
    const calls = stub({
      'GET /api/admin/accounts': { items: [] },
      'GET /api/management/session': { csrf_token: 'operator-proof' },
      'POST /api/admin/accounts': {},
    })
    renderPage()
    fireEvent.click(await screen.findByRole('button', { name: 'Add account' }))
    fireEvent.change(screen.getByLabelText('Username'), { target: { value: 'ann' } })
    fireEvent.change(screen.getByLabelText('Domain'), { target: { value: 'golia.jp' } })
    fireEvent.change(screen.getByLabelText('Password'), { target: { value: 'pw' } })
    fireEvent.click(screen.getByRole('button', { name: 'Save' }))
    await vi.waitFor(() => expect(calls.some((c) => c.method === 'POST')).toBe(true))
    expect(calls.find((c) => c.method === 'POST')?.body).toEqual({
      address: 'ann@golia.jp',
      display_name: '',
      password: 'pw',
    })
  })
})
