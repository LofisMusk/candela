import Foundation
import Observation
import CandelaCore

#if canImport(UIKit)
import UIKit
#endif

/// The app's state: which server, who is signed in, what is on the chart.
/// One instance for the app's life, on the main actor.
@MainActor
@Observable
public final class AppModel {
    /// Where the app is.
    public enum Phase: Equatable {
        /// Resuming the stored session.
        case starting
        /// No server picked yet, or the user is changing it.
        case needsServer
        /// A server, nobody signed in.
        case signedOut
        /// Signed in.
        case signedIn(UserInfo)
    }

    public private(set) var phase: Phase = .starting
    /// The core of the picked server.
    public private(set) var core: CandelaCore?
    /// The picked server's address.
    public private(set) var server: String?
    /// Set when the stored session could not be resumed for a transient reason.
    public private(set) var offlineMessage: String?
    /// The live connection.
    public private(set) var link: LinkState = .idle
    /// A message about the session for the sign-in screen (session expired).
    public var notice: String?

    /// Live quotes for lists.
    public let quotes = QuoteStore()
    /// The watchlist.
    public let watchlist = WatchlistModel()
    /// Paper trading.
    public let trade = TradeModel()
    /// Alerts.
    public let alerts = AlertsModel()
    /// Logos of symbols.
    public let logos = LogoStore()

    /// The server the app uses until the user picks another one.
    public static let defaultServer = "https://candelatrade.online"

    /// The symbol on the chart.
    public var symbol: String {
        didSet { defaults.set(symbol, forKey: Keys.symbol) }
    }
    /// The chart's timeframe (Pine notation).
    public var timeframe: String {
        didSet { defaults.set(timeframe, forKey: Keys.timeframe) }
    }

    private let defaults: UserDefaults
    private let secrets = KeychainStore()
    private var loops: [Task<Void, Never>] = []

    private enum Keys {
        static let server = "candela.server.v1"
        static let symbol = "candela.chart.symbol"
        static let timeframe = "candela.chart.timeframe"
    }

    public init(defaults: UserDefaults = .standard) {
        self.defaults = defaults
        symbol = defaults.string(forKey: Keys.symbol) ?? "BINANCE:BTCUSDT"
        timeframe = defaults.string(forKey: Keys.timeframe) ?? "60"
        server = defaults.string(forKey: Keys.server)
    }

    /// At launch: resume the stored session of the stored server.
    public func start() async {
        let server = server ?? Self.defaultServer
        do {
            try open(server: server)
        } catch {
            phase = .needsServer
            notice = errorText(error)
            return
        }
        await resume()
    }

    /// Tries the stored session again (after being offline).
    public func resume() async {
        guard let core else { return }
        phase = .starting
        do {
            if let user = try await core.resume() {
                offlineMessage = nil
                signedIn(user)
            } else {
                phase = .signedOut
            }
        } catch FfiError.Transient(_, let message) {
            // Offline is not signed out: keep the user and try later.
            offlineMessage = message
            if let user = core.currentUser() { signedIn(user) } else { phase = .signedOut }
        } catch {
            phase = .signedOut
            notice = errorText(error)
        }
    }

    /// Checks `address` and makes it the server. Signs out of the old one first.
    @discardableResult
    public func connect(to address: String) async throws -> ServerDetails {
        let details = try await checkServer(address: address)
        if let core, server != details.url {
            try? await core.signOut()
        }
        try open(server: details.url)
        defaults.set(details.url, forKey: Keys.server)
        phase = .signedOut
        return details
    }

    /// Shows the server step again.
    public func changeServer() {
        phase = .needsServer
    }

    /// Signs in with a username or email and the password.
    public func signIn(identifier: String, password: String) async throws {
        guard let core else { throw FfiError.Failed(code: "no_server", message: "Pick a server first.", fields: []) }
        let user = try await core.signIn(identifier: identifier, password: password)
        notice = nil
        signedIn(user)
    }

    /// Creates an account on the server.
    public func register(email: String, username: String, password: String) async throws {
        guard let core else { return }
        try await core.register(email: email, username: username, password: password)
    }

    /// Sends a password reset email.
    public func forgotPassword(email: String) async throws {
        try await core?.forgotPassword(email: email)
    }

    /// Sends the verification email again.
    public func resendVerification(email: String) async throws {
        try await core?.resendVerification(email: email)
    }

    /// Signs out.
    public func signOut() async {
        try? await core?.signOut()
        signedOut(expired: false)
    }

    /// The app came to the foreground or the network changed.
    public func wake() {
        core?.wake()
    }

    // MARK: - private

    private func open(server address: String) throws {
        for loop in loops { loop.cancel() }
        loops = []
        quotes.reset()
        let core = try CandelaCore(server: address, userAgent: Self.userAgent,
                                   dataDir: Self.dataDirectory(), secrets: secrets)
        self.core = core
        server = core.server()
        loops.append(Task { [weak self] in
            while let change = await core.nextSessionChange() {
                guard let self, self.core === core else { return }
                switch change {
                case let .signedIn(user): self.signedIn(user)
                case let .signedOut(expired): self.signedOut(expired: expired)
                case let .notSaved(message): self.notice = message
                }
            }
        })
        loops.append(Task { [weak self] in
            while let state = await core.nextLinkState() {
                guard let self, self.core === core else { return }
                self.link = state
            }
        })
    }

    private func signedIn(_ user: UserInfo) {
        phase = .signedIn(user)
        guard let core else { return }
        quotes.attach(core)
        logos.attach(core, server: server ?? "")
        watchlist.attach(core, quotes: quotes)
        trade.attach(core, scope: "\(server ?? "")|\(user.id)")
        alerts.attach(core)
    }

    private func signedOut(expired: Bool) {
        if case .signedIn = phase {
            phase = .signedOut
            if expired { notice = String(localized: "Your session ended. Sign in again.") }
        }
        quotes.reset()
        logos.reset()
        watchlist.reset()
        trade.reset()
        alerts.reset()
    }

    private static var userAgent: String {
        let version = Bundle.main.object(forInfoDictionaryKey: "CFBundleShortVersionString") as? String ?? "0"
        #if os(iOS)
        let os = "iOS \(UIDevice.current.systemVersion); \(UIDevice.current.model)"
        #else
        let v = ProcessInfo.processInfo.operatingSystemVersion
        let os = "macOS \(v.majorVersion).\(v.minorVersion)"
        #endif
        return "Candela/\(version) (\(os))"
    }

    private static func dataDirectory() -> String? {
        guard let base = FileManager.default.urls(for: .applicationSupportDirectory, in: .userDomainMask).first
        else { return nil }
        let dir = base.appendingPathComponent("Candela", isDirectory: true)
        try? FileManager.default.createDirectory(at: dir, withIntermediateDirectories: true)
        return dir.path
    }
}
