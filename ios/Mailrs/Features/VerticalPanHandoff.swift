#if os(iOS)
    import UIKit

    /// Hands a vertical drag on a message body to the thread around it.
    ///
    /// The body's own scroll view stays enabled for pinch and for panning a
    /// zoomed or wide message, and its pan recognizer claims any touch that
    /// lands on the body, so the thread only scrolled from the strip beside
    /// it. This recognizer begins only for a drag that is mostly vertical
    /// while the body is at its fitted zoom; the body's pan waits for it to
    /// fail, and it recognizes alongside everything else, so the thread's
    /// own pan takes the drag. A sideways drag, a pinch, and any drag once
    /// the reader has zoomed in still go to the body.
    final class VerticalPanHandoff: NSObject, UIGestureRecognizerDelegate {
        private let recognizer = UIPanGestureRecognizer()
        private weak var scrollView: UIScrollView?
        /// The scroll view's zoom when the body was last fitted. Not
        /// `minimumZoomScale`: the fit is a `pageZoom`, and WebKit then
        /// reports a minimum above the zoom actually on screen, so a
        /// comparison against it never saw the reader zoom in.
        private var fittedZoom: CGFloat = 1

        func install(on scrollView: UIScrollView) {
            self.scrollView = scrollView
            fittedZoom = scrollView.zoomScale
            recognizer.delegate = self
            recognizer.cancelsTouchesInView = false
            recognizer.delaysTouchesBegan = false
            recognizer.delaysTouchesEnded = false
            scrollView.addGestureRecognizer(recognizer)
            scrollView.panGestureRecognizer.require(toFail: recognizer)
        }

        /// Called each time the body has been fitted.
        func fitted() {
            if let scrollView { fittedZoom = scrollView.zoomScale }
        }

        func gestureRecognizerShouldBegin(_ gesture: UIGestureRecognizer) -> Bool {
            guard gesture === recognizer, let scrollView else { return false }
            if scrollView.zoomScale > fittedZoom + 0.01 { return false }
            let velocity = recognizer.velocity(in: scrollView)
            return abs(velocity.y) > abs(velocity.x)
        }

        func gestureRecognizer(
            _ gesture: UIGestureRecognizer,
            shouldRecognizeSimultaneouslyWith other: UIGestureRecognizer
        ) -> Bool {
            other !== scrollView?.panGestureRecognizer
        }
    }
#endif
