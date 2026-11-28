package jp.golia.mailrs

import jp.golia.mailrs.wire.Texts
import androidx.lifecycle.viewModelScope
import jp.golia.mailrs.wire.MailrsClient
import jp.golia.mailrs.wire.contactText
import jp.golia.mailrs.wire.resetPassword
import kotlinx.coroutines.flow.update
import kotlinx.coroutines.launch

/** Open the reset-code form without a failed sign-in. */
fun MailViewModel.openReset(server: String, address: String) {
    _state.update { it.copy(reset = ResetPrompt(server, address), error = null, notice = null) }
}

fun MailViewModel.closeReset() {
    _state.update { it.copy(reset = null) }
}

/**
 * Set a new password with the code an issuer handed out. On success the
 * form closes and the sign-in screen says to sign in with it; nothing is
 * signed in here.
 */
fun MailViewModel.submitReset(address: String, code: String, password: String, repeated: String) {
    val prompt = state.value.reset ?: return
    if (prompt.busy) return
    if (password != repeated) {
        _state.update { it.copy(reset = prompt.copy(failure = Texts.get(R.string.reset_mismatch))) }
        return
    }
    val submitted = prompt.copy(busy = true, failure = null)
    _state.update { it.copy(reset = submitted) }
    viewModelScope.launch {
        val result = client.resetPassword(prompt.server, address.trim(), code, password)
        _state.update { current ->
            if (current.reset !== submitted) return@update current
            when (result) {
                is MailrsClient.Outcome.Ok -> current.copy(
                    reset = null, notice = Texts.get(R.string.reset_done), error = null,
                )
                is MailrsClient.Outcome.Err -> {
                    val whom = prompt.contact ?: contactText("", "")
                    val text = when (result.code) {
                        jp.golia.mailrs.wire.INVALID_RESET_CODE -> Texts.get(R.string.reset_ask_new_code, result.message, whom)
                        else -> result.message
                    }
                    current.copy(reset = prompt.copy(failure = text))
                }
            }
        }
    }
}
