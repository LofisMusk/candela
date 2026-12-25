import AppKit
import WebKit

/// What the web app may ask of the shell. It finds the shell through
/// `window.candelaShell` and sends `{ v: 1, type, ... }`; messages from another
/// origin than the server's, from frames, or of a newer version are ignored
/// (docs/architecture.md, "Desktop apps").
@MainActor
final class Bridge: NSObject, WKScriptMessageHandler {
    static let name = "candela"
    static let version = 1

    private weak var app: AppDelegate?

    init(app: AppDelegate) {
        self.app = app
    }

    func makeContentController() -> WKUserContentController {
        let content = WKUserContentController()
        content.addUserScript(WKUserScript(source: Self.script, injectionTime: .atDocumentStart, forMainFrameOnly: true))
        content.add(WeakHandler(self), name: Self.name)
        return content
    }

    /// Set before the page's own scripts run.
    static let script = """
    (() => {
      const post = (message) => window.webkit.messageHandlers.\(name).postMessage(message);
      Object.defineProperty(window, "candelaShell", {
        value: Object.freeze({ version: \(version), platform: "macos", post }),
        configurable: false, enumerable: false, writable: false,
      });
    })();
    """

    func userContentController(_ controller: WKUserContentController, didReceive message: WKScriptMessage) {
        guard let app, let server = app.server, message.frameInfo.isMainFrame,
              Self.fromServer(message.frameInfo.securityOrigin, server),
              let body = message.body as? [String: Any],
              body["v"] as? Int == Self.version,
              let type = body["type"] as? String
        else { return }
        switch type {
        case "openWindow":
            if let url = Self.page(body["path"], on: server) { app.openWindow(at: url) }
        default:
            break
        }
    }

    private static func fromServer(_ origin: WKSecurityOrigin, _ server: URL) -> Bool {
        origin.protocol.lowercased() == server.scheme && origin.host.lowercased() == server.host
            && (origin.port == 0 ? (origin.protocol == "http" ? 80 : 443) : origin.port) == ServerAddress.port(server)
    }

    /// A path on the server (`/`, `/?layout=x`); nothing else opens.
    static func page(_ value: Any?, on server: URL) -> URL? {
        guard let path = value as? String else { return server }
        guard path.hasPrefix("/"), !path.hasPrefix("//"), path.count < 2048,
              let url = URL(string: String(path.dropFirst()), relativeTo: server)?.absoluteURL,
              ServerAddress.sameOrigin(url, server)
        else { return nil }
        return url
    }
}

/// `WKUserContentController` keeps its handlers; this keeps the bridge weakly.
private final class WeakHandler: NSObject, WKScriptMessageHandler {
    weak var target: (any WKScriptMessageHandler)?

    init(_ target: any WKScriptMessageHandler) {
        self.target = target
    }

    func userContentController(_ controller: WKUserContentController, didReceive message: WKScriptMessage) {
        target?.userContentController(controller, didReceive: message)
    }
}
