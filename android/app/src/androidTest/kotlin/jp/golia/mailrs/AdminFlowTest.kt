package jp.golia.mailrs

import androidx.compose.ui.semantics.SemanticsProperties
import androidx.compose.ui.semantics.getOrNull
import androidx.compose.ui.test.performImeAction
import androidx.compose.ui.test.assertCountEquals
import androidx.compose.ui.test.assertIsDisplayed
import androidx.compose.ui.test.assertIsEnabled
import androidx.compose.ui.test.assertIsNotEnabled
import androidx.compose.ui.test.hasTestTag
import androidx.compose.ui.test.junit4.v2.createAndroidComposeRule
import androidx.compose.ui.test.longClick
import androidx.compose.ui.test.onAllNodesWithTag
import androidx.compose.ui.test.onFirst
import androidx.compose.ui.test.onNodeWithTag
import androidx.compose.ui.test.performClick
import androidx.compose.ui.test.performScrollTo
import androidx.compose.ui.test.performTextClearance
import androidx.compose.ui.test.onNodeWithText
import androidx.compose.ui.test.onRoot
import androidx.compose.ui.test.printToString
import androidx.compose.ui.test.assertTextContains
import androidx.compose.ui.test.onAllNodesWithText
import androidx.compose.ui.test.performTextInput
import androidx.compose.ui.test.performTouchInput
import androidx.compose.ui.test.swipeRight
import androidx.test.ext.junit.runners.AndroidJUnit4
import androidx.test.platform.app.InstrumentationRegistry
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Before
import org.junit.Rule
import org.junit.Test
import org.junit.runner.RunWith

/**
 * The operator's screens.
 *
 * Split out of `MailFlowTest` when it reached 1,294 lines against this
 * repo's 500-line limit, and split here because these are a different
 * job: nothing in this file is on the path a person takes to read their
 * mail.
 */
@RunWith(AndroidJUnit4::class)
class AdminFlowTest : MailrsUiTest() {

    /**
     * The operator lists, and what deleting one names.
     *
     * A row's key is the identity the server knows the thing by — an
     * alias id, a domain name — kept beside the row rather than derived
     * from the text on it, so a row whose display changes still deletes
     * the right thing. The assertion is that the list came back one
     * shorter after a re-read, which is the server's answer rather than
     * the screen's.
     */
    @Test
    fun the_operator_lists_load_and_a_delete_names_its_row() {
        signIn()
        waitForTag("list.conversations", "the inbox never listed")
        compose.onNodeWithTag("button.folders").performClick()
        waitForTag("drawer.lists", "the drawer never opened")
        compose.onNodeWithTag("drawer.item.Settings").performScrollTo().performClick()
        scrollToTag("admin.Accounts", "settings never listed the operator sections")

        compose.onNodeWithTag("admin.Accounts").performClick()
        waitForTag("list.admin", "the accounts never listed")
        compose.onNodeWithText("lihao@golia.jp").assertIsDisplayed()

        pressBack()
        scrollToTag("admin.Domains", "back did not return to settings")
        compose.onNodeWithTag("admin.Domains").performClick()
        waitForTag("list.admin", "the domains never listed")
        val before = compose.onAllNodesWithTag("row.admin").fetchSemanticsNodes().size
        assertTrue("the fixture has no domains", before > 0)

        compose.onAllNodesWithTag("button.deleteAdminRow").onFirst().performClick()
        compose.waitUntil(TIMEOUT_MS) {
            compose.onAllNodesWithTag("row.admin").fetchSemanticsNodes().size == before - 1
        }
    }

