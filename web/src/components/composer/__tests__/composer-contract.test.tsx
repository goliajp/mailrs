/**
 * One set of compose behaviours, run against every shell: the inline reply,
 * the page and a floating window. Sending, undoing a send, saving and
 * restoring a draft, a failed send that keeps the draft, and scheduling
 * must not depend on which frame the composer is in.
 */
import type { ComposerStart } from '../start'

import { QueryClient, QueryClientProvider } from '@tanstack/react-query'
import { act, cleanup, fireEvent, render, screen, waitFor } from '@testing-library/react'
import { createStore, Provider } from 'jotai'
import { MemoryRouter } from 'react-router'
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'

import { NewConversation } from '@/components/new-conversation'
import { ReplyBox } from '@/components/reply-box'
import { authAtom } from '@/store/auth'
import { composerWindowsAtom } from '@/store/composer-windows'
import {
  composeCarrySourceAtom,
  composeDraftSourceAtom,
  composingNewAtom,
  connectionStatusAtom,
} from '@/store/ui'

import { FloatingComposers } from '../floating-composers'

const net = vi.hoisted(() => ({
  deleteDraft: vi.fn(),
  deletePending: vi.fn(),
  listDrafts: vi.fn(),
  listMasks: vi.fn(),
  saveDraft: vi.fn(),
  sendMail: vi.fn(),
  toastError: vi.fn(),
  toastInfo: vi.fn(),
  toastSuccess: vi.fn(),
}))

vi.mock('@/wire/endpoints/masked-email', () => ({ wireListMaskedEmails: net.listMasks }))
vi.mock('@/lib/api', async (original) => ({
  ...(await original<typeof import('@/lib/api')>()),
  deleteDraft: net.deleteDraft,
  listDrafts: net.listDrafts,
  saveDraft: net.saveDraft,
}))
vi.mock('@/lib/send-mail', async (original) => ({
  ...(await original<typeof import('@/lib/send-mail')>()),
  sendMail: net.sendMail,
}))
vi.mock('@/wire/endpoints/mail', async (original) => ({
  ...(await original<typeof import('@/wire/endpoints/mail')>()),
  wireDeletePendingSend: net.deletePending,
}))
vi.mock('@goliapkg/gds', async (original) => ({
  ...(await original<typeof import('@goliapkg/gds')>()),
  toast: { error: net.toastError, info: net.toastInfo, success: net.toastSuccess },
}))

const DRAFT = {
  bcc: '',
  body: 'saved earlier',
  cc: '',
  created_at: null,
  from: 'alias@example.com',
  id: 7,
  reply_to_thread_id: 'thread-1',
  // a whole minute: the schedule field holds minutes
  scheduled_at: 1_899_999_960,
  subject: 'Re: Test Subject',
  to: 'alice@example.com',
  updated_at: null,
}

const CTX = {
  lastMessageId: 'msg-1',
  originalBody: 'Original body',
  originalDate: '2024-01-01 10:00',
  originalFrom: 'alice@example.com',
  replyAllRecipients: 'alice@example.com, bob@example.com',
  replyRecipients: 'alice@example.com',
  subject: 'Test Subject',
  threadId: 'thread-1',
}

type Shell = {
  /** Mounts the shell, from a saved draft when `fromDraft`. */
  mount: (store: ReturnType<typeof createStore>, fromDraft: boolean) => React.ReactNode
  name: string
  /** The address a sent message goes to. */
  recipient: string
}

const SHELLS: Shell[] = [
  {
    name: 'inline reply',
    recipient: 'alice@example.com',
    mount: () => <ReplyBox {...CTX} mode="reply" onModeChange={() => {}} onSent={() => {}} />,
  },
  {
    name: 'page',
    recipient: 'carol@example.com',
    mount: (store, fromDraft) => {
      store.set(composingNewAtom, true)
      if (fromDraft)
        store.set(composeDraftSourceAtom, {
          ...DRAFT,
          replyToThreadId: 'thread-1',
          scheduledAt: DRAFT.scheduled_at,
        })
      return <NewConversation />
    },
  },
  {
    name: 'floating window',
    recipient: 'carol@example.com',
    mount: (store, fromDraft) => {
      store.set(composerWindowsAtom, [
        { id: 'w1', minimized: false, start: windowStart(fromDraft) },
      ])
      return <FloatingComposers />
    },
  },
]

async function body(): Promise<HTMLTextAreaElement> {
  return waitFor(() => {
    const el = document.querySelector('textarea')
    if (!el) throw new Error('editor not mounted yet')
    return el
  })
}

function clickSend() {
  fireEvent.click(screen.getByRole('button', { name: /^send$/i }))
}

