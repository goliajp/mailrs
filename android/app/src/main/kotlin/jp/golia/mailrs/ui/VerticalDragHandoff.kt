package jp.golia.mailrs.ui

import android.annotation.SuppressLint
import android.content.Context
import android.view.MotionEvent
import android.view.ViewConfiguration
import android.webkit.WebView
import android.widget.FrameLayout
import kotlin.math.abs

/**
 * Holds a message body's WebView and hands a vertical drag on it to the
 * screen's scroll.
 *
 * With zoom enabled the WebView asks its parent not to intercept as soon
 * as a finger lands on it, so the thread only scrolled from the strip
 * beside the body. While the page cannot pan sideways — it is at its
 * fitted zoom — a drag that turns out mostly vertical is not allowed to
 * keep that request, and the scroll around the body takes it. A sideways
 * drag, a pinch, and any drag on a zoomed-in page stay with the WebView.
 */
@SuppressLint("ViewConstructor")
class VerticalDragHandoff(context: Context, val web: WebView) : FrameLayout(context) {
    private val slop = ViewConfiguration.get(context).scaledTouchSlop
    private var downX = 0f
    private var downY = 0f
    private var vertical = false

    init {
        addView(web, LayoutParams(LayoutParams.MATCH_PARENT, LayoutParams.WRAP_CONTENT))
    }

    override fun dispatchTouchEvent(event: MotionEvent): Boolean {
        when (event.actionMasked) {
            MotionEvent.ACTION_DOWN -> {
                downX = event.x
                downY = event.y
                vertical = false
            }
            MotionEvent.ACTION_POINTER_DOWN -> vertical = false
            MotionEvent.ACTION_MOVE -> if (!vertical && event.pointerCount == 1 && atFit()) {
                val dx = abs(event.x - downX)
                val dy = abs(event.y - downY)
                if (dy > slop && dy > dx) {
                    vertical = true
                    parent?.requestDisallowInterceptTouchEvent(false)
                }
            }
        }
        return super.dispatchTouchEvent(event)
    }

    override fun requestDisallowInterceptTouchEvent(disallowIntercept: Boolean) {
        super.requestDisallowInterceptTouchEvent(disallowIntercept && !vertical)
    }

    private fun atFit(): Boolean = !web.canScrollHorizontally(1) && !web.canScrollHorizontally(-1)
}
