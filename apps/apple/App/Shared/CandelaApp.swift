import SwiftUI
import CandelaKit

@main
struct CandelaApp: App {
    @State private var app = AppModel()

    var body: some Scene {
        #if os(macOS)
        WindowGroup {
            root
        }
        .defaultSize(width: 1280, height: 800)
        .commands { CandelaCommands(app: app) }
        Settings {
            SettingsView()
                .environment(app)
                .frame(width: 460, height: 420)
        }
        #else
        WindowGroup {
            root
        }
        #endif
    }

    private var root: some View {
        RootView { MainView() }
            .environment(app)
            .tint(Color.Candela.accent)
            #if os(macOS)
            .formStyle(.grouped)
            #endif
    }
}
