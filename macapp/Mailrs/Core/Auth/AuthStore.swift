import Foundation
import Observation

@MainActor
@Observable
final class AuthStore {
    private(set) var authInfo: AuthInfo?
    private(set) var isRestoring: Bool = true

    private let keychain: KeychainTokenStore
    private let userDefaults: UserDefaults

    private let metaKey: String
    private let rememberedEmailKey: String

    var isAuthenticated: Bool { authInfo != nil }

    var rememberedEmail: String? {
        get { userDefaults.string(forKey: rememberedEmailKey) }
        set { userDefaults.set(newValue, forKey: rememberedEmailKey) }
    }

    init(keychain: KeychainTokenStore? = nil, userDefaults: UserDefaults = .standard, server: MailServer = .hosted) {
        let suffix = server.credentialSuffix
        self.keychain = keychain ?? KeychainTokenStore(account: "session" + suffix)
        metaKey = "mailrs_auth_meta" + suffix
        rememberedEmailKey = "mailrs_last_address" + suffix
        self.userDefaults = userDefaults
    }

    func restore() async {
        defer { isRestoring = false }

        guard let token = keychain.load(),
              let data = userDefaults.data(forKey: metaKey),
              let meta = try? JSONCoders.decoder.decode(AuthInfoMeta.self, from: data) else {
            authInfo = nil
            return
        }

        authInfo = AuthInfo(
            token: token,
            address: meta.address,
            display_name: meta.display_name,
            permissions: meta.permissions,
            accessible_domains: meta.accessible_domains,
            send_as: meta.send_as
        )
    }

    func persist(_ info: AuthInfo) throws {
        try keychain.save(info.token)
        let meta = AuthInfoMeta(
            address: info.address,
            display_name: info.display_name,
            permissions: info.permissions,
            accessible_domains: info.accessible_domains,
            send_as: info.send_as
        )
        let data = try JSONCoders.encoder.encode(meta)
        userDefaults.set(data, forKey: metaKey)
        authInfo = info
        rememberedEmail = info.address
    }

    func signOut() {
        keychain.clear()
        userDefaults.removeObject(forKey: metaKey)
        authInfo = nil
    }
}

extension AuthStore: TokenProvider {
    nonisolated func currentToken() async -> String? {
        await MainActor.run { self.authInfo?.token }
    }

    func handleUnauthorized(token: String) async {
        guard authInfo?.token == token else { return }
        signOut()
    }
}

private struct AuthInfoMeta: Codable {
    let address: String
    let display_name: String?
    let permissions: [String]
    let accessible_domains: [String]
    let send_as: [String]?
}
