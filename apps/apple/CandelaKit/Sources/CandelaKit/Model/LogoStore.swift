import CryptoKit
import Foundation
import Observation
import SwiftUI
import CandelaCore

#if canImport(UIKit)
import UIKit
#else
import AppKit
#endif

/// A decoded logo and whether it brings its own background up to its edges
/// (then it fills the circle; else it sits on a white plate).
struct LogoPicture {
    let image: Image
    let filled: Bool
}

/// What is known about a symbol's logo.
enum LogoState {
    /// From the server; may be kept for its max age.
    case image(LogoPicture)
    /// Loaded from Elbstream; shown only next to their credit link, kept in memory only.
    case elbstream(LogoPicture)
    /// None (yet): the letter.
    case missing
}

/// Logos of the symbols on screen (`GET /logos`). The server's pictures are kept
/// on disk for their max age (`LogoDiskCache`), so they show at once on the next
/// start, the way the browser's cache does it for the web app; an old one is
/// shown while it is asked for again. Elbstream's pictures are loaded from them
/// directly and left to the HTTP cache, never written anywhere else
/// (docs/api-market.md#logos-at-elbstream).
@MainActor
@Observable
public final class LogoStore {
    private(set) var logos: [String: LogoState] = [:]

    @ObservationIgnored private var core: CandelaCore?
    @ObservationIgnored private var disk: LogoDiskCache?
    @ObservationIgnored private var asked: [String: Date] = [:]
    /// Answers "still looking" in a row, per symbol (for the retry delays).
    @ObservationIgnored private var pending: [String: Int] = [:]
    @ObservationIgnored private let session: URLSession = {
        let config = URLSessionConfiguration.default
        config.httpAdditionalHeaders = ["Accept": "image/*"]
        config.urlCache = URLCache(memoryCapacity: 4 << 20, diskCapacity: 32 << 20)
        config.requestCachePolicy = .useProtocolCachePolicy
        return URLSession(configuration: config)
    }()

    /// Seconds before asking again while the server is still looking for a logo.
    static let retryDelays: [Double] = [3, 10, 30]

    func attach(_ core: CandelaCore, server: String) {
        guard self.core !== core else { return }
        reset()
        self.core = core
        disk = LogoDiskCache(server: server)
    }

    func reset() {
        logos = [:]
        asked = [:]
        pending = [:]
        core = nil
        disk = nil
    }

    /// Loads the logo of `symbol` unless it is known or was asked for lately.
    /// `freeOnly` for symbols the user did not pick (search results).
    func load(_ symbol: String, exchange: String?, freeOnly: Bool) {
        guard let core else { return }
        if let at = asked[symbol], Date().timeIntervalSince(at) < 60 { return }
        if case .image = logos[symbol] { return }
        if case .elbstream = logos[symbol] { return }
        asked[symbol] = Date()
        if logos[symbol] == nil, let saved = disk?.read(symbol) {
            if let picture = Self.image(saved.data) {
                logos[symbol] = .image(picture)
                if saved.fresh { return }
            }
        }
        Task { [weak self] in
            guard let answer = try? await core.logo(symbol: symbol, freeOnly: freeOnly, exchange: exchange) else { return }
            await self?.apply(answer, for: symbol, core: core, exchange: exchange, freeOnly: freeOnly)
        }
    }

    /// Whether any of `symbols` shows an Elbstream picture (the credit must be on screen).
    func anyElbstream(_ symbols: [String]) -> Bool {
        symbols.contains { if case .elbstream = logos[$0] { true } else { false } }
    }

    private func apply(_ answer: SymbolLogo, for symbol: String, core: CandelaCore,
                       exchange: String?, freeOnly: Bool) async {
        guard self.core === core else { return }
        switch answer {
        case let .image(bytes, maxAgeSecs):
            pending[symbol] = nil
            let data = Data(bytes)
            if let image = Self.image(data) {
                logos[symbol] = .image(image)
                if maxAgeSecs > 0 { disk?.write(symbol, data: data, maxAge: TimeInterval(maxAgeSecs)) }
            }
            if maxAgeSecs == 0 { asked[symbol] = nil }
        case let .elbstream(url):
            guard let url = URL(string: url), url.host == "api.elbstream.com", url.scheme == "https" else { return }
            var request = URLRequest(url: url)
            request.setValue(nil, forHTTPHeaderField: "Referer")
            guard let (data, response) = try? await session.data(for: request),
                  (response as? HTTPURLResponse)?.statusCode == 200,
                  let image = Self.image(data), self.core === core
            else { return }
            logos[symbol] = .elbstream(image)
        case let .missing(maxAgeSecs):
            if case .image = logos[symbol] {} else { logos[symbol] = .missing }
            if maxAgeSecs == 0 {
                // The server is still looking (it waits about 4 s itself): ask again
                // a few times, later each time, instead of waiting for the row to
                // come back on screen.
                let tries = pending[symbol, default: 0]
                pending[symbol] = tries + 1
                asked[symbol] = nil
                guard tries < Self.retryDelays.count else { return }
                let delay = Self.retryDelays[tries]
                Task { [weak self] in
                    try? await Task.sleep(for: .seconds(delay))
                    guard let self, self.core === core else { return }
                    self.load(symbol, exchange: exchange, freeOnly: freeOnly)
                }
            } else {
                pending[symbol] = nil
                disk?.remove(symbol)
            }
        }
    }

    private static func image(_ data: Data) -> LogoPicture? {
        #if canImport(UIKit)
        guard let image = UIImage(data: data), let cg = image.cgImage else { return nil }
        return LogoPicture(image: Image(uiImage: image), filled: opaqueEdges(cg))
        #else
        guard let image = NSImage(data: data),
              let cg = image.cgImage(forProposedRect: nil, context: nil, hints: nil) else { return nil }
        return LogoPicture(image: Image(nsImage: image), filled: opaqueEdges(cg))
        #endif
    }

