import XCTest

extension MailrsUITestCase {
    // SHA-256 of the sample.txt supplied by the UI test file picker.
    var sampleFileDigest: String { "0c83cfe7f0a85da91dcc97c725929a48f32bf1254335014f0a1a07866fda6c83" }

    /// Give the stub account other addresses to send as (`stub_role.py`).
    /// `launch` resets the stub, so call it after.
    func setSendAs(_ addresses: [String]) {
        stubPost("/debug/send-as", json: ["send_as": addresses])
    }

    /// Make the stub answer the next Undo with 409, as the server does once
    /// a held send has left (`stub_compose.py`).
    func makeUndoTooLate() {
        stubPost("/debug/send-late", json: [:])
    }

    /// The message ids the app asked the stub to stop.
    func pendingCancels() -> [String] {
        guard let url = URL(string: "http://localhost:6039/debug/pending-cancels") else { return [] }
        var result: [String] = []
        let data = stubData(url)
        if let data,
           let json = try? JSONSerialization.jsonObject(with: data) as? [String: Any],
           let cancels = json["cancels"] as? [String] {
            result = cancels
        }
        return result
    }

    /// The files a recorded send carried, including the digest of the received bytes: the
    /// form's own, and the ones the stub attached from the draft it named.
    /// A file uploaded when added goes the second way; one the send beat
    /// to the server goes the first.
    func sentFiles(_ sent: [String: Any]) -> [(name: String, sha256: String)] {
        let form = (sent["attachments"] as? [[String: Any]] ?? []).map {
            (name: $0["filename"] as? String ?? "", sha256: $0["sha256"] as? String ?? "")
        }
        let kept = (sent["draft_attachments"] as? [[String: Any]] ?? []).map {
            (name: $0["name"] as? String ?? "", sha256: $0["sha256"] as? String ?? "")
        }
        return kept + form
    }

    func refuseDraftSaves() {
        stubPost("/debug/refuse-draft-save", json: [:])
    }

    /// A draft saved as another client would, straight to the stub.
    func storeDraft(_ fields: [String: Any]) {
        stubPost("/api/mail/drafts", json: fields)
    }

    private func stubPost(_ path: String, json: [String: Any]) {
        guard let url = URL(string: "http://localhost:6039" + path) else { return }
        var request = URLRequest(url: url)
        request.httpMethod = "POST"
        request.setValue("Bearer stub-token", forHTTPHeaderField: "Authorization")
        request.setValue("application/json", forHTTPHeaderField: "Content-Type")
        request.httpBody = try? JSONSerialization.data(withJSONObject: json)
        let done = expectation(description: path)
        URLSession.shared.dataTask(with: request) { _, _, _ in done.fulfill() }.resume()
        wait(for: [done], timeout: 10)
    }

    /// Open a blank composer from the inbox and address it.
    func openComposer(_ app: XCUIApplication, to address: String) {
        XCTAssertTrue(app.staticTexts["Quarterly report and the follow-up notes"]
            .waitForExistence(timeout: 15), "inbox never listed")
        app.buttons["Compose"].tap()
        let to = app.textFields["someone@example.com"]
        XCTAssertTrue(to.waitForExistence(timeout: 5), "compose never opened")
        to.tap()
        to.typeText(address)
    }
}
