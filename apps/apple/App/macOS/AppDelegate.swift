import AppKit
import WebKit

/// The Mac app: windows that show the server's web app (docs/architecture.md,
/// "Desktop apps"). Tabs are the web app's own, so the system's window tabs are off.
@main
@MainActor
final class AppDelegate: NSObject, NSApplicationDelegate {
    private static var shared: AppDelegate?

    static func main() {
        let app = NSApplication.shared
        let delegate = AppDelegate()
        shared = delegate
        app.delegate = delegate
        app.run()
    }

    private(set) var server: URL?
    private var windows: [BrowserWindowController] = []
    private var connect: ConnectWindowController?
    /// One store and one script bridge for every window, so they share the session
    /// as tabs of a browser do.
    private lazy var bridge = Bridge(app: self)
    private lazy var content: WKUserContentController = bridge.makeContentController()

    func applicationDidFinishLaunching(_ notification: Notification) {
        NSWindow.allowsAutomaticWindowTabbing = false
        NSApp.mainMenu = Menus.make()
        // Unit tests run inside the app; they need no window.
        guard ProcessInfo.processInfo.environment["XCTestConfigurationFilePath"] == nil else { return }
        if let saved = ServerAddress.saved {
            server = saved
            openWindow(nil)
        } else {
            changeServer(nil)
        }
        NSApp.activate()
    }

    func applicationShouldHandleReopen(_ sender: NSApplication, hasVisibleWindows flag: Bool) -> Bool {
        if !flag, connect == nil { openWindow(nil) }
        return true
    }

    func applicationSupportsSecureRestorableState(_ app: NSApplication) -> Bool { true }

    // MARK: windows

    /// A new window on `url` (the server's start page when nil), optionally with
    /// the configuration WebKit gives for `window.open`.
    @discardableResult
    func openWindow(at url: URL?, configuration: WKWebViewConfiguration? = nil) -> BrowserWindowController? {
        guard let server else {
            changeServer(nil)
            return nil
        }
        let config = configuration ?? makeConfiguration()
        let controller = BrowserWindowController(server: server, configuration: config,
                                                 load: configuration == nil ? (url ?? server) : nil,
                                                 first: windows.isEmpty)
        controller.onClose = { [weak self] closed in self?.windows.removeAll { $0 === closed } }
        if let last = windows.last?.window, let window = controller.window {
            window.setFrameTopLeftPoint(last.cascadeTopLeft(from: NSPoint(x: last.frame.minX, y: last.frame.maxY)))
        }
        windows.append(controller)
        controller.showWindow(nil)
        return controller
    }

    @objc func openWindow(_ sender: Any?) {
        openWindow(at: nil)
    }

    private func makeConfiguration() -> WKWebViewConfiguration {
        let config = WKWebViewConfiguration()
        config.websiteDataStore = .default()
        config.userContentController = content
        config.applicationNameForUserAgent = "CandelaDesktop/\(Bundle.main.shortVersion)"
        config.preferences.isElementFullscreenEnabled = true
        config.preferences.javaScriptCanOpenWindowsAutomatically = false
        return config
    }

    /// Asks for the server (first start, or the menu). A new server closes the
    /// windows of the old one.
    @objc func changeServer(_ sender: Any?) {
        if let connect {
            connect.showWindow(nil)
            return
        }
        let controller = ConnectWindowController(current: server, canCancel: server != nil)
        controller.onDone = { [weak self] picked in
            guard let self else { return }
            self.connect = nil
            guard let picked else {
                if self.windows.isEmpty, self.server == nil { NSApp.terminate(nil) }
                return
            }
            let changed = picked != self.server
            ServerAddress.save(picked)
            self.server = picked
            if changed {
                for window in self.windows { window.close() }
                self.windows.removeAll()
            }
            if self.windows.isEmpty { self.openWindow(at: nil) }
        }
        connect = controller
        controller.showWindow(nil)
    }

    /// The window that shows `webView`, for the bridge.
    func window(of webView: WKWebView?) -> BrowserWindowController? {
        windows.first { $0.webView === webView }
    }
}

extension Bundle {
    var shortVersion: String {
        object(forInfoDictionaryKey: "CFBundleShortVersionString") as? String ?? "0"
    }
}
