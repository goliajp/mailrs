import XCTest

/// The sign-in address must be a whole address before it is sent: half of
/// one is said on the spot rather than answered by the server as a wrong
/// password.
final class SignInAddressTests: MailrsUITestCase {

    func testTemporaryOutageKeepsTheAddressAndAllowsRetry() {
        let app = launch()
        signIn(app, as: "outage@example.test")
        XCTAssertTrue(app.staticTexts["Sign-in is temporarily unavailable. Try again in a moment."].waitForExistence(timeout: 10))
        XCTAssertEqual(app.textFields["you@example.com"].value as? String, "outage@example.test")
        XCTAssertTrue(app.buttons["Sign in"].isEnabled)
        let screenshot = XCTAttachment(screenshot: app.screenshot())
        screenshot.name = "sign-in-outage"
        screenshot.lifetime = .keepAlways
        add(screenshot)
    }

    func testSignsInWithAnAdministratorCode() {
        let app = launch()
        signIn(app, as: "approval@example.test")
        let field = app.textFields["Sign-in verification code"]
        XCTAssertTrue(field.waitForExistence(timeout: 10))
        field.tap()
        field.typeText("AB23CD45EF")
        app.buttons["Sign in"].tap()
        let row = app.buttons.containing(NSPredicate(format: "label CONTAINS %@", "Quarterly report")).firstMatch
        XCTAssertTrue(row.waitForExistence(timeout: 10))
    }

    func testSignsInWithARecoveryCode() {
        let app = launch()
        signIn(app, as: "totp@golia.jp")
        let field = app.textFields["Authenticator or recovery code"]
        XCTAssertTrue(field.waitForExistence(timeout: 10))
        XCTAssertFalse(app.buttons["Sign in"].isEnabled)
        field.tap()
        field.typeText("00000")
        XCTAssertTrue(app.staticTexts["sign-in-code-hint"].exists)
        XCTAssertFalse(app.buttons["Sign in"].isEnabled)
        let hintShot = XCTAttachment(screenshot: app.screenshot())
        hintShot.name = "sign-in-code-format"
        hintShot.lifetime = .keepAlways
        add(hintShot)
        field.typeText("0")
        XCTAssertFalse(app.staticTexts["sign-in-code-hint"].exists)
        app.buttons["Sign in"].tap()
        let error = app.staticTexts["Check your authenticator or recovery code and try again"]
        XCTAssertTrue(error.waitForExistence(timeout: 10))
        XCTAssertTrue(field.exists, "a rejected code must remain editable")
        field.tap()
        field.typeText(String(repeating: XCUIKeyboardKey.delete.rawValue, count: 6))
        field.typeText("ABCD1234")
        app.buttons["Sign in"].tap()
        let row = app.buttons.containing(NSPredicate(format: "label CONTAINS %@", "Quarterly report")).firstMatch
        XCTAssertTrue(row.waitForExistence(timeout: 15))
    }

    func testAPartialAddressIsSaidAndCannotBeSent() {
        let app = launch()
        let address = app.textFields["you@example.com"]
        XCTAssertTrue(address.waitForExistence(timeout: 10), "sign-in form never appeared")
        address.tap()
        if let kept = address.value as? String, !kept.isEmpty, kept != "you@example.com" {
            address.typeText(String(repeating: XCUIKeyboardKey.delete.rawValue, count: kept.count))
        }
        let password = app.secureTextFields["Password"]
        let hint = app.staticTexts["sign-in-address-hint"]
        let signIn = app.buttons["Sign in"]

        address.typeText("me@golia")
        password.tap()
        password.typeText("hunter2")
        XCTAssertTrue(hint.waitForExistence(timeout: 5), "no hint for a partial address")
        XCTAssertFalse(signIn.isEnabled, "a partial address could be sent")

        address.tap()
        address.typeText(".jp")
        XCTAssertFalse(hint.waitForExistence(timeout: 2), "the hint stayed on a whole address")
        XCTAssertTrue(signIn.isEnabled, "a whole address could not be sent")
    }
}
