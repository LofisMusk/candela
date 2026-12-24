import SwiftUI
import CandelaKit

/// Menu bar commands carrying the chart's shortcuts.
struct CandelaCommands: Commands {
    let app: AppModel

    var body: some Commands {
        CommandMenu("Chart") {
            Menu("Interval") {
                ForEach(chartTimeframes, id: \.self) { tf in
                    Button(Format.timeframe(tf)) { app.timeframe = tf }
                }
            }
        }
        CommandGroup(after: .appSettings) {
            Button("Sign Out") { Task { await app.signOut() } }
        }
    }
}