    /**
     * Adding an alias, with the domain taken from the address.
     *
     * The two cannot disagree, so the form does not ask twice — a form
     * that lets them is a form that will be filled in wrong. The
     * assertion is that the list came back one longer, which is the
     * server's answer rather than the dialog's.
     */
    @Test
    fun an_alias_can_be_added_from_the_phone() {
        signIn()
        waitForTag("list.conversations", "the inbox never listed")
        compose.onNodeWithTag("button.folders").performClick()
        waitForTag("drawer.lists", "the drawer never opened")
        compose.onNodeWithTag("drawer.item.Settings").performScrollTo().performClick()
        scrollToTag("admin.Aliases", "settings never listed the aliases")
        compose.onNodeWithTag("admin.Aliases").performClick()
        waitForTag("list.admin", "the aliases never listed")

        val before = compose.onAllNodesWithTag("row.admin").fetchSemanticsNodes().size
        compose.onNodeWithTag("button.addAdminRow").performClick()
        waitForTag("field.admin0", "the form never opened")

        // Half filled: the button must not be live yet.
        compose.onNodeWithTag("field.admin0").performTextInput("help@golia.jp")
        compose.onNodeWithTag("button.confirmAdmin").assertIsNotEnabled()
        compose.onNodeWithTag("field.admin1").performTextInput("lihao@golia.jp")
        // The last field's Done key adds it — the button is right there
        // and this is the key a thumb is already on.
        compose.onNodeWithTag("field.admin1").performImeAction()

        // An alias can forward mail anywhere, so the server asks for the
        // password first. A wrong one says how many tries are left and
        // keeps the reader signed in; the right one lets the change through.
        confirmPassword("wrong-password")
        waitForTag("text.confirmMessage", "a wrong password said nothing")
        compose.onNodeWithTag("text.confirmMessage").assertTextContains("4 tries left", substring = true)
        compose.onNodeWithTag("field.confirmPassword").performTextClearance()
        confirmPassword()

        compose.waitUntil(TIMEOUT_MS) {
            compose.onAllNodesWithTag("row.admin").fetchSemanticsNodes().size == before + 1
        }
        compose.onNodeWithText("help@golia.jp → lihao@golia.jp").assertIsDisplayed()
    }

    @Test
    fun permission_groups_say_which_are_built_in() {
        signIn()
        waitForTag("list.conversations", "the inbox never listed")
        compose.onNodeWithTag("button.folders").performClick()
        waitForTag("drawer.lists", "the drawer never opened")
        compose.onNodeWithTag("drawer.item.Settings").performScrollTo().performClick()
        compose.onNodeWithTag("admin.Groups").performScrollTo().performClick()
        waitForTag("list.admin", "the groups never listed")

        compose.onNodeWithText("Administrators").assertIsDisplayed()
        compose.onNodeWithText("built in").assertIsDisplayed()
    }

    /**
     * A group is a list with a list inside it, and the inner one is the
     * point: "Support" says nothing, its members are what somebody came
     * for. Adding one goes to the server and the list is re-read.
     */
    @Test
    fun an_email_group_opens_to_its_members() {
        signIn()
        waitForTag("list.conversations", "the inbox never listed")
        compose.onNodeWithTag("button.folders").performClick()
        waitForTag("drawer.lists", "the drawer never opened")
        compose.onNodeWithTag("drawer.item.Settings").performScrollTo().performClick()
        compose.onNodeWithTag("admin.EmailGroups").performScrollTo().performClick()
        waitForTag("list.admin", "the email groups never listed")

        compose.onAllNodesWithTag("row.admin").onFirst().performClick()
        waitForTag("list.groupMembers", "the group never opened")
        compose.onNodeWithText("lihao@golia.jp").assertIsDisplayed()

        val before = compose.onAllNodesWithTag("row.member").fetchSemanticsNodes().size
        compose.onNodeWithTag("button.addMember").performClick()
        waitForTag("field.member", "the form never opened")
        compose.onNodeWithTag("field.member").performTextInput("newcomer@golia.jp")
        compose.onNodeWithTag("button.confirmMember").performClick()
        confirmPassword()
        compose.waitUntil(TIMEOUT_MS) {
            compose.onAllNodesWithTag("row.member").fetchSemanticsNodes().size == before + 1
        }
    }

    /**
     * A permission group shows what it grants and offers no edit.
     *
     * Its membership decides what somebody may *do*, and granting that
     * from a phone list — no confirmation, no record of why — is not an
     * edit this offers. So the grants are on screen and the add button
     * is not.
     */
    @Test
    fun a_permission_group_shows_its_grants_and_cannot_be_edited() {
        signIn()
        waitForTag("list.conversations", "the inbox never listed")
        compose.onNodeWithTag("button.folders").performClick()
        waitForTag("drawer.lists", "the drawer never opened")
        compose.onNodeWithTag("drawer.item.Settings").performScrollTo().performClick()
        compose.onNodeWithTag("admin.Groups").performScrollTo().performClick()
        waitForTag("list.admin", "the groups never listed")

        compose.onAllNodesWithTag("row.admin").onFirst().performClick()
        waitForTag("list.groupMembers", "the group never opened")
        compose.onNodeWithText("admin.accounts").assertIsDisplayed()
        compose.onAllNodesWithTag("button.addMember").assertCountEquals(0)
    }

