import { QueryClient, QueryClientProvider } from '@tanstack/react-query'
import { fireEvent, render, screen, waitFor, within } from '@testing-library/react'
import { createStore, getDefaultStore, Provider } from 'jotai'
import { MemoryRouter } from 'react-router'
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'

const toastError = vi.fn()
const toastSuccess = vi.fn()
vi.mock('@goliapkg/gds', async () => {
  const real = await vi.importActual<Record<string, unknown>>('@goliapkg/gds')
  return {
    ...real,
    toast: { error: (m: string) => toastError(m), success: (m: string) => toastSuccess(m) },
  }
})

import { AdminSidebar } from '@/components/admin-sidebar'
import { chosenLangAtom } from '@/i18n'
import { formatFullDate } from '@/lib/format'
import { ManagementRoleContext } from '@/lib/management-pages'
import { AdminRecallBatches } from '@/pages/admin-recall-batches'
import { authAtom } from '@/store/auth'

const LIST = '/api/admin/rejudge/batches'

const batch = {
  at: 1_793_700_000,
  confirmed_at: 0,
  conversations: 0,
  discarded_at: 0,
  pending: false,
  released_at: 0,
  rules: [] as string[],
  would_hold: 0,
}

const ITEMS = [
  { ...batch, observation: 'r41', pending: true, pending_decision: 'discard', would_hold: 18 },
  { ...batch, observation: 'r40', pending: true, rules: ['brand-lookalike'], would_hold: 80 },
  {
    ...batch,
    confirmed_at: 1_793_650_000,
    conversations: 6,
    observation: 'r39',
    rules: ['payee-change'],
    would_hold: 6,
  },
  { ...batch, conversations: 3, observation: 'r38', released_at: 1_793_750_000 },
  { ...batch, discarded_at: 1_793_760_000, observation: 'r37', would_hold: 90 },
]

type Answer = { body: unknown; status: number }

type Write = { button: string; dialog: boolean; observation: string }

/** Click a row's button, and accept the dialog when it asks first. */
function act(w: Write) {
  fireEvent.click(within(row(w.observation)).getByRole('button', { name: w.button }))
  if (!w.dialog) return
  fireEvent.click(within(screen.getByRole('alertdialog')).getByRole('button', { name: w.button }))
}

function listReads(calls: string[]): number {
  return calls.filter((c) => c === `GET ${LIST}`).length
}

function row(observation: string): HTMLElement {
  return screen.getByText(observation).closest('tr') as HTMLElement
}

/** A fake server: the list, and for each write the answers in order. */
function serve(writes: Record<string, Answer[]>) {
  const calls: string[] = []
  const mock = vi.fn(async (input: string, init?: RequestInit) => {
    const method = (init?.method ?? 'GET').toUpperCase()
    calls.push(`${method} ${input}`)
    if (method === 'GET' && input === LIST) return Response.json({ items: ITEMS })
    if (input === '/api/management/session') return Response.json({ csrf_token: 'operator-proof' })
    if (
      method === 'POST' &&
      new Headers(init?.headers).get('X-Mailrs-Admin-CSRF') !== 'operator-proof'
    )
      return Response.json({}, { status: 403 })
    const next = writes[input]?.shift()
    if (!next) return Response.json({ error: 'unexpected' }, { status: 500 })
    return Response.json(next.body, { status: next.status })
  })
  vi.stubGlobal('fetch', mock)
  return calls
}

function show() {
  render(
    <QueryClientProvider client={new QueryClient()}>
      <AdminRecallBatches />
    </QueryClientProvider>
  )
}

const refused = { body: { error: 'management_reauthentication_required' }, status: 403 }

beforeEach(() => {
  getDefaultStore().set(chosenLangAtom, 'zh')
})

afterEach(() => {
  getDefaultStore().set(chosenLangAtom, null)
  vi.unstubAllGlobals()
  vi.clearAllMocks()
})

