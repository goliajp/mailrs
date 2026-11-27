package jp.golia.mailrs

import androidx.compose.ui.test.assertIsDisplayed
import androidx.compose.ui.test.hasTestTag
import androidx.compose.ui.test.hasText
import androidx.compose.ui.test.onNodeWithTag
import androidx.compose.ui.test.onNodeWithText
import androidx.compose.ui.test.performClick
import androidx.compose.ui.test.performScrollTo
import androidx.compose.ui.test.performTextInput
import androidx.test.ext.junit.runners.AndroidJUnit4
import androidx.test.platform.app.InstrumentationRegistry
import org.junit.Assume.assumeNotNull
import org.junit.Test
import org.junit.runner.RunWith

@RunWith(AndroidJUnit4::class)
class SelfHostedMailTest : MailrsUiTest() {
    @Test
    fun signInReadAndSend() {
        val password = InstrumentationRegistry.getArguments().getString("mailrsInstallPassword")
        assumeNotNull(password)
        val url = requireNotNull(InstrumentationRegistry.getArguments().getString("mailrsInstallURL"))
        compose.activityRule.scenario.onActivity { it.resetServersForTest() }
        compose.onNodeWithTag("field.server").performClick()
        compose.onNodeWithTag("server.add").performClick()
        compose.onNodeWithTag("server.field.name").performTextInput("My mail server")
        compose.onNodeWithTag("server.field.address").performTextInput(url)
        compose.onNodeWithTag("server.save").performClick()
        waitForTag("server.row.My mail server", "the installation was not added")
        compose.onNodeWithTag("server.row.My mail server").performClick()
        saveScreenshot("self-hosted-sign-in")
        signInToSelectedServer("reader@example.test", requireNotNull(password))

        val delivery = hasTestTag("row.conversation") and hasText("Delivery check", substring = true)
        waitForTag("row.conversation", "the SMTP delivery never reached the inbox")
        saveScreenshot("self-hosted-inbox")
        compose.onNode(delivery).performClick()
        waitForTag("list.messages", "the delivered thread did not open")
        unfoldAll()
        compose.onNodeWithText("Hello from the SMTP peer.", substring = true).performScrollTo().assertIsDisplayed()
        saveScreenshot("self-hosted-incoming")
        compose.onNodeWithTag("button.back").performClick()

        waitForTag("button.compose", "the inbox did not reopen")
        compose.onNodeWithTag("button.compose").performClick()
        waitForTag("field.to", "the composer did not open")
        compose.onNodeWithTag("field.to").performTextInput("sender@sender.example.test")
        compose.onNodeWithTag("field.subject").performTextInput("Sent from Android")
        compose.onNodeWithTag("field.body").performTextInput("Mailbox setup confirmed.")
        saveScreenshot("self-hosted-compose")
        compose.onNodeWithTag("button.send").performClick()
        waitForTag("list.conversations", "the app did not return to the inbox after sending")
    }
}
