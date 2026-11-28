import type { SmtpEvent } from '@/lib/types'

import { act, renderHook } from '@testing-library/react'
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'

// mock WebSocket
let mockWs: {
  close: ReturnType<typeof vi.fn>
  onclose: ((ev?: unknown) => void) | null
  onerror: ((ev?: unknown) => void) | null
  onmessage: ((ev: { data: string }) => void) | null
  onopen: (() => void) | null
  readyState: number
  send: ReturnType<typeof vi.fn>
}

let lastWsUrl = ''

class MockWebSocket {
  static CLOSED = 3
  static CLOSING = 2
  static CONNECTING = 0
  static OPEN = 1

  close = vi.fn()
  onclose: ((ev?: unknown) => void) | null = null
  onerror: ((ev?: unknown) => void) | null = null
  onmessage: ((ev: { data: string }) => void) | null = null
  onopen: (() => void) | null = null
  readyState = 1
  send = vi.fn()

  constructor(url: string) {
    lastWsUrl = url
    // eslint-disable-next-line @typescript-eslint/no-this-alias
    mockWs = this
  }
}

let mockFetch: ReturnType<typeof vi.fn>

describe('useSmtpEvents', () => {
  beforeEach(() => {
    vi.useFakeTimers()
    mockFetch = vi.fn().mockResolvedValue({
      json: () =>
        Promise.resolve({
          active_connections: 0,
          receiver_uptime_secs: 42,
          total_connections: 0,
          total_messages: 0,
          uptime_secs: 100,
        }),
    })
    vi.stubGlobal('WebSocket', MockWebSocket)
    vi.stubGlobal('fetch', mockFetch)
    vi.stubGlobal('localStorage', {
      getItem: vi.fn().mockReturnValue(JSON.stringify({ token: 'test-token' })),
    })
    vi.stubGlobal('location', { host: 'localhost:3200', protocol: 'http:' })
  })

  afterEach(() => {
    vi.useRealTimers()
    vi.restoreAllMocks()
    vi.unstubAllGlobals()
  })

  // must import lazily so globals are stubbed before module evaluates
  async function renderSmtpEvents() {
    const { useSmtpEvents } = await import('../use-smtp-events')
    return renderHook(() => useSmtpEvents())
  }

  function sendEvent(event: SmtpEvent) {
    act(() => {
      mockWs.onmessage?.({ data: JSON.stringify(event) })
    })
  }

  // The defect this file did not catch for the life of the four-process
  // split: the hook subscribed to `/api/events`, which is the inbox feed
  // and carries `NewMessage` — never `ConnectionOpened`. Every other test
  // here passes by pushing frames into `onmessage` by hand, so none of
  // them can tell which stream those frames would really have come from.
  it('subscribes to the SMTP trace stream, not the inbox feed', async () => {
    await renderSmtpEvents()

    expect(lastWsUrl).toContain('/api/events/smtp')
    // the upgrade carries the session cookie; a token in the URL leaks into logs
    expect(lastWsUrl).not.toContain('token=')
  })

  it('returns initial state', async () => {
    const { result } = await renderSmtpEvents()

    expect(result.current.connected).toBe(false)
    expect(result.current.connections.size).toBe(0)
    expect(result.current.events).toEqual([])
    expect(result.current.status).toBeNull()
  })

  it('sets connected=true on ws open', async () => {
    const { result } = await renderSmtpEvents()

    act(() => {
      mockWs.onopen?.()
    })

    expect(result.current.connected).toBe(true)
  })

  it('handles ConnectionOpened event', async () => {
    const { result } = await renderSmtpEvents()

    act(() => {
      mockWs.onopen?.()
    })

    sendEvent({
      addr: '127.0.0.1:12345',
      id: 1,
      tls: false,
      type: 'ConnectionOpened',
    })

    expect(result.current.connections.size).toBe(1)
    const conn = result.current.connections.get(1)
    expect(conn).toEqual({
      addr: '127.0.0.1:12345',
      id: 1,
      lines: [],
      state: 'Connected',
      tls: false,
    })
    expect(result.current.events).toHaveLength(1)
  })

  it('handles ConnectionClosed event', async () => {
    const { result } = await renderSmtpEvents()

    act(() => {
      mockWs.onopen?.()
    })
    sendEvent({
      addr: '127.0.0.1:12345',
      id: 1,
      tls: false,
      type: 'ConnectionOpened',
    })
    expect(result.current.connections.size).toBe(1)

    sendEvent({ id: 1, type: 'ConnectionClosed' })
    expect(result.current.connections.size).toBe(0)
  })

  it('handles Authenticated event', async () => {
    const { result } = await renderSmtpEvents()

    act(() => {
      mockWs.onopen?.()
    })
    sendEvent({
      addr: '127.0.0.1:12345',
      id: 1,
      tls: false,
      type: 'ConnectionOpened',
    })
    sendEvent({ id: 1, type: 'Authenticated', username: 'alice@example.com' })

    const conn = result.current.connections.get(1)
    expect(conn?.authenticated).toBe('alice@example.com')
  })

  it('handles CommandReceived event', async () => {
    const { result } = await renderSmtpEvents()

    act(() => {
      mockWs.onopen?.()
    })
    sendEvent({
      addr: '127.0.0.1:12345',
      id: 1,
      tls: false,
      type: 'ConnectionOpened',
    })
    sendEvent({
      command: 'EHLO example.com',
      id: 1,
      state_before: 'Connected',
      type: 'CommandReceived',
    })

    const conn = result.current.connections.get(1)
    expect(conn?.lines).toHaveLength(1)
    expect(conn?.lines[0].direction).toBe('client')
    expect(conn?.lines[0].text).toBe('EHLO example.com')
    expect(conn?.state).toBe('Connected')
  })

  it('handles ResponseSent event', async () => {
    const { result } = await renderSmtpEvents()

    act(() => {
      mockWs.onopen?.()
    })
    sendEvent({
      addr: '127.0.0.1:12345',
      id: 1,
      tls: false,
      type: 'ConnectionOpened',
    })
    sendEvent({
      id: 1,
      response: '250 OK',
      state_after: 'MailFrom',
      type: 'ResponseSent',
    })

    const conn = result.current.connections.get(1)
    expect(conn?.lines).toHaveLength(1)
    expect(conn?.lines[0].direction).toBe('server')
    expect(conn?.lines[0].text).toBe('250 OK')
    expect(conn?.state).toBe('MailFrom')
  })

  it('handles TlsUpgraded event', async () => {
    const { result } = await renderSmtpEvents()

    act(() => {
      mockWs.onopen?.()
    })
    sendEvent({
      addr: '127.0.0.1:12345',
      id: 1,
      tls: false,
      type: 'ConnectionOpened',
    })
    expect(result.current.connections.get(1)?.tls).toBe(false)

    sendEvent({ id: 1, type: 'TlsUpgraded' })
    expect(result.current.connections.get(1)?.tls).toBe(true)
  })

  it('discards stale live sessions on reconnect and retains the event history', async () => {
    const { result } = await renderSmtpEvents()

    const firstWs = mockWs
    const opened = { addr: '127.0.0.1:12345', id: 1, tls: false, type: 'ConnectionOpened' } as const
    sendEvent(opened)

    act(() => {
      firstWs.onclose?.()
    })

    expect(result.current.connections.size).toBe(0)
    expect(result.current.events).toEqual([opened])
    act(() => {
      vi.advanceTimersByTime(2000)
    })

    expect(mockWs).not.toBe(firstWs)
    act(() => firstWs.onmessage?.({ data: JSON.stringify(opened) }))
    expect(result.current.connections.size).toBe(0)
    sendEvent({ ...opened, id: 2 })
    expect([...result.current.connections.keys()]).toEqual([2])
  })

  it('polls status on mount', async () => {
    await renderSmtpEvents()

    // fetch is called once immediately for status
    expect(mockFetch).toHaveBeenCalledWith('/api/status')
  })

  it('closes ws on unmount', async () => {
    const { unmount } = await renderSmtpEvents()
    const ws = mockWs

    unmount()

    expect(ws.close).toHaveBeenCalled()
    act(() => {
      ws.onclose?.()
      vi.advanceTimersByTime(5000)
    })
    expect(mockWs).toBe(ws)
  })

  it('reconnects on online event when socket is closed', async () => {
    const listeners: Record<string, ((ev?: unknown) => void)[]> = {}
    vi.spyOn(window, 'addEventListener').mockImplementation((type, fn) => {
      ;(listeners[type as string] ||= []).push(fn as (ev?: unknown) => void)
    })
    vi.spyOn(window, 'removeEventListener').mockImplementation(() => {})

    await renderSmtpEvents()
    const firstWs = mockWs
    firstWs.readyState = 3 // CLOSED

    act(() => {
      for (const fn of listeners.online ?? []) fn()
    })

    expect(mockWs).not.toBe(firstWs)
  })

  it('does not reconnect on online event when socket is open', async () => {
    const listeners: Record<string, ((ev?: unknown) => void)[]> = {}
    vi.spyOn(window, 'addEventListener').mockImplementation((type, fn) => {
      ;(listeners[type as string] ||= []).push(fn as (ev?: unknown) => void)
    })
    vi.spyOn(window, 'removeEventListener').mockImplementation(() => {})

    await renderSmtpEvents()
    const firstWs = mockWs
    firstWs.readyState = 1 // OPEN

    act(() => {
      for (const fn of listeners.online ?? []) fn()
    })

    expect(mockWs).toBe(firstWs)
  })

  it('cancels reconnect timer on offline event', async () => {
    const listeners: Record<string, ((ev?: unknown) => void)[]> = {}
    vi.spyOn(window, 'addEventListener').mockImplementation((type, fn) => {
      ;(listeners[type as string] ||= []).push(fn as (ev?: unknown) => void)
    })
    vi.spyOn(window, 'removeEventListener').mockImplementation(() => {})

    await renderSmtpEvents()

    // schedule a reconnect, then fire offline before it runs
    act(() => {
      mockWs.onclose?.()
    })
    const beforeCount = mockWs ? 1 : 0
    act(() => {
      for (const fn of listeners.offline ?? []) fn()
    })

    // advance past the reconnect delay — no new ws should be constructed
    const wsBefore = mockWs
    act(() => {
      vi.advanceTimersByTime(5000)
    })
    expect(mockWs).toBe(wsBefore)
    expect(beforeCount).toBe(1)
  })

  it('closes ws when error fires', async () => {
    await renderSmtpEvents()
    const ws = mockWs

    act(() => {
      ws.onerror?.()
    })

    expect(ws.close).toHaveBeenCalled()
  })

  it('ignores malformed JSON messages', async () => {
    await renderSmtpEvents()

    expect(() =>
      act(() => {
        mockWs.onmessage?.({ data: 'not-json' })
      })
    ).not.toThrow()
  })

  it('skips initial connect when offline', async () => {
    vi.stubGlobal('navigator', { onLine: false })

    const { result } = await renderSmtpEvents()

    expect(result.current.connected).toBe(false)
  })
})
