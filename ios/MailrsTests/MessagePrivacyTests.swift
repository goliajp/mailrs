import Foundation
import Testing
import WebKit
@testable import Mailrs

@MainActor
struct MessagePrivacyTests {
    @Test func remoteImageNeedsConsentEvenWithoutAContentRuleList() async throws {
        let host = "http://127.0.0.1:6039"
        for blocked in [true, false] {
            let key = UUID().uuidString
            let config = WKWebViewConfiguration()
            config.websiteDataStore = .nonPersistent()
            let web = WKWebView(frame: CGRect(x: 0, y: 0, width: 320, height: 240), configuration: config)
            let html = "<p>Newsletter</p><img id='probe' src='\(host)/debug/mail-image/\(key)'>"
            web.loadHTMLString(MessageBodyView.document(for: html, dark: false, blockRemote: blocked), baseURL: nil)
            let deadline = Date().addingTimeInterval(15)
            var finished = false
            while Date() < deadline && !finished {
                let state = try? await web.evaluateJavaScript("document.readyState === 'complete' && document.getElementById('probe')?.complete === true")
                finished = state as? Bool == true
                if !finished { try await Task.sleep(for: .milliseconds(100)) }
            }
            try #require(finished)
            let url = try #require(URL(string: "\(host)/debug/mail-image-seen/\(key)"))
            let (data, _) = try await URLSession.shared.data(from: url)
            let recorded = try JSONDecoder().decode([String: Bool].self, from: data)
            #expect(recorded["seen"] == !blocked)
        }
    }
}
