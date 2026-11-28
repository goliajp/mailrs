import type { ConnectionInfo, SmtpEvent } from '@/lib/types'

import { useEffect, useRef, useState } from 'react'

import { useSmtpEvents } from '@/hooks/use-smtp-events'
import { either, type Key, type Translate, useT } from '@/i18n'
import { formatUptime } from '@/lib/format'

// Format a counter that may legitimately be `null` from the backend.
// A `null` here means "this webapi process does not observe that
// counter" (see /api/status handler); render `-` so users can tell
// "unknown" apart from "zero".
function fmt(n: null | number | undefined): string {
  if (n == null) return '-'
  return n.toLocaleString('en-US')
}

const EVENT_COLORS: Record<string, string> = {
  Authenticated: 'text-info',
  CommandReceived: 'text-accent',
  ConnectionClosed: 'text-danger',
  ConnectionOpened: 'text-success',
  MessageDelivered: 'text-success',
  ResponseSent: 'text-warning',
  TlsUpgraded: 'text-accent',
}

const panels = [
  { label: 'monitor.sessionsTab', name: 'sessions' },
  { label: 'monitor.conversationTitle', name: 'conversation' },
  { label: 'monitor.eventsLabel', name: 'events' },
] as const
type Panel = (typeof panels)[number]['name']

export function Protocol() {
  const t = useT()
  const { connected, connections, events, status } = useSmtpEvents()
  const [selectedId, setSelectedId] = useState<null | number>(null)

  const [panel, setPanel] = useState<Panel>('sessions')
  const conversationButton = useRef<HTMLButtonElement>(null)

  const connList = Array.from(connections.values())
  const selectedConn = selectedId !== null ? (connections.get(selectedId) ?? null) : null

  return (
    <main className="flex h-full min-h-[26rem] flex-col lg:min-h-0">
      {/* header */}
      <div className="border-border flex items-center justify-between border-b px-4 py-3">
        <div>
          <h1 className="text-lg font-semibold">{t('monitor.title')}</h1>
          <p className="text-fg-muted mt-0.5 text-sm">{t('monitor.subtitle')}</p>
        </div>
        <div aria-live="polite" className="flex items-center gap-2" role="status">
          <div className={`h-2.5 w-2.5 rounded-full ${connected ? 'bg-success' : 'bg-danger'}`} />
          <span className="text-fg-muted text-xs">
            {t(either(connected, 'monitor.connected', 'monitor.disconnected'))}
          </span>
        </div>
      </div>

      {/* status cards. Backend nulls a counter when this webapi process
       * can't observe it directly (fastcore split: SMTP counters live in
       * mailrs-receiver, not here). Show `-` for those instead of a
       * misleading zero. */}
      <div className="border-border grid grid-cols-2 gap-3 border-b px-6 py-3 md:grid-cols-4">
        <StatusCard
          color="text-success"
          label={t('monitor.active')}
          value={fmt(status?.active_connections)}
        />
        <StatusCard
          color="text-accent"
          label={t('monitor.total')}
          value={fmt(status?.total_connections)}
        />
        <StatusCard
          color="text-warning"
          label={t('monitor.delivered')}
          value={fmt(status?.total_messages)}
        />
        <StatusCard
          color="text-fg-secondary"
          label={t('monitor.uptime')}
          value={formatUptime(status?.receiver_uptime_secs)}
        />
      </div>

      <div
        aria-label={t('monitor.title')}
        className="border-border flex border-b lg:hidden"
        role="group"
      >
        {panels.map(({ label, name }) => (
          <button
            aria-pressed={panel === name}
            className="text-fg-muted aria-pressed:border-accent aria-pressed:text-fg min-h-11 flex-1 border-b-2 border-transparent px-2 text-sm aria-pressed:font-medium"
            key={name}
            onClick={() => setPanel(name)}
            ref={name === 'conversation' ? conversationButton : undefined}
            type="button"
          >
            {t(label)}
          </button>
        ))}
      </div>
      <div className="flex min-h-0 flex-1 overflow-hidden">
        {/* left: connection list */}
        <section
          aria-label={t('monitor.sessionsLabel')}
          className={`border-border min-w-0 flex-1 flex-col lg:flex lg:w-72 lg:flex-none lg:border-r ${panel === 'sessions' ? 'flex' : 'hidden'}`}
        >
          <div className="border-border text-fg-muted border-b px-4 py-2 text-xs font-medium tracking-wider uppercase">
            {connected
              ? t('monitor.sessions', { count: connList.length })
              : t('monitor.sessionsLabel')}
          </div>
          <div className="flex-1 space-y-1 overflow-y-auto p-2">
            {connList.map((conn) => (
              <ConnectionRow
                conn={conn}
                key={conn.id}
                onClick={() => {
                  setSelectedId(conn.id)
                  setPanel('conversation')
                  conversationButton.current?.focus()
                }}
                selected={conn.id === selectedId}
              />
            ))}
            {connList.length === 0 && (
              <div className="text-fg-muted p-4 text-center text-xs">
                {t(either(connected, 'monitor.noConnections', 'monitor.sessionsUnavailable'))}
              </div>
            )}
          </div>
        </section>

        {/* center: conversation */}
        <section
          aria-label={t('monitor.conversation')}
          className={`min-w-0 flex-1 flex-col lg:flex ${panel === 'conversation' ? 'flex' : 'hidden'}`}
        >
          <div className="border-border text-fg-muted border-b px-4 py-2 text-xs font-medium tracking-wider uppercase">
            {sessionTitle(selectedConn, t)}
          </div>
          <div className="flex-1 overflow-hidden">
            <ConversationView conn={selectedConn} />
          </div>
        </section>

        {/* right: event log */}
        <section
          aria-label={t('monitor.eventsLabel')}
          className={`border-border min-w-0 flex-1 flex-col lg:flex lg:w-96 lg:flex-none lg:border-l ${panel === 'events' ? 'flex' : 'hidden'}`}
        >
          <div className="border-border text-fg-muted border-b px-4 py-2 text-xs font-medium tracking-wider uppercase">
            {t('monitor.events', { count: events.length })}
          </div>
          <div className="flex-1 overflow-hidden">
            <EventLog events={events} />
          </div>
        </section>
      </div>
    </main>
  )
}

