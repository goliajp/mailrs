import XCTest

final class SelfHostedMailTests: MailrsUITestCase {
    func testSignInReadAndSend() throws {
        let env = ProcessInfo.processInfo.environment
        guard let origin = env["MAILRS_INSTALL_ORIGIN"] else {
            throw XCTSkip("Run scripts/test-self-host.py VERSION --check-ios to start a mail server")
        }
        let password = try XCTUnwrap(env["MAILRS_INSTALL_PASSWORD"])
        let app = XCUIApplication()
        app.launchArguments = [
            "-mailrsBaseURL", "http://localhost:9", "-mailrsFreshCache", "-mailrsSignedOut",
            "-mailrs.language", "en", "-AppleLanguages", "(en)", "-AppleLocale", "en_US",
        ]
        app.launch()
        let picker = app.buttons["sign-in-server"]
        XCTAssertTrue(picker.waitForExistence(timeout: 10))
        picker.tap()
        app.buttons["server.add"].tap()
        let name = app.textFields["server.field.name"]
        name.tap()
        name.typeText("My mail server")
        let url = app.textFields["server.field.address"]
        url.tap()
        url.typeText(origin)
        app.buttons["server.save"].tap()
        XCTAssertTrue(app.buttons["server.row.My mail server"].waitForExistence(timeout: 5))
        app.buttons["server.done"].tap()
        XCTAssertTrue(picker.label.contains("My mail server"))
        capture(app, "Self-hosted sign-in")
        signIn(app, as: "reader@example.test", password: password)
        let delivered = app.staticTexts["Delivery check"].firstMatch
        XCTAssertTrue(delivered.waitForExistence(timeout: 20))
        // Start a new process using the saved session. iOS dismisses its
        // system password-save sheet when the sign-in process closes.
        app.launchArguments.removeAll { $0 == "-mailrsSignedOut" || $0 == "-mailrsFreshCache" }
        app.launchArguments += ["-mailrsKeepServers"]
        app.terminate()
        app.launch()
        XCTAssertTrue(delivered.waitForExistence(timeout: 20))
        let systemAlert = XCUIApplication(bundleIdentifier: "com.apple.springboard").alerts.firstMatch
        if systemAlert.waitForExistence(timeout: 3) {
            systemAlert.buttons.firstMatch.tap()
        }
        capture(app, "Self-hosted inbox")
        let row = app.buttons.containing(NSPredicate(format: "label CONTAINS %@", "Delivery check")).firstMatch
        row.tap()
        XCTAssertTrue(app.buttons["More"].waitForExistence(timeout: 10))
        let incomingText = "Hello from the SMTP peer."
        let preview = app.buttons.matching(NSPredicate(
            format: "identifier BEGINSWITH %@ AND label CONTAINS %@", "collapsed-", incomingText
        )).firstMatch
        if preview.exists {
            preview.tap()
            XCTAssertTrue(preview.waitForNonExistence(timeout: 5))
        }
        let body = app.staticTexts.matching(NSPredicate(
            format: "label CONTAINS %@", incomingText
        )).firstMatch
        XCTAssertTrue(body.waitForExistence(timeout: 15))
        XCTAssertTrue(body.isHittable, "the received message body is off screen")
        capture(app, "Incoming message")

        app.navigationBars.buttons.firstMatch.tap()
        let compose = app.buttons["Compose"]
        XCTAssertTrue(compose.waitForExistence(timeout: 15))
        compose.tap()
        let to = app.textFields["someone@example.com"]
        to.tap()
        to.typeText("sender@sender.example.test")
        let subject = app.textFields["composer-subject"]
        subject.tap()
        subject.typeText("Sent from iPhone")
        let editor = app.textViews.firstMatch
        editor.tap()
        editor.typeText("Mailbox setup confirmed.")
        capture(app, "Outgoing message")
        app.buttons["Send"].tap()
        XCTAssertTrue(subject.waitForNonExistence(timeout: 15))
    }

    private func capture(_ app: XCUIApplication, _ name: String) {
        let attachment = XCTAttachment(screenshot: app.screenshot())
        attachment.name = name
        attachment.lifetime = .keepAlways
        add(attachment)
    }
}
