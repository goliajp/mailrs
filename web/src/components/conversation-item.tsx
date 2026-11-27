import type { ContextMenuItem } from '@/components/context-menu'
import type { SingleAction } from '@/components/conversation-actions'
import type { RowState } from '@/lib/actions'
import type { ConversationSummary } from '@/lib/types'

import { Check, Clock, Pin, ShieldAlert, Star } from 'lucide-react'
import { memo, useMemo } from 'react'

import { CategoryBadge, ImportanceBadge } from '@/components/category-badge'
import { ActionSheet, ContextMenu, useContextMenu } from '@/components/context-menu'
import { RowLabels } from '@/components/label-chip'
import { SenderAvatar } from '@/components/sender-avatar'
import { currentLocale, type Key, type Translate, useT } from '@/i18n'
import { ACTIONS, rowActions, toggle } from '@/lib/actions'
import { extractEmail, extractName } from '@/lib/avatar'
import { formatDate, formatFullDate, formatTimeOfDay } from '@/lib/format'
import {
  MAIL_ROW_CONTENT,
  MAIL_ROW_FOCUS,
  MAIL_ROW_FRAME,
  mailRowStateClass,
} from '@/lib/list-row-class'
import { rowCategory } from '@/lib/row-category'

export const ConversationItem = memo(function ConversationItem({
  batchMode,
  checked,
  convo,
  isJunkView,
  isNpView,
  isSearching,
  myEmail,
  onContextAction,
  onSelect,
  onToggleCheck,
  selected,
}: {
  batchMode: boolean
  checked: boolean
  convo: ConversationSummary
  /**
   * v2.4.1 Phase 3 (RFC-B §3.8) — whether this row renders inside the
   * Junk folder view. Drives which of `Mark as junk` /
   * `Mark as not junk` appears in the context menu.
   */
  isJunkView: boolean
  /**
   * v2.9 triage — whether this row renders inside the merged N & P
   * view. Drives the "Move to Inbox" context item.
   */
  isNpView: boolean
  isSearching: boolean
  myEmail: string
  onContextAction: (threadId: string, action: SingleAction) => void
  onSelect: (threadId: string) => void
  onToggleCheck: (threadId: string) => void
  selected: boolean
}) {
  const t = useT()
  // the row's face is the OTHER side of the conversation (Gmail rule:
  // "Thripura, me (7)" — never bare "Me"). After the user replies their
  // own address can bubble to participants[0], which used to flip the
  // row to "Me" and read like a sent mail sitting in the Inbox
  // (2026-07-17). Only a self-only thread falls back to Me.
  const others = convo.participants.filter((p) => extractEmail(p) !== myEmail)
  const displayParticipant = others[0] ?? convo.participants[0] ?? ''
  const isOwn = others.length === 0
  const name = isOwn ? 'Me' : extractName(displayParticipant)
  const extraParticipants = Math.max(0, others.length - 1)
  const hasUnread = convo.unread_count > 0
  const fullDate = formatFullDate(convo.last_date)
  const isFlagged = convo.flagged
  const isPinned = convo.pinned
  const isArchived = convo.archived
  const category = rowCategory(convo, Math.floor(Date.now() / 1000))
  // A thread that is asleep is filed away, so it shows up in Archived
  // and nowhere else. Without saying when it comes back, that reads as
  // an ordinary archived thread and the way out is not obvious.
  const snoozedUntil = convo.snoozed_until ?? 0
  const isSnoozed = snoozedUntil > Date.now() / 1000

  const ctx = useContextMenu()

  // Stable references for the memo'd item — without useMemo these rebuild
  // every render, defeating React.memo and forcing the entire list of 50+
  // rows to re-render on every parent update (WebSocket tick, hover on
  // another row when group-hover used to be useState, etc).
  const contextItems = useMemo<ContextMenuItem[]>(
    () =>
      rowActions({
        archived: isArchived,
        flagged: isFlagged,
        pinned: isPinned,
        snoozed: isSnoozed,
        unread: hasUnread,
        view: listView(isJunkView, isNpView),
      }).map((id) => {
        const spec = ACTIONS[id]
        const Icon = spec.icon
        return {
          danger: spec.danger,
          icon: <Icon aria-hidden className="h-4 w-4" />,
          label: t(spec.label),
          onClick: () => onContextAction(convo.thread_id, id),
        }
      }),
    [
      convo.thread_id,
      hasUnread,
      isFlagged,
      isPinned,
      isArchived,
      isSnoozed,
      isJunkView,
      isNpView,
      onContextAction,
      t,
    ]
  )

  const handleClick = () => {
    if (batchMode) {
      onToggleCheck(convo.thread_id)
    } else {
      onSelect(convo.thread_id)
    }
  }

  return (
    <div
      className={`group ${MAIL_ROW_FRAME} ${mailRowStateClass({ batchMode, checked, selected })}`}
      onTouchEnd={ctx.onTouchEnd}
      onTouchMove={ctx.onTouchMove}
      onTouchStart={ctx.onTouchStart}
      role="listitem"
    >
      {/* The row's activation, stretched under the content rather than
          wrapped around it. A `<button>` cannot contain the archive and
          star buttons — no interactive content model — and React said so
          on every render. Empty, so its accessible name is the label
          below and nothing else. */}
      <button
        // `aria-current`, not `aria-selected`: selected is only defined on
        // option / tab / row / gridcell and was ignored here. "The one the
        // reading pane is showing" is what current means.
        aria-current={selected && !batchMode}
        aria-label={rowLabel(
          name,
          convo.subject || t('mobile.noSubject'),
          hasUnread,
          convo.unread_count,
          isPinned,
          t
        )}
        // h-24 (96px) — HARD-FIXED row height. The previous design let
        // the row collapse when convo.snippet was empty, which mixed
        // two row-heights into the same list and broke the virtualizer's
        // dynamic-size measureElement path (measureElement race +
        // selected-state re-measure + absolute-positioned siblings ⇒
        // intermittent row overlap). With a
        // fixed height the virtualizer never has to re-measure anything,
        // so the overlap bug class is eliminated by construction —
        // no patch, no hack.
        className={`absolute inset-0 z-0 ${MAIL_ROW_FOCUS}`}
        onClick={handleClick}
        onContextMenu={ctx.open}
        type="button"
      />
      {/* Transparent to the pointer so a tap anywhere lands on the button
          above; the action buttons opt back in. */}
      <div className={`pointer-events-none relative z-10 ${MAIL_ROW_CONTENT}`}>
        {batchMode && (
          <div className="mt-0.5 flex shrink-0 items-center" data-row-dims>
            <div
              className={`flex h-5 w-5 items-center justify-center rounded border-2 transition-colors ${
                checked ? 'border-accent bg-accent' : 'border-border bg-bg'
              }`}
            >
              {checked && <Check className="text-accent-fg h-3 w-3" />}
            </div>
          </div>
        )}
        <SenderAvatar sender={displayParticipant} size={36} />
        <div className="min-w-0 flex-1" data-row-dims>
          <div className="flex items-center justify-between gap-2">
            <span className={getSenderClass({ hasUnread, isOwn })}>
              {name}
              {extraParticipants > 0 && (
                <span className="text-fg-muted"> +{extraParticipants}</span>
              )}
            </span>
            <div className="flex shrink-0 items-center gap-1.5">
              {convo.message_count > 1 && (
                <span
                  className="bg-bg-secondary text-fg-muted md:text-tiny rounded px-1 py-px text-xs tabular-nums"
                  title={t('row.receivedSent', {
                    received: convo.received_count,
                    sent: convo.sent_count,
                  })}
                >
                  {convo.sent_count > 0 && convo.received_count > 0 ? (
                    <>
                      {convo.received_count}↓ {convo.sent_count}↑
                    </>
                  ) : (
                    convo.message_count
                  )}
                </span>
              )}
              {isPinned && <Pin className="text-accent h-3 w-3" />}
              {isSnoozed && (
                <span
                  className="bg-bg-secondary text-fg-muted md:text-tiny flex items-center gap-0.5 rounded px-1 py-px text-xs"
                  title={t('row.snoozedUntil', {
                    when: new Date(snoozedUntil * 1000).toLocaleString(currentLocale()),
                  })}
                >
                  <Clock className="h-3 w-3" />
                  {new Date(snoozedUntil * 1000).toLocaleDateString(currentLocale(), {
                    day: 'numeric',
                    month: 'short',
                  })}
                </span>
              )}
              {/* Desktop hover actions sit on top of the date, which keeps its
                  width: nothing in the row moves under the pointer, and the
                  rest of the row still opens the conversation. Shown on
                  keyboard focus too. */}
              <span className="relative shrink-0">
                <span className={dateClass(batchMode)} title={fullDate}>
                  <span className="md:hidden">
                    {isSearching ? formatDate(convo.last_date) : formatTimeOfDay(convo.last_date)}
                  </span>
                  <span className="hidden md:inline">{fullDate}</span>
                </span>
                {!batchMode && (
                  <span className="pointer-events-auto absolute inset-y-0 right-0 hidden items-center gap-0.5 md:group-focus-within:flex md:group-hover:flex">
                    <button
                      aria-label={t(archiveLabel(isArchived))}
                      className="text-fg-muted hover:bg-bg-secondary hover:text-fg-secondary rounded p-0.5"
                      onClick={(e) => {
                        e.stopPropagation()
                        onContextAction(convo.thread_id, archiveAction(isArchived))
                      }}
                      title={t(archiveLabel(isArchived))}
                    >
                      <ArchiveIcon archived={isArchived} className="h-3.5 w-3.5" />
                    </button>
                    <button
                      aria-label={t(starLabel(isFlagged))}
                      className={getStarClass({ density: 'desktop', isFlagged })}
                      onClick={(e) => {
                        e.stopPropagation()
                        onContextAction(convo.thread_id, starAction(isFlagged))
                      }}
                      title={t(starLabel(isFlagged))}
                    >
                      <Star className="h-3.5 w-3.5" fill={starFill(isFlagged)} />
                    </button>
                  </span>
                )}
              </span>
              {/* mobile: always show action buttons; desktop: show on hover
                  (group-hover, no useState — keeps the row out of the
                  re-render path for hover changes). */}
              {!batchMode && (
                <span className="pointer-events-auto flex items-center md:hidden">
                  <button
                    aria-label={t(archiveLabel(isArchived))}
                    className="mail-row-touch-action text-fg-muted hover:bg-bg-secondary hover:text-fg-secondary rounded"
                    onClick={(e) => {
                      e.stopPropagation()
                      onContextAction(convo.thread_id, archiveAction(isArchived))
                    }}
                    title={t(archiveLabel(isArchived))}
                  >
                    <ArchiveIcon archived={isArchived} className="h-4 w-4" />
                  </button>
                  <button
                    aria-label={t(starLabel(isFlagged))}
                    className={getStarClass({ density: 'mobile', isFlagged })}
                    onClick={(e) => {
                      e.stopPropagation()
                      onContextAction(convo.thread_id, starAction(isFlagged))
                    }}
                    title={t(starLabel(isFlagged))}
                  >
                    <Star className="h-4 w-4" fill={starFill(isFlagged)} />
                  </button>
                </span>
              )}
            </div>
          </div>
          <div className="flex items-center gap-1.5">
            <p
              className={`min-w-0 flex-1 truncate text-sm ${hasUnread ? 'text-fg font-medium' : 'text-fg-muted'}`}
            >
              {convo.subject || t('mobile.noSubject')}
            </p>
            <RowLabels ids={convo.labels ?? []} />
            {/* A held conversation is only ever on screen because the
                reader asked to see held ones — so it is marked. An
                unmarked one would be worse than a hidden one: the
                reader would have no way to tell the mail that was
                judged an attempt to defraud them from the rest. */}
            {convo.quarantined && (
              <ShieldAlert
                aria-label={t('list.held')}
                className="h-3.5 w-3.5 shrink-0 text-red-500"
              />
            )}
            {isFlagged && (
              <Star className="text-warning h-3.5 w-3.5 shrink-0" fill="currentColor" />
            )}
            <span className="shrink-0">
              <ImportanceBadge level={convo.importance_level} />
            </span>
            {category !== null && (
              <span className="shrink-0">
                <CategoryBadge category={category} />
              </span>
            )}
            {hasUnread && (
              <span className="bg-accent text-accent-fg flex h-5 min-w-5 shrink-0 items-center justify-center rounded-full px-1.5 text-xs font-medium">
                {convo.unread_count}
              </span>
            )}
          </div>
          {/* compact rows: no snippet/preview line (2026-07-17, user) */}
        </div>
      </div>
      <ContextMenu items={contextItems} onClose={ctx.close} position={ctx.position} />
      <ActionSheet items={contextItems} onClose={ctx.close} open={ctx.actionSheetOpen} />
    </div>
  )
})

