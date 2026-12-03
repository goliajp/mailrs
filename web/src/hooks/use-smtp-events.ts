import type { ConnectionInfo, ConversationLine, ServerStatus, SmtpEvent } from '@/lib/types'

import { useCallback, useEffect, useState } from 'react'

import { http } from '@/lib/http'
import { managementLoginFor } from '@/lib/management-pages'

function getWsUrl() {
  const proto = location.protocol === 'https:' ? 'wss:' : 'ws:'
  // the upgrade carries the session cookie; nothing goes in the URL
  return `${proto}//${location.host}${SMTP_WS_PATH}`
}

// The monitor's own stream. `/api/events` is the inbox feed and carries
// a different event vocabulary entirely — pointing this hook at it is
// why the page reported "connected" and showed nothing for as long as
// the four-process split has existed.
//
// Spelled as its own literal rather than interpolated into the URL
// above: `scripts/check-dead-routes.sh` scans for path literals, and a
// path that only ever appears glued to a `${...}` is a path the gate
// cannot see a caller for.
const SMTP_WS_PATH = '/api/events/smtp'
const STATUS_URL = '/api/status'

export function useSmtpEvents() {
  const [connections, setConnections] = useState<Map<number, ConnectionInfo>>(new Map())
  const [events, setEvents] = useState<SmtpEvent[]>([])
  const [status, setStatus] = useState<null | ServerStatus>(null)
  const [connected, setConnected] = useState(false)

  const handleEvent = useCallback((event: SmtpEvent) => {
    setEvents((prev) => [...prev.slice(-500), event])

    setConnections((prev) => {
      const next = new Map(prev)

      switch (event.type) {
        case 'Authenticated': {
          const conn = next.get(event.id)
          if (conn) {
            next.set(event.id, { ...conn, authenticated: event.username })
          }
          break
        }

        case 'CommandReceived': {
          const conn = next.get(event.id)
          if (conn) {
            const line: ConversationLine = {
              direction: 'client',
              text: event.command,
              timestamp: Date.now(),
            }
            next.set(event.id, {
              ...conn,
              lines: [...conn.lines, line],
              state: event.state_before,
            })
          }
          break
        }

        case 'ConnectionClosed':
          next.delete(event.id)
          break

        case 'ConnectionOpened':
          next.set(event.id, {
            addr: event.addr,
            id: event.id,
            lines: [],
            state: 'Connected',
            tls: event.tls,
          })
          break

        case 'ResponseSent': {
          const conn = next.get(event.id)
          if (conn) {
            const line: ConversationLine = {
              direction: 'server',
              text: event.response,
              timestamp: Date.now(),
            }
            next.set(event.id, {
              ...conn,
              lines: [...conn.lines, line],
              state: event.state_after,
            })
          }
          break
        }

        case 'TlsUpgraded': {
          const conn = next.get(event.id)
          if (conn) {
            next.set(event.id, { ...conn, tls: true })
          }
          break
        }
      }

      return next
    })
  }, [])

  useEffect(() => {
    let ws: WebSocket
    let retryTimeout: ReturnType<typeof setTimeout>
    let retryDelay = 1000
    const RETRY_MAX = 30_000

    const connect = () => {
      if (!navigator.onLine) return
      clearTimeout(retryTimeout)
      const socket = new WebSocket(getWsUrl())
      ws = socket

      ws.onopen = () => {
        if (ws !== socket) return
        setConnected(true)
        retryDelay = 1000
      }
      ws.onclose = (event) => {
        if (ws !== socket) return
        setConnected(false)
        // A session can close while the event stream is unavailable.
        setConnections(new Map())
        if (event?.code === 1008) {
          setEvents([])
          window.location.assign(managementLoginFor('/protocol'))
          return
        }
        retryTimeout = setTimeout(connect, retryDelay)
        retryDelay = Math.min(retryDelay * 2, RETRY_MAX)
      }
      ws.onerror = () => socket.close()
      ws.onmessage = (msg) => {
        if (ws !== socket) return
        try {
          const event = JSON.parse(msg.data) as SmtpEvent
          handleEvent(event)
        } catch {
          // ignore malformed messages
        }
      }
    }

    const onOnline = () => {
      retryDelay = 1000
      if (!ws || (ws.readyState !== WebSocket.OPEN && ws.readyState !== WebSocket.CONNECTING)) {
        connect()
      }
    }
    const onOffline = () => clearTimeout(retryTimeout)

    window.addEventListener('online', onOnline)
    window.addEventListener('offline', onOffline)

    connect()
    return () => {
      clearTimeout(retryTimeout)
      window.removeEventListener('online', onOnline)
      window.removeEventListener('offline', onOffline)
      if (ws) {
        ws.onclose = null
        ws.close()
      }
    }
  }, [handleEvent])

  useEffect(() => {
    const poll = () => {
      http(STATUS_URL)
        .then((r) => r.json())
        .then((data) => setStatus(data as ServerStatus))
        .catch(() => {})
    }
    poll()
    const interval = setInterval(poll, 3000)
    return () => clearInterval(interval)
  }, [])

  return { connected, connections, events, status }
}
