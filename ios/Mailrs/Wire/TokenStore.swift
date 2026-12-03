import Foundation
import Security

/// Where the session token lives between launches.
///
/// The Keychain, not `UserDefaults`: a token is a credential, and
/// `UserDefaults` is a plist inside the app container that goes into
/// unencrypted backups. `afterFirstUnlock` rather than `whenUnlocked` so
/// a background refresh on a locked phone can still use it.
enum TokenStore {
    // A Mac UI test signs out on the same computer as the installed app.
    static let service = Bundle.main.bundleIdentifier == "jp.golia.mailrs.mac-ui-tests"
        ? "jp.golia.mailrs.mac-ui-tests" : "jp.golia.mailrs"
    private static let account = "session-token"

    struct SavedSession: Codable, Equatable {
        let token: String
        let address: String
        let server: String

        init(token: String, address: String, server: URL) {
            self.token = token
            self.address = address
            self.server = server.absoluteString
        }

        func matches(_ endpoint: URL) -> Bool {
            guard let issuer = ServerAddress.normalise(server),
                  let requested = ServerAddress.normalise(endpoint.absoluteString) else { return false }
            return issuer == requested
        }
    }

    private static var query: [String: Any] {
        [kSecClass as String: kSecClassGenericPassword, kSecAttrService as String: service,
         kSecAttrAccount as String: account]
    }

    static func save(_ session: SavedSession) {
        guard let data = try? JSONEncoder().encode(session) else { return }
        let changes: [String: Any] = [kSecValueData as String: data]
        let status = SecItemUpdate(query as CFDictionary, changes as CFDictionary)
        if status == errSecItemNotFound {
            var attributes = query
            attributes[kSecValueData as String] = data
            attributes[kSecAttrAccessible as String] = kSecAttrAccessibleAfterFirstUnlock
            SecItemAdd(attributes as CFDictionary, nil)
        }
    }

    static func load() -> SavedSession? {
        var lookup = query
        lookup[kSecReturnData as String] = true
        lookup[kSecMatchLimit as String] = kSecMatchLimitOne
        var item: CFTypeRef?
        guard SecItemCopyMatching(lookup as CFDictionary, &item) == errSecSuccess,
              let data = item as? Data else { return nil }
        return try? JSONDecoder().decode(SavedSession.self, from: data)
    }

    static func clear() {
        UserDefaults.standard.removeObject(forKey: "signed-in-address")
        SecItemDelete(query as CFDictionary)
    }
}