    /**
     * An account opens to the three things kept away from its row: what
     * it may hold, the rule that files its mail, and what subscribes to
     * it.
     *
     * The sieve script is the reason this screen exists — an operator
     * asking "why did that go to Ops" wants to read the rule. The sieve
     * and the webhooks are read-only, and the webhook's signing secret
     * is on the wire and deliberately not on the screen.
     */
    @Test
    fun an_account_opens_to_its_quota_sieve_and_webhooks() {
        signIn()
        waitForTag("list.conversations", "the inbox never listed")
        compose.onNodeWithTag("button.folders").performClick()
        waitForTag("drawer.lists", "the drawer never opened")
        compose.onNodeWithTag("drawer.item.Settings").performScrollTo().performClick()
        scrollToTag("admin.Accounts", "settings never listed the accounts")
        compose.onNodeWithTag("admin.Accounts").performClick()
        waitForTag("list.admin", "the accounts never listed")

        compose.onAllNodesWithTag("row.admin").onFirst().performClick()
        waitForTag("account.detail", "the account never opened")

        compose.onNodeWithTag("account.quota").assertTextContains("5.4 GB")
        compose.onNodeWithTag("account.sieve").assertTextContains("fileinto", substring = true)
        compose.onNodeWithText("https://hooks.example/mail").assertIsDisplayed()
        // The secret proves a delivery came from this server. A screen
        // that prints it turns a glance over a shoulder into a forgery.
        compose.onAllNodesWithText("whsec_x", substring = true).assertCountEquals(0)
    }

    /**
     * The storage limit can be changed from here.
     *
     * The assertion is the number the *server* answers with afterwards,
     * not the one typed: the screen re-reads the account, so a client that
     * only wrote to its own state would keep showing the old value and
     * this would fail.
     *
     * Clearing the field lifts the cap, which is the second half — a
     * limit that can only be raised is not an edit anybody trusts.
     */
    @Test
    fun an_accounts_storage_limit_can_be_changed_and_lifted() {
        signIn()
        waitForTag("list.conversations", "the inbox never listed")
        compose.onNodeWithTag("button.folders").performClick()
        waitForTag("drawer.lists", "the drawer never opened")
        compose.onNodeWithTag("drawer.item.Settings").performScrollTo().performClick()
        scrollToTag("admin.Accounts", "settings never listed the accounts")
        compose.onNodeWithTag("admin.Accounts").performClick()
        waitForTag("list.admin", "the accounts never listed")
        compose.onAllNodesWithTag("row.admin").onFirst().performClick()
        waitForTag("account.detail", "the account never opened")

        compose.onNodeWithTag("account.quota").performClick()
        waitForTag("field.quota", "the storage limit never opened")
        compose.onNodeWithTag("field.quota").performTextClearance()
        compose.onNodeWithTag("field.quota").performTextInput("3")
        compose.onNodeWithTag("button.saveQuota").performClick()

        compose.waitUntil(10_000) {
            compose.onAllNodesWithTag("account.quota")
                .fetchSemanticsNodes()
                .any { node ->
                    node.config.getOrNull(SemanticsProperties.Text)
                        ?.any { it.text.contains("3.0 GB") } == true
                }
        }

        // And back to no cap, by clearing the field rather than by a
        // control that only exists for it.
        compose.onNodeWithTag("account.quota").performClick()
        waitForTag("field.quota", "the storage limit never reopened")
        compose.onNodeWithTag("field.quota").performTextClearance()
        compose.onNodeWithTag("button.saveQuota").performClick()
        compose.waitUntil(10_000) {
            compose.onAllNodesWithTag("account.quota")
                .fetchSemanticsNodes()
                .any { node ->
                    node.config.getOrNull(SemanticsProperties.Text)
                        ?.any { it.text == "No limit" } == true
                }
        }
    }

