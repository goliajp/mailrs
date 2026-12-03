import XCTest

@MainActor
final class InstalledMailboxTests: XCTestCase {
    func testReadAndSendFromShippingMacApp() throws {
        let env = ProcessInfo.processInfo.environment
        guard let origin = env["MAILRS_MAC_UI_ORIGIN"] else {
            throw XCTSkip("Requires the self-host installation and its SMTP peer")
        }
        let url = try XCTUnwrap(URL(string: origin))
        XCTAssertEqual(url.host, "127.0.0.1")
        let password = try XCTUnwrap(env["MAILRS_INSTALL_PASSWORD"])
        let app = XCUIApplication()
        app.launchArguments = ["-mailrsBaseURL", origin, "-mailrsSignedOut", "-mailrsFreshCache",
                               "-mailrs.language", "en"]
        app.launch()
        defer { app.terminate() }
        let address = app.textFields["mac.signin.address"]
        XCTAssertTrue(address.waitForExistence(timeout: 15))
        address.click()
        address.typeKey("a", modifierFlags: .command)
        address.typeText("reader@example.test")
        let secret = app.secureTextFields["mac.signin.password"]
        secret.click()
        secret.typeText(password)
        app.buttons["mac.signin.submit"].click()
        let delivered = app.staticTexts["Delivery check"].firstMatch
        XCTAssertTrue(delivered.waitForExistence(timeout: 30))
        app.terminate()
        app.launchArguments = ["-mailrsBaseURL", origin, "-mailrsKeepServers", "-mailrs.language", "en"]
        app.launch()
        XCTAssertTrue(delivered.waitForExistence(timeout: 30))
        delivered.click()
        XCTAssertTrue(app.staticTexts.matching(
            NSPredicate(format: "label CONTAINS %@ OR value CONTAINS %@", "Hello from the SMTP peer.", "Hello from the SMTP peer.")
        ).firstMatch.waitForExistence(timeout: 15))
        app.typeKey("n", modifierFlags: .command)
        let to = app.textFields["composer-to"]
        XCTAssertTrue(to.waitForExistence(timeout: 10))
        to.click()
        to.typeText("sender@sender.example.test")
        let subject = app.textFields["composer-subject"]
        subject.click()
        subject.typeText("Sent from MailrsMac")
        let body = app.textViews.firstMatch
        body.click()
        body.typeText("Mailbox setup confirmed.")
        app.buttons["Send"].click()
        XCTAssertTrue(subject.waitForNonExistence(timeout: 20))
    }
}
