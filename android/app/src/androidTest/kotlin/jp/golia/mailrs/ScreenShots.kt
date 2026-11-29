package jp.golia.mailrs

import androidx.compose.ui.test.performScrollTo
import androidx.compose.ui.test.longClick
import androidx.compose.ui.test.onAllNodesWithTag
import androidx.compose.ui.test.onFirst
import androidx.compose.ui.test.onNodeWithTag
import androidx.compose.ui.test.performClick
import androidx.compose.ui.test.performTextInput
import androidx.compose.ui.test.performTextReplacement
import androidx.compose.ui.test.performTouchInput
import androidx.core.view.ViewCompat
import androidx.core.view.WindowInsetsCompat
import androidx.test.ext.junit.runners.AndroidJUnit4
import androidx.test.platform.app.InstrumentationRegistry
import org.junit.Assume.assumeTrue
import org.junit.Test
import org.junit.runner.RunWith

/** Keep release-review images accessible to adb after the test APK is removed. */
internal fun MailrsUiTest.saveScreenshot(name: String) {
    compose.waitForIdle()
    val ui = InstrumentationRegistry.getInstrumentation().uiAutomation
    val run = InstrumentationRegistry.getArguments().getString("shotRun")
    require(run == null || run.matches(Regex("[a-zA-Z0-9-]+")))
    val directory = if (run == null) "/data/local/tmp/mailrs-shots" else "/data/local/tmp/mailrs-shots-$run"
    for (command in listOf("mkdir -p $directory", "screencap -p $directory/$name.png")) {
        android.os.ParcelFileDescriptor.AutoCloseInputStream(ui.executeShellCommand(command)).use { it.readBytes() }
    }
    val size = ui.executeShellCommand("wc -c $directory/$name.png")
    android.os.ParcelFileDescriptor.AutoCloseInputStream(size).bufferedReader().use {
        check((it.readText().trim().substringBefore(' ').toLongOrNull() ?: 0) > 0) {
            "The emulator did not capture $name.png"
        }
    }
}

/**
 * Pictures of the screens the filing work changed, in each language and
 * both themes, for a person to look at. Not a check: it runs only when
 * asked (`MAILRS_SHOTS=1 scripts/android-build.sh test <class>`, which
 * passes `shots=true`) and saves PNGs to `/data/local/tmp/mailrs-shots`
 * on the device, from where `adb pull` takes them.
 */
abstract class ScreenShots(private val tag: String, private val theme: String) : MailrsUiTest() {
    init {
        configuration.appLocale = tag
        configuration.night = when (theme) {
            "dark" -> "yes"
            else -> "no"
        }
    }

    /**
     * `screencap` by the shell, into `/data/local/tmp/mailrs-shots`: the
     * app's own files go when the test run uninstalls it, and the shell's
     * directory is where `adb pull` reads from.
     */
    private fun shot(name: String) {
        saveScreenshot("$tag-$theme-$name")
    }

    @Test
    fun the_changed_screens() {
        assumeTrue(InstrumentationRegistry.getArguments().getString("shots") == "true")
        signIn()
        waitForTag("list.conversations", "the inbox never listed")
        waitForTag("row.conversation", "no messages appeared in the inbox")
        // The IME belongs to the system and can still be sliding out after Compose is idle.
        compose.waitUntil(5_000) {
            compose.runOnUiThread {
                ViewCompat.getRootWindowInsets(compose.activity.window.decorView)
                    ?.getInsets(WindowInsetsCompat.Type.ime())?.bottom == 0
            }
        }
        InstrumentationRegistry.getInstrumentation().uiAutomation.waitForIdle(500, 5_000)
        shot("1-inbox")
        compose.onNodeWithTag("button.folders").performClick()
        waitForTag("drawer.lists", "the drawer never opened")
        // the drawer's slide-in: the test owns the frame clock, so it is advanced, not waited for
        compose.mainClock.advanceTimeBy(600)
        shot("2-drawer")
        compose.onNodeWithTag("drawer.item.Inbox").performScrollTo().performClick()
        waitForTag("row.conversation", "the inbox did not come back")
        compose.onAllNodesWithTag("row.conversation").onFirst().performTouchInput { longClick() }
        waitForTag("button.selectionMore", "selecting did not offer more actions")
        compose.onNodeWithTag("button.selectionMore").performClick()
        waitForTag("action.Trash", "the menu did not open")
        shot("3-selection-menu")
        // back closes the menu, and may end the selection with it
        pressBack()
        if (compose.onAllNodesWithTag("button.endSelection").fetchSemanticsNodes().isNotEmpty()) {
            compose.onNodeWithTag("button.endSelection").performClick()
        }
        compose.onAllNodesWithTag("row.conversation").onFirst().performClick()
        waitForTag("button.threadMore", "the thread did not open")
        compose.onNodeWithTag("button.threadMore").performClick()
        waitForTag("action.Pin", "the thread menu did not open")
        shot("4-thread-menu")
    }