function setup(shell: Shell, fromDraft = false) {
  const store = createStore()
  store.set(authAtom, {
    accessible_domains: [],
    address: 'user@example.com',
    display_name: 'U',
    is_admin: false,
    is_super: false,
    permissions: [],
  })
  const ui = shell.mount(store, fromDraft)
  render(
    <QueryClientProvider
      client={new QueryClient({ defaultOptions: { queries: { retry: false } } })}
    >
      <Provider store={store}>
        <MemoryRouter>{ui}</MemoryRouter>
      </Provider>
    </QueryClientProvider>
  )
  return store
}

async function write(shell: Shell, text: string) {
  const to = screen.queryByLabelText('To') as HTMLInputElement | null
  if (to && !to.value) fireEvent.change(to, { target: { value: shell.recipient } })
  fireEvent.change(await body(), { target: { value: text } })
}

beforeEach(() => {
  net.listDrafts.mockResolvedValue([])
  net.saveDraft.mockResolvedValue({ id: 41, success: true })
  net.deleteDraft.mockResolvedValue({ success: true })
  net.sendMail.mockResolvedValue({ message_id: 'mid-1', success: true })
  net.deletePending.mockResolvedValue(undefined)
})

afterEach(() => {
  cleanup()
  vi.clearAllMocks()
})

it('carries every editable block when a floating draft opens as a page', async () => {
  const store = setup(SHELLS[2])
  await write(SHELLS[2], 'one')
  fireEvent.click(screen.getByRole('button', { name: 'Add block' }))
  fireEvent.click(screen.getByRole('button', { name: 'Text' }))
  fireEvent.change(document.querySelectorAll('textarea')[1], { target: { value: '📬' } })
  fireEvent.click(screen.getByRole('button', { name: 'Open as a full page' }))
  await waitFor(() =>
    expect(store.get(composeCarrySourceAtom)).toMatchObject({
      body: 'one\n\n📬',
      bodyLayout: [
        { type: 'text', utf16_length: 3 },
        { type: 'text', utf16_length: 2 },
      ],
    })
  )
})

it('forwards all authored blocks without adding the original a second time', async () => {
  const shell = {
    ...SHELLS[0],
    mount: () => (
      <ReplyBox
        {...CTX}
        forwardMessageId="source-mid"
        mode="forward"
        onModeChange={() => {}}
        onSent={() => {}}
      />
    ),
  }
  setup(shell)
  await write(shell, 'first')
  fireEvent.click(screen.getByRole('button', { name: 'Add block' }))
  fireEvent.click(screen.getByRole('button', { name: 'Text' }))
  fireEvent.change(document.querySelectorAll('textarea')[1], { target: { value: 'next' } })
  clickSend()
  await waitFor(() =>
    expect(net.sendMail).toHaveBeenCalledWith(
      expect.objectContaining({
        body: 'first\n\nnext',
        forwardMessageId: 'source-mid',
        htmlBody: expect.stringMatching(/first[\s\S]+next/),
      })
    )
  )
})

it('restores a multi-block draft with Unicode text and its editable divider', async () => {
  net.listDrafts.mockResolvedValue([
    {
      ...DRAFT,
      body: '📬東京\n\n\n---\n\n\nhello',
      body_layout: [
        { type: 'text', utf16_length: 4 },
        { type: 'divider' },
        { type: 'text', utf16_length: 5 },
      ],
    },
  ])
  setup(SHELLS[0])
  await waitFor(() =>
    expect(Array.from(document.querySelectorAll('textarea'), (el) => el.value)).toEqual([
      '📬東京',
      'hello',
    ])
  )
  clickSend()
  await waitFor(() =>
    expect(net.sendMail).toHaveBeenCalledWith(
      expect.objectContaining({
        htmlBody: expect.stringMatching(/東京[\s\S]+<hr[\s\S]+hello/),
      })
    )
  )
})

it('keeps the page draft open when Back encounters a save error', async () => {
  const page = SHELLS.find((shell) => shell.name === 'page')!
  const store = setup(page)
  await write(page, 'before back')
  net.saveDraft.mockRejectedValueOnce(new Error('service unavailable'))
  fireEvent(window, new PopStateEvent('popstate'))
  expect(await screen.findByText(/latest changes haven’t been saved/)).toBeVisible()
  expect(store.get(composingNewAtom)).toBe(true)
  expect((await body()).value).toBe('before back')
})

