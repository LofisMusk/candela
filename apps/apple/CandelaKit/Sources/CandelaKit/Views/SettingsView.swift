import SwiftUI
import CandelaCore

/// The Mac's Settings window: account and server.
public struct SettingsView: View {
    @Environment(AppModel.self) private var app
    public init() {}

    public var body: some View {
        Form {
            AccountSection()
        }
        .formStyle(.grouped)
    }
}

/// Who is signed in, on which server, and the way out.
struct AccountSection: View {
    @Environment(AppModel.self) private var app

    var body: some View {
        Section("Account") {
            if case let .signedIn(user) = app.phase {
                LabeledContent("Username", value: user.username)
                LabeledContent("Email", value: user.email)
            }
            LabeledContent("Server", value: app.server ?? "—")
            LabeledContent("Connection", value: linkText)
            Button("Sign Out", role: .destructive) { Task { await app.signOut() } }
        }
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