    /** The sign-in screen's server line, the saved list, and the add and edit forms. */
    @Test
    fun the_server_picker_screens() {
        assumeTrue(InstrumentationRegistry.getArguments().getString("shots") == "true")
        compose.activityRule.scenario.onActivity { it.resetServersForTest() }
        compose.waitForIdle()
        shot("s1-sign-in")
        compose.onNodeWithTag("field.server").performClick()
        waitForTag("sheet.servers", "the server list never opened")
        for ((name, address) in listOf("Office" to "mail.example.com", "Home lab" to "http://192.168.1.20:8080")) {
            // Saving a server closes the keyboard and moves the Add row.
            tapWhenSteady("server.add", 0)
            waitForTag("server.field.address", "the add form never opened")
            compose.onNodeWithTag("server.field.name").performTextInput(name)
            compose.onNodeWithTag("server.field.address").performTextInput(address)
            if (name == "Home lab") {
                compose.mainClock.advanceTimeBy(600)
                shot("s3-add-server")
            }
            compose.onNodeWithTag("server.save").performClick()
            waitForTag("server.row.$name", "the list never showed $name")
        }
        compose.mainClock.advanceTimeBy(600)
        shot("s2-servers")
        compose.onNodeWithTag("server.edit.Office").performClick()
        waitForTag("server.delete", "the edit form never opened")
        compose.onNodeWithTag("server.field.address").performTextReplacement("mail.golia.ai")
        compose.mainClock.advanceTimeBy(600)
        shot("s4-edit-server-refused")
        compose.onNodeWithTag("server.cancel").performClick()
        compose.waitUntil(TIMEOUT_MS) {
            compose.onAllNodesWithTag("server.field.address").fetchSemanticsNodes().isEmpty()
        }
        // The sheet moves as the edit dialog and its keyboard leave.
        tapWhenSteady("server.hideBuiltIn", 0)
        waitForTag("server.restore", "nothing offers the hidden server back")
        compose.mainClock.advanceTimeBy(600)
        shot("s5-built-in-hidden")
    }

    private fun verdictSwitch(on: String) {
        val c = java.net.URL(stubBase() + "/debug/verdict?on=" + on).openConnection() as java.net.HttpURLConnection
        c.requestMethod = "POST"
        c.inputStream.use { it.readBytes() }
    }

    /** The verdict panel, the sender checks, the callback notice and the link question. */
    @Test
    fun the_verdict_screens() {
        assumeTrue(InstrumentationRegistry.getArguments().getString("shots") == "true")
        verdictSwitch("1")
        try {
            signIn()
            waitForTag("list.conversations", "the inbox never listed")
            compose.onAllNodesWithTag("row.conversation").onFirst().performClick()
            waitForTag("list.messages", "the thread did not open")
            compose.waitUntil(TIMEOUT_MS) {
                compose.onAllNodesWithTag("verdict.panel").fetchSemanticsNodes().isNotEmpty()
            }
            compose.onAllNodesWithTag("verdict.panel").onFirst().performScrollTo()
            shot("5-verdict-panel")
            compose.onAllNodesWithTag("callback.notice").onFirst().performScrollTo()
            shot("6-link-and-callback")
            compose.activityRule.scenario.onActivity { activity ->
                val web = lastWebView(activity.window.decorView) ?: return@onActivity
                val request = object : android.webkit.WebResourceRequest {
                    override fun getUrl(): android.net.Uri = android.net.Uri.parse("mailrs-link-warning:0")
                    override fun isForMainFrame() = true
                    override fun isRedirect() = false
                    override fun hasGesture() = true
                    override fun getMethod() = "GET"
                    override fun getRequestHeaders(): Map<String, String> = emptyMap()
                }
                web.webViewClient.shouldOverrideUrlLoading(web, request)
            }
            waitForTag("link.question", "the link question did not open")
            // the dialog's fade-in: the test owns the frame clock, so it is advanced
            compose.mainClock.advanceTimeBy(600)
            shot("7-link-question")
        } finally {
            verdictSwitch("0")
        }
    }

    /** The composer's bar, the invite card, and Snooze's choices. */
    @Test
    fun the_compose_invite_and_snooze_screens() {
        assumeTrue(InstrumentationRegistry.getArguments().getString("shots") == "true")
        signIn()
        waitForTag("list.conversations", "the inbox never listed")
        compose.onNodeWithTag("button.compose").performClick()
        waitForTag("button.sendLater", "the composer has no send-later button")
        shot("p11-compose")
        compose.onNodeWithTag("button.cancel").performClick()
        waitForTag("list.conversations", "the composer did not close")
        compose.onAllNodesWithTag("row.conversation").onFirst().performClick()
        waitForTag("invite.card", "the invite card did not mount")
        compose.onNodeWithTag("invite.card").performScrollTo()
        shot("p11-invite")
        compose.onNodeWithTag("button.threadMore").performClick()
        waitForTag("action.Snooze", "the thread menu did not open")
        compose.onNodeWithTag("action.Snooze").performClick()
        waitForTag("dialog.snooze", "Snooze did not ask until when")
        compose.mainClock.advanceTimeBy(600)
        shot("p11-snooze")
    }

    private fun lastWebView(view: android.view.View): android.webkit.WebView? {
        if (view is android.webkit.WebView) return view
        if (view !is android.view.ViewGroup) return null
        return (view.childCount - 1 downTo 0).firstNotNullOfOrNull { lastWebView(view.getChildAt(it)) }
    }
}

@RunWith(AndroidJUnit4::class) class ShotsEnLight : ScreenShots("en", "light")
@RunWith(AndroidJUnit4::class) class ShotsEnDark : ScreenShots("en", "dark")
@RunWith(AndroidJUnit4::class) class ShotsJaLight : ScreenShots("ja", "light")
@RunWith(AndroidJUnit4::class) class ShotsJaDark : ScreenShots("ja", "dark")
@RunWith(AndroidJUnit4::class) class ShotsZhLight : ScreenShots("zh-CN", "light")
@RunWith(AndroidJUnit4::class) class ShotsZhDark : ScreenShots("zh-CN", "dark")
