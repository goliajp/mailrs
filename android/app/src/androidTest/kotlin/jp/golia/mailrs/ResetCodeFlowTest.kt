package jp.golia.mailrs

import androidx.compose.ui.test.assertTextContains
import androidx.compose.ui.test.onNodeWithTag
import androidx.compose.ui.test.performClick
import androidx.compose.ui.test.performTextClearance
import androidx.compose.ui.test.performTextInput
import androidx.lifecycle.ViewModelProvider
import androidx.lifecycle.viewModelScope
import kotlinx.coroutines.Job
import kotlinx.coroutines.job
import kotlinx.coroutines.joinAll
import kotlinx.coroutines.runBlocking
import kotlinx.coroutines.withTimeout
import androidx.test.ext.junit.runners.AndroidJUnit4
import androidx.test.platform.app.InstrumentationRegistry
import org.junit.Assert.assertTrue
import org.junit.Test
import org.junit.runner.RunWith

/**
 * An account whose password an administrator cleared: signing in opens the
 * reset-code form, saying whom to ask; a wrong code is said as such; the
 * right one sets the new password and the sign-in screen says to use it.
 * The form also opens without a failed sign-in.
 */
@RunWith(AndroidJUnit4::class)
class ResetCodeFlowTest : MailrsUiTest() {
    private fun done(): Boolean = readStub("/debug/reset-state").replace(" ", "").contains("\"done\":true")

    private fun useStub() {
        val stub = InstrumentationRegistry.getArguments().getString("mailrsBaseURL") ?: stubBase()
        compose.activityRule.scenario.onActivity { it.useStubServer(stub) }
    }

    @Test
    fun signing_in_to_a_cleared_account_leads_to_the_code() {
        useStub()
        compose.onNodeWithTag("field.address").performTextInput("cleared@golia.jp")
        compose.onNodeWithTag("field.password").performTextInput("an-old-password")
        compose.onNodeWithTag("button.signIn").performClick()

        waitForTag("text.resetExplain", "the reset form never opened")
        compose.onNodeWithTag("text.resetExplain").assertTextContains("Li Hao (lihao@golia.jp)", substring = true)
        compose.onNodeWithTag("field.resetAddress").assertTextContains("cleared@golia.jp", substring = true)

        compose.onNodeWithTag("field.resetCode").performTextInput("WRONGCODE2")
        compose.onNodeWithTag("field.resetPassword").performTextInput("a sound new passphrase")
        compose.onNodeWithTag("field.resetRepeat").performTextInput("a sound new passphrase")
        compose.onNodeWithTag("button.resetSubmit").performClick()
        waitForTag("text.resetFailure", "a wrong code said nothing")
        compose.onNodeWithTag("text.resetFailure")
            .assertTextContains("Ask Li Hao (lihao@golia.jp) for a new code", substring = true)
        assertTrue("a wrong code went through", !done())

        // typed as handed over: a dash and lower case
        compose.onNodeWithTag("field.resetCode").performTextClearance()
        compose.onNodeWithTag("field.resetCode").performTextInput("goodc-ode23")
        compose.onNodeWithTag("button.resetSubmit").performClick()
        waitForTag("text.resetDone", "the sign-in screen did not say the password is set")
        assertTrue("the reset never reached the server", done())
    }

    @Test
    fun leaving_a_submitted_reset_keeps_its_reply_out_of_the_next_form() {
        useStub()
        for (code in listOf("WRONGCODE2", "goodc-ode23")) {
            lateinit var pending: List<Job>
            lateinit var vm: MailViewModel
            compose.activityRule.scenario.onActivity { activity ->
                vm = ViewModelProvider(activity)[MailViewModel::class.java]
                val scope = vm.viewModelScope.coroutineContext.job
                val previous = scope.children.toSet()
                vm.openReset(stubBase(), "cleared@golia.jp")
                vm.submitReset("cleared@golia.jp", code, "a sound new passphrase", "a sound new passphrase")
                pending = scope.children.filterNot { it in previous }.toList()
                vm.closeReset()
                vm.openReset(stubBase(), "other@example.test")
            }
            assertTrue("the reset request was not in flight", pending.isNotEmpty())
            runBlocking { withTimeout(TIMEOUT_MS) { pending.joinAll() } }
            val state = vm.state.value
            assertTrue("the previous request changed the new form", state.reset?.address == "other@example.test")
            assertTrue("the previous request displayed a result", state.reset?.failure == null && state.notice == null)
        }
        waitForTag("field.resetAddress", "the new reset form disappeared")
        if (InstrumentationRegistry.getArguments().getString("shots") == "true") saveScreenshot("reset-new-form")
    }

    @Test
    fun system_back_returns_from_reset_to_sign_in() {
        useStub()
        compose.onNodeWithTag("button.haveResetCode").performClick()
        waitForTag("field.resetCode", "the reset form never opened")
        pressBack()
        waitForTag("button.signIn", "system back did not return to sign in")
    }

    @Test
    fun the_code_form_opens_without_a_failed_sign_in() {
        useStub()
        compose.onNodeWithTag("button.haveResetCode").performClick()
        waitForTag("text.resetExplain", "the reset form never opened")
        compose.onNodeWithTag("text.resetExplain").assertTextContains("Use the reset code from an administrator to set a new password.")
        compose.onNodeWithTag("button.resetCancel").performClick()
        waitForTag("button.signIn", "cancelling did not go back to sign in")
    }
}
