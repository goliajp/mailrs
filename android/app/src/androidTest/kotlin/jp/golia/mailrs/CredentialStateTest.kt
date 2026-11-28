package jp.golia.mailrs

import android.os.Bundle
import android.os.Parcel
import androidx.compose.ui.test.onNodeWithTag
import androidx.compose.ui.test.performClick
import androidx.compose.ui.test.performTextClearance
import androidx.compose.ui.test.performTextInput
import androidx.lifecycle.ViewModelProvider
import androidx.test.ext.junit.runners.AndroidJUnit4
import androidx.test.platform.app.InstrumentationRegistry
import kotlinx.coroutines.flow.update
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test
import org.junit.runner.RunWith

@RunWith(AndroidJUnit4::class)
class CredentialStateTest : MailrsUiTest() {
    @Test
    fun saved_activity_state_keeps_the_address_but_not_reset_credentials() {
        compose.onNodeWithTag("button.haveResetCode").performClick()
        waitForTag("field.resetCode", "the reset form never opened")
        val address = "restore-check@example.test"
        val code = "RESETCHECK27"
        val password = "synthetic-passphrase-37" // alt:allow-secret (local test input)
        compose.onNodeWithTag("field.resetAddress").performTextClearance()
        compose.onNodeWithTag("field.resetAddress").performTextInput(address)
        compose.onNodeWithTag("field.resetCode").performTextInput(code)
        compose.onNodeWithTag("field.resetPassword").performTextInput(password)
        compose.onNodeWithTag("field.resetRepeat").performTextInput(password)
        checkSavedCredentials(listOf(code, password), retained = address)
    }

    @Test
    fun saved_activity_state_excludes_password_confirmation_and_second_factor() {
        signIn()
        waitForTag("list.conversations", "the inbox never listed")
        compose.activityRule.scenario.onActivity { activity ->
            ViewModelProvider(activity)[MailViewModel::class.java]._state.update {
                it.copy(confirm = ConfirmPrompt(needsCode = true))
            }
        }
        waitForTag("field.confirmPassword", "the confirmation form never opened")
        val password = "synthetic-confirmation-24" // alt:allow-secret (local test input)
        val code = "739142"
        compose.onNodeWithTag("field.confirmPassword").performTextInput(password)
        compose.onNodeWithTag("field.confirmCode").performTextInput(code)
        checkSavedCredentials(listOf(password, code))
    }

    private fun checkSavedCredentials(credentials: List<String>, retained: String? = null) {
        compose.waitForIdle()
        compose.activityRule.scenario.onActivity { activity ->
            val bundle = Bundle()
            InstrumentationRegistry.getInstrumentation().callActivityOnSaveInstanceState(activity, bundle)
            val parcel = Parcel.obtain()
            try {
                parcel.writeBundle(bundle)
                val bytes = parcel.marshall()
                val encodings = listOf(Charsets.UTF_8, Charsets.UTF_16LE).map { bytes.toString(it) }
                if (retained != null) {
                    assertTrue("the address must survive restoration", encodings.any { retained in it })
                }
                for (credential in credentials) {
                    assertFalse("a credential was stored in activity state", encodings.any { credential in it })
                }
            } finally {
                parcel.recycle()
            }
        }
    }
}
