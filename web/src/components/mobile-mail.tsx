import type { ThreadMessage } from '@/lib/types'

import { useAtomValue, useSetAtom } from 'jotai'
// mobile-mail.tsx — complete mobile email experience
// replaces desktop Chat (MPaneGroup/MPane) with full-screen view switching
// shares data layer (atoms, API) but independent UI
import { ArrowLeft, Mail, MessageSquare, Reply } from 'lucide-react'
import { useEffect, useRef, useState } from 'react'

import { CallbackNumberNotice } from '@/components/callback-number-notice'
import { FraudVerdictPanel } from '@/components/fraud-verdict-panel'
import { InviteCard } from '@/components/invite-card'
import { MessageBubble } from '@/components/message-bubble'
import { ReplyBox, type ReplyMode } from '@/components/reply-box'
import { SenderAvatar } from '@/components/sender-avatar'
import { UnsubscribeFooter } from '@/components/unsubscribe-footer'
import {
  useConversationRows,
  useCurrentThreadMessages,
  useSelectedThreadId,
} from '@/hooks/use-current-list'
import { useThreadQuery } from '@/hooks/use-mail-queries'
import { useMarkReadOnOpen } from '@/hooks/use-mark-read-on-open'
import { useT } from '@/i18n'
import { extractEmail, extractName } from '@/lib/avatar'
import { formatDate, formatFullDate } from '@/lib/format'
import { ownName } from '@/lib/own-name'
import { replyAddressees } from '@/lib/recipients'
import { verifiedSender } from '@/lib/sender-identity'
import { authAtom } from '@/store/auth'
import { mobileViewAtom, selectedDomainsAtom } from '@/store/ui'

/**
 * Stable empty-array reference so `?? []` doesn't manufacture a fresh
 * array reference on every render — matches ThreadView's convention.
 */
const EMPTY_MESSAGES: readonly ThreadMessage[] = []

// ─── mobile mail router ─────────────────────────────────────

export function MobileMail() {
  const mobileView = useAtomValue(mobileViewAtom)

  switch (mobileView) {
    case 'conversation':
      return <MobileConversationView />
    case 'reply':
      return <MobileReplyView />
    case 'thread':
      return <MobileThreadView />
    default:
      return null
  }
}

// ─── thread view (full-screen email reader) ──────────────────

function MobileConversationView() {
  const t = useT()
  // v2.1 phase-5d: read thread messages from RQ instead of the atom.
  const messages = useCurrentThreadMessages()
  const auth = useAtomValue(authAtom)
  const myEmail = auth?.address ?? ''
  const setMobileView = useSetAtom(mobileViewAtom)
  // v2.1 phase-5b: reader migrated off `conversationsAtom` — reads
  // directly from the same RQ cache line the mail list owns.
  const { rows: conversations } = useConversationRows()
  const selectedId = useSelectedThreadId()
  const conversation = conversations.find((c) => c.thread_id === selectedId)
  const bottomRef = useRef<HTMLDivElement>(null)

  useEffect(() => {
    bottomRef.current?.scrollIntoView({ behavior: 'instant' })
  }, [messages.length])

  return (
    <div className="flex h-full flex-col">
      {/* header */}
      <div className="border-border flex shrink-0 items-center gap-2 border-b px-3 py-2">
        <button
          aria-label={t('mobile.backToThread')}
          className="touch-target text-fg-muted hover:text-fg -ml-1 p-1"
          onClick={() => setMobileView('thread')}
          type="button"
        >
          <ArrowLeft className="h-5 w-5" />
        </button>
        <div className="min-w-0 flex-1">
          <h2 className="truncate text-sm font-semibold">
            {t('mobile.conversationCount', { count: messages.length })}
          </h2>
          <p className="text-fg-muted truncate text-xs">
            {conversation?.subject || t('mobile.noSubject')}
          </p>
        </div>
      </div>

      {/* message timeline — scrollable */}
      <div className="min-h-0 flex-1 overflow-y-auto px-4 py-3">
        <div className="space-y-3">
          {messages.map((msg) => {
            const name = extractName(msg.sender)
            const isOwn = extractEmail(msg.sender) === myEmail
            const text = msg.text_body || msg.summary || ''
            const preview = text.length > 200 ? text.slice(0, 200) + '...' : text

            return (
              <div className="border-border flex gap-3 border-b pb-3 last:border-b-0" key={msg.uid}>
                <SenderAvatar sender={msg.sender} size={28} />
                <div className="min-w-0 flex-1">
                  <div className="flex items-center gap-2">
                    <span
                      className={`truncate text-xs font-medium ${isOwn ? 'text-accent' : 'text-fg'}`}
                    >
                      {ownName(isOwn, name)}
                    </span>
                    <span className="text-fg-muted text-tiny shrink-0">
                      {formatDate(msg.internal_date)}
                    </span>
                  </div>
                  <p className="text-fg-muted mt-0.5 text-xs leading-relaxed">{preview}</p>
                </div>
              </div>
            )
          })}
          <div ref={bottomRef} />
        </div>
      </div>

      {/* reply button at bottom */}
      <div className="border-border shrink-0 border-t px-4 py-3">
        <button
          className="bg-accent text-accent-fg flex w-full items-center justify-center gap-2 rounded-lg py-2.5 text-sm font-medium active:opacity-90"
          onClick={() => setMobileView('reply')}
          type="button"
        >
          <Reply className="h-4 w-4" />
          {t('read.reply')}
        </button>
      </div>
    </div>
  )
}

