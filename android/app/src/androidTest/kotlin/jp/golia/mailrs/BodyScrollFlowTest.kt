package jp.golia.mailrs

import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Rect
import androidx.compose.ui.test.onAllNodesWithText
import androidx.compose.ui.test.onNodeWithTag
import androidx.compose.ui.test.onNodeWithText
import androidx.compose.ui.test.onRoot
import androidx.compose.ui.test.performClick
import androidx.compose.ui.test.performTouchInput
import androidx.compose.ui.test.swipe
import androidx.compose.ui.unit.toSize
import androidx.test.ext.junit.runners.AndroidJUnit4
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Test
import org.junit.runner.RunWith

/**
 * A long message scrolls from a drag that starts on its body.
 *
 * The body is a WebView inside the thread's vertical scroll, and the
 * WebView asked its parents not to intercept as soon as a finger landed
 * on it: the thread only moved when the drag started beside the body.
 * The drags here start in the middle of the part of the body that is
 * on screen.
 */
@RunWith(AndroidJUnit4::class)
class BodyScrollFlowTest : MailrsUiTest() {

    @Test
    fun a_vertical_drag_on_the_body_scrolls_the_thread() {
        signIn()
        waitForTag("list.conversations", "the inbox never listed")
        compose.activityRule.scenario.onActivity { it.useFolderForTest("Long") }
        compose.waitUntil(TIMEOUT_MS) {
            compose.onAllNodesWithText("A long letter").fetchSemanticsNodes().isNotEmpty()
        }
        compose.onNodeWithText("A long letter").performClick()
        waitForTag("list.messages", "the thread never opened")

        // measured, not merely present: the WebView grows to its
        // content's height once the page has loaded
        val screen = compose.onRoot().fetchSemanticsNode().size.height
        compose.waitUntil(TIMEOUT_MS) { bodyBounds().height > screen }
        saveScreenshot("long-letter-opened")
        val top = headerTop()

        // the part of the body on screen, in the body's own coordinates;
        // the list's clipped bounds are the scroll's viewport
        val list = compose.onNodeWithTag("list.messages").fetchSemanticsNode().boundsInRoot
        val body = bodyBounds()
        val visibleTop = maxOf(body.top, list.top) - body.top
        val visibleBottom = minOf(body.bottom, list.bottom) - body.top
        val visibleHeight = visibleBottom - visibleTop
        assertTrue("no part of the body is on screen", visibleHeight > 0)
        val centre = Offset(body.width / 2, visibleTop + visibleHeight / 2)

        // sideways first: the thread must not move for it
        compose.onNodeWithTag("body.web").performTouchInput {
            swipe(centre, centre - Offset(body.width * 0.35f, 0f), durationMillis = 400)
        }
        compose.waitForIdle()
        assertEquals("a sideways drag on the body scrolled the thread", top, headerTop(), 20f)

        compose.onNodeWithTag("body.web").performTouchInput {
            swipe(centre, centre - Offset(0f, visibleHeight * 0.4f), durationMillis = 400)
        }
        compose.waitForIdle()
        saveScreenshot("long-letter-after-drag")
        val moved = top - headerTop()
        assertTrue(
            "a vertical drag on the body moved the thread ${moved}px of the ${visibleHeight * 0.4f}px dragged",
            moved > visibleHeight * 0.2f,
        )
    }

    // unclipped: `boundsInRoot` stops at the edge of the scroll
    private fun bodyBounds(): Rect {
        val node = compose.onNodeWithTag("body.web").fetchSemanticsNode()
        return Rect(node.positionInRoot, node.size.toSize())
    }

    private fun headerTop() = compose.onNodeWithTag("message.header.9").fetchSemanticsNode().positionInRoot.y
}
