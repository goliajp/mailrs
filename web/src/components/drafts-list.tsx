import type { ContextMenuItem } from '@/components/context-menu'
import type { Draft } from '@/lib/api'

import { toast } from '@goliapkg/gds'
import { useSetAtom } from 'jotai'
import { Trash2 } from 'lucide-react'
import { memo, useMemo } from 'react'

import { AttachmentsNotIncluded } from '@/components/attachments-not-included'
import { ActionSheet, ContextMenu, useContextMenu } from '@/components/context-menu'
import { DateDivider } from '@/components/conversation-list'
import { FilterBar } from '@/components/conversation-list-filter-bar'
import { ListSearchInput } from '@/components/list-search-input'
import { SenderAvatar } from '@/components/sender-avatar'
import { useDraftRows } from '@/hooks/use-current-list'
import { useDeleteDraftMutation } from '@/hooks/use-drafts'
import { teamConvOf } from '@/hooks/use-team'
import { useT } from '@/i18n'
import { dateGroupLabel, formatFullDate } from '@/lib/format'
import { MAIL_ROW_CONTENT, MAIL_ROW_FOCUS, mailRowStateClass } from '@/lib/list-row-class'
import { splitAddressList } from '@/lib/recipients'
import { composeDraftSourceAtom, composeReplySourceAtom, composingNewAtom } from '@/store/ui'
import { wireClearSharedDraft } from '@/wire/endpoints/shared'

// rows interleaved with Today / Yesterday / weekday group pills, same
// grouping the inbox list uses (drafts group on updated_at).
type DraftListItem = { draft: Draft; type: 'row' } | { label: string; type: 'divider' }

// server-backed drafts list, shown when the Draft tab is active. clicking
// a row reopens it in the composer (which upserts the same id on autosave
// and deletes it on send).
export function DraftsList() {
  const t = useT()
  // Nothing is auto-selected here, and that is not an omission: a draft
  // row opens the composer, so picking one for you would pop it open the
  // moment you arrived. `useCurrentListRows` returns no rows for this
  // list, so the reading pane beside it is empty — which it now is
  // because of a derivation rather than a `setSelectedThreadId(null)` on
  // mount racing three other components' effects.
  const { all: drafts, loading: isLoading, rows: filtered } = useDraftRows()
  const deleteDraftMut = useDeleteDraftMutation()
  const setComposingNew = useSetAtom(composingNewAtom)
  const setDraftSource = useSetAtom(composeDraftSourceAtom)
  const setReplySource = useSetAtom(composeReplySourceAtom)

  const openDraft = (d: Draft) => {
    setReplySource(null)
    setDraftSource({
      attachments: d.attachments ?? [],
      attachmentsNotIncluded: d.attachments_not_included ?? [],
      bcc: d.bcc,
      body: d.body,
      bodyLayout: d.body_layout,
      cc: d.cc,
      id: Number(d.id),
      // Without this a reply reopened from here loses its threading: the
      // subject still says `Re:` and nothing tells the server what it is a
      // reply to.
      from: d.from ?? '',
      replyToThreadId: d.reply_to_thread_id ?? null,
      scheduledAt: d.scheduled_at ?? null,
      subject: d.subject,
      to: d.to,
    })
    setComposingNew(true)
  }

  const removeDraft = (id: number) => {
    // a team reply thrown away: the team no longer sees it being written
    const team = teamConvOf(drafts.find((d) => Number(d.id) === id)?.reply_to_thread_id)
    if (team) void wireClearSharedDraft(team).catch(() => {})
    deleteDraftMut.mutate(id, {
      onError: () => toast.error(t('drafts.deleteFailed')),
    })
  }

  // the list body varies by load/empty/populated; the FilterBar (tab
  // navigation) must stay mounted above it in every state so switching
  // away from the Draft tab is always possible.
  const renderBody = () => {
    if (isLoading) {
      return <div className="text-fg-muted p-4 text-xs">{t('drafts.loading')}</div>
    }
    if (drafts.length === 0) {
      return <div className="text-fg-muted p-8 text-center text-sm">{t('list.draft.empty')}</div>
    }
    if (filtered.length === 0) {
      return <div className="text-fg-muted p-8 text-center text-sm">{t('drafts.noMatch')}</div>
    }
    return (
      <div className="flex flex-col">
        {/* h-16 two-line rows + 3px left border, matching ROW_BASE in
            conversation-list so every list shares one row height. */}
        {groupByDate(filtered).map((item) => {
          if (item.type === 'divider') {
            return <DateDivider key={`d:${item.label}`} label={item.label} />
          }
          return (
            <DraftRow
              draft={item.draft}
              key={item.draft.id}
              onDelete={removeDraft}
              onOpen={openDraft}
            />
          )
        })}
      </div>
    )
  }

  return (
    <div className="flex h-full flex-col">
      <ListSearchInput label={t('drafts.search')} placeholder={t('drafts.searchPlaceholder')} />
      <FilterBar />
      <div className="min-h-0 flex-1 overflow-y-auto">{renderBody()}</div>
    </div>
  )
}