    /// Whether the picture is opaque just inside the middle of each edge: a round
    /// or square logo with its own background. Transparent ones get a plate.
    static func opaqueEdges(_ image: CGImage) -> Bool {
        let side = 16
        var pixels = [UInt8](repeating: 0, count: side * side * 4)
        let drawn: Bool = pixels.withUnsafeMutableBytes { buffer in
            guard let context = CGContext(data: buffer.baseAddress, width: side, height: side, bitsPerComponent: 8,
                                          bytesPerRow: side * 4, space: CGColorSpaceCreateDeviceRGB(),
                                          bitmapInfo: CGImageAlphaInfo.premultipliedLast.rawValue)
            else { return false }
            context.interpolationQuality = .medium
            context.draw(image, in: CGRect(x: 0, y: 0, width: side, height: side))
            return true
        }
        guard drawn else { return false }
        let mid = side / 2
        let points = [(mid, 1), (mid, side - 2), (1, mid), (side - 2, mid)]
        return points.allSatisfy { x, y in pixels[(y * side + x) * 4 + 3] > 230 }
    }
}

/// The server's logo pictures on disk, in the caches folder (the system may
/// empty it): one file per server and symbol, the time it expires in front of the
/// bytes. Never used for Elbstream's pictures.
struct LogoDiskCache {
    let folder: URL

    init?(server: String) {
        guard let caches = FileManager.default.urls(for: .cachesDirectory, in: .userDomainMask).first else { return nil }
        folder = caches.appending(path: "logos/\(Self.hash(server))", directoryHint: .isDirectory)
        try? FileManager.default.createDirectory(at: folder, withIntermediateDirectories: true)
    }

    /// The bytes and whether they are still within their max age.
    func read(_ symbol: String) -> (data: Data, fresh: Bool)? {
        guard let file = try? Data(contentsOf: url(symbol)), file.count > 8 else { return nil }
        let expires = file.prefix(8).withUnsafeBytes { $0.loadUnaligned(as: Int64.self) }
        return (file.dropFirst(8), Date().timeIntervalSince1970 < Double(Int64(littleEndian: expires)))
    }

    func write(_ symbol: String, data: Data, maxAge: TimeInterval) {
        var expires = Int64(Date().timeIntervalSince1970 + maxAge).littleEndian
        var file = Data(bytes: &expires, count: 8)
        file.append(data)
        try? file.write(to: url(symbol), options: .atomic)
    }

    func remove(_ symbol: String) {
        try? FileManager.default.removeItem(at: url(symbol))
    }

    private func url(_ symbol: String) -> URL {
        folder.appending(path: Self.hash(symbol))
    }

    static func hash(_ text: String) -> String {
        SHA256.hash(data: Data(text.utf8)).prefix(12).map { String(format: "%02x", $0) }.joined()
    }
}

/// Whether the screen shows Elbstream's credit link, so their pictures may be shown.
private struct ElbstreamCreditKey: EnvironmentKey {
    static let defaultValue = false
}

extension EnvironmentValues {
    var elbstreamCredit: Bool {
        get { self[ElbstreamCreditKey.self] }
        set { self[ElbstreamCreditKey.self] = newValue }
    }
}

/// A round logo, or the ticker's first letter. A logo with its own background
/// fills the circle (cropped a little so its own rim does not show); a
/// transparent one sits on a white plate.
struct SymbolLogoView: View {
    @Environment(AppModel.self) private var app
    @Environment(\.elbstreamCredit) private var credit
    let symbol: String
    var size: CGFloat = 32
    var exchange: String?
    var freeOnly = false

    var body: some View {
        if let badge = MarketBadge.of(symbol) {
            // Ours, at once; the server is not asked.
            MarketBadgeView(badge: badge, size: size)
        } else {
            logo
        }
    }

    private var logo: some View {
        Group {
            switch app.logos.logos[symbol] {
            case let .image(image):
                plate(image)
            case let .elbstream(image) where credit:
                plate(image)
            default:
                letter
            }
        }
        .frame(width: size, height: size)
        .accessibilityHidden(true)
        .task(id: symbol) {
            app.logos.load(symbol, exchange: exchange ?? app.quotes.exchanges[symbol], freeOnly: freeOnly)
        }
    }

    @ViewBuilder private func plate(_ picture: LogoPicture) -> some View {
        if picture.filled {
            picture.image.resizable().interpolation(.high).scaledToFill()
                .frame(width: size, height: size)
                .scaleEffect(1.12)
                .clipShape(Circle())
        } else {
            picture.image.resizable().interpolation(.high).scaledToFit()
                .padding(size * 0.14)
                .frame(width: size, height: size)
                .background(Color.white)
                .clipShape(Circle())
        }
    }

    private var letter: some View {
        Text(String(Format.ticker(symbol).prefix(1)))
            .font(.system(size: size * 0.45, weight: .semibold))
            .foregroundStyle(Color.Candela.textPrimary)
            .frame(width: size, height: size)
            .background(Color.Candela.surfaceRaised, in: Circle())
    }
}

/// The link Elbstream's free plan asks for wherever one of their logos shows.
struct ElbstreamCredit: View {
    var body: some View {
        if let url = URL(string: "https://elbstream.com/logos") {
            Link("Logos by Elbstream", destination: url)
                .font(.footnote)
                .foregroundStyle(Color.Candela.textSecondary)
                .frame(maxWidth: .infinity, minHeight: 32)
                .background(Color.Candela.surface)
        }
    }
}
