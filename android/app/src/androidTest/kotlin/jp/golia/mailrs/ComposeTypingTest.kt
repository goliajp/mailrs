package jp.golia.mailrs

import android.os.ParcelFileDescriptor
import androidx.compose.ui.test.assertIsFocused
import androidx.compose.ui.test.assertTextContains
import androidx.compose.ui.test.onNodeWithTag
import androidx.compose.ui.test.performClick
import androidx.compose.ui.test.performTextInput
import androidx.test.platform.app.InstrumentationRegistry
import org.json.JSONObject
import org.junit.Assert.assertEquals
import org.junit.Test

class ComposeTypingTest : MailrsUiTest() {
    @Test
    fun fast_keyboard_input_survives_in_the_sent_body() {
        signIn()
        waitForTag("button.compose", "the inbox did not open")
        compose.onNodeWithTag("button.compose").performClick()
        waitForTag("field.body", "the composer did not open")
        val recipient = "reader@example.test"
        compose.onNodeWithTag("field.to").performTextInput(recipient)
        val body = compose.onNodeWithTag("field.body")
        body.performClick()
        val phrase = "check the complete reply before sending"
        val automation = InstrumentationRegistry.getInstrumentation().uiAutomation
        // Send individual Android key events without waiting for Compose between characters.
        val events = automation.executeShellCommand("input text " + phrase.replace(" ", "%s"))
        ParcelFileDescriptor.AutoCloseInputStream(events).use { it.readBytes() }
        compose.onNodeWithTag("field.to").assertTextContains(recipient)
        body.assertIsFocused()
        body.assertTextContains(phrase)
        fun sentMessages() = JSONObject(readStub("/debug/sent")).getJSONArray("sent")
        val previousCount = sentMessages().length()
        compose.onNodeWithTag("button.send").performClick()
        waitForTag("list.conversations", "the app did not return to the inbox")
        val sent = sentMessages()
        assertEquals(previousCount + 1, sent.length())
        val message = sent.getJSONObject(previousCount)
        val recipients = message.getJSONArray("to")
        assertEquals(1, recipients.length())
        assertEquals(recipient, recipients.getString(0))
        assertEquals("$phrase\n\n-- \nLi Hao\nGOLIA", message.getString("body"))
    }
}