function ConnectionRow({
  conn,
  onClick,
  selected,
}: {
  conn: ConnectionInfo
  onClick: () => void
  selected: boolean
}) {
  return (
    <button
      aria-pressed={selected}
      className={`flex w-full items-center gap-3 rounded px-3 py-2 text-left text-sm transition-colors ${
        selected ? 'bg-accent/20 text-fg' : 'text-fg-secondary hover:bg-bg-secondary'
      }`}
      onClick={onClick}
      type="button"
    >
      <span className="text-fg-muted font-mono text-xs">#{conn.id}</span>
      <span className="truncate">{conn.addr}</span>
      <div className="ml-auto flex items-center gap-1.5">
        {conn.tls && (
          <span className="bg-success/10 text-success rounded-md px-1.5 py-0.5 text-xs">TLS</span>
        )}
        {conn.authenticated && (
          <span className="bg-accent/10 text-accent rounded-md px-1.5 py-0.5 text-xs">
            {conn.authenticated}
          </span>
        )}
        <span className="bg-bg-secondary text-fg-muted rounded px-1.5 py-0.5 text-xs">
          {conn.state}
        </span>
      </div>
    </button>
  )
}

function ConversationView({ conn }: { conn: ConnectionInfo | null }) {
  const t = useT()
  const scrollRef = useRef<HTMLDivElement>(null)

  useEffect(() => {
    scrollRef.current?.scrollTo({
      behavior: 'smooth',
      top: scrollRef.current.scrollHeight,
    })
  }, [conn?.lines.length])

  if (!conn) {
    return (
      <div className="text-fg-muted flex h-full items-center justify-center text-sm">
        {t('monitor.selectConnection')}
      </div>
    )
  }

  return (
    <div className="h-full space-y-2 overflow-y-auto p-4" ref={scrollRef}>
      {conn.lines.map((line, i) => {
        const isServer = line.direction === 'server'
        return (
          <div className={`flex gap-2 ${isServer ? '' : 'flex-row-reverse'}`} key={i}>
            <div
              aria-label={t(sideLabel(isServer))}
              className={`flex h-6 w-6 shrink-0 items-center justify-center rounded-full text-xs font-bold ${
                isServer ? 'bg-success/10 text-success' : 'bg-accent/10 text-accent'
              }`}
            >
              {isServer ? 'S' : 'C'}
            </div>
            <div
              className={`max-w-[80%] rounded-md px-3 py-1.5 font-mono text-xs leading-relaxed wrap-anywhere ${
                isServer ? 'bg-bg-secondary text-success' : 'bg-bg-secondary text-accent'
              }`}
            >
              {line.text.split('\r\n').map((l, j) => (
                <div key={j}>{l || ' '}</div>
              ))}
            </div>
          </div>
        )
      })}
      {conn.lines.length === 0 && (
        <div className="text-fg-muted text-sm">{t('monitor.waiting')}</div>
      )}
    </div>
  )
}

