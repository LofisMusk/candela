import SwiftUI
import CandelaCore

/// Account, notifications and the rest.
struct MoreView: View {
    @Environment(AppModel.self) private var app
    @State private var confirmSignOut = false

    var body: some View {
        ScrollView {
            VStack(spacing: 0) {
                if case let .signedIn(user) = app.phase {
                    HStack(spacing: 12) {
                        Text(String(user.username.prefix(1)).uppercased())
                            .font(.title3.weight(.semibold))
                            .foregroundStyle(.white)
                            .frame(width: 44, height: 44)
                            .background(Color.Candela.accent, in: Circle())
                        VStack(alignment: .leading, spacing: 2) {
                            Text(user.username)
                                .font(.headline)
                                .foregroundStyle(Color.Candela.textPrimary)
                            Text(user.email)
                                .font(.subheadline)
                                .foregroundStyle(Color.Candela.textSecondary)
                        }
                        Spacer()
                    }
                    .padding(16)
                    Hairline()
                }
                MenuLink(title: "Notifications", icon: "bell.badge", detail: nil) { NotificationsView() }
                MenuHeader(title: "About")
                MenuRowLabel(title: "Server", icon: "server.rack", detail: serverHost)
                MenuRowLabel(title: "Connection", icon: "dot.radiowaves.left.and.right", detail: linkText)
                MenuRowLabel(title: "Version", icon: "info.circle",
                             detail: Bundle.main.object(forInfoDictionaryKey: "CFBundleShortVersionString") as? String ?? "—")
                Button { confirmSignOut = true } label: { Text("Sign Out") }
                    .buttonStyle(CandelaButtonStyle(.secondary))
                    .foregroundStyle(Color.Candela.down)
                    .padding(16)
                    .padding(.top, 16)
            }
        }
        .background(Color.Candela.bgPanel)
        .navigationTitle("More")
        .candelaScreen()
        .confirmationDialog("Sign out?", isPresented: $confirmSignOut, titleVisibility: .visible) {
            Button("Sign Out", role: .destructive) { Task { await app.signOut() } }
        }
    }

    private var serverHost: String {
        guard let server = app.server else { return "—" }
        return URL(string: server)?.host ?? server
    }

    private var linkText: String {
        switch app.link {
        case .live: String(localized: "Live")
        case .connecting: String(localized: "Connecting…")
        case .offline: String(localized: "Offline")
        case .idle: String(localized: "Idle")
        }
    }
}

/// ntfy: the Apple apps get notifications through the ntfy app (no APNs).
struct NotificationsView: View {
    @Environment(AppModel.self) private var app
    @Environment(\.openURL) private var openURL
    @State private var info: NotificationInfo?
    @State private var error: String?
    @State private var report: [String] = []
    @State private var confirmRenew = false
    @State private var busy = false

    var body: some View {
        Form {
            if let error {
                Section { Text(error).foregroundStyle(Color.Candela.down) }
            }
            if let info {
                Section {
                    Toggle("ntfy", isOn: Binding(get: { info.ntfyEnabled && info.ntfyAvailable }, set: { on in
                        run { try await app.core?.setNtfyEnabled(enabled: on) }
                    }))
                    .disabled(!info.ntfyAvailable || busy)
                    if let url = info.ntfySubscribeUrl, info.ntfyEnabled {
                        LabeledContent("Topic") {
                            Text(url).font(.footnote.monospaced()).textSelection(.enabled).lineLimit(2)
                        }
                        Button("Open in ntfy", systemImage: "arrow.up.forward.app") {
                            if let link = ntfyLink(url) { openURL(link) }
                        }
                        ShareLink(item: url) { Label("Share Topic Address", systemImage: "square.and.arrow.up") }
                        Button("New Topic…", systemImage: "arrow.triangle.2.circlepath") { confirmRenew = true }
                    }
                } header: {
                    Text("Push")
                } footer: {
                    Text(info.ntfyAvailable
                         ? "Install the ntfy app and subscribe to this topic to get alerts on this device. Whoever knows the topic can read them, so keep it to yourself."
                         : "The server has no ntfy set up.")
                }
                Section("Email") {
                    LabeledContent("Email", value: info.emailEnabled ? (info.emailAddress ?? "On") : String(localized: "Off"))
                }
                Section {
                    Button("Send Test Notification") {
                        run {
                            report = try await app.core?.testNotification() ?? []
                            return nil
                        }
                    }
                    .disabled(busy)
                    ForEach(report, id: \.self) { Text($0).font(.footnote) }
                }
            } else if error == nil {
                ProgressView()
            }
        }
        .navigationTitle("Notifications")
        .task { await load() }
        .confirmationDialog("New ntfy topic?", isPresented: $confirmRenew, titleVisibility: .visible) {
            Button("New Topic", role: .destructive) { run { try await app.core?.renewNtfyTopic() } }
        } message: {
            Text("Devices subscribed to the old topic get nothing more until they subscribe to the new one.")
        }
    }

    /// The ntfy app's own link for a subscribe address (`ntfy://host/topic`).
    private func ntfyLink(_ url: String) -> URL? {
        guard var parts = URLComponents(string: url) else { return nil }
        parts.scheme = "ntfy"
        return parts.url
    }

    private func load() async {
        do {
            info = try await app.core?.notificationSettings()
            error = nil
        } catch {
            self.error = errorText(error)
        }
    }

    private func run(_ work: @escaping () async throws -> NotificationInfo?) {
        busy = true
        Task {
            defer { busy = false }
            do {
                if let next = try await work() { info = next }
                error = nil
            } catch {
                self.error = errorText(error)
            }
        }
    }
}
