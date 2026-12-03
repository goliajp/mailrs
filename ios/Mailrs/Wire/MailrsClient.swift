import Foundation

enum MailrsError: Error, LocalizedError, Equatable {
    case badCredentials
    case needsTotp
    case needsAdministratorCode
    case invalidSignInCode
    case signInUnavailable
    case server(status: Int)
    case decoding(String)
    case transport(String)
    /// A write the server could not take while restarting. Never repeated
    /// here — sending, moving or deleting twice could do it twice.
    case restarting
    /// The server wants the password typed again first (`confirm_required`).
    case confirmRequired
    /// A wrong password or code at the confirmation, with the tries left
    /// before the server ends the session.
    case confirmFailed(remaining: Int)
    /// The account has an authenticator; the confirmation needs its code.
    case totpRequired
    /// Too many wrong confirmations: the server ended this session.
    case sessionEnded
    /// An administrator cleared this account's password; a reset code from
    /// the person named sets a new one (`password_cleared`).
    case passwordCleared(name: String, address: String)
    /// The reset code was wrong, used up or replaced (`invalid_reset_code`).
    case invalidResetCode

    /// Whom a cleared account's owner asks for a reset code.
    struct Contact: Equatable {
        let name: String
        let address: String

        /// "Li Hao (lihao@golia.jp)", or whichever half is set.
        var text: String {
            if !name.isEmpty, !address.isEmpty { return "\(name) (\(address))" }
            if !name.isEmpty { return name }
            return address
        }
    }

    /// In the app's language: this is shown as a `String`, which `Text`
    /// never looks up again.
    var errorDescription: String? {
        switch self {
        case .badCredentials: AppText.string("That address and password did not match")
        case .signInUnavailable: AppText.string("Sign-in is temporarily unavailable. Try again in a moment.")
        case .invalidSignInCode: AppText.string("Check your authenticator or recovery code and try again")
        case .needsAdministratorCode: AppText.string("Enter your authenticator or recovery code, or ask your administrator for a sign-in code.")
        case .needsTotp: AppText.string("Enter a six-digit authenticator code or an eight-character recovery code")
        case let .server(status): AppText.string("The server answered \(status)")
        case let .decoding(what): AppText.string("The server sent something unexpected: \(what)")
        // Mostly the server's own words, which pass through as they are;
        // the few written here ("No HTTP response") are catalog keys.
        case let .transport(what): AppText.string(String.LocalizationValue(what))
        case .restarting: AppText.string("The server is restarting. Try again in a moment")
        case .confirmRequired: AppText.string("Enter your password to continue")
        case let .confirmFailed(remaining) where remaining == 1:
            AppText.string("Wrong password or code. 1 try left before you are signed out")
        case let .confirmFailed(remaining):
            AppText.string("Wrong password or code. \(remaining) tries left before you are signed out")
        case .totpRequired: AppText.string("Enter the code from your authenticator app")
        case .sessionEnded: AppText.string("Signed out after too many wrong passwords")
        case .passwordCleared: AppText.string("Your password was reset by an administrator")
        case .invalidResetCode:
            AppText.string("That code does not work: it may be mistyped, used up, or replaced by a newer one")
        }
    }
}

