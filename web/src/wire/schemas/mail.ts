/**
 * Mail write / drafts / feedback schemas — v2.1 §9
 * batch 3 (2026-07-08), audit-repaired 2026-07-08 (§10-audit).
 *
 * Every list/read shape here is verified against the Rust handler
 * signature in `crates/webapi/src/handlers/{prefs,mail,complete}.rs`
 * and the `DraftWire` / `SaveDraftResponse`
 * structs in `crates/core-api/src/method/admin.rs`.
 */

import { z } from '@/lib/zod'

/** id fields on the wire come as either i64 (drafts) or hex string
 * (message_id). Callers that need to round-trip a value use it as
 * an opaque token. Normalising to string simplifies downstream. */
const wireIdSchema = z.union([z.string(), z.number()]).transform((v) => String(v))

const wireTimestampSchema = z.union([z.string(), z.number()]).nullish()

// ── /mail/sent ────────────────────────────────────────────────────
//
// Backend: GET /api/mail/sent
//   fastcore  crates/webapi/src/handlers/conversations.rs — list_sent_messages
//             → core-api SentMessageSummary (crates/core-api/src/method/thread.rs)
//   monolith  crates/server/src/web/mail/folders.rs — list_sent_messages
// One row per outbound message: { uid, message_id, thread_id, to,
// subject, internal_date }. Verified against both handlers 2026-07-16.
export const sentMessageSchema = z.object({
  internal_date: z.number().default(0),
  message_id: z.string().default(''),
  subject: z.string().default(''),
  thread_id: z.string(),
  to: z.string().default(''),
  uid: z.number(),
})

export type WireSentMessage = z.infer<typeof sentMessageSchema>

export const sentMessagesSchema = z.array(sentMessageSchema)

// ── /mail/send ────────────────────────────────────────────────────

export const sendResultSchema = z
  .object({
    message: z.string().optional(),
    message_id: z.string().optional(),
    success: z.boolean().default(true),
  })
  .passthrough()

export type WireSendResult = z.infer<typeof sendResultSchema>

// Backend: crates/webapi/src/handlers/inline.rs — fn inline_upload, which
// answers `{"url": ...}` and nothing else; a refusal is a 4xx with no body.
export const inlineUploadResultSchema = z.object({ url: z.string() }).passthrough()

export type WireInlineUploadResult = z.infer<typeof inlineUploadResultSchema>

export const snoozeResultSchema = z
  .object({
    message: z.string().optional(),
    success: z.boolean().default(true),
  })
  .passthrough()

export type WireSnoozeResult = z.infer<typeof snoozeResultSchema>

// ── /mail/drafts ──────────────────────────────────────────────────
//
// Backend `DraftWire`:
//   {id: i64, to: String, cc: String, bcc: String, subject: String,
//    body: String, reply_to_thread_id: Option<String>,
//    created_at: i64, updated_at: i64}
// (see `crates/core-api/src/method/admin.rs`). Frontend originally
// typed these as `to_addresses` / `cc_addresses` / `bcc_addresses`
// with string timestamps — every draft list Zod-parsed to an empty
// object under Zod strip (default '' for the wrong-name fields,
// validation error for the wrong-type timestamps).

// Backend: crates/core-api/src/method/admin/userdata.rs — struct DraftAttachment
export const draftAttachmentSchema = z.object({
  blob_id: z.string(),
  content_type: z.string(),
  name: z.string(),
  size: z.number(),
})

export type WireDraftAttachment = z.infer<typeof draftAttachmentSchema>

const draftBodyLayoutSchema = z.array(
  z.discriminatedUnion('type', [
    z.object({ type: z.literal('text'), utf16_length: z.number().int().nonnegative() }),
    z.object({ type: z.literal('divider') }),
  ])
)
export type DraftBodyLayout = z.infer<typeof draftBodyLayoutSchema>

export const draftSchema = z
  .object({
    // absent when the draft has none; listed only to a client that asks
    // with `with_attachments=true` (crates/webapi/src/handlers/draft_send.rs)
    attachments: z.array(draftAttachmentSchema).default([]),
    // the attachments a draft a restore returned could not carry, by name
    attachments_not_included: z.array(z.string()).default([]),
    bcc: z.string().default(''),
    body: z.string().default(''),
    body_layout: draftBodyLayoutSchema.optional().catch(undefined),
    cc: z.string().default(''),
    created_at: wireTimestampSchema,
    from: z.string().default(''),
    id: wireIdSchema,
    reply_to_thread_id: z.string().nullable().default(null),
    scheduled_at: z.number().nullable().default(null),
    subject: z.string().default(''),
    to: z.string().default(''),
    updated_at: wireTimestampSchema,
    withheld_send_at: z.number().nullable().default(null),
  })
  .passthrough()

export type WireDraft = z.infer<typeof draftSchema>

export const draftListSchema = z.union([
  z.object({ items: z.array(draftSchema) }),
  z.array(draftSchema).transform((items) => ({ items })),
])

/**
 * Backend `SaveDraftResponse` = `{id: i64}` — no envelope. Frontend
 * schema previously required `success: bool` which the handler
 * doesn't emit, so every draft save silently failed validation.
 */
export const saveDraftResultSchema = z
  .object({
    id: wireIdSchema,
    message: z.string().optional(),
    success: z.boolean().default(true),
  })
  .passthrough()

export type WireSaveDraftResult = z.infer<typeof saveDraftResultSchema>

export const deleteDraftResultSchema = z
  .object({
    message: z.string().optional(),
    success: z.boolean().default(true),
  })
  .passthrough()

export type WireDeleteDraftResult = z.infer<typeof deleteDraftResultSchema>

// ── /mail/feedback ────────────────────────────────────────────────

export const feedbackResultSchema = z
  .object({
    message: z.string().optional(),
    success: z.boolean().default(true),
  })
  .passthrough()

export type WireFeedbackResult = z.infer<typeof feedbackResultSchema>

/**
 * Backend: `UnsubscribeResult` in
 * crates/webapi/src/handlers/unsubscribe.rs:32 — `ok` always, `status`
 * and `message` only when the request reached the sender's endpoint.
 */
export const unsubscribeResultSchema = z.object({
  message: z.string().optional(),
  ok: z.boolean(),
  status: z.number().optional(),
})