// unified tab bar
// Spam = AI-derived category filter (categoryFilter='spam', see classify.rs).
// Junk = physical Junk mailbox (mb.name='Junk'), populated by sieve / "mark spam" action.

function archiveAction(archived: boolean): SingleAction {
  return toggle(archived, 'unarchive', 'archive')
}

/** Archive, or put back from the archive. */
function ArchiveIcon({ archived, className }: { archived: boolean; className: string }) {
  const Icon = ACTIONS[archiveAction(archived)].icon
  return <Icon aria-hidden className={className} />
}

function archiveLabel(archived: boolean): Key {
  return ACTIONS[archiveAction(archived)].label
}

/** The date gives its place to the hover actions, keeping its width. */
function dateClass(batchMode: boolean): string {
  if (batchMode) return 'text-fg-muted text-tiny'
  return 'text-fg-muted text-tiny md:group-focus-within:invisible md:group-hover:invisible'
}

function getSenderClass({ hasUnread, isOwn }: { hasUnread: boolean; isOwn: boolean }): string {
  // hasUnread wins over isOwn — same effective cascade as the previous
  // double-ternary (`text-accent text-fg ...` resolves to the last token).
  const color = hasUnread ? 'text-fg font-semibold' : isOwn ? 'text-accent' : 'text-fg-secondary'
  return `truncate text-sm ${color}`
}

