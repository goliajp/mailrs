import type {
  ConversationSummary,
  MailboxChangedEvent,
  NewMessageEvent,
  SmtpEvent,
} from '@/lib/types'

import { useAtomValue, useSetAtom } from 'jotai'
import { useEffect, useRef } from 'react'

import { useSelectedThreadId } from '@/hooks/use-current-list'
import { langAtom, translate } from '@/i18n'
import { announce } from '@/lib/announce'
import { lastLocalChangeAt } from '@/lib/mail-cache'
import { showNewMailNotice } from '@/lib/new-mail-notice'
import { playNotificationSound } from '@/lib/notification-sound'
import { queryClient } from '@/lib/query-client'
import { mailKeys } from '@/lib/query-keys'
import { isTeamEvent, onTeamEvent, type TeamEvent } from '@/lib/team-events'
import { onMailboxChanged, onNewMessage, refreshMailState } from '@/reducers/events/conversation'
import { notificationsAtom, notificationSoundAtom } from '@/store/settings'
import { connectionStatusAtom } from '@/store/ui'

// shallow equality over the conversation fields ConversationItem actually
// renders. Used to preserve object identity across refetches so memo'd
// rows don't re-render when their payload is unchanged. Exported for tests
// and for chat.tsx's bridge from query data to legacy atoms.
export function shallowEqualConvo(a: ConversationSummary, b: ConversationSummary): boolean {
  if (a === b) return true
  if (
    a.thread_id !== b.thread_id ||
    a.subject !== b.subject ||
    a.snippet !== b.snippet ||
    a.last_date !== b.last_date ||
    a.unread_count !== b.unread_count ||
    a.message_count !== b.message_count ||
    a.flagged !== b.flagged ||
    a.pinned !== b.pinned ||
    a.archived !== b.archived
  ) {
    return false
  }
  if (a.participants.length !== b.participants.length) return false
  for (let i = 0; i < a.participants.length; i++) {
    if (a.participants[i] !== b.participants[i]) return false
  }
  return true
}

const POLL_INTERVAL = 60_000
const WS_PING_INTERVAL = 30_000
const RECONNECT_BASE = 1_000
const RECONNECT_MAX = 30_000