function EventBadge({ type }: { type: string }) {
  return (
    <span className={`shrink-0 ${EVENT_COLORS[type] ?? 'text-fg-muted'}`}>
      {type.replace(/([A-Z])/g, ' $1').trim()}
    </span>
  )
}

function EventLog({ events }: { events: SmtpEvent[] }) {
  const t = useT()
  const scrollRef = useRef<HTMLDivElement>(null)

  useEffect(() => {
    scrollRef.current?.scrollTo({
      behavior: 'smooth',
      top: scrollRef.current.scrollHeight,
    })
  }, [events.length])

  return (
    <div className="h-full space-y-1 overflow-y-auto p-3" ref={scrollRef}>
      {events
        .slice()
        .reverse()
        .slice(0, 100)
        .map((event, i) => (
          <div className="flex items-center gap-2 rounded-md px-2 py-1 font-mono text-xs" key={i}>
            <span className="text-fg-muted">#{event.id}</span>
            <EventBadge type={event.type} />
            <span className="text-fg-muted min-w-0 wrap-anywhere lg:truncate">
              {formatEvent(event)}
            </span>
          </div>
        ))}
      {events.length === 0 && <div className="text-fg-muted text-xs">{t('monitor.noEvents')}</div>}
    </div>
  )
}

function formatEvent(event: SmtpEvent): string {
  switch (event.type) {
    case 'Authenticated':
      return event.username
    case 'CommandReceived':
      return event.command
    case 'ConnectionClosed':
      return 'closed'
    case 'ConnectionOpened':
      return `${event.addr}${event.tls ? ' (TLS)' : ''}`
    case 'MessageDelivered':
      return `${event.from} → ${event.to.join(', ')} (${event.size}B)`
    case 'MessageQueued':
      return `${event.from} → ${event.to.join(', ')}`
    case 'ResponseSent':
      return event.response.split('\r\n')[0] ?? ''
    case 'SpamRejected':
      return event.reason
    case 'TlsUpgraded':
      return 'TLS handshake complete'
    default:
      return ''
  }
}

function sessionTitle(conn: ConnectionInfo | null | undefined, t: Translate): string {
  if (conn) return t('monitor.session', { addr: conn.addr, id: conn.id })
  return t('monitor.conversationTitle')
}

function sideLabel(server: boolean): Key {
  if (server) return 'monitor.server'
  return 'monitor.client'
}

function StatusCard({
  color,
  label,
  value,
}: {
  color: string
  label: string
  value: number | string
}) {
  return (
    <div className="border-border bg-bg-secondary rounded-lg border p-3">
      <div className="text-fg-muted text-xs">{label}</div>
      <div className={`mt-1 text-2xl font-bold tabular-nums ${color}`}>{value}</div>
    </div>
  )
}