describe.each(SHELLS.filter((shell) => shell.name !== 'inline reply'))(
  'closing the $name',
  (shell) => {
    it('keeps the editor available if its draft write fails', async () => {
      net.saveDraft.mockRejectedValueOnce(new Error('service unavailable'))
      setup(shell)
      await write(shell, 'keep this text')
      fireEvent.click(screen.getByRole('button', { name: /^Close$/ }))
      expect(await screen.findByText(/latest changes haven’t been saved/)).toBeVisible()
      expect((await body()).value).toBe('keep this text')
    })

    it('keeps edits typed while a close is waiting for the server', async () => {
      let finish!: (result: { id: number; success: boolean }) => void
      net.saveDraft.mockImplementationOnce(
        () =>
          new Promise((resolve) => {
            finish = resolve
          })
      )
      setup(shell)
      await write(shell, 'first version')
      fireEvent.click(screen.getByRole('button', { name: /^Close$/ }))
      await waitFor(() => expect(net.saveDraft).toHaveBeenCalledTimes(1))
      await write(shell, 'second version')
      await act(async () => finish({ id: 83, success: true }))
      expect(await screen.findByText(/latest changes haven’t been saved/)).toBeVisible()
      expect((await body()).value).toBe('second version')
    })
  }
)

describe.each(SHELLS)('the composer in the $name', (shell) => {
  it('sends what was written to whom it was addressed', async () => {
    setup(shell)
    await write(shell, 'hello there')
    const preview = screen.getByRole('button', { name: 'Preview' })
    preview.focus()
    fireEvent.click(preview)
    const frame = screen
      .getByRole('dialog', { name: 'Preview — what the recipient sees' })
      .querySelector('iframe')
    const documentShown = frame?.getAttribute('srcdoc')
    expect(documentShown).toContain('hello there')
    expect(frame?.getAttribute('sandbox')).toBe('')
    fireEvent.keyDown(document, { key: 'Escape' })
    expect(screen.queryByRole('dialog', { name: 'Preview — what the recipient sees' })).toBeNull()
    expect(document.activeElement).toBe(preview)
    clickSend()
    await waitFor(() => expect(net.sendMail).toHaveBeenCalledTimes(1))
    const sent = net.sendMail.mock.calls[0][0]
    expect(sent.to).toEqual([shell.recipient])
    expect(sent.body).toContain('hello there')
    expect(documentShown).toBe(sent.htmlBody)
    expect(sent.from).toBe('user@example.com')
    expect(sent.scheduledAt).toBeNull()
  })

  it('takes a send back from the toast while the server still holds it', async () => {
    setup(shell)
    await write(shell, 'oops')
    clickSend()
    await waitFor(() => expect(net.toastSuccess).toHaveBeenCalled())
    const [, options] = net.toastSuccess.mock.calls[0]
    await options.action.onClick()
    expect(net.deletePending).toHaveBeenCalledWith('mid-1')
  })

  it('saves what is typed as a draft', async () => {
    setup(shell)
    await write(shell, 'a draft in progress')
    // autosave runs on a 3 s interval, so the first save can be 3 s away
    await waitFor(
      () =>
        expect(net.saveDraft).toHaveBeenCalledWith(
          expect.objectContaining({ body: 'a draft in progress' })
        ),
      { timeout: 8_000 }
    )
  })

  it('comes back to a saved draft', async () => {
    net.listDrafts.mockResolvedValue([DRAFT])
    setup(shell, true)
    const editor = await body()
    await waitFor(() => expect(editor.value).toBe('saved earlier'))
  })

  it('comes back to who a saved draft is from and when it goes', async () => {
    net.listDrafts.mockResolvedValue([DRAFT])
    setup(shell, true)
    const editor = await body()
    await waitFor(() => expect(editor.value).toBe('saved earlier'))
    clickSend()
    await waitFor(() => expect(net.sendMail).toHaveBeenCalledTimes(1))
    const sent = net.sendMail.mock.calls[0][0]
    expect(sent.from).toBe('alias@example.com')
    expect(sent.scheduledAt).toBe(1_899_999_960)
  })

  it('keeps the draft when the send fails, and offers to try again', async () => {
    net.sendMail.mockRejectedValue(new Error('offline'))
    setup(shell)
    await write(shell, 'not lost')
    clickSend()
    await waitFor(() => expect(net.toastError).toHaveBeenCalled())
    await waitFor(() =>
      expect(net.saveDraft).toHaveBeenCalledWith(expect.objectContaining({ body: 'not lost' }))
    )
    const [, options] = net.toastError.mock.calls[0]
    expect(options.action.label).toBe('Retry')
  })

  it('keeps offline edits available to send after reconnecting', async () => {
    const store = setup(shell)
    act(() => store.set(connectionStatusAtom, 'offline'))
    await write(shell, 'edited offline')
    expect(screen.getByText(/Keep this message open/)).toBeVisible()
    expect(screen.getByRole('button', { name: /^send$/i })).toBeDisabled()
    clickSend()
    expect(net.sendMail).not.toHaveBeenCalled()
    act(() => store.set(connectionStatusAtom, 'connected'))
    expect(screen.queryByText(/Keep this message open/)).toBeNull()
    clickSend()
    await waitFor(() =>
      expect(net.sendMail).toHaveBeenCalledWith(
        expect.objectContaining({ body: expect.stringContaining('edited offline') })
      )
    )
  })

  it('sends the latest edit using the draft allocated by a pending save', async () => {
    let finish!: (result: { id: number; success: boolean }) => void
    net.saveDraft.mockImplementationOnce(
      () =>
        new Promise((resolve) => {
          finish = resolve
        })
    )
    setup(shell)
    await write(shell, 'first version')
    fireEvent(window, new Event('online'))
    await waitFor(() => expect(net.saveDraft).toHaveBeenCalledTimes(1))
    await write(shell, 'latest version')
    clickSend()
    await act(async () => finish({ id: 83, success: true }))
    await waitFor(() => expect(net.sendMail).toHaveBeenCalledTimes(1))
    expect(net.saveDraft).toHaveBeenNthCalledWith(
      2,
      expect.objectContaining({
        body: 'latest version',
        id: 83,
      })
    )
  })

  it('saves and sends every authored block, including text after a divider', async () => {
    setup(shell)
    await write(shell, 'First paragraph')
    for (const name of ['Divider', 'Text']) {
      fireEvent.click(screen.getByRole('button', { name: 'Add block' }))
      fireEvent.click(screen.getByRole('button', { name }))
    }
    const editors = document.querySelectorAll('textarea')
    fireEvent.change(editors[1], { target: { value: 'Second paragraph' } })
    clickSend()
    await waitFor(() => expect(net.sendMail).toHaveBeenCalled())
    expect(net.saveDraft).toHaveBeenCalledWith(
      expect.objectContaining({
        body: expect.stringMatching(/^First paragraph\s+---\s+Second paragraph$/),
      })
    )
    expect(net.sendMail).toHaveBeenCalledWith(
      expect.objectContaining({
        body: expect.stringMatching(/First paragraph[\s\S]+Second paragraph/),
        htmlBody: expect.stringMatching(/First paragraph[\s\S]+<hr[\s\S]+Second paragraph/),
      })
    )
  })

  it('schedules a send', async () => {
    setup(shell)
    await write(shell, 'later')
    fireEvent.click(screen.getByRole('button', { name: 'Schedule send' }))
    fireEvent.change(screen.getByLabelText('Schedule send time'), {
      target: { value: '2030-01-02T09:30' },
    })
    clickSend()
    await waitFor(() => expect(net.sendMail).toHaveBeenCalledTimes(1))
    expect(net.sendMail.mock.calls[0][0].scheduledAt).toBe(
      Math.floor(new Date('2030-01-02T09:30').getTime() / 1000)
    )
  })
})

