package jp.golia.mailrs.ui

import jp.golia.mailrs.MailViewModel
import jp.golia.mailrs.R
import jp.golia.mailrs.UiState
import jp.golia.mailrs.openReset
import jp.golia.mailrs.wire.ServerAddress
import jp.golia.mailrs.wire.ServerList
import androidx.activity.compose.BackHandler
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import jp.golia.mailrs.wire.Texts
import androidx.compose.runtime.getValue
import androidx.compose.runtime.setValue
import androidx.compose.foundation.background
import androidx.compose.ui.text.input.ImeAction
import androidx.compose.ui.semantics.contentType
import androidx.compose.ui.autofill.ContentType
import androidx.compose.foundation.text.KeyboardActions
import androidx.compose.foundation.layout.imePadding
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.Button
import androidx.compose.material3.ButtonDefaults
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.Composable
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalUriHandler
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.input.KeyboardType
import jp.golia.mailrs.wire.looksLikeAddress
import androidx.compose.ui.text.input.PasswordVisualTransformation
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp

/**
 * The sign-in screen is a front door.
 *
 * The mark, the name, one line of what this is, and a full-width
 * prominent button — not another table row. The first
 * Android draft was three bare fields and a text button, which is the
 * table row.
 *
 * Typing belongs at the top: the fields sit in the upper half so the
 * keyboard does not cover the thing the reader came to type into.
 */
@Composable
fun SignInScreen(state: UiState, vm: MailViewModel) {
    val servers by vm.servers.list.collectAsStateWithLifecycle()
    SignInScreen(
        state.busy,
        state.error,
        state.needsTotp,
        servers = servers,
        administratorChallenge = state.administratorChallenge,
        onServers = { vm.servers.change(it) },
        onCancelCode = vm::cancelSignInCode,
        onSignIn = { s, u, p, c -> vm.signIn(s, u, p, c) },
        notice = state.notice,
        onHaveCode = { s, a -> vm.openReset(s, a) },
    )
}

