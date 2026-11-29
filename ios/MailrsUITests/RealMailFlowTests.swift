import Foundation
import XCTest

/// Connects an external mailbox, fetches a known IMAP message, and sends
/// through the TLS servers started by scripts/ios-build.sh.
final class RealMailFlowTests: MailrsUITestCase {
    private let imaps = 9993
    private let submission = 9587

    /// A plain TCP connect, because a UI test bundle runs **in the
    /// simulator** and cannot start a process on the host. The
    /// simulator shares the host's network stack, so this reaches the
    /// same listener the app will.
    private func stubIsUp(_ port: Int) -> Bool {
        let sock = socket(AF_INET, SOCK_STREAM, 0)
        guard sock >= 0 else { return false }
        defer { close(sock) }
        var address = sockaddr_in()
        address.sin_family = sa_family_t(AF_INET)
        address.sin_port = UInt16(port).bigEndian
        address.sin_addr.s_addr = inet_addr("127.0.0.1")
        return withUnsafePointer(to: &address) {
            $0.withMemoryRebound(to: sockaddr.self, capacity: 1) {
                connect(sock, $0, socklen_t(MemoryLayout<sockaddr_in>.size)) == 0
            }
        }
    }

    private func openMailboxes(_ app: XCUIApplication) {
        tapInListsMenu(app, "Settings")
        scrollTo(app, button: "Mailboxes")
        app.buttons["Mailboxes"].tap()
        XCTAssertTrue(
            app.textFields["account.address"].waitForExistence(timeout: 10),
            "the mailboxes sheet never opened")
    }

    private func fill(_ field: XCUIElement, _ text: String) {
        field.tap()
        // Cleared first: the manual fields open **filled in** with what
        // the app guessed, and typing appends to a guess.
        if let existing = field.value as? String, !existing.isEmpty {
            field.press(forDuration: 1.0)
            if app0().menuItems["Select All"].waitForExistence(timeout: 2) {
                app0().menuItems["Select All"].tap()
            }
        }
        field.typeText(text)
    }

    private func app0() -> XCUIApplication { XCUIApplication() }

    /// Add the account through the form, then fetch, then send.
    func testAMailboxIsAddedFetchedFromAndSentThrough() async throws {
        try XCTSkipUnless(stubIsUp(imaps), "the TLS mail stub is not listening")
        let app = launch(signedIn: true)
        openMailboxes(app)

        let address = app.textFields["account.address"]
        address.tap()
        address.typeText("me@example.com")

        XCTAssertTrue(
            app.secureTextFields["account.secret"].waitForExistence(timeout: 5),
            "no secret was asked for")
        app.secureTextFields["account.secret"].tap()
        app.secureTextFields["account.secret"].typeText("app-password")

        scrollTo(app, button: "Enter the server settings myself")
        app.buttons["Enter the server settings myself"].tap()

        fill(app.textFields["account.incoming.host"], "127.0.0.1")
        fill(app.textFields["account.incoming.port"], "\(imaps)")
        fill(app.textFields["account.outgoing.host"], "127.0.0.1")
        fill(app.textFields["account.outgoing.port"], "\(submission)")

        scrollTo(app, button: "Add")
        app.buttons["account.add"].tap()

        // The form closes on success and stays open with a reason on
        // failure — so asserting the reason is absent is not the same
        // as asserting it worked, and both are checked.
        XCTAssertFalse(
            app.staticTexts["account.failure"].waitForExistence(timeout: 20),
            "the server refused: \(app.staticTexts["account.failure"].label)")
        // The added account appears as its own row in the same sheet.
        // Asserting on the row rather than on the form having closed
        // says the account was **kept**, which is the thing that has
        // to be true for anything after this to work.
        let id = accountId(for: "me@example.com")
        XCTAssertTrue(
            app.otherElements["account.\(id)"].waitForExistence(timeout: 20)
                || app.staticTexts["me@example.com"].waitForExistence(timeout: 5),
            "the server accepted the credential but no account was kept")

        // --- and now write one and send it ---------------------------
        //
        // The compose sheet dismissing is a fact about the sheet. What
        // has to be true is that a message crossed the socket, and the
        // only place that is knowable is the server — so this asks it.
        let before = try await receipts().count

        // Out of the accounts sheet and into the mail itself: two
        // different screens, reached from the same settings section
        // because a screen reached from nowhere is a screen nobody
        // finds.
        app.buttons["accounts.done"].tap()
        scrollTo(app, button: "Other mail")
        app.buttons["Other mail"].tap()
        let fetch = app.buttons["mailboxes.sync"]
        XCTAssertTrue(fetch.waitForExistence(timeout: 15))
        fetch.tap()
        let fetched = element(app, "mailboxes.row.\(id)/INBOX/1001")
        XCTAssertTrue(fetched.waitForExistence(timeout: 20), "IMAP message 1001 never appeared")
        XCTAssertTrue(fetched.label.contains("会議"), "the fetched subject was not decoded")

        XCTAssertTrue(
            app.buttons["mail.compose"].waitForExistence(timeout: 10),
            "there was no way to write a message")
        app.buttons["mail.compose"].tap()

        let to = app.textFields["compose.to"]
        XCTAssertTrue(
            to.waitForExistence(timeout: 10),
            "the composer never opened. Bars: "
                + app.navigationBars.allElementsBoundByIndex.map { $0.identifier }
                .joined(separator: "/")
                + " fields: "
                + app.textFields.allElementsBoundByIndex.map {
                    $0.identifier.isEmpty ? "(\($0.placeholderValue ?? "?"))" : $0.identifier
                }.joined(separator: ", "))
        to.tap()
        to.typeText("you@example.com")
        app.textFields["compose.subject"].tap()
        app.textFields["compose.subject"].typeText("Lunch")
        app.textViews["compose.body"].tap()
        app.textViews["compose.body"].typeText("Half twelve?")
        app.buttons["compose.send"].tap()

        XCTAssertFalse(
            app.staticTexts["compose.failure"].waitForExistence(timeout: 20),
            "the send failed: \(app.staticTexts["compose.failure"].label)")

        var received = try await receipts()
        for _ in 0..<40 where received.count == before {
            try await Task.sleep(for: .milliseconds(500))
            received = try await receipts()
        }
        XCTAssertEqual(received.count, before + 1)
        XCTAssertTrue(received.last.contains("Subject: Lunch"))
    }

    private struct Receipts: Decodable {
        let count: Int
        let last: String
    }

    private func receipts() async throws -> Receipts {
        let url = try XCTUnwrap(URL(string: "http://127.0.0.1:9995/received"))
        let (data, response) = try await URLSession.shared.data(from: url)
        let http = try XCTUnwrap(response as? HTTPURLResponse)
        XCTAssertEqual(http.statusCode, 200)
        return try JSONDecoder().decode(Receipts.self, from: data)
    }

    /// `MailAccount.id(for:)`, spelled again here because a UI test
    /// bundle cannot import the app's types. A drift between the two
    /// makes this look for a row that exists under another name, so
    /// the fallback above is on the address rather than on nothing.
    private func accountId(for address: String) -> String {
        var hash: UInt64 = 0xcbf2_9ce4_8422_2325
        for scalar in address.lowercased().unicodeScalars {
            hash ^= UInt64(scalar.value)
            hash = hash &* 0x100_0000_01b3
        }
        return "acct-\(hash)"
    }
}