    /**
     * Settings, and the way out of the account.
     *
     * Sign out used to be a text button beside refresh — one mis-tap
     * from losing the session on the screen used most. It lives at the
     * bottom of settings now, so the path a person actually takes is
     * the one this walks.
     */
    @Test
    fun settings_holds_the_account_and_the_way_out() {
        signIn()
        waitForTag("list.conversations", "the inbox never listed")

        compose.onNodeWithTag("button.folders").performClick()
        waitForTag("drawer.lists", "the drawer never opened")
        compose.onNodeWithTag("drawer.item.Settings").performScrollTo().performClick()
        waitForTag("appearance.System", "settings never opened")

        // Choosing dark must not be a no-op the next screen forgets.
        compose.onNodeWithTag("appearance.Dark").performClick()
        // Scrolled to first: settings is longer than a phone, and a tap
        // at a coordinate below the edge is not the tap this means.
        compose.onNodeWithTag("button.signOut").performScrollTo().performClick()
        waitForTag("field.address", "signing out did not return to sign-in")
    }

    /**
     * The appearance choice is written where the next launch reads it.
     *
     * The screen showing dark is not the same as the phone remembering
     * it: `chooseAppearance` writes through to `SharedPreferences` as
     * it is chosen, and the next launch builds its first state from
     * there. This taps Dark and then asks the store — a fresh `Prefs`
     * over the same file, which is what a cold start does.
     */
    @Test
    fun choosing_dark_is_written_where_the_next_launch_reads_it() {
        signIn()
        waitForTag("list.conversations", "the inbox never listed")
        compose.onNodeWithTag("button.folders").performClick()
        waitForTag("drawer.lists", "the drawer never opened")
        compose.onNodeWithTag("drawer.item.Settings").performScrollTo().performClick()
        waitForTag("appearance.Dark", "settings never opened")

        val context = InstrumentationRegistry.getInstrumentation().targetContext
        compose.onNodeWithTag("appearance.Dark").performClick()
        compose.waitUntil(TIMEOUT_MS) {
            jp.golia.mailrs.wire.Prefs(context).appearance == jp.golia.mailrs.wire.Prefs.Appearance.Dark
        }

        fun assertSystemBars(light: Boolean) {
            compose.runOnIdle {
                val window = compose.activity.window
                val bars = androidx.core.view.WindowCompat.getInsetsController(window, window.decorView)
                assertEquals(light, bars.isAppearanceLightStatusBars)
                assertEquals(light, bars.isAppearanceLightNavigationBars)
            }
        }
        assertSystemBars(light = false)
        saveScreenshot("settings-dark-system-bars")
        compose.onNodeWithTag("appearance.Light").performClick()
        assertSystemBars(light = true)
        saveScreenshot("settings-light-system-bars")

        // Restore the phone’s appearance for the next launch.
        compose.onNodeWithTag("appearance.System").performClick()
        compose.waitUntil(TIMEOUT_MS) {
            jp.golia.mailrs.wire.Prefs(context).appearance == jp.golia.mailrs.wire.Prefs.Appearance.System
        }
    }

    /**
     * The splash screen is wired, which is all there is to check.
     *
     * What the system draws before the first frame is not visible to
     * this suite, but the two things that make it the app's own are:
     * the activity launches with the splash theme, and that theme hands
     * over to the real one. Both are declarations, and a declaration
     * that is missing is exactly how an app ends up with the white
     * rectangle again.
     */
    @Test
    fun the_activity_launches_with_the_splash_theme() {
        val context = InstrumentationRegistry.getInstrumentation().targetContext
        val activity = context.packageManager.getActivityInfo(
            android.content.ComponentName(context, MainActivity::class.java),
            0,
        )
        val expected = context.resources.getIdentifier(
            "Theme.Mailrs.Splash",
            "style",
            context.packageName,
        )
        assertTrue("Theme.Mailrs.Splash is not declared", expected != 0)
        assertEquals("the activity does not launch with the splash theme", expected, activity.theme)

        // And it hands over: without `postSplashScreenTheme` the splash
        // theme stays up and the app wears it.
        val styled = context.obtainStyledAttributes(
            expected,
            intArrayOf(context.resources.getIdentifier("postSplashScreenTheme", "attr", context.packageName)),
        )
        val handover = styled.getResourceId(0, 0)
        styled.recycle()
        assertTrue("the splash theme does not hand over to another", handover != 0)
    }

}
