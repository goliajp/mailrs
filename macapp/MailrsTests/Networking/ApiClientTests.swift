import Testing
import Foundation
@testable import Mailrs

@Suite("ApiClient")
struct ApiClientTests {
    @Test("server selection keeps HTTPS, WSS and existing hosted credentials on the same origin")
    func serverOrigin() throws {
        let hosted = try #require(MailServer("HTTPS://MAIL.GOLIA.AI:443/"))
        #expect(hosted == .hosted)
        #expect(hosted.credentialSuffix == "")
        let other = try #require(MailServer(" https://example.test:8443/ "))
        #expect(other.origin.absoluteString == "https://example.test:8443")
        #expect(other.webSocketOrigin.absoluteString == "wss://example.test:8443")
        for invalid in ["http://example.test", "https://user@example.test", "https://example.test/path",
                        "https://example.test?query", "https://example.test/#fragment"] {
            #expect(MailServer(invalid) == nil)
        }
    }

    @Test("authenticated redirects stay on the selected secure host and port")
    func redirectOrigin() throws {
        let server = try #require(MailServer("https://example.test:8443"))
        let redirects = MailServerRedirects(server: server)
        #expect(redirects.accepts(URL(string: "https://EXAMPLE.test:8443/api/mail")))
        for address in ["https://example.test/api/mail", "https://other.test:8443/api/mail",
                        "wss://example.test:8443/api/mail", "http://example.test:8443/api/mail", "https://user@example.test:8443/api/mail"] {
            #expect(!redirects.accepts(URL(string: address)))
        }
        #expect(MailServerRedirects(server: .hosted).accepts(URL(string: "https://mail.golia.ai:443/api/me")))
    }

    @Test("injects bearer token on every request")
    func bearerInjection() async throws {
        let recorder = RequestRecorder()
        let (session, tokenProvider) = Self.makeSession(
            recorder: recorder,
            response: (Data("{}".utf8), 200)
        )
        tokenProvider.tokenOverride = "hexhexhex"

        let client = ApiClient(baseURL: URL(string: "http://localhost:3200")!, session: session, tokenProvider: tokenProvider)
        let _: EmptyResponse = try await client.get("/api/foo")

        let request = try #require(await recorder.lastRequest)
        #expect(request.value(forHTTPHeaderField: "Authorization") == "Bearer hexhexhex")
        #expect(request.url?.path == "/api/foo")
    }