function getStarClass({
  density,
  isFlagged,
}: {
  density: 'desktop' | 'mobile'
  isFlagged: boolean
}): string {
  const base =
    density === 'mobile' ? 'mail-row-touch-action rounded' : 'hover:bg-bg-secondary rounded p-0.5'
  const color = isFlagged ? 'text-warning' : 'text-fg-muted hover:text-fg-secondary'
  return `${base} ${color}`
}

/** Which list the row is seen in, as the action table distinguishes them. */
function listView(isJunkView: boolean, isNpView: boolean): RowState['view'] {
  if (isJunkView) return 'junk'
  if (isNpView) return 'np'
  return 'other'
}

/** What a screen reader hears for a row: who, what, and its state. */
function rowLabel(
  name: string,
  subject: string,
  unread: boolean,
  unreadCount: number,
  pinned: boolean,
  t: Translate
): string {
  let label = t('row.label', { name, subject })
  if (unread) label += t('row.unreadSuffix', { count: unreadCount })
  if (pinned) label += t('row.pinnedSuffix')
  return label
}

function starAction(flagged: boolean): SingleAction {
  return toggle(flagged, 'unstar', 'star')
}

function starFill(flagged: boolean): string {
  if (flagged) return 'currentColor'
  return 'none'
}

function starLabel(flagged: boolean): Key {
  return ACTIONS[starAction(flagged)].label
}
