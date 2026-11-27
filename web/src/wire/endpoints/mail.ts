/**
 * Mail write endpoints — v2.1 §9 batch 3 (2026-07-08).
 *
 * `/mail/send` (JSON), `/mail/drafts` CRUD, `/mail/feedback`,
 * `/mail/pending/{id}` (undo send).
 *
 * `/mail/send-multipart` and `/mail/inline-upload` are FormData
 * bodies — deferred to a follow-up (`wireFetch` FormData support
 * is planned for §D).
 */

import { http } from '@/lib/http'

import { wireFetch } from '../client'
import { WireErrorException } from '../errors'
import {
  deleteDraftResultSchema,
  type DraftBodyLayout,
  draftListSchema,
  feedbackResultSchema,
  inlineUploadResultSchema,
  saveDraftResultSchema,
  sendResultSchema,
  sentMessagesSchema,
  snoozeResultSchema,
  unsubscribeResultSchema,
  type WireDeleteDraftResult,
  type WireDraft,
  type WireDraftAttachment,
  type WireFeedbackResult,
  type WireInlineUploadResult,
  type WireSaveDraftResult,
  type WireSendResult,
  type WireSentMessage,
  type WireSnoozeResult,
} from '../schemas/mail'
import { emptyResponseSchema } from '../schemas/mutations'

// ── /mail/send ────────────────────────────────────────────────────

export const wireSendMailJson = (payload: Record<string, unknown>): Promise<WireSendResult> =>
  wireFetch(sendResultSchema, {
    body: payload,
    method: 'POST',
    path: '/mail/send',
  })

/**
 * Multipart send — attachments path. The browser derives the correct
 * multipart boundary from FormData, so we pass `bodyRaw` and let the
 * transport skip the JSON path.
 */
export const wireSendMailMultipart = (fd: FormData): Promise<WireSendResult> =>
  wireFetch(sendResultSchema, {
    bodyRaw: fd,
    method: 'POST',
    path: '/mail/send-multipart',
  })

// ── snooze / unsnooze conversation ────────────────────────────────

/**
 * Backend: fastcore `handlers::conversations::{snooze_thread,
 * unsnooze_thread}` both answer 204 with no body. Same 204-vs-object
 * mismatch that broke draft deletion (2026-07-19) — `allowEmpty` is
 * required, and the schema stays optional so a monolith-style
 * `{success, message}` envelope still parses.
 */
/**
 * Backend: `SnoozeBody { snoozed_until: i64 }` in
 * crates/webapi/src/handlers/conversations.rs — Unix epoch **seconds**.
 *
 * This sent `{until: <ISO string>}`, which is neither the field name nor
 * the type, so every snooze failed deserialization with a 422 and no
 * thread was ever snoozed on the fastcore lane. The name and the unit both
 * now match the handler, and the monolith's `SnoozeRequest` was changed to
 * agree rather than being left accepting a third form.
 *
 * Seconds, matching `scheduled_at`, so the API has one time format.
 */
export const wireSnoozeConversation = (
  threadId: string,
  snoozedUntil: number
): Promise<undefined | WireSnoozeResult> =>
  wireFetch(snoozeResultSchema.optional(), {
    allowEmpty: true,
    body: { snoozed_until: snoozedUntil },
    method: 'PUT',
    path: `/conversations/${encodeURIComponent(threadId)}/snooze`,
  })

export const wireUnsnoozeConversation = (threadId: string): Promise<undefined | WireSnoozeResult> =>
  wireFetch(snoozeResultSchema.optional(), {
    allowEmpty: true,
    method: 'DELETE',
    path: `/conversations/${encodeURIComponent(threadId)}/snooze`,
  })

// ── /mail/inline-upload ──────────────────────────────────────────

export const wireUploadInlineImage = (file: File): Promise<WireInlineUploadResult> => {
  const fd = new FormData()
  fd.append('image', file)
  return wireFetch(inlineUploadResultSchema, {
    bodyRaw: fd,
    method: 'POST',
    path: '/mail/inline-upload',
  })
}

// ── /mail/pending (undo send) ─────────────────────────────────────

/**
 * Backend: crates/webapi/src/handlers/prefs.rs — `save_draft`, taking
 * `mailrs_core_api::method::admin::SaveDraftRequest`.
 *
 * The payload used to be `Record<string, unknown>`, so a misspelled or
 * renamed field compiled and serde dropped it on arrival. The autosave that
 * runs every three seconds is this call; when it fails it fails identically
 * forever, and until 2026-07-31 it did so behind an empty catch.
 *
 * `id` absent allocates a draft, `id` present upserts that one — which is
 * what keeps a compose session updating a single draft instead of spawning
 * one per tick.
 */
export type WireSaveDraftRequest = {
  /** Absent keeps the draft's files; `[]` removes them. */
  attachments?: readonly WireDraftAttachment[]
  bcc?: string
  body?: string
  body_layout?: DraftBodyLayout
  cc?: string
  from?: string
  id?: number
  reply_to_thread_id?: string
  scheduled_at?: number
  subject?: string
  to?: string
}

