import SwiftUI
import CandelaCore

/// Server, then sign in / create account / forgot password.
public struct SignInView: View {
    @Environment(AppModel.self) private var app
    public init() {}

    public var body: some View {
        NavigationStack {
            Group {
                if app.phase == .needsServer || app.server == nil {
                    ServerForm()
                } else {
                    AccountForm()
                }
            }
            #if os(macOS)
            .formStyle(.grouped)
            .frame(maxWidth: 460)
            .frame(maxWidth: .infinity, maxHeight: .infinity)
            #endif
        }
    }
}

/// The first step: which Candela server.
struct ServerForm: View {
    @Environment(AppModel.self) private var app
    @State private var address = ""
    @State private var busy = false
    @State private var error: String?

    var body: some View {
        Form {
            Section {
                TextField("Address", text: $address, prompt: Text(verbatim: "candela.example.org"))
                    .textContentType(.URL)
                    .autocorrectionDisabled()
                    #if os(iOS)
                    .keyboardType(.URL)
                    .textInputAutocapitalization(.never)
                    #endif
                    .onSubmit(connect)
                    .accessibilityLabel("Server address")
            } header: {
                Text("Server")
            } footer: {
                Text("The address of your Candela server, for example the one a friend runs. The app checks that a Candela server answers there.")
            }
            if let error {
                Section { Text(error).foregroundStyle(Color.Candela.down) }
            }
            Section {
                Button(action: connect) {
                    HStack {
                        Text("Connect")
                        if busy { Spacer(); ProgressView() }
                    }
                }
                .disabled(busy || address.trimmingCharacters(in: .whitespaces).isEmpty)
                if app.server != nil {
                    Button("Cancel", role: .cancel) { Task { await app.resume() } }
                }
            }
        }
        .navigationTitle("Candela")
        .onAppear {
            if address.isEmpty, let server = app.server { address = server }
            error = app.notice
        }
    }

    private func connect() {
        busy = true
        error = nil
        Task {
            defer { busy = false }
            do {
                try await app.connect(to: address)
            } catch {
                self.error = errorText(error)
            }
        }
    }
}

/// Sign in, with links to create an account and reset the password.
struct AccountForm: View {
    @Environment(AppModel.self) private var app
    @State private var identifier = ""
    @State private var password = ""
    @State private var busy = false
    @State private var error: String?
    @State private var info: String?

    var body: some View {
        Form {
            if let notice = app.notice {
                Section { Text(notice).foregroundStyle(.secondary) }
            }
            Section {
                TextField("Username or email", text: $identifier)
                    .textContentType(.username)
                    .autocorrectionDisabled()
                    #if os(iOS)
                    .textInputAutocapitalization(.never)
                    #endif
                SecureField("Password", text: $password)
                    .textContentType(.password)
                    .onSubmit(signIn)
            } footer: {
                if let server = app.server {
                    HStack(spacing: 4) {
                        Text(server)
                        Button("Change") { app.changeServer() }
                            .buttonStyle(.borderless)
                    }
                    .font(.footnote)
                }
            }
            if let error {
                Section { Text(error).foregroundStyle(Color.Candela.down) }
            }
            if let info {
                Section { Text(info) }
            }
            Section {
                Button(action: signIn) {
                    HStack {
                        Text("Sign In")
                        if busy { Spacer(); ProgressView() }
                    }
                }
                .disabled(busy || identifier.isEmpty || password.isEmpty)
                NavigationLink("Create Account") { RegisterForm() }
                NavigationLink("Forgot Password") { EmailForm(kind: .forgot) }
                NavigationLink("Resend Verification Email") { EmailForm(kind: .verify) }
            }
        }
        .navigationTitle("Sign In")
    }

    private func signIn() {
        guard !identifier.isEmpty, !password.isEmpty else { return }
        busy = true
        error = nil
        Task {
            defer { busy = false }
            do {
                try await app.signIn(identifier: identifier.trimmingCharacters(in: .whitespaces), password: password)
                password = ""
            } catch {
                self.error = errorText(error)
            }
        }
    }
}

struct RegisterForm: View {
    @Environment(AppModel.self) private var app
    @Environment(\.dismiss) private var dismiss
    @State private var email = ""
    @State private var username = ""
    @State private var password = ""
    @State private var busy = false
    @State private var error: String?
    @State private var done = false

    var body: some View {
        Form {
            if done {
                Section {
                    Text("Check your inbox: we sent a link to \(email). Open it, then sign in.")
                    Button("Back to Sign In") { dismiss() }
                }
            } else {
                Section {
                    TextField("Email", text: $email)
                        .textContentType(.emailAddress)
                        .autocorrectionDisabled()
                        #if os(iOS)
                        .keyboardType(.emailAddress)
                        .textInputAutocapitalization(.never)
                        #endif
                    TextField("Username", text: $username)
                        .textContentType(.username)
                        .autocorrectionDisabled()
                        #if os(iOS)
                        .textInputAutocapitalization(.never)
                        #endif
                    SecureField("Password", text: $password)
                        .textContentType(.newPassword)
                } footer: {
                    Text("At least 8 characters.")
                }
                if let error {
                    Section { Text(error).foregroundStyle(Color.Candela.down) }
                }
                Section {
                    Button("Create Account") {
                        busy = true
                        error = nil
                        Task {
                            defer { busy = false }
                            do {
                                try await app.register(email: email, username: username, password: password)
                                done = true
                            } catch {
                                self.error = errorText(error)
                            }
                        }
                    }
                    .disabled(busy || email.isEmpty || username.isEmpty || password.count < 8)
                }
            }
        }
        .navigationTitle("Create Account")
    }
}

struct EmailForm: View {
    enum Kind { case forgot, verify }
    let kind: Kind
    @Environment(AppModel.self) private var app
    @State private var email = ""
    @State private var busy = false
    @State private var message: String?

    var body: some View {
        Form {
            Section {
                TextField("Email", text: $email)
                    .textContentType(.emailAddress)
                    .autocorrectionDisabled()
                    #if os(iOS)
                    .keyboardType(.emailAddress)
                    .textInputAutocapitalization(.never)
                    #endif
            } footer: {
                Text(kind == .forgot
                     ? "We send a link to set a new password. It opens the web app."
                     : "We send the link to verify your email address again.")
            }
            if let message {
                Section { Text(message) }
            }
            Section {
                Button(kind == .forgot ? "Send Reset Link" : "Send Link") {
                    busy = true
                    Task {
                        defer { busy = false }
                        do {
                            if kind == .forgot {
                                try await app.forgotPassword(email: email)
                            } else {
                                try await app.resendVerification(email: email)
                            }
                            message = String(localized: "If an account uses this address, an email is on its way.")
                        } catch {
                            message = errorText(error)
                        }
                    }
                }
                .disabled(busy || email.isEmpty)
            }
        }
        .navigationTitle(kind == .forgot ? "Forgot Password" : "Verify Email")
    }
}
