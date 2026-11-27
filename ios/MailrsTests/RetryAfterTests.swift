import Foundation
import Testing

@testable import Mailrs

/// How long a read waits before asking a restarting server again.
@Suite("Retry-After", .serialized)
struct RetryAfterTests {
    @Test("the server's seconds are used, capped at thirty")
    func secondsAreUsed() {
        #expect(MailrsClient.retryAfterMs("1") == 1_000)
        #expect(MailrsClient.retryAfterMs(" 5 ") == 5_000)
        #expect(MailrsClient.retryAfterMs("3600") == 30_000)
        #expect(MailrsClient.retryAfterMs(String(Int.max)) == 30_000)
        #expect(MailrsClient.retryAfterMs(String(repeating: "9", count: 50)) == 30_000)
        #expect(MailrsClient.retryAfterMs("0000002") == 2_000)
    }

    @Test("no usable value waits five seconds")
    func defaults() {
        #expect(MailrsClient.retryAfterMs(nil) == 5_000)
        #expect(MailrsClient.retryAfterMs("0") == 5_000)
        #expect(MailrsClient.retryAfterMs("-3") == 5_000)
        // the HTTP-date form is not what the server sends; it is not guessed at
        #expect(MailrsClient.retryAfterMs("Wed, 21 Oct 2026 07:28:00 GMT") == 5_000)
    }

    @Test("a cancelled or signed-out read ends during backoff", arguments: [false, true])
    func abandonedRead(changeToken: Bool) async throws {
        let host = URL(string: "http://127.0.0.1:6039")!
        let client = MailrsClient(baseURL: host, token: "fixture")
        var arm = URLRequest(url: URL(string: "/debug/restarting/1?path=/api/status", relativeTo: host)!)
        arm.httpMethod = "POST"
        _ = try await URLSession.shared.data(for: arm)
        func state() async throws -> [String: Int] {
            let (data, _) = try await URLSession.shared.data(from: host.appending(path: "debug/restart-state"))
            return try JSONDecoder().decode([String: Int].self, from: data)
        }
        let read = Task { try await client.send("GET", "/api/status", body: nil, authorized: true) }
        defer { read.cancel() }
        for _ in 0..<100 {
            if try await state()["remaining"] == 0 { break }
            try await Task.sleep(for: .milliseconds(10))
        }
        try #require(try await state()["remaining"] == 0)
        if changeToken { try await client.logout() } else { read.cancel() }
        do {
            _ = try await read.value
            Issue.record("Abandoned read completed")
        } catch is CancellationError {}
        #expect(try await state()["served_after"] == 0)
    }
}
