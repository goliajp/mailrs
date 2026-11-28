package jp.golia.mailrs

import android.content.res.Configuration
import androidx.test.platform.app.InstrumentationRegistry
import jp.golia.mailrs.wire.Prefs
import org.junit.rules.ExternalResource

/**
 * System settings a test needs in place before the activity launches.
 *
 * Font scale is a global setting, and changing it while the app is up
 * recreates the activity — which leaves the compose rule holding a dead
 * one. So it is a rule ordered before that one, and it puts the setting
 * back afterwards whether the test passed or not: an enlarged font left
 * behind would meet every later test as a layout none of them was
 * written against.
 */
class SystemConfiguration : ExternalResource() {

    /**
     * Set before the activity launches. Called from a subclass's own
     * `@Before`-ordered rule, or from a test's constructor — not from
     * the test body, which is already too late.
     */
    var fontScale: String? = null

    /**
     * `WIDTHxHEIGHT`, as `wm size` takes it, with [density] in dpi.
     *
     * Resizing the display *while the app runs* is what the two-pane
     * test used to do, and it hung the suite twice: the app came back
     * idle and Compose's `waitForIdle` sat waiting for a frame the
     * reconfigured display never produced. Nothing was spinning — the
     * main thread was parked in its looper — so it looked like a
     * fluke, and it was not. Set before the activity launches, there
     * is no reconfiguration to survive.
     */
    var displaySize: String? = null
    var density: String? = null

    /**
     * The app's own language (a BCP 47 tag, `ja`, `zh-CN`), as a person
     * sets it in the system's per-app language settings. Set before the
     * activity launches for the same reason as the rest: changing it
     * after recreates the activity under the compose rule.
     */
    var appLocale: String? = null

    /** Dark mode on (`yes`) or off (`no`), as the system's own switch sets it. */
    var night: String? = null

    private var previousAppearance: Prefs.Appearance? = null

    private fun locales(): android.app.LocaleManager =
        InstrumentationRegistry.getInstrumentation().targetContext
            .getSystemService(android.app.LocaleManager::class.java)

    override fun before() {
        night?.let { mode ->
            val context = InstrumentationRegistry.getInstrumentation().targetContext
            val prefs = Prefs(context)
            previousAppearance = prefs.appearance
            prefs.appearance = Prefs.Appearance.System
            val expected = if (mode == "yes") Configuration.UI_MODE_NIGHT_YES else Configuration.UI_MODE_NIGHT_NO
            settle("night mode $mode", "cmd uimode night $mode") {
                (context.resources.configuration.uiMode and Configuration.UI_MODE_NIGHT_MASK) == expected
            }
        }
        appLocale?.let { tag ->
            val wanted = android.os.LocaleList.forLanguageTags(tag)
            locales().applicationLocales = wanted
            // Asked for is not applied: the app's own resources follow a
            // moment later, and an activity launched in between is
            // recreated under the compose rule. Wait for the resources.
            val app = InstrumentationRegistry.getInstrumentation().targetContext.applicationContext
            repeat(100) {
                val now = app.resources.configuration.locales[0]
                if (locales().applicationLocales == wanted && now.language == wanted[0].language) {
                    Thread.sleep(500)
                    return@let
                }
                Thread.sleep(100)
            }
            error("the app's language never became $tag")
        }
        fontScale?.let {
            // Checked against the **system configuration**, not against
            // `settings get`. The setting reads back at once and the
            // configuration follows later, so waiting on the setting
            // let an activity launch at 1.0 while the rule believed it
            // had 2.0 — caught by the test's own witness, which is the
            // same quantity this now waits for.
            settle("font scale $it", "settings put system font_scale $it") {
                android.content.res.Resources.getSystem().configuration.fontScale.toString().startsWith(it)
            }
        }
        displaySize?.let {
            settle("display size $it", "wm size $it") { shell("wm size").contains("Override size: $it") }
        }
        density?.let {
            settle("density $it", "wm density $it") { shell("wm density").contains("Override density: $it") }
        }
    }

    /**
     * Wait for a setting to actually take, not just to be asked for.
     *
     * `wm size` returns before the display has reconfigured, so an
     * activity launched immediately afterwards can come up on the old
     * one — which is a test that quietly proves nothing. Caught by the
     * wide-screen test's own witness, which is why it has one.
     */
    /**
     * Ask, then check, and ask again if it did not take.
     *
     * Two things go wrong here and they look alike. `wm size` returns
     * before the display has reconfigured, so an activity launched
     * straight afterwards comes up on the old one — that is a wait.
     * And in a full suite, `settings put system font_scale 2.0` is
     * sometimes simply lost: ten seconds later the device still reads
     * back 1.0, though the same call in a short run takes at once. I
     * have no account of why, so the write is repeated rather than
     * explained, and the message says how many times it was asked.
     */
    private fun settle(what: String, ask: String, settled: () -> Boolean) {
        repeat(ATTEMPTS) { attempt ->
            shell(ask)
            repeat(10) {
                if (settled()) return
                Thread.sleep(100)
            }
            if (attempt == ATTEMPTS - 1) {
                error(
                    "$what never took effect after $ATTEMPTS attempts; " +
                        "the system reads font scale " +
                        android.content.res.Resources.getSystem().configuration.fontScale,
                )
            }
        }
    }

    private companion object {
        const val ATTEMPTS = 10
    }

    /**
     * The resets wait too. A reset that has not landed yet still reads
     * as the test's own value, so the next test of the same class found
     * 2.0 already in place, asked once, launched — and then the late 1.0
     * arrived and its activity ran at normal size.
     */
    override fun after() {
        if (fontScale != null) {
            settle("font scale 1.0", "settings put system font_scale 1.0") {
                android.content.res.Resources.getSystem().configuration.fontScale.toString().startsWith("1.0")
            }
        }
        if (displaySize != null) {
            settle("display size reset", "wm size reset") { !shell("wm size").contains("Override size") }
        }
        if (density != null) {
            settle("density reset", "wm density reset") { !shell("wm density").contains("Override density") }
        }
        if (appLocale != null) locales().applicationLocales = android.os.LocaleList.getEmptyLocaleList()
        previousAppearance?.let {
            Prefs(InstrumentationRegistry.getInstrumentation().targetContext).appearance = it
            shell("cmd uimode night no")
        }
    }

    /**
     * @return whatever the command printed, so a caller can check it.
     *
     * The stream owns the descriptor, so it is not also closed here:
     * closing it twice leaves later calls returning nothing, which
     * reads as "the setting never took effect" — and did, for one run.
     */
    private fun shell(command: String): String {
        val fd = InstrumentationRegistry.getInstrumentation().uiAutomation.executeShellCommand(command)
        return android.os.ParcelFileDescriptor.AutoCloseInputStream(fd).bufferedReader().use { it.readText() }
    }
}
