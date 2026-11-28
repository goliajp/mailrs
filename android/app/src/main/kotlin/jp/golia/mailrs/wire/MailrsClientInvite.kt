package jp.golia.mailrs.wire

import jp.golia.mailrs.R
import kotlinx.serialization.Serializable
import kotlinx.serialization.json.buildJsonObject
import kotlinx.serialization.json.put

/**
 * A meeting invitation, and the answer to it.
 *
 * Extensions, like the operator endpoints beside them, so they reach
 * the `internal` plumbing without any of it becoming public.
 */

/**
 * `GET /api/mail/messages/{uid}` — the invitation this message carries,
 * and whatever answer this reader already gave.
 *
 * Asked only when the message's own `invite_method` says there is one:
 * the event is a few kilobytes and every other message would pay for
 * it.
 */
suspend fun MailrsClient.invite(uid: Int): MailrsClient.Outcome<Wire.MessageDetail> =
    one(get("/api/mail/messages/$uid"), Wire.MessageDetail.serializer())

@Serializable
internal data class InviteReply(val success: Boolean, val message: String? = null) {
    fun outcome(): MailrsClient.Outcome<Unit> =
        if (success) MailrsClient.Outcome.Ok(Unit)
        else MailrsClient.Outcome.Err(message?.takeIf { it.isNotBlank() } ?: Texts.get(R.string.reply_notify_not_sent))
}

/**
 * `POST /api/invites/{uid}/rsvp` — answer it.
 *
 * The server records the choice **and** queues an iTIP `REPLY` to the
 * organiser. A `202` means the choice was recorded and the reply could
 * not be sent, which must not read as success: the organiser is then
 * still waiting, and a card that says "accepted" anyway is the failure
 * this whole change is about.
 */
suspend fun MailrsClient.rsvp(uid: Int, partstat: String): MailrsClient.Outcome<Unit> {
    val body = buildJsonObject { put("partstat", partstat) }
    return when (val reply = one(post("/api/invites/$uid/rsvp", body.toString()), InviteReply.serializer())) {
        is MailrsClient.Outcome.Ok -> reply.value.outcome()
        is MailrsClient.Outcome.Err -> reply
    }
}
