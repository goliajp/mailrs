import Testing
import Foundation
import Security
@testable import Mailrs

/// Keychain tests. On macOS they require a signed bundle with keychain-access-groups.
/// When running unsigned (xcodebuild without a developer team), the data-protection
/// keychain returns errSecMissingEntitlement (-34018). We detect and skip in that
/// case — the real Keychain path is exercised manually via the login flow.
@Suite("KeychainTokenStore")
struct KeychainTokenStoreTests {
    private static func makeStore() throws -> KeychainTokenStore? {
        let probe = KeychainTokenStore(
            service: "jp.golia.mailrs.tests",
            account: "probe-\(UUID().uuidString)"
        )
        do {
            try probe.save("probe")
            probe.clear()
        } catch KeychainError.status(let status) where status == errSecMissingEntitlement {
            return nil
        }
        return KeychainTokenStore(
            service: "jp.golia.mailrs.tests",
            account: "session-\(UUID().uuidString)"
        )
    }

    @Test("save then load returns the stored token")
    func saveAndLoad() throws {
        guard let store = try Self.makeStore() else {
            print("[skip] Keychain entitlement unavailable in this test host")
            return
        }
        defer { store.clear() }

        try store.save("alpha-token")
        #expect(store.load() == "alpha-token")
    }

    @Test("save twice overwrites the previous value")
    func overwrite() throws {
        guard let store = try Self.makeStore() else {
            print("[skip] Keychain entitlement unavailable in this test host")
            return
        }
        defer { store.clear() }

        try store.save("first")
        try store.save("second")
        #expect(store.load() == "second")
    }

    @Test("a late rejection cannot clear the replacement mailbox credential")
    @MainActor
    func lateRejection() async throws {
        guard let keychain = try Self.makeStore() else {
            print("[skip] Keychain entitlement unavailable in this test host")
            return
        }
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
        guard let store = try Self.makeStore() else {
            print("[skip] Keychain entitlement unavailable in this test host")
            return
        }

        try store.save("to-be-cleared")
        store.clear()
        #expect(store.load() == nil)
    }
}
