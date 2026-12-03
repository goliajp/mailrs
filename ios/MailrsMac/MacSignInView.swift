import SwiftUI

/// The front door, as a Mac window rather than a phone form.
///
/// What was here before was `SignInView`, the phone's screen, and it
/// arrived looking broken: on this platform a `TextField`'s title is
/// rendered as a **label beside the field**, so every placeholder —
/// `you@example.com`, `https://mail.example.com` — hung off the left
/// edge in blue, and the fields themselves stretched the full width of
/// a window that can be twelve hundred points across.
///
/// A sign-in on a Mac is a small centred panel: fixed width, labels
/// above their fields, the placeholder *inside* the field where it
/// belongs, and Return submitting.
struct MacSignInView: View {
    @Environment(Session.self) private var session
    @State private var address = ""
    @State private var password = ""
    @State private var totpCode = ""
    @State private var typedServer: String?

    private var selectedServer: URL? {
        ServerAddress.normalise(typedServer ?? session.baseURL.absoluteString).flatMap(URL.init(string:))
    }
    /// The password field appears unless Touch ID can answer for it.
    @State private var showsPassword = true

    /// Absent rather than empty: the server reads an empty code as a
    /// wrong one, and "I have no code" is a different claim.
    private var submittedTotp: String? {
        session.signInCode(totpCode)
    }

    private var canSubmit: Bool {
        selectedServer != nil && !address.isEmpty && !password.isEmpty && (!session.needsTotp || submittedTotp != nil) && session.state != .signingIn
    }

    var body: some View {
        VStack(spacing: 22) {
            VStack(spacing: 8) {
                BrandMark(size: 64)
                Text("Mailrs")
                    .font(.system(.title, design: .rounded, weight: .bold))
            }

            VStack(alignment: .leading, spacing: 14) {
                field("Account") {
                    // `prompt:`, and the label hidden: the title of a
                    // `TextField` becomes a leading label on this
                    // platform, which is how the placeholder ended up
                    // outside the field.
                    TextField("", text: $address,
                              prompt: Text(verbatim: "you@example.com"))
                        .textContentType(.username)
                        .accessibilityIdentifier("mac.signin.address")
                }
                if showsPassword {
                    field("Password") {
                        SecureField("", text: $password,
                                    prompt: Text("Password"))
                            .textContentType(.password)
                            .accessibilityIdentifier("mac.signin.password")
                    }
                }
                if session.needsTotp {
                    field(session.administratorChallenge ? "Sign-in verification code" : "Authenticator or recovery code") {
                        TextField("", text: $totpCode,
                                  prompt: Text("Authenticator or recovery code"))
                            .accessibilityIdentifier("mac.signin.totp")
                    }
                    if session.administratorChallenge {
                        Text("Enter your authenticator or recovery code, or ask your administrator for a sign-in code.")
                            .font(.footnote)
                    }
                }
                // Shown, not hidden in Preferences: the address decides
                // which mailbox this is, and getting it wrong is the
                // difference between "wrong password" and "wrong
                // server".
                field("Server") {
                    TextField("", text: Binding(
                        get: { typedServer ?? session.baseURL.absoluteString },
                        set: { typedServer = $0 }),
                        prompt: Text(verbatim: "https://mail.example.com"))
                        .disabled(session.state == .signingIn)
                        .accessibilityIdentifier("mac.signin.server")
                }
            }

            if case let .failed(message) = session.state {
                Text(message)
                    .font(.callout)
                    .foregroundStyle(.red)
                    .fixedSize(horizontal: false, vertical: true)
                    .accessibilityIdentifier("mac.signin.error")
            }

            VStack(spacing: 10) {
                Button {
                    guard let server = selectedServer else { return }
                    session.baseURL = server
                    Task {
                        await session.signIn(address: address, password: password,
                                             totpCode: submittedTotp)
                    }
                } label: {
                    Group {
                        if session.state == .signingIn {
                            ProgressView().controlSize(.small)
                        } else {
                            Text("Sign in")
                        }
                    }
                    .frame(maxWidth: .infinity)
                }
                .buttonStyle(.borderedProminent)
                .controlSize(.large)
                // Return submits, which is what every other panel on
                // this machine does.
                .keyboardShortcut(.defaultAction)
                .disabled(!canSubmit)
                .accessibilityIdentifier("mac.signin.submit")

                if !showsPassword {
                    Button {
                        Task { await signInWithBiometrics() }
                    } label: {
                        // "Unlock", not the settings screen's "Require
                        // Touch ID": this is the action, not the
                        // preference. And an SF Symbol, because
                        // `BiometricLock.kind().symbol` is Lucide path
                        // data for the phone's own row style.
                        Label("Unlock", systemImage: "touchid")
                    }
                    .accessibilityIdentifier("mac.signin.biometric")
                    Button("Use password instead") { showsPassword = true }
                        .buttonStyle(.link)
                }
            }
        }
        .padding(28)
        // A panel, not a page: the window is as wide as the desk allows
        // and this is a form with four short fields in it.
        .frame(width: 360)
        .frame(maxWidth: .infinity, maxHeight: .infinity)
        .onChange(of: address) {
            if session.needsTotp {
                totpCode = ""
                password = ""
                session.needsTotp = false
                session.state = .signedOut
            }
        }
        .onChange(of: typedServer) {
            password = ""
            totpCode = ""
            showsPassword = true
            session.needsTotp = false
        }
        .task { await restoreLastAccount() }
    }

    @ViewBuilder
    private func field(_ label: LocalizedStringKey,
                       @ViewBuilder content: () -> some View) -> some View {
        VStack(alignment: .leading, spacing: 4) {
            Text(label)
                .font(.callout)
                .foregroundStyle(.secondary)
            content()
                .textFieldStyle(.roundedBorder)
                .labelsHidden()
        }
    }

    /// Who it was last time, and whether this Mac can answer for them.
    private func restoreLastAccount() async {
        guard let last = CredentialStore.lastAddress(on: session.baseURL) else { return }
        address = last
        // A driven launch always types its password: the Touch ID
        // prompt is a system panel no test can answer, and a credential
        // left behind by an earlier run otherwise hides the field the
        // sign-in test types into.
        guard !UITestLaunchArguments.current.contains("-mailrsBaseURL") else { return }
        showsPassword = !(BiometricLock.isAvailable && CredentialStore.has(address: last, on: session.baseURL))
    }

    /// Sign in with the stored credential.
    ///
    /// Three ways back to the password field, and all three are the
    /// same sentence: this cannot answer for you right now. Nothing
    /// stored, the look not passed, or the server refusing what was
    /// stored — the last one also forgets it, because a password that
    /// has changed will not start working again.
    private func signInWithBiometrics() async {
        guard let server = selectedServer else { return }
        session.baseURL = server
        let account = address.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !account.isEmpty,
              let stored = CredentialStore.password(
                for: account, on: server, reason: AppText.string("Sign in to your mail"))
        else {
            showsPassword = true
            return
        }
        address = account
        await session.signIn(address: account, password: stored, totpCode: submittedTotp, usingSavedPassword: true)
        if session.needsTotp {
            password = stored
            showsPassword = true
        } else if case .failed = session.state {
            showsPassword = !CredentialStore.has(address: account, on: server)
        }
    }
}