describe('recall batches', () => {
  it('shows each batch with its state, count, rules and time', async () => {
    serve({})
    show()
    expect(await screen.findByText('r40')).toBeDefined()
    expect(within(row('r40')).getByText('等待确认')).toBeDefined()
    expect(within(row('r40')).getByText('80')).toBeDefined()
    expect(within(row('r40')).getByText('brand-lookalike')).toBeDefined()
    expect(within(row('r39')).getByText('已撤回')).toBeDefined()
    expect(within(row('r39')).getByText('6')).toBeDefined()
    expect(within(row('r38')).getByText('已放回')).toBeDefined()
    expect(within(row('r37')).getByText('已放弃')).toBeDefined()
  })

  it('counts what a discarded round would have held', async () => {
    serve({})
    show()
    await screen.findByText('r37')
    expect(within(row('r37')).getByText('90')).toBeDefined()
  })

  it('shows when each batch was confirmed, put back or discarded', async () => {
    serve({})
    show()
    await screen.findByText('r39')
    expect(within(row('r39')).getByText(formatFullDate(1_793_650_000))).toBeDefined()
    expect(within(row('r38')).getByText(formatFullDate(1_793_750_000))).toBeDefined()
    expect(within(row('r37')).getByText(formatFullDate(1_793_760_000))).toBeDefined()
    expect(within(row('r40')).getByText('—', { selector: 'td' })).toBeDefined()
  })

  it('says how many it will hold before confirming, and sends nothing on cancel', async () => {
    const calls = serve({})
    show()
    await screen.findByText('r40')
    fireEvent.click(within(row('r40')).getByRole('button', { name: '确认撤回' }))
    const dialog = screen.getByRole('alertdialog')
    expect(dialog.textContent).toContain('80 个会话')
    fireEvent.click(within(dialog).getByRole('button', { name: '取消' }))
    expect(screen.queryByRole('alertdialog')).toBeNull()
    expect(calls.filter((c) => c.startsWith('POST'))).toEqual([])
  })

  it('says a discard cannot be undone before discarding, and sends nothing on cancel', async () => {
    const calls = serve({})
    show()
    await screen.findByText('r40')
    fireEvent.click(within(row('r40')).getByRole('button', { name: '放弃' }))
    const dialog = screen.getByRole('alertdialog')
    expect(dialog.textContent).toContain('80 个会话')
    expect(dialog.textContent).toContain('放弃后这批不会再被撤回，也不能恢复')
    fireEvent.click(within(dialog).getByRole('button', { name: '取消' }))
    expect(calls.filter((c) => c.startsWith('POST'))).toEqual([])
  })

  it('puts a batch back without a second dialog', async () => {
    serve({})
    show()
    await screen.findByText('r39')
    fireEvent.click(within(row('r39')).getByRole('button', { name: '整批放回' }))
    expect(screen.queryByRole('alertdialog')).toBeNull()
  })

  it('offers confirm and discard on a waiting batch, release on a held one, nothing on the rest', async () => {
    serve({})
    show()
    await screen.findByText('r40')
    expect(within(row('r41')).getByText('已请求放弃')).toBeDefined()
    expect(within(row('r41')).queryByRole('button', { name: '确认撤回' })).toBeNull()
    expect(within(row('r41')).getByRole('button', { name: '放弃' })).toBeDefined()
    expect(within(row('r40')).getByRole('button', { name: '确认撤回' })).toBeDefined()
    expect(within(row('r40')).getByRole('button', { name: '放弃' })).toBeDefined()
    expect(within(row('r39')).getByRole('button', { name: '整批放回' })).toBeDefined()
    expect(within(row('r38')).queryAllByRole('button')).toEqual([])
    expect(within(row('r37')).queryAllByRole('button')).toEqual([])
  })

  const writes = [
    { button: '确认撤回', dialog: true, done: { held: 78 }, observation: 'r40', verb: 'confirm' },
    { button: '放弃', dialog: true, done: { would_hold: 80 }, observation: 'r40', verb: 'discard' },
    {
      button: '整批放回',
      dialog: false,
      done: { released: 6 },
      observation: 'r39',
      verb: 'release',
    },
  ]

  for (const w of writes) {
    it(`uses the management proof for ${w.verb} and refreshes`, async () => {
      const path = `${LIST}/${w.observation}/${w.verb}`
      const calls = serve({ [path]: [{ body: w.done, status: 200 }] })
      show()
      await screen.findByText(w.observation)
      act(w)
      await waitFor(() => expect(listReads(calls)).toBe(2))
      expect(calls.filter((c) => c === `POST ${path}`)).toHaveLength(1)
      expect(toastSuccess).toHaveBeenCalledTimes(1)
      expect(toastError).not.toHaveBeenCalled()
    })

    it(`says the batch was already handled when ${w.verb} answers 409, and refreshes`, async () => {
      const path = `${LIST}/${w.observation}/${w.verb}`
      const calls = serve({ [path]: [{ body: {}, status: 409 }] })
      show()
      await screen.findByText(w.observation)
      act(w)
      await waitFor(() => expect(listReads(calls)).toBe(2))
      expect(toastError).toHaveBeenCalledWith('这个批次已经处理过')
    })
  }

  it('never replays a write when management authentication expires', async () => {
    const path = `${LIST}/r39/release`
    const calls = serve({ [path]: [refused] })
    show()
    await screen.findByText('r39')
    fireEvent.click(within(row('r39')).getByRole('button', { name: '整批放回' }))
    await waitFor(() => expect(toastError).toHaveBeenCalledTimes(1))
    expect(calls.filter((c) => c === `POST ${path}`)).toHaveLength(1)
  })
})

describe('who sees the recall batches page', () => {
  function sidebar(role: 'domains' | 'instance' | null) {
    const store = createStore()
    store.set(chosenLangAtom, 'zh')
    store.set(authAtom, {
      accessible_domains: [],
      address: 'admin@example.com',
      display_name: 'A',
      is_admin: true,
      is_super: true,
      permissions: ['admin.accounts', 'admin.domains', 'admin.system_config'],
    })
    render(
      <Provider store={store}>
        <MemoryRouter>
          <ManagementRoleContext.Provider value={role}>
            <AdminSidebar />
          </ManagementRoleContext.Provider>
        </MemoryRouter>
      </Provider>
    )
  }

  it('is in the admin navigation for an instance administrator', () => {
    sidebar('instance')
    expect(screen.getAllByText('撤回批次').length).toBeGreaterThan(0)
  })

  it.each([null, 'domains'] as const)(
    'hides recall from mailbox administrators and domain delegates (%s)',
    (role) => {
      sidebar(role)
      if (role === 'domains') expect(screen.getByText('账号')).toBeVisible()
      else expect(screen.queryByText('账号')).toBeNull()
      expect(screen.queryAllByText('撤回批次')).toEqual([])
    }
  )
})
