import XCTest

/// A long message scrolls from a drag that starts on its body.
///
/// The body is a web view inside the thread's scroll view, and the web
/// view's own pan used to claim every touch that landed on it: the
/// thread only moved when the finger started in the strip beside the
/// body. The drags here start in the middle of the body on purpose —
/// `app.swipeUp()` picks its own start point and can miss it.
final class BodyScrollFlowTests: MailrsUITestCase {

    func testAVerticalDragOnTheBodyScrollsTheThread() {
        let app = launch(signedIn: true, folder: "Long")
        let (_, subject, visible) = openLongLetter(app)
        let top = settledMinY(subject)
        shoot(app, "long-letter-opened")
        let origin = app.coordinate(withNormalizedOffset: .zero)
        let centre = origin.withOffset(CGVector(dx: visible.midX, dy: visible.midY))

        // sideways first: the thread must not move for it
        let side = origin.withOffset(CGVector(dx: visible.midX - visible.width * 0.35, dy: visible.midY))
        centre.press(forDuration: 0.05, thenDragTo: side, withVelocity: .slow, thenHoldForDuration: 0.2)
        XCTAssertEqual(settledMinY(subject), top, accuracy: 20, "a sideways drag on the body scrolled the thread")

        let up = origin.withOffset(CGVector(dx: visible.midX, dy: visible.midY - visible.height * 0.4))
        centre.press(forDuration: 0.05, thenDragTo: up, withVelocity: .slow, thenHoldForDuration: 0.2)
        let moved: CGFloat
        if subject.exists {
            moved = top - settledMinY(subject)
        } else {
            moved = .greatestFiniteMagnitude
        }
        shoot(app, "long-letter-after-drag")
        XCTAssertGreaterThan(
            moved, visible.height * 0.2,
            "a vertical drag on the body moved the thread \(moved)pt of the \(visible.height * 0.4)pt dragged"
        )
    }

    /// Once the reader has zoomed in, a vertical drag pans the body
    /// rather than the thread: that is how the zoomed page is read.
    func testAZoomedInBodyKeepsVerticalDrags() {
        let app = launch(signedIn: true, folder: "Long")
        let (body, subject, visible) = openLongLetter(app)
        let paragraph = body.staticTexts.matching(
            NSPredicate(format: "label BEGINSWITH %@", "Paragraph 2.")
        ).firstMatch
        XCTAssertTrue(paragraph.waitForExistence(timeout: 10), "the second paragraph is not on screen")
        let narrow = paragraph.frame.width
        paragraph.pinch(withScale: 2.5, velocity: 1)
        waitUntil("the pinch did not zoom the body") {
            paragraph.frame.width > narrow * 1.5
        }
        let top = settledMinY(subject)
        shoot(app, "long-letter-zoomed")

        let origin = app.coordinate(withNormalizedOffset: .zero)
        let centre = origin.withOffset(CGVector(dx: visible.midX, dy: visible.midY))
        let up = origin.withOffset(CGVector(dx: visible.midX, dy: visible.midY - visible.height * 0.4))
        centre.press(forDuration: 0.05, thenDragTo: up, withVelocity: .slow, thenHoldForDuration: 0.2)
        XCTAssertTrue(subject.exists, "the thread scrolled its subject away")
        XCTAssertEqual(settledMinY(subject), top, accuracy: 20, "a vertical drag on a zoomed body scrolled the thread")
    }

    /// Opens the long letter and waits for its body to be measured.
    /// Returns the body, the thread's subject, and the part of the body
    /// on screen clear of the bars.
    private func openLongLetter(_ app: XCUIApplication) -> (XCUIElement, XCUIElement, CGRect) {
        let row = app.buttons.containing(
            NSPredicate(format: "label CONTAINS %@", "A long letter")
        ).firstMatch
        XCTAssertTrue(row.waitForExistence(timeout: 15), "no long letter row")
        row.tap()

        let window = app.windows.firstMatch.frame
        let body = app.webViews.firstMatch
        XCTAssertTrue(body.waitForExistence(timeout: 15), "the body never appeared")
        // measured, not merely present: until the height resolves the
        // web view is a 1pt sliver and there is nothing to drag on
        waitUntil("the body never grew taller than the screen") {
            body.frame.height > window.height
        }
        let subject = app.descendants(matching: .any)["thread-subject"].firstMatch
        let visible = body.frame.intersection(window.insetBy(dx: 0, dy: 120))
        XCTAssertFalse(visible.isNull, "no part of the body is on screen")
        return (body, subject, visible)
    }

    /// The element's top edge once it has stopped moving: a scroll view
    /// keeps coasting after the finger lifts.
    private func settledMinY(_ element: XCUIElement) -> CGFloat {
        var last = CGFloat.nan
        var same = 0
        for _ in 0..<40 {
            let now = element.frame.minY
            if now == last {
                same += 1
            } else {
                same = 0
            }
            if same >= 2 { break }
            last = now
            Thread.sleep(forTimeInterval: 0.15)
        }
        return last
    }

    private func waitUntil(_ message: String, _ condition: () -> Bool) {
        for _ in 0..<100 {
            if condition() { return }
            Thread.sleep(forTimeInterval: 0.15)
        }
        XCTFail(message)
    }

    private func shoot(_ app: XCUIApplication, _ name: String) {
        let shot = XCTAttachment(screenshot: app.screenshot())
        shot.name = name
        shot.lifetime = .keepAlways
        add(shot)
    }
}
