import SwiftUI
import CandelaCore

/// Sign in, create an account, reset the password. The server is
/// candelatrade.online unless the user picks another one at the bottom.
public struct SignInView: View {
    @Environment(AppModel.self) private var app
    public init() {}

    public var body: some View {
        NavigationStack {
            if app.phase == .needsServer || app.server == nil {
                AuthPage { ServerForm(onDone: nil) }
            } else {
                AuthPage { AccountForm() }
            }
        }
    }
}

/// The frame of every sign-in page: the name on top, the form below, centred
/// and no wider than a phone.
struct AuthPage<Content: View>: View {
    var title: LocalizedStringKey?
    @ViewBuilder var content: () -> Content

    var body: some View {
        ScrollView {
            VStack(alignment: .leading, spacing: 0) {
                if let title {
                    Text(title)
                        .font(.title2.weight(.semibold))
                        .foregroundStyle(Color.Candela.textPrimary)
                        .padding(.top, 24)
                        .padding(.bottom, 24)
                } else {
                    Wordmark()
                        .padding(.top, 56)
                        .padding(.bottom, 40)
                }
                content()
            }
            .padding(.horizontal, 24)
            .padding(.bottom, 24)
            .frame(maxWidth: 440)
            .frame(maxWidth: .infinity)
        }
        .scrollDismissesKeyboard(.interactively)
        .background(Color.Candela.surface.ignoresSafeArea())
        #if os(iOS)
        .toolbarBackground(.hidden, for: .navigationBar)
        #endif
    }
}

/// Candela's name and what it is, in one line.
struct Wordmark: View {
    var body: some View {
        VStack(alignment: .leading, spacing: 6) {
            HStack(spacing: 10) {
                CandleMark().frame(width: 26, height: 30)
                Text(verbatim: "Candela")
                    .font(.system(size: 34, weight: .bold))
                    .foregroundStyle(Color.Candela.textPrimary)
            }
            Text("Charts, paper trading and alerts.")
                .font(.body)
                .foregroundStyle(Color.Candela.textSecondary)
        }
    }
}

/// Two candles, drawn flat: the mark next to the name.
struct CandleMark: View {
    var body: some View {
        Canvas { ctx, size in
            let w = size.width, h = size.height
            let body = w * 0.3
            func candle(x: CGFloat, top: CGFloat, bottom: CGFloat, wickTop: CGFloat, wickBottom: CGFloat, color: Color) {
                ctx.fill(Path(CGRect(x: x + body / 2 - 1, y: wickTop * h, width: 2, height: (wickBottom - wickTop) * h)), with: .color(color))
                ctx.fill(Path(roundedRect: CGRect(x: x, y: top * h, width: body, height: (bottom - top) * h), cornerRadius: 1.5), with: .color(color))
            }
            candle(x: w * 0.08, top: 0.42, bottom: 0.86, wickTop: 0.30, wickBottom: 1.0, color: Color.Candela.down)
            candle(x: w * 0.62, top: 0.14, bottom: 0.62, wickTop: 0.0, wickBottom: 0.74, color: Color.Candela.up)
        }
        .accessibilityHidden(true)
    }
}

/// Sign in, with the ways to an account and a new password.
struct AccountForm: View {
    @Environment(AppModel.self) private var app
    @State private var identifier = ""
    @State private var password = ""
    @State private var busy = false
    @State private var error: String?
    @State private var changingServer = false
    @FocusState private var focus: Field?

    enum Field { case identifier, password }

