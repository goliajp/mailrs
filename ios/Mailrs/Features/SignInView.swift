import SwiftUI

struct SignInView: View {
    @Environment(Session.self) private var session
    @State private var address = ""
    @State private var password = ""
    @State private var totpCode = ""
    /// The password field appears unless Face ID can answer for it.
    @State private var showsPassword = true
    /// Said once a reset code has set a new password.
    @State private var resetDone = false
    @State private var showsServers = false

    /// Sign in with the stored credential.
    ///
    /// Three ways back to the password field, and all three are the
    /// same sentence: this cannot answer for you right now. Nothing
    /// stored, the look not passed, or the server refusing what was
    /// stored — the last one also forgets it, because a password that
    /// has changed will not start working again.
    private func signInWithBiometrics() async {
        let server = session.baseURL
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

    /// Absent rather than empty: the server reads an empty code as a
    /// wrong one, and "I have no code" is a different claim.
    private var submittedTotp: String? {
        guard session.needsTotp else { return nil }
        let code = totpCode.trimmingCharacters(in: .whitespacesAndNewlines)
        if session.administratorChallenge { return code.isEmpty || code.count > 32 ? nil : code }
        switch code.count {
        case 6 where code.allSatisfy({ $0.isASCII && $0.isNumber }):
            return code
        case 8 where code.allSatisfy({ $0.isASCII && $0.isHexDigit }):
            return code.lowercased()
        default:
            return nil
        }
    }

    private var trimmedAddress: String {
        address.trimmingCharacters(in: .whitespaces)
    }

    var body: some View {
        NavigationStack {
            Form {
                // The brand, before the form: the mark from the app
                // icon in accent, the name in rounded — a front door,
                // not a settings page.
                Section {
                    VStack(spacing: 10) {
                        // The icon's own artwork, not a tinted system
                        // glyph: the sign-in screen and the home screen
                        // are the first two things anyone sees, and
                        // they were different colours.
                        BrandMark(size: 76)
                        Text("Mailrs")
                            .font(.system(.largeTitle, design: .rounded, weight: .bold))
                    }
                    .frame(maxWidth: .infinity)
                    .padding(.vertical, 12)
                    .listRowBackground(Color.clear)
                }
                .accessibilityElement(children: .combine)

                Section("Account") {
                    // `.username`, not `.emailAddress`, even though it is
                    // one: `.emailAddress` only picks the keyboard and
                    // offers addresses from Contacts. A field iOS will
                    // save a password *against* has to be the username
                    // half of a credential, and without it the offer to
                    // save one never appears.
                    TextField("you@example.com", text: $address)
                        .textContentType(.username)
                        .mailKeyboard()
                        .neverCapitalised()
                        .autocorrectionDisabled()
                    // said once something is typed, not while it is empty
                    if !trimmedAddress.isEmpty && !MailAddress.looksLike(trimmedAddress) {
                        Text("Enter the full address, like name@example.com")
                            .font(.footnote)
                            .foregroundStyle(.red)
                            .accessibilityIdentifier("sign-in-address-hint")
                    }
                    // Hidden while Face ID can stand in for it, and
                    // back the moment it cannot: no stored credential,
                    // one the server refused, or a look that did not
                    // pass.
                    if showsPassword {
                        SecureField("Password", text: $password)
                            .textContentType(.password)
                    }
                    if session.needsTotp {
                        TextField(session.administratorChallenge ? "Sign-in verification code" : "Authenticator or recovery code", text: $totpCode)
                            .textContentType(.oneTimeCode)
                            .neverCapitalised()
                            .autocorrectionDisabled()
                        if session.administratorChallenge {
                            Text("Enter your authenticator or recovery code, or ask your administrator for a sign-in code.").font(.footnote)
                        } else if !totpCode.isEmpty && submittedTotp == nil {
                            Text("Enter a six-digit authenticator code or an eight-character recovery code")
                                .font(.footnote)
                                .accessibilityIdentifier("sign-in-code-hint")
                        }
                    }
                }

                if !showsPassword {
                    Section {
                        Button {
                            Task { await signInWithBiometrics() }
                        } label: {
                            LucideRow(title: BiometricLock.kind().label,
                                      icon: BiometricLock.kind().symbol, opens: false)
                        }
                        .accessibilityIdentifier("sign-in-biometric")
                        Button("Use password instead") { showsPassword = true }
                            .foregroundStyle(.secondary)
                    }
                }

                Section("Server") {
                    // Shown, not hidden in a settings screen: the server
                    // decides which mailbox this is, and getting it wrong
                    // is the difference between "wrong password" and
                    // "wrong server".
                    Button {
                        showsServers = true
                    } label: {
                        ServerChoiceRow()
                    }
                    .disabled(session.state == .signingIn)
                    .accessibilityIdentifier("sign-in-server")
                    .sheet(isPresented: $showsServers) {
                        ServerPickerSheet()
                    }
                }

                if case let .failed(message) = session.state {
                    Section {
                        Text(message).foregroundStyle(.red)
                    }
                }
                if resetDone {
                    Section {
                        Text("Your new password is set. Sign in with it.")
                            .foregroundStyle(.green)
                            .accessibilityIdentifier("text.resetDone")
                    }
                }

                Section {
                    Button {
                        // a second tap while the first is out does nothing;
                        // the button stays enabled so its accent fill, and
                        // the white spinner on it, stay visible
                        guard session.state != .signingIn else { return }
                        Task {
                            await session.signIn(
                                address: trimmedAddress,
                                password: password,
                                totpCode: submittedTotp
                            )
                        }
                    } label: {
                        // Full width and centered: the front door's one
                        // action should not read as another table row.
                        Group {
                            if session.state == .signingIn {
                                ProgressView().tint(.white)
                            } else {
                                Text("Sign in").fontWeight(.semibold)
                            }
                        }
                        .frame(maxWidth: .infinity)
                        .frame(minHeight: 22)
                    }
                    .buttonStyle(.borderedProminent)
                    .controlSize(.large)
                    .disabled(!MailAddress.looksLike(trimmedAddress) || password.isEmpty || (session.needsTotp && submittedTotp == nil))
                    .listRowBackground(Color.clear)
                    .listRowInsets(EdgeInsets(top: 4, leading: 0, bottom: 4, trailing: 0))
                }
                if !session.needsTotp {
                    Section {
                        Link("Forgot password?", destination: ServerAddress.recoveryURL(on: session.baseURL))
                            .disabled(session.state == .signingIn)
                            .accessibilityIdentifier("button.forgotPassword")
                    }
                }
            }
            .navigationTitle("")
            .inlineTitle()
            .toolbar {
                ToolbarItem(placement: .screenActions) {
                    Button("I have a reset code") {
                        session.resetContact = nil
                        session.showsReset = true
                    }
                    .accessibilityIdentifier("button.haveResetCode")
                }
            }
            .sheet(isPresented: Bindable(session).showsReset) {
                ResetCodeSheet(initialAddress: trimmedAddress) { done in
                    address = done
                    password = ""
                    resetDone = true
                }
            }
            .onChange(of: address) {
                if session.needsTotp {
                    totpCode = ""
                    password = ""
                    session.needsTotp = false
                    session.state = .signedOut
                }
            }
            .onChange(of: session.baseURL) {
                password = ""
                totpCode = ""
                showsPassword = true
                session.needsTotp = false
            }
            .task {
                // Who it was last time, and whether the phone can answer
                // for them. A form that has forgotten the account on
                // every launch is the one thing a sign-in screen should
                // not do.
                guard let last = CredentialStore.lastAddress(on: session.baseURL) else { return }
                address = last
                // A driven launch always types its password. The Face ID
                // sheet is a system prompt no test can answer, and a
                // credential left on the simulator by an earlier run
                // otherwise hides the field the sign-in test types into.
                guard !UITestLaunchArguments.current.contains("-mailrsBaseURL") else {
                    return
                }
                showsPassword = !(BiometricLock.isAvailable
                    && CredentialStore.has(address: last, on: session.baseURL))
            }
        }
    }
}