// ─── conversation timeline view ──────────────────────────────

function MobileReplyView() {
  const t = useT()
  const auth = useAtomValue(authAtom)
  const selectedId = useSelectedThreadId()
  const messages = useCurrentThreadMessages()
  const setMobileView = useSetAtom(mobileViewAtom)
  const { rows: conversations } = useConversationRows()
  const conversation = conversations.find((c) => c.thread_id === selectedId)

  const canCloseRef = useRef<() => Promise<boolean>>(null)
  const [replyMode, setReplyMode] = useState<ReplyMode>('reply')
  const lastMsg = messages[messages.length - 1]
  const subject = conversation?.subject || lastMsg?.subject || '(no subject)'

  // bounce back to thread if there's nothing to reply to. Doing this in a
  // useEffect (not directly during render) avoids the React "setState
  // during render" warning + cascading re-render.
  const shouldBounce = !selectedId || !lastMsg
  useEffect(() => {
    if (shouldBounce) setMobileView('thread')
  }, [shouldBounce, setMobileView])
  if (shouldBounce) return null

  const recipients = replyAddressees(lastMsg, auth?.address ?? '')
  const originalTo = [lastMsg.recipients, lastMsg.cc].filter(Boolean).join(', ')

  return (
    <div className="flex h-full flex-col">
      {/* header */}
      <div className="border-border flex shrink-0 items-center gap-2 border-b px-3 py-2">
        <button
          aria-label={t('mobile.backToThread')}
          className="touch-target text-fg-muted hover:text-fg -ml-1 p-1"
          onClick={async () => {
            if (await canCloseRef.current?.()) setMobileView('thread')
          }}
          type="button"
        >
          <ArrowLeft className="h-5 w-5" />
        </button>
        <h2 className="min-w-0 flex-1 truncate text-sm font-semibold">{subject}</h2>
      </div>

      {/* The reply box takes the space that is left — and `flex flex-col`
          is what makes that true. ReplyBox's own root is `flex-1`, which
          resolves against nothing unless this is a flex container, so it
          sized to its content instead and the Send bar hung below the
          bottom of a box that clips. Invisible while the screen was tall
          enough to hold the content anyway; the moment the keyboard took
          336px it put Send under the keyboard, which is the thing the
          shell was shrunk to prevent. */}
      <div className="flex min-h-0 flex-1 flex-col overflow-hidden">
        <ReplyBox
          canCloseRef={canCloseRef}
          lastMessageId={lastMsg.message_id ?? ''}
          mode={replyMode}
          onModeChange={setReplyMode}
          onSent={() => setMobileView('thread')}
          originalBody={lastMsg.text_body || ''}
          originalDate={new Date(lastMsg.internal_date * 1000).toISOString()}
          originalFrom={lastMsg.sender}
          originalHtmlBody={lastMsg.html_body || null}
          originalTo={originalTo}
          replyAllRecipients={recipients.replyAll}
          replyRecipients={recipients.reply}
          subject={subject}
          threadId={selectedId}
        />
      </div>
    </div>
  )
}