// One draft row + its context menu. Same pattern as SentRow /
// ConversationItem: right-click / long-press → Open + Delete.
// Hover-to-reveal trash button kept for pointer-only flows; the
// context menu is the discoverable, mobile-safe path.
const DraftRow = memo(function DraftRow({
  draft,
  onDelete,
  onOpen,
}: {
  draft: Draft
  onDelete: (id: number) => void
  onOpen: (d: Draft) => void
}) {
  const ctx = useContextMenu()
  const t = useT()
  const items = useMemo<ContextMenuItem[]>(
    () => [
      {
        label: t('drafts.open'),
        onClick: () => onOpen(draft),
      },
      {
        danger: true,
        label: t('labels.delete'),
        onClick: () => onDelete(Number(draft.id)),
      },
    ],
    [draft, onOpen, onDelete, t]
  )

  return (
    <div
      className={`group relative h-16 border-l-[3px] ${mailRowStateClass({})}`}
      onTouchEnd={ctx.onTouchEnd}
      onTouchMove={ctx.onTouchMove}
      onTouchStart={ctx.onTouchStart}
      role="listitem"
    >
      {/* The same frame every other list row uses. This one had its
          own: no avatar, `justify-center` instead of top-aligned, and
          `pr-10` reserving space for the trash button — so switching
          from Inbox to Draft shunted the whole column of text 48px
          left and re-centred it vertically. The comment above claimed
          it matched; it did not. */}
      <button
        className={`${MAIL_ROW_CONTENT} ${MAIL_ROW_FOCUS}`}
        onClick={() => onOpen(draft)}
        onContextMenu={ctx.open}
        type="button"
      >
        <SenderAvatar className="shrink-0" sender={firstRecipient(draft.to)} size={36} />
        <div className="flex min-w-0 flex-1 flex-col gap-1">
          <div className="flex items-center justify-between gap-2">
            <span className="text-fg-secondary truncate text-sm font-medium">
              {draftTitle(draft.subject)}
            </span>
            <span className="text-fg-muted text-tiny shrink-0">
              {formatFullDate(Number(draft.updated_at))}
            </span>
          </div>
          <span className="text-fg-muted truncate text-sm">
            {withheldNote(draft, t)}
            {(draft.attachments_not_included?.length ?? 0) > 0 && (
              <>
                <AttachmentsNotIncluded names={draft.attachments_not_included} /> ·{' '}
              </>
            )}
            {t('drafts.to', { to: draft.to || '—' })} · {draftPreview(draft.body)}
          </span>
        </div>
      </button>
      {/* `focus-visible` beside `group-hover`: the button could be
          focused and stayed at `opacity-0`, so a keyboard user could
          land on Delete without seeing it. */}
      <button
        aria-label={t('drafts.delete')}
        className="text-fg-muted hover:text-danger focus-visible:ring-accent/50 absolute top-1/2 right-3 -translate-y-1/2 rounded p-1 opacity-0 transition-opacity group-hover:opacity-100 focus-visible:opacity-100 focus-visible:ring-2 focus-visible:outline-none"
        onClick={() => onDelete(Number(draft.id))}
        type="button"
      >
        <Trash2 className="h-4 w-4" />
      </button>
      <ContextMenu items={items} onClose={ctx.close} position={ctx.position} />
      <ActionSheet items={items} onClose={ctx.close} open={ctx.actionSheetOpen} />
    </div>
  )
})

function draftPreview(body: string): string {
  const flat = body.replace(/\s+/g, ' ').trim()
  if (flat.length <= 120) return flat
  return `${flat.slice(0, 120)}…`
}

function draftTitle(subject: string): string {
  if (subject.trim()) return subject
  return '(no subject)'
}

/// The first name on the To line, for the avatar.
///
/// Copied in shape from the send list, which draws the same row.
function firstRecipient(to: string): string {
  const first = splitAddressList(to)[0]
  if (!first) return '?'
  return first
}

function groupByDate(drafts: readonly Draft[]): DraftListItem[] {
  const out: DraftListItem[] = []
  let prev = ''
  for (const d of drafts) {
    const label = dateGroupLabel(Number(d.updated_at))
    if (label !== prev) {
      out.push({ label, type: 'divider' })
      prev = label
    }
    out.push({ draft: d, type: 'row' })
  }
  return out
}

/// A draft the account's restore returned, unsent, says when it was set to
/// go; any other draft says nothing here.
function withheldNote(draft: Draft, t: ReturnType<typeof useT>) {
  if (draft.withheld_send_at === null || draft.withheld_send_at === undefined) return null
  return (
    <span className="text-warning">
      {t('drafts.withheldSendAt', { time: formatFullDate(draft.withheld_send_at) })} ·{' '}
    </span>
  )
}
