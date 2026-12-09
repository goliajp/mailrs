import Foundation
import Observation
import SwiftUI

/// Who is signed in, and the client that speaks for them.
///
/// `@Observable` rather than `ObservableObject`: the app targets iOS 18,
/// where Observation is the supported shape and a view only re-renders
/// for the properties it actually reads.
@Observable
@MainActor
final class Session {
    enum State: Equatable {
        case signedOut
        case signingIn
        case signedIn(address: String, displayName: String)
        case failed(String)
    }

    /// Where this app points. A simulator reaches the host's localhost
    /// directly, so the local stack works with no extra plumbing; a
    /// device needs the LAN address or the public host instead.
    /// The list on screen. Everything the list, its paging and its search
    /// ask for comes from this one value.
    // settable within the module: a label is chosen in Session+Filing
    var activeList: MailList = .inbox

    /// Points the list at the stub's paging fixture, which is not one of
    /// the real lists. Not `Self.launchValue(…)`: a stored property
    /// initialiser cannot reference the covariant `Self` of a non-final
    /// class, and the `@Observable` macro expands this into one.
    private let folderOverride: String? = launchValue("-mailrsFolder")

    /// The Inbox section on screen, nil for the whole Inbox; see Session+Sections.
    var inboxSection: InboxSection?
    var showingCalendar = false

    var axes: MailListAxes {
        if let folderOverride { return MailListAxes(folder: folderOverride) }
        if activeList == .label { return MailListAxes(label: activeLabel?.id ?? "") }
        var axes = activeList.axes
        if activeList == .inbox { axes.section = inboxSection?.rawValue }
        return axes
    }

    /// The server chosen on the sign-in screen: at launch the one that
    /// last signed in, unless a UI test names a stub.
    let servers = ServerStore.shared
    var baseURL: URL = ServerStore.shared.launchURL()
    var state: State = .signedOut

    // `private(set)` would make the *setter* file-private, and these
    // are written from Session+Compose / +Directory, which are the
    // same type in another file. Swift has no "settable within the
    // type" — so the compiler no longer forbids a view assigning
    // these, and nothing does.
    var conversations: [Wire.Conversation] = []

    /// Whether the server has any older threads left.
    var reachedEnd = false

    var loadingMore = false

    /// True from asking for a list until its first page answers.
    ///
    /// Its whole purpose is the empty state: without it, "All caught up"
    /// flashes on every cold open and every list switch while the first
    /// page is still in flight — an empty mailbox announced about a full
    /// one. Apple Mail never shows the empty state until it knows.
    var initialLoading = false

    /// Last-known rows on disk; every successful fetch overwrites.
    let cache: MailCache

    init(cache: MailCache = .bootstrap()) {
        self.cache = cache
    }

    /// The query the visible rows answer, or nil when they are the list.
    /// A request that failed while signed in.
    ///
    /// Not `state = .failed`: `RootView` shows `SignInView` for every
    /// state that is not `.signedIn`, so a refused search or a failed
    /// star threw the reader out of the mailbox and printed the error
    /// on the sign-in form as a red button. Reported from the phone as
    /// searching sometimes logging you out, and as a red button on the
    /// login page saying something had been cancelled. Signing in is
    /// the one failure that belongs on that screen; the rest belong
    /// over the mailbox they happened in.
    var banner: String?
    let confirmGate = ConfirmGate()
    /// What the account may do; nil until the server has said, which
    /// offers no admin page. See `Session+Role.swift`.
    var role: Wire.Role?

    var searchQuery: String?
    /// The reader's saved searches, offered while the search field is empty.
    var savedSearches: [SavedSearch] = []

    var searchResults: [Wire.Conversation] = []

    /// What the list draws — search results while searching, the mailbox
    /// otherwise. One property so no screen has to know which it is
    /// looking at, and no screen can show one while counting the other.
    /// The signed-in address, lowercased for comparison — the "me" the
    /// row-face rule filters out.
    var myAddress: String {
        if case let .signedIn(address, _) = state { return address.lowercased() }
        return ""
    }

    var visibleConversations: [Wire.Conversation] {
        // Pinned first, here rather than in the store: undo restores a
        // row to the index it left from, and that index belongs to the
        // order the server sent. The web draws the same division at
        // render for the same reason.
        if searchQuery == nil { return PinOrder.arrange(conversations, pinned: \.pinned) }
        // Not in search: results come back ranked, and lifting a set out
        // of a relevance order answers a question nobody asked.
        return searchResults
    }

