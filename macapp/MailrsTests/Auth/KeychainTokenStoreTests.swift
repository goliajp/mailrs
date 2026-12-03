import Testing
import Foundation
import Security
@testable import Mailrs

private func testHostCanUseKeychain() throws -> Bool {
    let probe = KeychainTokenStore(service: "jp.golia.mailrs.tests", account: "probe-\(UUID().uuidString)")
    do {
        try probe.save("probe")
        probe.clear()
        return true
    } catch KeychainError.status(let status) where status == errSecMissingEntitlement {
        return false
    }
}

@Suite("KeychainTokenStore", .enabled(if: try testHostCanUseKeychain(), "The test host lacks the Keychain entitlement"))
struct KeychainTokenStoreTests {
    private static func makeStore() -> KeychainTokenStore {
        return KeychainTokenStore(
            service: "jp.golia.mailrs.tests",
            account: "session-\(UUID().uuidString)"
        )
    }

    @Test("save then load returns the stored token")
    func saveAndLoad() throws {
        let store = Self.makeStore()
        defer { store.clear() }

        try store.save("alpha-token")
        #expect(store.load() == "alpha-token")
    }

    @Test("save twice overwrites the previous value")
    func overwrite() throws {
        let store = Self.makeStore()
        defer { store.clear() }

        try store.save("first")
        try store.save("second")
        #expect(store.load() == "second")
    }

    @Test("a late rejection cannot clear the replacement mailbox credential")
    @MainActor
    func lateRejection() async throws {
        let keychain = Self.makeStore()
        let suite = "jp.golia.mailrs.tests.\(UUID().uuidString)"
        let defaults = try #require(UserDefaults(suiteName: suite))
        defer {
            defaults.removePersistentDomain(forName: suite)
            keychain.clear()
        }
        let store = AuthStore(keychain: keychain, userDefaults: defaults)
        let replacement = AuthInfo(token: "new", address: "reader@example.test", display_name: nil,
                                   permissions: [], accessible_domains: [], send_as: nil)
        try store.persist(replacement)
        await store.handleUnauthorized(token: "old")
        #expect(store.authInfo == replacement)
        #expect(keychain.load() == replacement.token)
        await store.handleUnauthorized(token: replacement.token)
        #expect(store.authInfo == nil)
        #expect(keychain.load() == nil)
    }

    @Test("clear removes the token")
    func clearRemoves() throws {
        let store = Self.makeStore()

        try store.save("to-be-cleared")
        store.clear()
        #expect(store.load() == nil)
    }
}
