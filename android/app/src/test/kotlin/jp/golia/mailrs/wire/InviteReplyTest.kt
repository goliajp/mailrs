package jp.golia.mailrs.wire

import kotlinx.serialization.SerializationException
import kotlinx.serialization.json.Json
import org.junit.Assert.assertEquals
import org.junit.Assert.assertThrows
import org.junit.Test

class InviteReplyTest {
    @Test
    fun aRecordedAnswerWhoseMailWasNotQueuedReportsTheServerReason() {
        val reply = Json.decodeFromString<InviteReply>("""{"success":false,"message":"No sending account"}""")
        assertEquals(MailrsClient.Outcome.Err("No sending account"), reply.outcome())
    }

    @Test
    fun aQueuedReplyConfirmsTheAnswer() {
        val reply = Json.decodeFromString<InviteReply>("""{"success":true}""")
        assertEquals(MailrsClient.Outcome.Ok(Unit), reply.outcome())
    }

    @Test
    fun aResponseMissingTheDeliveryResultCannotConfirmAnAnswer() {
        assertThrows(SerializationException::class.java) {
            Json.decodeFromString<InviteReply>("""{}""")
        }
    }
}