/// `onOpen` opens a conversation, for a click on a new-mail notice.
export function useMailEvents(user: string, onOpen?: (threadId: string) => void) {
  const onOpenRef = useRef(onOpen)
  onOpenRef.current = onOpen
  const setConnectionStatus = useSetAtom(connectionStatusAtom)
  const selectedThreadId = useSelectedThreadId()
  const selectedRef = useRef(selectedThreadId)
  selectedRef.current = selectedThreadId
  const notificationsEnabled = useAtomValue(notificationsAtom)
  const notificationsRef = useRef(notificationsEnabled)
  notificationsRef.current = notificationsEnabled
  const soundEnabled = useAtomValue(notificationSoundAtom)
  const soundRef = useRef(soundEnabled)
  soundRef.current = soundEnabled
  const lang = useAtomValue(langAtom)
  const langRef = useRef(lang)
  langRef.current = lang

  const wsRef = useRef<null | WebSocket>(null)
  const reconnectTimer = useRef<ReturnType<typeof setTimeout>>(null)
  const pingTimer = useRef<ReturnType<typeof setInterval>>(null)
  const pollTimer = useRef<ReturnType<typeof setInterval>>(null)

  useEffect(() => {
    if (!user) return
    let closed = false
    let reconnectDelay = RECONNECT_BASE

    // Refetch everything the reader is shown. RQ deduplicates concurrent
    // calls, so a burst still collapses to one round-trip per query.
    //
    // This invalidated `mailKeys.conversations()` until 2026-11-02, a key
    // no query had used since the lists moved to `conversationKeys`: a
    // reconnect, a return to the tab and the offline poll all refreshed
    // nothing, and the unread badge kept the count it loaded with.
    const invalidateAllMail = () => {
      refreshMailState(queryClient, { lists: true })
      const tid = selectedRef.current
      if (tid) {
        queryClient.invalidateQueries({ queryKey: mailKeys.thread(tid) }).catch(() => {})
      }
    }

    function connect() {
      if (closed) return
      if (!navigator.onLine) {
        setConnectionStatus('offline')
        return
      }
      if (
        wsRef.current?.readyState === WebSocket.OPEN ||
        wsRef.current?.readyState === WebSocket.CONNECTING
      )
        return
      if (reconnectTimer.current) clearTimeout(reconnectTimer.current)
      setConnectionStatus('connecting')
      if (pingTimer.current) clearInterval(pingTimer.current)

      const proto = location.protocol === 'https:' ? 'wss:' : 'ws:'
      // the upgrade carries the session cookie; nothing goes in the URL
      const ws = new WebSocket(`${proto}//${location.host}/api/events`)
      wsRef.current = ws

      ws.onopen = () => {
        if (closed || wsRef.current !== ws) return
        reconnectDelay = RECONNECT_BASE
        setConnectionStatus('connected')
        // **Refetch on connect.** Events live in kevy for five minutes
        // (`live_sync.rs::publish_new_mail`, SET+EXPIRE 300), and the
        // comment there says a consumer offline longer than that "is
        // fine because the frontend refetches full state on WS
        // reconnect". It did not: this handler reset the backoff, set
        // the status and started the ping, and nothing else.
        //
        // With `staleTime: Infinity` on the thread query that is not a
        // gap of five minutes but a permanent one — a thread opened
        // before a reply arrives stays at the message count it had,
        // through navigation and through reload, because the cache is
        // persisted. Reported 2026-09-01: the list row carried the
        // reply's timestamp and the conversation pane showed two
        // messages where the server had three.
        invalidateAllMail()
        pingTimer.current = setInterval(() => {
          if (ws.readyState === WebSocket.OPEN) {
            ws.send('ping')
          }
        }, WS_PING_INTERVAL)
      }

      ws.onmessage = (e) => {
        if (closed || wsRef.current !== ws) return
        try {
          const parsed: unknown = JSON.parse(e.data)
          if (
            !parsed ||
            typeof parsed !== 'object' ||
            typeof (parsed as { type?: unknown }).type !== 'string'
          ) {
            return
          }
          if (isTeamEvent(parsed as { type: string })) {
            onTeamEvent(parsed as TeamEvent)
            return
          }
          const event = parsed as MailboxChangedEvent | NewMessageEvent | SmtpEvent
          if (event.type === 'MailboxChanged') {
            // the server addresses it by the stored, lowercased address
            if (event.user.toLowerCase() === user.toLowerCase()) {
              onMailboxChanged(queryClient, Date.now(), lastLocalChangeAt())
            }
            return
          }
          if (event.type === 'NewMessage') {
            const msg = event
            if (msg.user === user) {
              // Surgical cache update instead of a blanket
              // `invalidateQueries` over every conversation list
              // — that variant marks every cached filter stale and
              // refetches all loaded pages of the active filter on every
              // received mail. For existing threads (the common case
              // when replies arrive in an ongoing conversation) we can
              // patch the cached entry in place and move it to the top
              // of page 0 with zero network. For genuinely new threads
              // we still need the server's filter logic — but invalidate
              // only the cache that doesn't already know the thread,
              // not every conversations-shaped cache the user ever
              // visited.
              // v2.1 phase-4: cache mutation is now a pure reducer
              // (`reducers/events/conversation.ts::onNewMessage`).
              // The hook layer just dispatches; every "how do we
              // patch RQ on this event" decision is testable in
              // isolation. Local `patchConversationCaches` kept until
              // the next Phase pass cleans it up.
              onNewMessage(queryClient, msg)
              queryClient.invalidateQueries({ queryKey: mailKeys.categories([]) }).catch(() => {})
              // also bust the thread the event belongs to, if it's the one
              // we're viewing
              if (selectedRef.current && msg.thread_id === selectedRef.current) {
                queryClient
                  .invalidateQueries({ queryKey: mailKeys.thread(selectedRef.current) })
                  .catch(() => {})
              }

              // Mail held for review refreshes what is shown, Review
              // included, and is not announced: no sound, desktop notice
              // or screen-reader line naming the scam's sender.
              if (msg.held === true) return
              announce(
                translate(langRef.current, 'live.newMail', {
                  sender: msg.sender,
                  subject: msg.subject || msg.snippet,
                })
              )
              if (notificationsRef.current) {
                if (soundRef.current) playNotificationSound()
                showNewMailNotice(msg, (threadId) => onOpenRef.current?.(threadId))
              }
            }
          }
        } catch {
          // ignore
        }
      }

      ws.onclose = () => {
        if (closed || wsRef.current !== ws) return
        wsRef.current = null
        if (pingTimer.current) clearInterval(pingTimer.current)
        setConnectionStatus(navigator.onLine ? 'connecting' : 'offline')
        if (navigator.onLine) {
          reconnectTimer.current = setTimeout(connect, reconnectDelay)
          reconnectDelay = Math.min(reconnectDelay * 2, RECONNECT_MAX)
        }
      }

      ws.onerror = () => {
        ws.close()
      }
    }

    connect()

    // periodic polling as fallback — only when WS is not connected and tab is visible
    function startPolling() {
      if (pollTimer.current) clearInterval(pollTimer.current)
      pollTimer.current = setInterval(() => {
        if (document.hidden) return
        if (wsRef.current?.readyState === WebSocket.OPEN) return
        invalidateAllMail()
      }, POLL_INTERVAL)
    }
    startPolling()

    function onVisibilityChange() {
      if (document.visibilityState === 'visible') {
        invalidateAllMail()
        connect()
      }
    }
    document.addEventListener('visibilitychange', onVisibilityChange)

    function onOnline() {
      reconnectDelay = RECONNECT_BASE
      connect()
      invalidateAllMail()
    }

    function onOffline() {
      if (pingTimer.current) clearInterval(pingTimer.current)
      const ws = wsRef.current
      wsRef.current = null
      ws?.close()
      if (reconnectTimer.current) clearTimeout(reconnectTimer.current)
      setConnectionStatus('offline')
    }

    window.addEventListener('online', onOnline)
    window.addEventListener('offline', onOffline)

    return () => {
      closed = true
      if (reconnectTimer.current) clearTimeout(reconnectTimer.current)
      if (pingTimer.current) clearInterval(pingTimer.current)
      if (pollTimer.current) clearInterval(pollTimer.current)
      document.removeEventListener('visibilitychange', onVisibilityChange)
      window.removeEventListener('online', onOnline)
      window.removeEventListener('offline', onOffline)
      wsRef.current?.close()
      wsRef.current = null
    }
  }, [user, setConnectionStatus])
}

// v2.1 phase-4: the previous local `patchConversationCaches` moved to
// `reducers/events/conversation.ts::onNewMessage`. This hook now
// dispatches to that reducer — see the onmessage handler above.