function windowStart(fromDraft: boolean): ComposerStart {
  if (fromDraft)
    return {
      draft: { ...DRAFT, replyToThreadId: 'thread-1', scheduledAt: DRAFT.scheduled_at },
      kind: 'draft',
    }
  return { kind: 'new' }
}

it('resolves the original mask before saving or sending a quick reply-all', async () => {
  const mask = 'shop@example.com'
  const neighbour = 'bookshop@example.com'
  const pending = Promise.withResolvers<{ email: string; state: string }[]>()
  net.listMasks.mockReturnValue(pending.promise)
  const shell = {
    ...SHELLS[0],
    mount: () => (
      <ReplyBox
        {...CTX}
        mode="reply-all"
        onModeChange={() => {}}
        onSent={() => {}}
        originalTo={`Orders <${mask}>, ${neighbour}`}
        replyAllRecipients={`alice@example.com, ${mask}, ${neighbour}`}
      />
    ),
  }
  setup(shell)
  await write(shell, 'Order received')
  clickSend()
  expect(net.sendMail).not.toHaveBeenCalled()
  pending.resolve([{ email: mask, state: 'enabled' }])
  await waitFor(() => expect(net.sendMail).toHaveBeenCalledTimes(1))
  expect(net.sendMail).toHaveBeenCalledWith(
    expect.objectContaining({
      from: mask,
      to: ['alice@example.com', neighbour],
    })
  )
  expect(net.saveDraft).toHaveBeenCalledWith(expect.objectContaining({ from: mask }))
})