// ── /mail/drafts ──────────────────────────────────────────────────

export async function wireDeletePendingSend(messageId: string): Promise<void> {
  await wireFetch(emptyResponseSchema, {
    allowEmpty: true,
    method: 'DELETE',
    path: `/mail/pending/${encodeURIComponent(messageId)}`,
  })
}

/**
 * Drafts with files are listed only to a client that asks: one that does
 * not name the draft when it sends would send it without them.
 */
export async function wireListDrafts(): Promise<readonly WireDraft[]> {
  const raw = await wireFetch(draftListSchema, { path: '/mail/drafts?with_attachments=true' })
  return raw.items
}

export function wireListSentMessages(): Promise<readonly WireSentMessage[]> {
  return wireFetch(sentMessagesSchema, { path: '/mail/sent' })
}

export async function wireSaveDraft(payload: WireSaveDraftRequest): Promise<WireSaveDraftResult> {
  const save = (body: WireSaveDraftRequest) =>
    wireFetch(saveDraftResultSchema, {
      body,
      method: 'POST',
      path: '/mail/drafts',
    })
  try {
    return await save(payload)
  } catch (e) {
    // Earlier servers reject an unknown JSON field before writing a draft.
    // The Markdown body also carries every paragraph and horizontal rule.
    if (
      !payload.body_layout ||
      !(e instanceof WireErrorException) ||
      e.detail.kind !== 'server' ||
      e.detail.status !== 422
    )
      throw e
    const { body_layout: _layout, ...portable } = payload
    return save(portable)
  }
}

/**
 * Backend: fastcore `handlers::prefs::delete_draft` answers 204 with no
 * body; the monolith's `web/mail/drafts.rs::delete_draft` answers 200
 * with `{success, message}`. Both mean "gone", so accept either —
 * `allowEmpty` short-circuits the 204 and the union tolerates the JSON.
 * Without `allowEmpty` the 204 was parsed as `undefined` against an
 * object schema and surfaced as "Could not delete draft" even though
 * the draft had in fact been deleted (2026-07-19).
 */
export const wireDeleteDraft = (id: number): Promise<undefined | WireDeleteDraftResult> =>
  wireFetch(deleteDraftResultSchema.optional(), {
    allowEmpty: true,
    method: 'DELETE',
    path: `/mail/drafts/${id}`,
  })

// ── /mail/feedback ────────────────────────────────────────────────

export const wireRecordFeedback = (
  senderEmail: string,
  action: string
): Promise<WireFeedbackResult> =>
  wireFetch(feedbackResultSchema, {
    body: { action, sender_email: senderEmail },
    method: 'POST',
    path: '/mail/feedback',
  })

// ── message source ───────────────────────────────────────────────

/**
 * `GET /api/mail/messages/{uid}/raw` — the message as it arrived.
 *
 * `message/rfc822`, not JSON, so it does not go through `wireFetch`:
 * that parses a body through a Zod schema and there is no schema for
 * "the bytes a sender sent". The headers a client normally hides are
 * the point — `Authentication-Results` is where the answer lives when
 * a message landed in Junk or claims to be from someone it is not.
 *
 * The route has been live since before this client existed and no web
 * page has ever called it; iOS gained a viewer for it this week.
 */
export async function wireGetMessageSource(uid: number): Promise<string> {
  const res = await http(`/api/mail/messages/${encodeURIComponent(String(uid))}/raw`)
  if (!res.ok) throw new Error(`The server answered ${res.status}`)
  return res.text()
}

/**
 * `POST /api/conversations/{threadId}/images` — fetch the thread's remote
 * images now (mail from before they were fetched on arrival). `junk` when
 * the server refuses: mail in Junk or held, unless `anyway` (the reader
 * asked, knowing it tells the sender the address is read).
 */
export async function wirePrefetchThreadImages(
  threadId: string,
  anyway = false
): Promise<'junk' | 'queued'> {
  let query = ''
  if (anyway) query = '?anyway=true'
  try {
    await wireFetch(emptyResponseSchema, {
      allowEmpty: true,
      method: 'POST',
      path: `/conversations/${encodeURIComponent(threadId)}/images${query}`,
    })
    return 'queued'
  } catch (e) {
    if (e instanceof WireErrorException && e.detail.kind === 'server' && e.detail.status === 409) {
      return 'junk'
    }
    throw e
  }
}

/**
 * `POST /api/mail/unsubscribe` — take the sender at their word.
 *
 * The server reads the URL out of the message's own `List-Unsubscribe`
 * header rather than taking one from this body, which is what stops
 * the endpoint being a request forwarder pointed at any URL a caller
 * names. So the request identifies the message, not the destination.
 *
 * Backend: `UnsubscribeRequest { thread_id, uid }` in
 * crates/webapi/src/handlers/unsubscribe.rs:24.
 */
export async function wireUnsubscribe(
  threadId: string,
  uid: number
): Promise<{ message?: string; ok: boolean; status?: number }> {
  return wireFetch(unsubscribeResultSchema, {
    body: { thread_id: threadId, uid },
    method: 'POST',
    path: '/mail/unsubscribe',
  })
}
