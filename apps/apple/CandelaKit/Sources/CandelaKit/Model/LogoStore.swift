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

/// Logos of the symbols on screen (`GET /logos`), in memory only. Elbstream's
/// pictures are loaded from them directly and never written anywhere
/// (docs/api-market.md#logos-at-elbstream).
@MainActor
@Observable
public final class LogoStore {
    private(set) var logos: [String: LogoState] = [:]

    @ObservationIgnored private var core: CandelaCore?
    @ObservationIgnored private var asked: [String: Date] = [:]
    @ObservationIgnored private let session: URLSession = {
        let config = URLSessionConfiguration.default
        config.httpAdditionalHeaders = ["Accept": "image/*"]
        return URLSession(configuration: config)
    }()

    func attach(_ core: CandelaCore) {
        guard self.core !== core else { return }
        reset()
        self.core = core
    }

    func reset() {
        logos = [:]
        asked = [:]
        core = nil
    }

    /// Loads the logo of `symbol` unless it is known or was asked for lately.
    /// `freeOnly` for symbols the user did not pick (search results).
    func load(_ symbol: String, exchange: String?, freeOnly: Bool) {
        guard let core else { return }
        if let at = asked[symbol], Date().timeIntervalSince(at) < 60 { return }
        if case .image = logos[symbol] { return }
        if case .elbstream = logos[symbol] { return }
        asked[symbol] = Date()
        Task { [weak self] in
            guard let answer = try? await core.logo(symbol: symbol, freeOnly: freeOnly, exchange: exchange) else { return }
            await self?.apply(answer, for: symbol, core: core)
        }
    }

    /// Whether any of `symbols` shows an Elbstream picture (the credit must be on screen).
    func anyElbstream(_ symbols: [String]) -> Bool {
        symbols.contains { if case .elbstream = logos[$0] { true } else { false } }
    }

    private func apply(_ answer: SymbolLogo, for symbol: String, core: CandelaCore) async {
        guard self.core === core else { return }
        switch answer {
        case let .image(bytes, maxAgeSecs):
            if let image = Self.image(Data(bytes)) {
                logos[symbol] = .image(image)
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
            logos[symbol] = .missing
            // 0: the server is still looking; ask again when it is on screen next.
            if maxAgeSecs == 0 { asked[symbol] = Date().addingTimeInterval(-50) }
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
