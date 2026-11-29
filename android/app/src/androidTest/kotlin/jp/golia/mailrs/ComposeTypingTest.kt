package jp.golia.mailrs

import android.os.ParcelFileDescriptor
import androidx.compose.ui.test.assertTextContains
import androidx.compose.ui.test.onNodeWithTag
import androidx.compose.ui.test.performClick
import androidx.compose.ui.test.performTextInput
import androidx.test.platform.app.InstrumentationRegistry
import org.junit.Assert.assertTrue
import org.junit.Test

class ComposeTypingTest : MailrsUiTest() {
    @Test
    fun fast_keyboard_input_survives_in_the_sent_body() {
        signIn()
        waitForTag("button.compose", "the inbox did not open")
        compose.onNodeWithTag("button.compose").performClick()
        waitForTag("field.body", "the composer did not open")
        compose.onNodeWithTag("field.to").performTextInput("reader@example.test")
        val body = compose.onNodeWithTag("field.body")
        body.performClick()
        val phrase = "check the complete reply before sending"
        val automation = InstrumentationRegistry.getInstrumentation().uiAutomation
        // Send individual Android key events without waiting for Compose between characters.
        val events = automation.executeShellCommand("input text " + phrase.replace(" ", "%s"))
        ParcelFileDescriptor.AutoCloseInputStream(events).use { it.readBytes() }
        body.assertTextContains(phrase)
        compose.onNodeWithTag("button.send").performClick()
        waitForTag("list.conversations", "the app did not return to the inbox")
        assertTrue(readStub("/debug/sent").contains(phrase))
    }
}
