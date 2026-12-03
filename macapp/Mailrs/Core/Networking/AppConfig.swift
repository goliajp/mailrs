import Foundation

enum AppConfig {
    static let appGroupService = "jp.golia.mailrs"
    static let serverPreference = "mailrs.selectedServer"
}

struct MailServer: Equatable {
    static let hosted = MailServer("https://mail.golia.ai")!

    let origin: URL
    let webSocketOrigin: URL

    init?(_ address: String) {
        let text = address.trimmingCharacters(in: .whitespacesAndNewlines)
        guard var parts = URLComponents(string: text),
              parts.scheme?.lowercased() == "https",
              let host = parts.host, !host.isEmpty,
              parts.user == nil, parts.password == nil,
              parts.query == nil, parts.fragment == nil,
              parts.path.isEmpty || parts.path == "/",
              parts.port.map({ (1...65535).contains($0) }) ?? true else { return nil }
        parts.scheme = "https"
        parts.host = host.lowercased()
        parts.path = ""
        if parts.port == 443 { parts.port = nil }
        guard let https = parts.url else { return nil }
        parts.scheme = "wss"
        guard let wss = parts.url else { return nil }
        origin = https
        webSocketOrigin = wss
    }

    var credentialSuffix: String {
        self == .hosted ? "" : ":" + origin.absoluteString
    }

    static func selected(in defaults: UserDefaults = .standard) -> Self {
        defaults.string(forKey: AppConfig.serverPreference).flatMap(Self.init) ?? .hosted
    }
}