    var administratorChallenge = false
    var needsTotp = false { didSet { if !needsTotp { administratorChallenge = false } } }
    /// Whom to ask for a reset code, after a sign-in to an account whose
    /// password was cleared; nil when nothing said so.
    var resetContact: MailrsError.Contact?
    /// The reset-code sheet is up.
    var showsReset = false

    // Stored properties cannot live in an extension, so the state the
    // split subjects act on stays here with the type. Their methods are
    // in Session+Directory / +Triage / +Compose / +Operations.

    /// The signature this account signs with, and the row it lives in.
    ///
    /// From the server, not from the device: a signature kept locally
    /// belongs to a phone rather than to a person, which is how the web
    /// ended up signing differently in every browser.
    var signature = ""
    var signatureId: Int64?

    /// Mail that has not left yet — the only way to stop one.
    var scheduledSends: [Wire.ScheduledSend] = []

    var drafts: [Wire.Draft] = []

    /// Why the last load failed, if it did.
    ///
    /// `(try? …) ?? []` said "you have no drafts" when the server had
    /// said nothing at all — the one swallowed error in this file that
    /// the reader would have believed, because an empty draft list is
    /// perfectly ordinary. A failure now keeps the previous drafts and
    /// says so.
    var draftsFailure: String?

    var sendRows: [SendJoin.Row] = []

    /// The aliases that deliver to the signed-in address.
    ///
    /// Held so a thread can say which of my addresses a message actually
    /// arrived at. Loaded once per session and not refreshed: aliases
    /// change on the order of never, and a mail app that polls the
    /// directory is spending someone's battery on it.
    var myAliases: [Wire.Alias] = []
    /// The reader's labels, and the one shown while `activeList` is `.label`.
    var labels: [Wire.LabelItem] = []
    var activeLabel: Wire.LabelItem?
    /// What a swipe on a row does, the reader's setting on the server.
    var swipe: SwipeSetting = .standard
    /// Whether the Inbox shows its section tabs, the reader's setting on the server.
    var sectionedInbox = true
    /// Both sender lists, for the message menu's Block / Unblock; nil until read.
    var senderLists: SenderLists?
    var pendingUndo: PendingUndo?
    var pendingSend: PendingSend?
    var undoDismissTask: Task<Void, Never>?

    // `private(set)`: the moved extensions read it, and Swift's
    // `private` would hide it from a file that is still this type.
    // Setting it stays here, with signing in and out.
    private(set) var client: MailrsClient?

    /// Start using `client`. Whatever it is refused with a 403 may mean the
    /// account's rights changed, so it reads them again then; it reads them
    /// now too, without holding up the first screen.
    private func adopt(_ client: MailrsClient) async {
        if let previous = self.client, previous !== client { await previous.setToken(nil) }
        self.client = client
        await client.setOnForbidden { [weak self] in
            Task { @MainActor in await self?.refreshRole() }
        }
        Task { await refreshRole() }
    }

    /// Sign back in from the Keychain, if a token is there.
    ///
    /// Optimistic: the token is used, and a 401 on the first real request
    /// sends the user back to the sign-in screen. The alternative is a
    /// round trip before the UI can decide what to draw, which shows a
    /// login form to an already-signed-in user every cold launch.
    func restore() async {
        // A UI test starts from a known state. Without this the Keychain
        // token from the previous test survives, the app restores
        // straight into the inbox, and the next test looks for a
        // sign-in form that is not there — which is exactly how the
        // first run of these tests failed.
        if UITestLaunchArguments.current.contains("-mailrsSignedOut") {
            TokenStore.clear()
            return
        }
        // A UI test whose subject is not the login screen starts already
        // signed in. Not only for speed: typing into a `.password` field
        // makes iOS offer to save it, and that prompt is drawn by a
        // system process — not by this app and not by SpringBoard — so it
        // sits over the inbox where no test can dismiss it and every row
        // underneath is genuinely untappable.
        if let token = launchValue("-mailrsToken") {
            let client = MailrsClient(baseURL: baseURL, token: token)
            await adopt(client)
            state = .signedIn(address: "me@golia.jp", displayName: "Test")
            // Through loadConversations, not an inline fetch: the badge
            // refresh lives there, and this path quietly skipping it is
            // exactly how the real cold launch below shipped a badge
            // that never updated.
            await loadConversations()
            await loadMyAliases()
            await loadSignature()
            // Every signed-in path, not only the one where a password
            // was typed: a restored session never passes through
            // sign-in, so a phone that stays logged in would never
            // register for push at all.
            PushRegistrar.requestAuthorization()
            return
        }
        guard let saved = TokenStore.load(), saved.matches(baseURL) else { return }
        let client = MailrsClient(baseURL: baseURL, token: saved.token)
        await adopt(client)
        state = .signedIn(address: saved.address, displayName: "")
        await loadConversations()
        guard self.client === client else { return }
        await loadMyAliases()
        await loadSignature()
        PushRegistrar.requestAuthorization()
    }