/// Talks to a mailrs instance.
///
/// One session token, sent as `Authorization: Bearer`. The web client
/// keeps the same token in `localStorage` under `mailrs_auth`; this holds
/// it in the Keychain instead, because an app's container is readable
/// from a backup and `UserDefaults` is not a place for a credential.
actor MailrsClient {
    // Internal rather than private: `private` in Swift is file-scoped,
    // and the calls that use these now live in MailrsClient+*.swift.
    let baseURL: URL

    let session: URLSession

    var token: String?


    init(baseURL: URL, session: URLSession = .shared, token: String? = nil) {
        self.baseURL = baseURL
        self.session = session
        self.token = token
    }

    func setToken(_ token: String?) {
        self.token = token
    }

    /// Told on a 403 that is not a request for the password: the account
    /// may have lost a right.
    var onForbidden: (@Sendable () -> Void)?

    func setOnForbidden(_ handler: @escaping @Sendable () -> Void) {
        onForbidden = handler
    }


    /// `POST /api/auth/login`.
    ///
    /// The handler answers 401 for both "no such account" and "wrong
    /// password" — deliberately, so the response cannot be used to
    /// enumerate addresses — so this cannot say which it was either.
    func logIn(address: String, password: String, totpCode: String? = nil, adminCode: String? = nil) async throws -> Wire.LoginResponse {
        let body = Wire.LoginRequest(address: address, password: password, totpCode: totpCode, adminCode: adminCode)
        let (data, response) = try await send(
            "POST", "/api/auth/login", body: try JSONEncoder().encode(body), authorized: false
        )
        guard let http = response as? HTTPURLResponse else {
            throw MailrsError.transport("No HTTP response")
        }
        if http.statusCode == 401 {
            if Self.errorCode(data) == "invalid TOTP code" { throw MailrsError.invalidSignInCode }
            if let cleared = try? JSONDecoder().decode(Wire.PasswordCleared.self, from: data),
               cleared.error == "password_cleared" {
                throw MailrsError.passwordCleared(name: cleared.contact.name, address: cleared.contact.address)
            }
            if adminCode != nil { throw MailrsError.needsAdministratorCode }
            throw MailrsError.badCredentials
        }
        guard (200..<300).contains(http.statusCode) else {
            throw MailrsError.server(status: http.statusCode)
        }
        // The TOTP short-circuit comes back 200 with a different body, so
        // it has to be ruled out before the success decode — otherwise
        // "enter your code" surfaces as a decoding failure.
        if let challenge = try? JSONDecoder().decode(Wire.TotpChallenge.self, from: data),
           challenge.requiresTotp {
            throw challenge.factor == "administrator" ? MailrsError.needsAdministratorCode : .needsTotp
        }
        do {
            let login = try JSONDecoder().decode(Wire.LoginResponse.self, from: data)
            token = login.token
            return login
        } catch {
            throw MailrsError.decoding("login response — \(error)")
        }
    }


    func getJSON<T: Decodable>(_ path: String) async throws -> T {
        let (data, response) = try await send("GET", path, body: nil, authorized: true)
        guard let http = response as? HTTPURLResponse else {
            throw MailrsError.transport("No HTTP response")
        }
        guard (200..<300).contains(http.statusCode) else {
            throw MailrsError.server(status: http.statusCode)
        }
        do {
            return try JSONDecoder().decode(T.self, from: data)
        } catch {
            // With the key path *and* what actually arrived. A GitHub
            // notification would not open on the phone and the message
            // said only "the server sent something unexpected", which
            // names neither the field nor the value — so the next
            // occurrence is a report you can act on rather than a
            // reproduction you have to hunt for.
            let head = String(decoding: data.prefix(240), as: UTF8.self)
            throw MailrsError.decoding("\(path) — \(error) — got: \(head)")
        }
    }


    /// One path segment, safe to interpolate.
    ///
    /// A thread id is a Message-ID and can hold anything a sender put
    /// there — GitHub's are
    /// `goliajp/kevy/check-suites/CS_kw…/1786297239@github.com`, four
    /// slashes deep. Interpolated raw they became four path segments,
    /// the request reached some other route, and what came back decoded
    /// into nothing: "the server sent something unexpected" on every
    /// GitHub notification. The web client had always encoded them.
    /// `baseURL` + an already-encoded path.
    ///
    /// Not `appendingPathComponent`, which treats its argument as a
    /// literal component and escapes the `%` — turning the `%2F` of an
    /// encoded thread id into `%252F` and breaking it a second way.
    nonisolated func url(_ encodedPath: String) -> URL {
        URL(string: baseURL.absoluteString + encodedPath) ?? baseURL
    }

    static func segment(_ raw: String) -> String {
        raw.addingPercentEncoding(withAllowedCharacters: .alphanumerics.union(
            CharacterSet(charactersIn: "-._~")
        )) ?? raw
    }

    func verb(_ method: String, _ path: String) async throws {
        let (_, response) = try await send(method, path, body: nil, authorized: true)
        guard let http = response as? HTTPURLResponse else {
            throw MailrsError.transport("No HTTP response")
        }
        guard (200..<300).contains(http.statusCode) else {
            throw MailrsError.server(status: http.statusCode)
        }
    }


    func send(
        _ method: String, _ path: String, body: Data?, authorized: Bool
    ) async throws -> (Data, URLResponse) {
        try await send(method, url: url(path), body: body, authorized: authorized)
    }


    /// A 503 is the server restarting during a deploy. A read waits the
    /// `Retry-After` it gives and goes once more; a write is never
    /// repeated, and says the server is restarting instead.
    func send(
        _ method: String, url: URL, body: Data?, authorized: Bool,
        contentType: String = "application/json", retried: Bool = false
    ) async throws -> (Data, URLResponse) {
        var request = URLRequest(url: url)
        request.httpMethod = method
        request.httpBody = body
        if body != nil {
            request.setValue(contentType, forHTTPHeaderField: "Content-Type")
        }
        let requestToken = token
        if authorized, let token = requestToken {
            request.setValue("Bearer \(token)", forHTTPHeaderField: "Authorization")
        }
        let answer: (Data, URLResponse)
        do {
            answer = try await session.data(for: request)
        } catch {
            throw MailrsError.transport(error.localizedDescription)
        }
        guard let http = answer.1 as? HTTPURLResponse else { return answer }
        if http.statusCode == 403, Self.errorCode(answer.0) == "confirm_required" {
            throw MailrsError.confirmRequired
        }
        if http.statusCode == 403 { onForbidden?() }
        if (500...599).contains(http.statusCode), method == "POST", url.path.hasSuffix("/api/auth/login") {
            throw MailrsError.signInUnavailable
        }
        guard http.statusCode == 503 else { return answer }
        guard method == "GET", !retried else { throw MailrsError.restarting }
        let wait = Self.retryAfterMs(http.value(forHTTPHeaderField: "Retry-After"))
        try await Task.sleep(for: .milliseconds(wait))
        if authorized, token != requestToken { throw CancellationError() }
        return try await send(
            method, url: url, body: body, authorized: authorized,
            contentType: contentType, retried: true
        )
    }

    /// The `error` field of a JSON error body, if there is one.
    nonisolated static func errorCode(_ body: Data) -> String? {
        (try? JSONSerialization.jsonObject(with: body) as? [String: Any])?["error"] as? String
    }

    /// How long a read waits before asking a restarting server again: its
    /// `Retry-After` in seconds, at most thirty; five when it gives none.
    nonisolated static func retryAfterMs(_ header: String?) -> Int {
        guard let value = header?.trimmingCharacters(in: .whitespaces), !value.isEmpty,
              value.utf8.allSatisfy({ (48...57).contains($0) }) else { return 5_000 }
        let digits = value.drop(while: { $0 == "0" })
        guard !digits.isEmpty else { return 5_000 }
        guard digits.count <= 2, let seconds = Int(digits) else { return 30_000 }
        return min(seconds, 30) * 1000
    }
}