@Composable
fun SignInScreen(
    busy: Boolean,
    error: String?,
    needsCode: Boolean,
    servers: ServerList,
    onServers: ((ServerList) -> ServerList) -> Unit,
    onCancelCode: () -> Unit,
    onSignIn: (server: String, address: String, password: String, totpCode: String?) -> Unit,
    /** Said once a reset code set a new password. */
    notice: String? = null,
    onHaveCode: (server: String, address: String) -> Unit = { _, _ -> },
    administratorChallenge: Boolean = false,
) {
    val theme = LocalTheme.current
    // **Saveable, so a rotation does not empty the form** — typing an
    // address and turning the phone should not start it again.
    // The entry, by id: the list can change under it while the picker
    // is open, and an id that left the list falls back to the list's
    // own choice — the server that last signed in.
    var serverId by rememberSaveable { mutableStateOf(servers.preselected.id) }
    val chosen = servers.visible.firstOrNull { it.id == serverId } ?: servers.preselected
    val server = chosen.address
    var picking by rememberSaveable { mutableStateOf(false) }
    var username by rememberSaveable { mutableStateOf("") }
    // **Except the password.** Saved state is a Bundle, and a Bundle
    // goes to disk in the saved instance state; a password that
    // survives a rotation by being written there is a password on the
    // device. Retyping it is the cheaper cost.
    var password by remember(server) { mutableStateOf("") }
    // Short-lived and a second factor, so kept like the password.
    var code by remember(server, needsCode, administratorChallenge) { mutableStateOf("") }

    fun leaveCodePrompt() {
        password = ""
        code = ""
        onCancelCode()
    }
    LaunchedEffect(needsCode, password.isEmpty()) {
        if (needsCode && password.isEmpty()) onCancelCode()
    }
    BackHandler(enabled = needsCode && !busy) { leaveCodePrompt() }

    val addressOk = looksLikeAddress(username.trim())
    val codeOk = (administratorChallenge && code.isNotBlank() && code.length <= 32) || (code.length == 6 && code.all { it in '0'..'9' }) ||
        (code.length == 8 && code.all { it in '0'..'9' || it in 'a'..'f' || it in 'A'..'F' })
    val ready = !busy && addressOk && password.isNotBlank() && (codeOk || !needsCode)
    fun submit() {
        // Absent rather than empty until the server asks for it: "I have
        // no code" and "this code" are different claims.
        if (ready) onSignIn(server, username.trim(), password, (if (administratorChallenge) code else code.lowercase()).takeIf { needsCode })
    }

    Column(
        Modifier
            .fillMaxSize()
            .background(theme.bg)
            // Edge to edge puts this under the keyboard as well as under
            // the system bars: without these the Sign in button sits
            // beneath the IME on a short screen, and the only way to
            // reach it is to dismiss the keyboard first.
            .verticalScroll(rememberScrollState())
            .imePadding()
            .padding(horizontal = 24.dp)
            .padding(top = if (needsCode) 32.dp else 72.dp, bottom = 24.dp),
        horizontalAlignment = Alignment.CenterHorizontally,
    ) {
        AppMark(size = 64.dp)
        Text(
            "Mailrs",
            color = theme.fg,
            fontSize = 30.sp,
            fontWeight = FontWeight.SemiBold,
            modifier = Modifier.padding(top = 14.dp, bottom = 28.dp),
        )

        if (needsCode) {
            Text(username.trim(), color = theme.fg, fontWeight = FontWeight.SemiBold,
                modifier = Modifier.testTag("text.challengeAddress"))
            Text(ServerAddress.display(server), color = theme.fgSecondary, fontSize = 14.sp,
                modifier = Modifier.padding(bottom = 12.dp))
        } else {
            ServerField(chosen, enabled = !busy, onClick = { picking = true })
            OutlinedTextField(
                enabled = !busy,
                value = username,
                onValueChange = { username = it },
                label = { Text(Texts.get(R.string.account_email_address)) },
                singleLine = true,
                keyboardOptions = addressKeyboard(),
                // said once something is typed, not while the field is empty
                isError = username.isNotBlank() && !addressOk,
                supportingText = if (username.isNotBlank() && !addressOk) {
                    { Text(Texts.get(R.string.signin_address_hint)) }
                } else {
                    null
                },
                // Named to the autofill service, so a password manager can
                // offer the saved account rather than the reader retyping an
                // address into a phone keyboard.
                modifier = Modifier
                    .fillMaxWidth()
                    .padding(top = 6.dp)
                    .semantics { contentType = ContentType.EmailAddress }
                    .testTag("field.address"),
            )
            OutlinedTextField(
                enabled = !busy,
                value = password,
                onValueChange = { password = it },
                label = { Text(Texts.get(R.string.common_password)) },
                singleLine = true,
                visualTransformation = PasswordVisualTransformation(),
                keyboardOptions = KeyboardOptions(
                    keyboardType = KeyboardType.Password,
                    // The last field, so the keyboard offers Go rather than
                    // a newline — and it does what the button does.
                    imeAction = ImeAction.Go,
                ),
                keyboardActions = KeyboardActions(onGo = { submit() }),
                modifier = Modifier
                    .fillMaxWidth()
                    .padding(top = 10.dp)
                    .semantics { contentType = ContentType.Password }
                    .testTag("field.password"),
            )
        }
        if (needsCode) {
            OutlinedTextField(
                enabled = !busy,
                value = code,
                onValueChange = { code = it.trim() },
                label = { Text(Texts.get(if (administratorChallenge) R.string.signin_verification else R.string.signin_code)) },
                singleLine = true,
                isError = code.isNotEmpty() && !codeOk,
                supportingText = if (administratorChallenge) {
                    { Text(Texts.get(R.string.signin_administrator_hint)) }
                } else if (code.isNotEmpty() && !codeOk) {
                    { Text(Texts.get(R.string.signin_code_hint)) }
                } else {
                    null
                },
                keyboardOptions = KeyboardOptions(keyboardType = KeyboardType.Ascii, imeAction = ImeAction.Go),
                keyboardActions = KeyboardActions(onGo = { submit() }),
                modifier = Modifier
                    .fillMaxWidth()
                    .padding(top = 10.dp)
                    .semantics { contentType = ContentType.SmsOtpCode }
                    .testTag("field.totp"),
            )
        }

        if (notice != null) {
            Text(
                notice,
                color = theme.accent,
                fontSize = 13.sp,
                modifier = Modifier.fillMaxWidth().padding(top = 10.dp).testTag("text.resetDone"),
            )
        }
        if (error != null) {
            Text(
                error,
                color = theme.dangerText,
                fontSize = 13.sp,
                modifier = Modifier.fillMaxWidth().padding(top = 10.dp).testTag("text.signInError"),
            )
        }

        Button(
            onClick = { submit() },
            enabled = ready,
            colors = ButtonDefaults.buttonColors(containerColor = theme.accent, contentColor = theme.accentFg),
            shape = RoundedCornerShape(10.dp),
            modifier = Modifier.fillMaxWidth().padding(top = 20.dp).height(48.dp).testTag("button.signIn"),
        ) {
            Text(
                when (busy) {
                    true -> Texts.get(R.string.signin_busy)
                    false -> Texts.get(R.string.signin_button)
                },
                fontWeight = FontWeight.SemiBold,
            )
        }
        if (needsCode) {
            TextButton(
                onClick = { leaveCodePrompt() },
                enabled = !busy,
                modifier = Modifier.fillMaxWidth().testTag("button.backFromCode"),
            ) {
                Text(Texts.get(R.string.common_back), color = theme.accent)
            }
        } else {
            val uriHandler = LocalUriHandler.current
            var recoveryLinkFailed by remember(server) { mutableStateOf(false) }
            TextButton(
                onClick = {
                    recoveryLinkFailed = try {
                        uriHandler.openUri(ServerAddress.recoveryUrl(server))
                        false
                    } catch (_: IllegalArgumentException) {
                        true
                    }
                },
                enabled = !busy,
                modifier = Modifier.fillMaxWidth().testTag("button.forgotPassword"),
            ) {
                Text(Texts.get(R.string.signin_forgot_password), color = theme.accent)
            }
            if (recoveryLinkFailed) {
                Text(Texts.get(R.string.unsub_no_app), color = theme.dangerText)
            }
            TextButton(
                onClick = { onHaveCode(server, username.trim()) },
                enabled = !busy,
                modifier = Modifier.fillMaxWidth().padding(top = 4.dp).testTag("button.haveResetCode"),
            ) {
                Text(Texts.get(R.string.signin_have_reset_code), color = theme.accent)
            }
        }
    }
    if (picking) {
        ServerPickerSheet(
            servers = servers,
            chosen = chosen,
            onChoose = { serverId = it.id },
            onServers = onServers,
            onDismiss = { picking = false },
        )
    }
}