    @Test("401 triggers handleUnauthorized and throws")
    func unauthorizedHook() async throws {
        let recorder = RequestRecorder()
        let (session, tokenProvider) = Self.makeSession(
            recorder: recorder,
            response: (Data("{}".utf8), 401)
        )
        tokenProvider.tokenOverride = "whatever"

        let client = ApiClient(baseURL: URL(string: "http://localhost:3200")!, session: session, tokenProvider: tokenProvider)

        await #expect(throws: ApiError.self) {
            let _: EmptyResponse = try await client.get("/api/bar")
        }
        #expect(tokenProvider.unauthorizedCallCount == 1)
    }

    @Test("refused sign-in leaves the active mailbox signed in")
    func refusedLogin() async throws {
        let (session, provider) = Self.makeSession(recorder: RequestRecorder(), response: (Data(), 401))
        provider.tokenOverride = "existing-mailbox"
        let client = ApiClient(baseURL: URL(string: "https://example.test")!, session: session, tokenProvider: provider)
        do {
            let _: EmptyResponse = try await client.post("/api/auth/login", body: EmptyBody())
            Issue.record("expected refused credentials")
        } catch ApiError.badCredentials {
            #expect(provider.unauthorizedCallCount == 0)
        }
    }

    @Test("a mailbox can sign in before its domain list is fetched")
    func minimalMailboxLogin() async throws {
        let body = Data(#"{"address":"user@example.test","display_name":"User","permissions":[],"is_admin":false,"is_super":false,"token":"fixture"}"#.utf8)
        let (session, provider) = Self.makeSession(recorder: RequestRecorder(), response: (body, 200))
        let api = ApiClient(baseURL: URL(string: "https://example.test")!, session: session, tokenProvider: provider)
        let login = try await AuthService(api: api).login(address: "user@example.test", password: "fixture", totpCode: nil)
        guard case .success(let account) = login else {
            Issue.record("expected mailbox sign-in")
            return
        }
        #expect(account.accessibleDomains.isEmpty)
        #expect(account.token == "fixture")
    }

    @Test("recognizes the administrator sign-in challenge and encodes its proof separately")
    func administratorChallenge() async throws {
        let body = Data(#"{"requires_totp":true,"factor":"administrator"}"#.utf8)
        let (session, provider) = Self.makeSession(recorder: RequestRecorder(), response: (body, 200))
        let api = ApiClient(baseURL: URL(string: "https://example.test")!, session: session, tokenProvider: provider)
        let result = try await AuthService(api: api).login(address: "a@example.test", password: "fixture", totpCode: nil)
        guard case .administratorCodeRequired = result else {
            Issue.record("expected an administrator challenge")
            return
        }
        let proof = LoginRequest(address: "a@example.test", password: "fixture", totp_code: nil, admin_code: "AB23CD45EF")
        let fields = try #require(JSONSerialization.jsonObject(with: JSONEncoder().encode(proof)) as? [String: String])
        #expect(fields["admin_code"] == "AB23CD45EF")
        #expect(fields["totp_code"] == nil)
    }

    @Test("429 surfaces rate limit with Retry-After")
    func rateLimit() async throws {
        let recorder = RequestRecorder()
        let (session, tokenProvider) = Self.makeSession(
            recorder: recorder,
            response: (Data("{}".utf8), 429, ["Retry-After": "30"])
        )

        let client = ApiClient(baseURL: URL(string: "http://localhost:3200")!, session: session, tokenProvider: tokenProvider)

        do {
            let _: EmptyResponse = try await client.get("/api/baz")
            Issue.record("expected throw")
        } catch ApiError.rateLimited(let retryAfter) {
            #expect(retryAfter == 30)
        }
    }

    @Test("builds query items into URL")
    func queryItems() async throws {
        let recorder = RequestRecorder()
        let (session, tokenProvider) = Self.makeSession(
            recorder: recorder,
            response: (Data("{}".utf8), 200)
        )
        let client = ApiClient(baseURL: URL(string: "http://localhost:3200")!, session: session, tokenProvider: tokenProvider)

        let _: EmptyResponse = try await client.get("/api/conversations", query: [
            URLQueryItem(name: "limit", value: "50"),
            URLQueryItem(name: "folder", value: "INBOX"),
        ])

        let request = try #require(await recorder.lastRequest)
        let comps = try #require(URLComponents(url: request.url!, resolvingAgainstBaseURL: false))
        #expect(comps.queryItems?.contains(URLQueryItem(name: "limit", value: "50")) == true)
        #expect(comps.queryItems?.contains(URLQueryItem(name: "folder", value: "INBOX")) == true)
    }

    // MARK: helpers

    private static func makeSession(
        recorder: RequestRecorder,
        response: (data: Data, status: Int, headers: [String: String])
    ) -> (URLSession, StubTokenProvider) {
        MockURLProtocol.register(response: response, recorder: recorder)
        let config = URLSessionConfiguration.ephemeral
        config.protocolClasses = [MockURLProtocol.self]
        let session = URLSession(configuration: config)
        return (session, StubTokenProvider())
    }

    private static func makeSession(
        recorder: RequestRecorder,
        response: (data: Data, status: Int)
    ) -> (URLSession, StubTokenProvider) {
        makeSession(recorder: recorder, response: (response.data, response.status, [:]))
    }
}

final class StubTokenProvider: TokenProvider, @unchecked Sendable {
    var tokenOverride: String?
    var unauthorizedCallCount: Int = 0

    func currentToken() async -> String? { tokenOverride }
    func handleUnauthorized(token: String) async {
        if token == tokenOverride { unauthorizedCallCount += 1 }
    }
}

actor RequestRecorder {
    private(set) var lastRequest: URLRequest?
    private(set) var allRequests: [URLRequest] = []

    func record(_ request: URLRequest) {
        lastRequest = request
        allRequests.append(request)
    }
}

final class MockURLProtocol: URLProtocol, @unchecked Sendable {
    nonisolated(unsafe) static var stubResponse: (data: Data, status: Int, headers: [String: String])?
    nonisolated(unsafe) static var recorder: RequestRecorder?

    static func register(
        response: (data: Data, status: Int, headers: [String: String]),
        recorder: RequestRecorder
    ) {
        stubResponse = response
        self.recorder = recorder
    }

    override class func canInit(with request: URLRequest) -> Bool { true }
    override class func canonicalRequest(for request: URLRequest) -> URLRequest { request }

    override func startLoading() {
        if let recorder = Self.recorder {
            let captured = request
            Task { await recorder.record(captured) }
        }
        guard let stub = Self.stubResponse else {
            client?.urlProtocol(self, didFailWithError: URLError(.badServerResponse))
            return
        }
        let httpResponse = HTTPURLResponse(
            url: request.url!,
            statusCode: stub.status,
            httpVersion: "HTTP/1.1",
            headerFields: stub.headers
        )!
        client?.urlProtocol(self, didReceive: httpResponse, cacheStoragePolicy: .notAllowed)
        client?.urlProtocol(self, didLoad: stub.data)
        client?.urlProtocolDidFinishLoading(self)
    }

    override func stopLoading() {}
}
