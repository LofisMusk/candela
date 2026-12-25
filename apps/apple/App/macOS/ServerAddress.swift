import Foundation

/// The Candela server whose web app the windows show, as people type it.
/// Foundation only, so the tests can build it without the app.
enum ServerAddress {
    static let defaultServer = "candelatrade.online"
    private static let key = "server.v1"

    /// The server picked last, if any.
    static var saved: URL? {
        UserDefaults.standard.string(forKey: key).flatMap(parse)
    }

    static func save(_ url: URL) {
        UserDefaults.standard.set(url.absoluteString, forKey: key)
    }

    /// `host`, `host:port` or a whole address; `https`, or plain `http` for this
    /// computer only. A pasted `/healthz` or `/api/v1` is dropped, a path under
    /// which the server runs is kept. Always ends in `/`.
    static func parse(_ text: String) -> URL? {
        var text = text.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !text.isEmpty, !text.contains(where: \.isWhitespace) else { return nil }
        if !text.contains("://") {
            let authority = text.split(separator: "/", maxSplits: 1).first.map(String.init) ?? text
            text = (isLocal(hostOf(authority)) ? "http://" : "https://") + text
        }
        guard var parts = URLComponents(string: text),
              let scheme = parts.scheme?.lowercased(),
              let host = parts.host?.lowercased(), !host.isEmpty,
              scheme == "https" || (scheme == "http" && isLocal(host)),
              parts.user == nil, parts.password == nil
        else { return nil }
        var path = parts.path
        while path.hasSuffix("/") { path.removeLast() }
        for suffix in ["/healthz", "/api/v1"] where path.hasSuffix(suffix) {
            path.removeLast(suffix.count)
        }
        while path.hasSuffix("/") { path.removeLast() }
        parts.scheme = scheme
        parts.host = host
        parts.path = path + "/"
        parts.query = nil
        parts.fragment = nil
        return parts.url
    }

    /// What to show in the field for a saved server: the host, with the scheme
    /// only when it is not `https`.
    static func display(_ url: URL) -> String {
        var text = url.absoluteString
        if text.hasPrefix("https://") { text.removeFirst("https://".count) }
        while text.hasSuffix("/") { text.removeLast() }
        return text
    }

    /// Whether `url` is on the server's origin (scheme, host and port).
    static func sameOrigin(_ url: URL?, _ server: URL) -> Bool {
        guard let url, let host = url.host?.lowercased() else { return false }
        return url.scheme?.lowercased() == server.scheme && host == server.host
            && port(url) == port(server)
    }

    static func port(_ url: URL) -> Int {
        url.port ?? (url.scheme?.lowercased() == "http" ? 80 : 443)
    }

    static func isLocal(_ host: String) -> Bool {
        let host = host.lowercased()
        return ["localhost", "127.0.0.1", "::1", "[::1]"].contains(host) || host.hasSuffix(".localhost")
    }

    private static func hostOf(_ authority: String) -> String {
        if authority.hasPrefix("[") { return String(authority.prefix { $0 != "]" }) + "]" }
        return String(authority.prefix { $0 != ":" })
    }

    enum Probe: Equatable {
        case ok
        case notCandela
        case unreachable(String)
    }

    /// Asks `GET /healthz`, which a Candela server answers with `{"status":"ok"}`.
    static func probe(_ server: URL) async -> Probe {
        let config = URLSessionConfiguration.ephemeral
        config.timeoutIntervalForRequest = 8
        let session = URLSession(configuration: config)
        defer { session.finishTasksAndInvalidate() }
        guard let url = URL(string: "healthz", relativeTo: server) else { return .notCandela }
        do {
            let (data, response) = try await session.data(from: url)
            guard (response as? HTTPURLResponse)?.statusCode == 200,
                  let body = try? JSONSerialization.jsonObject(with: data) as? [String: Any],
                  body["status"] as? String == "ok"
            else { return .notCandela }
            return .ok
        } catch {
            var reason = error.localizedDescription
            // macOS answers "offline" when it blocks a server on the local network
            // (a home server, or a domain that resolves to one) for this app.
            if (error as? URLError)?.code == .notConnectedToInternet, !isLocal(server.host ?? "") {
                reason += " If the server is on your local network, allow Candela in System Settings → "
                    + "Privacy & Security → Local Network."
            }
            return .unreachable(reason)
        }
    }
}