// ─── full-screen reply view ──────────────────────────────────

function MobileThreadView() {
  const t = useT()
  const auth = useAtomValue(authAtom)
  const myEmail = auth?.address ?? ''
  const selectedId = useSelectedThreadId()
  const setMobileView = useSetAtom(mobileViewAtom)
  const { rows: conversations } = useConversationRows()

  const [selectedMsgIdx, setSelectedMsgIdx] = useState<null | number>(null)
  const scrollRef = useRef<HTMLDivElement>(null)

  // v2.1 2026-07-08: read `messages` straight from the RQ cache — the
  // desktop ThreadView already dropped its `useState` + bridge for the
  // same reason (repeated cache-hit round-trips leaked stale copies of
  // the previous thread's messages into the new thread's timeline).
  // Two independent mirrors would just recreate the same accumulation
  // path here.
  // the same domain scope the desktop pane reads the thread under
  const selectedDomains = useAtomValue(selectedDomainsAtom)
  const threadQuery = useThreadQuery(selectedId, selectedDomains)
  const loading = threadQuery.isPending && !!selectedId
  const messages: readonly ThreadMessage[] = threadQuery.data ?? EMPTY_MESSAGES

  // reset the active message pointer on thread switch; the auto-pick
  // below re-seeks to the last message once the new thread resolves.
  useEffect(() => {
    setSelectedMsgIdx(null)
  }, [selectedId])
  const lastResolvedRef = useRef<null | string>(null)
  useEffect(() => {
    if (!selectedId || !threadQuery.data) return
    if (lastResolvedRef.current === selectedId) return
    lastResolvedRef.current = selectedId
    if (threadQuery.data.length > 0) setSelectedMsgIdx(threadQuery.data.length - 1)
  }, [threadQuery.data, selectedId])

  useEffect(() => {
    scrollRef.current?.scrollTo(0, 0)
  }, [selectedId])

  // This view only renders while the phone is on the thread, so showing
  // is true whenever it is mounted. Until 2026-08-05 nothing here marked
  // anything read — the hidden desktop tree did it, which is also why it
  // happened without the mail being on screen.
  useMarkReadOnOpen(selectedId, true)

  const selectedMsg =
    selectedMsgIdx != null ? messages[selectedMsgIdx] : messages[messages.length - 1]
  const conversation = conversations.find((c) => c.thread_id === selectedId)
  const subject = conversation?.subject || selectedMsg?.subject || '(no subject)'

  if (!selectedId) return null

  return (
    <div className="flex h-full flex-col">
      {/* header */}
      <div className="border-border flex shrink-0 items-center gap-2 border-b px-3 py-2">
        <button
          aria-label={t('mobile.backToInbox')}
          className="touch-target text-fg-muted hover:text-fg -ml-1 p-1"
          onClick={() => setMobileView('list')}
          type="button"
        >
          <ArrowLeft className="h-5 w-5" />
        </button>
        <h2 className="min-w-0 flex-1 truncate text-sm font-semibold">{subject}</h2>
        {messages.length > 1 && (
          <button
            aria-label={t('mobile.viewConversation', { count: messages.length })}
            className="touch-target text-fg-muted hover:text-fg flex items-center gap-1 rounded-md px-2 py-1 text-xs"
            onClick={() => setMobileView('conversation')}
            type="button"
          >
            <MessageSquare className="h-4 w-4" />
            <span>{messages.length}</span>
          </button>
        )}
      </div>

      {/* email body — scrollable */}
      {/* data-selectable — see thread-view.tsx: opts the reading pane out of
          the gds user-select:none base reset for the whole subtree */}
      <div className="relative min-h-0 flex-1 overflow-y-auto" data-selectable ref={scrollRef}>
        {loading ? (
          <div className="flex items-center justify-center py-12">
            <div className="border-border border-t-accent h-6 w-6 animate-spin rounded-full border-2" />
          </div>
        ) : selectedMsg ? (
          // One rule for separation: the column draws the lines between
          // its sections and no section draws its own. Two sections that
          // each drew one produced the doubled hairlines reported
          // 2026-08-22, and two that drew none produced no line at all.
          <div className="divide-border divide-y">
            {/* sender metadata */}
            <div className="px-4 py-3">
              <div className="flex items-center gap-3">
                <SenderAvatar sender={selectedMsg.sender} size={40} />
                <div className="min-w-0 flex-1">
                  <div className="flex items-center gap-2">
                    <span className="text-fg truncate text-sm font-semibold">
                      {extractName(selectedMsg.sender)}
                    </span>
                    <span className="text-fg-muted shrink-0 text-xs">
                      {formatFullDate(selectedMsg.internal_date)}
                    </span>
                  </div>
                  <p className="text-fg-muted truncate text-xs">
                    {t('compose.toRecipients', { recipients: selectedMsg.recipients })}
                  </p>
                </div>
              </div>
            </div>

            <FraudVerdictPanel messageId={selectedMsg.message_id} threadId={selectedId} />
            {extractEmail(selectedMsg.sender) !== myEmail && (
              <CallbackNumberNotice conversation={messages} message={selectedMsg} />
            )}

            {/* The meeting, above the body — it is what the message is
                about and the HTML around it is packaging. The phone
                needs this more than the desktop does: the join link is
                buried in a wall of Teams boilerplate that takes three
                scrolls to pass. */}
            {selectedMsg.invite_method && (
              <div className="px-4">
                <InviteCard messageUid={selectedMsg.uid} />
              </div>
            )}

            {/* email content */}
            <div className="px-0">
              <MessageBubble
                attachments={selectedMsg.attachments}
                htmlBody={selectedMsg.html_body}
                imagesFrom={verifiedSender(selectedMsg)}
                imagesOf={selectedId ?? undefined}
                isOwn={extractEmail(selectedMsg.sender) === myEmail}
                textBody={selectedMsg.text_body}
                uid={selectedMsg.uid}
              />
              <div className="px-4 pb-2">
                <UnsubscribeFooter
                  header={selectedMsg.unsubscribe}
                  threadId={selectedId ?? ''}
                  uid={selectedMsg.uid}
                />
              </div>
            </div>

            {/* conversation hint */}
            {messages.length > 1 && (
              <div className="px-4 py-3">
                <button
                  className="text-accent flex w-full items-center justify-center gap-2 rounded-lg py-2 text-sm font-medium"
                  onClick={() => setMobileView('conversation')}
                  type="button"
                >
                  <MessageSquare className="h-4 w-4" />
                  {t('mobile.viewConversation', { count: messages.length })}
                </button>
              </div>
            )}

            {/* bottom spacer for FAB */}
            <div className="h-20" />
          </div>
        ) : (
          <div className="text-fg-muted flex flex-col items-center justify-center py-12">
            <Mail className="mb-2 h-8 w-8" />
            <p className="text-sm">{t('mobile.noMessage')}</p>
          </div>
        )}

        {/* floating reply button */}
        <button
          aria-label={t('read.reply')}
          className="bg-accent text-accent-fg sticky bottom-4 left-full z-10 mr-4 -ml-20 flex h-14 w-14 items-center justify-center rounded-full shadow-lg active:scale-95"
          onClick={() => setMobileView('reply')}
          type="button"
        >
          <Reply className="h-6 w-6" />
        </button>
      </div>
    </div>
  )
}
