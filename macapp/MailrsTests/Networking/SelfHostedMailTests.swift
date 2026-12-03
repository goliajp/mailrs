import Foundation
import Security
import Testing
@testable import Mailrs

/// Accept the disposable installation CA only for the test's localhost connection.
private final class InstallationTrust: NSObject, URLSessionDelegate, @unchecked Sendable {
    let ca: SecCertificate

    init(ca: SecCertificate) { self.ca = ca }

    func urlSession(_ session: URLSession, didReceive challenge: URLAuthenticationChallenge,
                    completionHandler: @escaping (URLSession.AuthChallengeDisposition, URLCredential?) -> Void) {
        let space = challenge.protectionSpace
        guard space.authenticationMethod == NSURLAuthenticationMethodServerTrust,
              space.host == "localhost", let trust = space.serverTrust,
              SecTrustSetAnchorCertificates(trust, [ca] as CFArray) == errSecSuccess,
              SecTrustSetAnchorCertificatesOnly(trust, true) == errSecSuccess,
              SecTrustEvaluateWithError(trust, nil) else {
            completionHandler(.cancelAuthenticationChallenge, nil)
            return
        }
        completionHandler(.useCredential, URLCredential(trust: trust))
    }
}

@Suite("Installed mail server")
struct SelfHostedMailTests {
    @MainActor
    @Test(.enabled(if: ProcessInfo.processInfo.environment["MAILRS_INSTALL_ORIGIN"] != nil,
                   "Requires the disposable HTTPS installation and SMTP peer"))
    func signInReadAndSend() async throws {
        let env = ProcessInfo.processInfo.environment
        let server = try #require(env["MAILRS_INSTALL_ORIGIN"].flatMap(MailServer.init))
        #expect(server.origin.host == "localhost")
        let password = try #require(env["MAILRS_INSTALL_PASSWORD"])
        let caPath = try #require(env["MAILRS_INSTALL_CA"])
        let pem = try String(contentsOfFile: caPath, encoding: .utf8)
        let encoded = pem.split(separator: "\n").filter { !$0.hasPrefix("-----") }.joined()
        let der = try #require(Data(base64Encoded: encoded))
        let ca = try #require(SecCertificateCreateWithData(nil, der as CFData))
        let session = URLSession(configuration: .ephemeral, delegate: InstallationTrust(ca: ca), delegateQueue: nil)
        defer { session.invalidateAndCancel() }

        let suite = "jp.golia.mailrs.tests." + UUID().uuidString
        let defaults = try #require(UserDefaults(suiteName: suite))
        let keychain = KeychainTokenStore(service: suite)
        let auth = AuthStore(keychain: keychain, userDefaults: defaults, server: server)
        defer {
            auth.signOut()
            defaults.removePersistentDomain(forName: suite)
        }
        let address = "reader@example.test"
        let login = AuthService(api: ApiClient(baseURL: server.origin, session: session, tokenProvider: auth))
        guard case .success(let user) = try await login.login(address: address, password: password, totpCode: nil) else {
            Issue.record("The test mailbox did not sign in")
            return
        }
        try auth.persist(user)
        let reopened = AuthStore(keychain: keychain, userDefaults: defaults, server: server)
        await reopened.restore()
        let api = ApiClient(baseURL: server.origin, session: session, tokenProvider: reopened)
        let rows = try await ConversationService(api: api).list(ConversationListOptions())
        let row = try #require(rows.first { $0.subject == "Delivery check" })
        let messages = try await ThreadService(api: api).fetch(threadId: row.thread_id)
        #expect(messages.contains { $0.text_body?.contains("Hello from the SMTP peer.") == true })
        let outgoing = SendPayload(from: address, to: ["sender@sender.example.test"], subject: "Sent from Mac",
                                   body: "Mailbox setup confirmed.", html_body: "")
        let sent = try await MailSendService(api: api).send(outgoing)
        #expect(sent.success)
    }
}
