import SwiftUI
import CandelaKit

/// The iPhone and iPad app. The Mac app is a shell around the web app (`App/macOS`).
@main
struct CandelaApp: App {
    @State private var app = AppModel()

    var body: some Scene {
        WindowGroup {
            RootView { MainView() }
                .environment(app)
                .tint(Color.Candela.accent)
        }
    }
}