    func signInCode(_ totpCode: String) -> String? {
        guard needsTotp else { return nil }
        let code = totpCode.trimmingCharacters(in: .whitespacesAndNewlines)
        if administratorChallenge { return code.isEmpty || code.count > 32 ? nil : code }
        switch code.count {
        case 6 where code.allSatisfy({ $0.isASCII && $0.isNumber }):
            return code
        case 8 where code.allSatisfy({ $0.isASCII && $0.isHexDigit }):
            return code.lowercased()
        default:
            return nil
        }
    }

    func signIn(address: String, password: String, totpCode: String?, usingSavedPassword: Bool = false) async {
        state = .signingIn
        let server = baseURL
        let client = MailrsClient(baseURL: server)
        do {
            let login = try await client.logIn(
                address: address, password: password, totpCode: administratorChallenge ? nil : totpCode,
                adminCode: administratorChallenge ? totpCode : nil
            )
            cache.clear()
            await adopt(client)
            needsTotp = false
            TokenStore.save(.init(token: login.token, address: login.address, server: server))
            // Remembered for the next sign-in: who it was, and behind
            // Face ID, what to send. Kept on the address the server
            // answered with rather than the one that was typed, so a
            // login by alias stores itself under the account it reached.
            CredentialStore.remember(address: login.address, on: server)
            CredentialStore.save(password: password, address: login.address, on: server)
            servers.update { $0.recordSuccess(address: server.absoluteString) }
            state = .signedIn(address: login.address, displayName: login.displayName)
            await loadConversations()
            await loadMyAliases()
            await loadSignature()
            // Every signed-in path, not only the one where a password
            // was typed: a restored session never passes through
            // sign-in, so a phone that stays logged in would never
            // register for push at all.
            PushRegistrar.requestAuthorization()
        } catch MailrsError.needsAdministratorCode {
            administratorChallenge = true
            needsTotp = true
            state = totpCode == nil ? .signedOut : .failed(MailrsError.needsAdministratorCode.localizedDescription)
        } catch MailrsError.needsTotp {
            administratorChallenge = false
            needsTotp = true
            state = .signedOut
        } catch MailrsError.invalidSignInCode {
            needsTotp = true
            state = .failed(MailrsError.invalidSignInCode.localizedDescription)
        } catch let MailrsError.passwordCleared(name, address) {
            needsTotp = false
            resetContact = MailrsError.Contact(name: name, address: address)
            showsReset = true
            state = .signedOut
        } catch {
            if usingSavedPassword {
                CredentialStore.removeIfRefused(address: address, on: server, error: error)
            }
            state = .failed(error.localizedDescription)
        }
    }

    func signOut() {
        // the server ends the session and with it this phone's pushes
        clearSession(logOutOnServer: true)
    }

    func clearSession(logOutOnServer: Bool = false) {
        if let leaving = client {
            Task {
                if logOutOnServer { try? await leaving.logout() } else { await leaving.setToken(nil) }
            }
        }
        PushRemoval.shared.forget()
        cache.clear()
        clearUndo()
        AppBadge.update(0)
        signature = ""
        signatureId = nil
        myAliases = []
        labels = []
        savedSearches = []
        drafts = []
        draftsFailure = nil
        scheduledSends = []
        sendRows = []
        senderLists = nil
        pendingSend = nil
        searchQuery = nil
        searchResults = []
        activeList = .inbox
        activeLabel = nil
        inboxSection = nil
        reachedEnd = false
        loadingMore = false
        initialLoading = false
        banner = nil
        TokenStore.clear()
        client = nil
        role = nil
        conversations = []
        state = .signedOut
    }
}

