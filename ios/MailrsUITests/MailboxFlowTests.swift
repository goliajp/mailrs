import XCTest

/// Adding a mailbox somewhere else.
///
/// A screen with no test on it is a screen exercised only by hand —
/// and the last time this app had one, three defects across three
/// platforms were hiding behind it. There is no stub for IMAP here, so
/// what is checked is everything up to the connection: that the form
/// says what this provider wants before anybody types it, that the
/// server boxes stay shut until asked for and open **filled in**, and
/// that a provider which refuses passwords says so rather than letting
/// somebody type one that cannot work.
final class MailboxFlowTests: MailrsUITestCase {
    private func openMailboxes(_ app: XCUIApplication) {
        tapInListsMenu(app, "Settings")
        scrollTo(app, button: "Mailboxes")
        app.buttons["Mailboxes"].tap()
        XCTAssertTrue(
            app.textFields["account.address"].waitForExistence(timeout: 10),
            "the mailboxes sheet never opened")
    }

    /// Nothing is asked for until there is an address to ask about:
    /// a secret field over an empty address has nothing to label
    /// itself with.
    func testTheSecretIsNotAskedForUntilThereIsAnAddress() {
        let app = launch(signedIn: true)
        openMailboxes(app)
        XCTAssertFalse(
            app.secureTextFields["account.secret"].exists,
            "a secret was asked for before the address")

        let address = app.textFields["account.address"]
        address.tap()
        address.typeText("someone@qq.com")
        XCTAssertTrue(
            app.secureTextFields["account.secret"].waitForExistence(timeout: 5),
            "the secret field never appeared")
    }

    /// The provider's own word, and a link to make one. Typing a login
    /// password into a field labelled 授权码 is a mistake somebody
    /// recovers from; typing it into one labelled "Password" and being
    /// refused is not.
    func testAProviderThatWantsACodeSaysWhatItCallsIt() {
        let app = launch(signedIn: true)
        openMailboxes(app)
        let address = app.textFields["account.address"]
        address.tap()
        address.typeText("someone@qq.com")

        XCTAssertTrue(
            app.secureTextFields["授权码"].waitForExistence(timeout: 5),
            "the field was not labelled with the provider's own word")
        // SwiftUI's `Link` is a button to XCUITest, not a link.
        XCTAssertTrue(
            app.descendants(matching: .any)["Get one"].exists,
            "no way to go and make one")
    }

    /// Said at the start, rather than discovered at the end of a
    /// sign-in that could not have finished.
    func testAProviderThatRefusesPasswordsSaysSo() {
        let app = launch(signedIn: true, appearance: "dark")
        openMailboxes(app)
        let address = app.textFields["account.address"]
        address.tap()
        address.typeText("someone@gmail.com")

        XCTAssertTrue(
            app.descendants(matching: .any)["account.oauthUnavailable"]
                .waitForExistence(timeout: 5),
            "Missing guidance for this mailbox")
        XCTAssertFalse(app.secureTextFields["account.secret"].exists)
        XCTAssertFalse(app.buttons["account.manual"].exists)
        XCTAssertFalse(app.buttons["account.add"].exists)
        let screenshot = XCTAttachment(screenshot: app.screenshot())
        screenshot.name = "external-mailbox-provider"
        screenshot.lifetime = .keepAlways
        add(screenshot)
    }

    /// Shut until asked for — a form that opens with five empty boxes
    /// teaches everybody that connecting mail is hard — and then
    /// **filled in**, because an empty form is one somebody has to
    /// research and a filled one is one they correct.
    func testTheServerBoxesOpenFilledIn() {
        let app = launch(signedIn: true)
        openMailboxes(app)
        let address = app.textFields["account.address"]
        address.tap()
        address.typeText("someone@qq.com")

        XCTAssertTrue(app.buttons["account.manual"].waitForExistence(timeout: 5))
        XCTAssertFalse(
            app.textFields["account.incoming.host"].exists,
            "the boxes were open before anybody asked for them")
        app.buttons["account.manual"].tap()

        let host = app.textFields["account.incoming.host"]
        XCTAssertTrue(host.waitForExistence(timeout: 5), "the boxes never opened")
        XCTAssertEqual(
            host.value as? String, "imap.qq.com",
            "the boxes opened empty rather than filled in")
        XCTAssertEqual(app.textFields["account.incoming.port"].value as? String, "993")
    }

    /// The protocol is offered only where the servers are typed by
    /// hand: a preset knows its own answer, and asking somebody to
    /// pick one for Gmail is asking a question already on file.
    func testTheProtocolIsOnlyAskedAboutForACustomAccount() {
        let app = launch(signedIn: true)
        openMailboxes(app)
        let address = app.textFields["account.address"]
        address.tap()
        address.typeText("me@example.com")
        XCTAssertFalse(
            app.segmentedControls["account.kind"].exists,
            "a protocol was asked about before the servers were")

        scrollTo(app, button: "Enter the server settings myself")
        app.buttons["Enter the server settings myself"].tap()
        XCTAssertTrue(
            app.segmentedControls["account.kind"].waitForExistence(timeout: 5),
            "the protocol was never offered")
    }

    /// JMAP submits over the API it reads from, so there is no second
    /// server. A box for one is a box somebody fills in with the first
    /// server name to get past the form.
    func testJmapAsksForOneServerAndTheOthersAskForTwo() {
        let app = launch(signedIn: true)
        openMailboxes(app)
        let address = app.textFields["account.address"]
        address.tap()
        address.typeText("me@example.com")
        scrollTo(app, button: "Enter the server settings myself")
        app.buttons["Enter the server settings myself"].tap()

        let kind = app.segmentedControls["account.kind"]
        XCTAssertTrue(kind.waitForExistence(timeout: 5), "the protocol was never offered")
        XCTAssertTrue(
            app.textFields["account.outgoing.host"].waitForExistence(timeout: 5),
            "IMAP did not ask for an outgoing server")

        kind.buttons["JMAP"].tap()
        XCTAssertFalse(
            app.textFields["account.outgoing.host"].exists,
            "an outgoing server was asked for on a protocol that has none")
    }
}
