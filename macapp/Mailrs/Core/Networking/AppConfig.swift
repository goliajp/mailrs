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

/// A redirected login or upload can carry its original request body.
final class MailServerRedirects: NSObject, URLSessionTaskDelegate {
    let server: MailServer

    init(server: MailServer) { self.server = server }

    func accepts(_ target: URL?, scheme originalScheme: String = "https") -> Bool {
        guard let target,
              let scheme = target.scheme?.lowercased(),
              scheme == originalScheme.lowercased(), (scheme == "https" || scheme == "wss"),
              target.user == nil, target.password == nil,
              target.host?.lowercased() == server.origin.host?.lowercased() else { return false }
        return (target.port ?? 443) == (server.origin.port ?? 443)
    }

    func urlSession(_ session: URLSession, task: URLSessionTask,
                    willPerformHTTPRedirection response: HTTPURLResponse, newRequest request: URLRequest,
                    completionHandler: @escaping (URLRequest?) -> Void) {
        let allowed = task.originalRequest?.url?.scheme.map { accepts(request.url, scheme: $0) } ?? false
        completionHandler(allowed ? request : nil)
    }
}
