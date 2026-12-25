import SwiftUI
import CandelaCore

/// Chooses between starting, sign-in and the app.
public struct RootView<Content: View>: View {
    @Environment(AppModel.self) private var app
    @Environment(\.scenePhase) private var scenePhase
    let content: () -> Content

    public init(@ViewBuilder content: @escaping () -> Content) {
        self.content = content
    }

    public var body: some View {
        Group {
            switch app.phase {
            case .starting:
                ProgressView().controlSize(.large)
            case .needsServer, .signedOut:
                SignInView()
            case .signedIn:
                content()
            }
        }
        .task { await app.start() }
        .onChange(of: scenePhase) { _, phase in
            if phase == .active { app.wake() }
        }
    }
}
