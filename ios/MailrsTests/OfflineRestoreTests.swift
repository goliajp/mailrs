import Foundation
import Testing

@testable import Mailrs

@MainActor
struct OfflineRestoreTests {
    @Test func restoringOfflineKeepsTheMailboxUntilSignOut() async throws {
        let directory = FileManager.default.temporaryDirectory.appendingPathComponent(UUID().uuidString)
        let cache = MailCache(directory: directory)
        let originalToken = TokenStore.load()
        defer {
            TokenStore.clear()
            if let originalToken { TokenStore.save(originalToken) }
            cache.clear()
        }

        let address = "reader@example.test"
        let host = URL(string: "http://127.0.0.1:6039")!
        let client = MailrsClient(baseURL: host, token: "fixture")
        let rows = try await client.conversations(axes: MailList.inbox.axes, page: nil)
        let thread = try #require(rows.first)
        let messages = try await client.messages(threadId: thread.threadId)
        #expect(!messages.isEmpty)
        cache.writeConversations(rows, list: "inbox")
        cache.writeMessages(messages, threadId: thread.threadId)
        let offline = URL(string: "http://127.0.0.1:1")!
        TokenStore.save(.init(token: "offline-fixture-token", address: address, server: offline))

        let session = Session(cache: cache)
        session.baseURL = host
        await session.restore()
        #expect(session.state == .signedOut)
        #expect(session.client == nil)
        session.baseURL = offline
        await session.restore()
        #expect(session.myAddress == address)
        #expect(TokenStore.load()?.token == "offline-fixture-token")
        #expect(session.conversations.map(\.threadId) == rows.map(\.threadId))
        #expect(session.cachedMessages(threadId: thread.threadId)?.count == messages.count)

        session.signOut()
        #expect(TokenStore.load() == nil)
        #expect(session.conversations.isEmpty)
        #expect(cache.readConversations(list: "inbox") == nil)
        #expect(cache.readMessages(threadId: thread.threadId) == nil)

        // A server that actually rejects the restored token must still clear it.
        var control = URLRequest(url: host.appendingPathComponent("debug/reject-session"))
        control.httpMethod = "POST"
        let (_, armed) = try await URLSession.shared.data(for: control)
        try #require((armed as? HTTPURLResponse)?.statusCode == 200)
        cache.writeConversations(rows, list: "inbox")
        TokenStore.save(.init(token: "revoked-fixture-token", address: address, server: host))
        session.baseURL = host
        await session.restore()
        control.url = host.appendingPathComponent("debug/reset")
        let (_, reset) = try await URLSession.shared.data(for: control)
        try #require((reset as? HTTPURLResponse)?.statusCode == 200)
        #expect(session.state == .signedOut)
        #expect(TokenStore.load() == nil)
        #expect(cache.readConversations(list: "inbox") == nil)
    }
}