    var body: some View {
        VStack(alignment: .leading, spacing: 16) {
            if let notice = app.notice {
                FormMessage(text: notice, isError: false)
            }
            CandelaField(label: "Email or username") {
                TextField("", text: $identifier)
                    .textContentType(.username)
                    .autocorrectionDisabled()
                    #if os(iOS)
                    .keyboardType(.emailAddress)
                    .textInputAutocapitalization(.never)
                    #endif
                    .focused($focus, equals: .identifier)
                    .submitLabel(.next)
                    .onSubmit { focus = .password }
            }
            CandelaField(label: "Password") {
                SecureField("", text: $password)
                    .textContentType(.password)
                    .focused($focus, equals: .password)
                    .submitLabel(.go)
                    .onSubmit(signIn)
            }
            if let error { FormMessage(text: error) }
            Button(action: signIn) {
                if busy { ProgressView().tint(.white) } else { Text("Sign In") }
            }
            .buttonStyle(CandelaButtonStyle(.primary))
            .disabled(busy || identifier.isEmpty || password.isEmpty)
            .padding(.top, 4)
            NavigationLink { AuthPage(title: "Reset your password") { EmailForm(kind: .forgot) } } label: {
                Text("Forgot password?")
            }
            .buttonStyle(CandelaButtonStyle(.plain, height: 36))

            Hairline().padding(.vertical, 8)
            Text("New to Candela?")
                .font(.footnote)
                .foregroundStyle(Color.Candela.textSecondary)
                .frame(maxWidth: .infinity)
            NavigationLink { AuthPage(title: "Create your account") { RegisterForm() } } label: {
                Text("Create Account")
            }
            .buttonStyle(CandelaButtonStyle(.secondary))

            ServerLine { changingServer = true }
                .padding(.top, 24)
        }
        .sheet(isPresented: $changingServer) {
            NavigationStack {
                AuthPage(title: "Server") { ServerForm { changingServer = false } }
                    .toolbar {
                        ToolbarItem(placement: .cancellationAction) {
                            Button("Cancel") { changingServer = false }
                        }
                    }
            }
            .presentationDetents([.medium, .large])
        }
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

/// "Server: candelatrade.online · Change", small, at the bottom.
struct ServerLine: View {
    @Environment(AppModel.self) private var app
    let change: () -> Void

    var body: some View {
        HStack(spacing: 6) {
            Text("Server")
            Text(verbatim: host)
                .foregroundStyle(Color.Candela.textPrimary)
                .lineLimit(1)
            Button("Change", action: change)
                .foregroundStyle(Color.Candela.accent)
                .buttonStyle(.plain)
        }
        .font(.footnote)
        .foregroundStyle(Color.Candela.textSecondary)
        .frame(maxWidth: .infinity)
    }

    private var host: String {
        guard let server = app.server else { return "" }
        return URL(string: server)?.host ?? server
    }
}

/// Another Candela server, for example one a friend runs.
struct ServerForm: View {
    @Environment(AppModel.self) private var app
    /// Called once connected; `nil` when this is the whole page.
    let onDone: (() -> Void)?
    @State private var address = ""
    @State private var busy = false
    @State private var error: String?

    var body: some View {
        VStack(alignment: .leading, spacing: 16) {
            CandelaField(label: "Server address") {
                TextField("", text: $address, prompt: Text(verbatim: "candelatrade.online"))
                    .textContentType(.URL)
                    .autocorrectionDisabled()
                    #if os(iOS)
                    .keyboardType(.URL)
                    .textInputAutocapitalization(.never)
                    #endif
                    .submitLabel(.go)
                    .onSubmit(connect)
            }
            FormMessage(text: String(localized: "Most people use candelatrade.online. Change it only if someone runs Candela for you on their own server."), isError: false)
            if let error { FormMessage(text: error) }
            Button(action: connect) {
                if busy { ProgressView().tint(.white) } else { Text("Connect") }
            }
            .buttonStyle(CandelaButtonStyle(.primary))
            .disabled(busy || address.trimmingCharacters(in: .whitespaces).isEmpty)
            if address != AppModel.defaultServer {
                Button("Use candelatrade.online") {
                    address = AppModel.defaultServer
                    connect()
                }
                .buttonStyle(CandelaButtonStyle(.plain, height: 36))
            }
        }
        .onAppear {
            if address.isEmpty { address = app.server ?? AppModel.defaultServer }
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
                onDone?()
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
        VStack(alignment: .leading, spacing: 16) {
            if done {
                FormMessage(text: String(localized: "Almost done. We sent a link to \(email): open it, then sign in."), isError: false)
                Button("Back to Sign In") { dismiss() }
                    .buttonStyle(CandelaButtonStyle(.primary))
            } else {
                CandelaField(label: "Email") {
                    TextField("", text: $email)
                        .textContentType(.emailAddress)
                        .autocorrectionDisabled()
                        #if os(iOS)
                        .keyboardType(.emailAddress)
                        .textInputAutocapitalization(.never)
                        #endif
                }
                CandelaField(label: "Username") {
                    TextField("", text: $username)
                        .textContentType(.username)
                        .autocorrectionDisabled()
                        #if os(iOS)
                        .textInputAutocapitalization(.never)
                        #endif
                }
                CandelaField(label: "Password") {
                    SecureField("", text: $password)
                        .textContentType(.newPassword)
                }
                FormMessage(text: String(localized: "At least 8 characters."), isError: false)
                if let error { FormMessage(text: error) }
                Button {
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
                } label: {
                    if busy { ProgressView().tint(.white) } else { Text("Create Account") }
                }
                .buttonStyle(CandelaButtonStyle(.primary))
                .disabled(busy || email.isEmpty || username.isEmpty || password.count < 8)
            }
        }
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
        VStack(alignment: .leading, spacing: 16) {
            FormMessage(text: kind == .forgot
                        ? String(localized: "Enter your email and we send you a link to choose a new password.")
                        : String(localized: "Enter your email and we send the confirmation link again."),
                        isError: false)
            CandelaField(label: "Email") {
                TextField("", text: $email)
                    .textContentType(.emailAddress)
                    .autocorrectionDisabled()
                    #if os(iOS)
                    .keyboardType(.emailAddress)
                    .textInputAutocapitalization(.never)
                    #endif
            }
            if let message { FormMessage(text: message, isError: false) }
            Button {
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
            } label: {
                if busy { ProgressView().tint(.white) } else { Text("Send Link") }
            }
            .buttonStyle(CandelaButtonStyle(.primary))
            .disabled(busy || email.isEmpty)
            if kind == .forgot {
                NavigationLink { AuthPage(title: "Confirm your email") { EmailForm(kind: .verify) } } label: {
                    Text("Didn't get the confirmation email?")
                }
                .buttonStyle(CandelaButtonStyle(.plain, height: 36))
            }
        }
    }
}
