import SwiftUI

/// Badges we draw ourselves for markets that have no logo: a stock index by the
/// number in its name, a US Treasury future by the years of its bond
/// (docs/data-providers.md, "Drawn badges").
///
/// A copy of the web app's `apps/web/src/ui/marketBadge.ts`, which decides which
/// symbol gets which badge. `MarketBadgeTests` reads that file and fails when the
/// tables or the characters here differ, so change both together.
struct MarketBadge: Equatable {
    let text: String
    /// The disc, `#RRGGBB`. White on it has a contrast of at least 4.5.
    let color: String

    struct Market {
        let text: String
        let color: String
        /// Futures on it: the exchange (`CME` or `CBOT`) and the roots, micro contracts included.
        var exchange: String?
        var roots: [String] = []
        /// Yahoo's names of the index itself.
        var indices: [String] = []
    }

    private static let rates = "#546070"

    /// One number stands for one index; see the web file for which index keeps
    /// its letter where two share a number.
    static let markets: [Market] = [
        Market(text: "500", color: "#C62828", exchange: "CME", roots: ["ES", "MES"], indices: ["^GSPC", "^SPX"]),
        Market(text: "100", color: "#1565C0", exchange: "CME", roots: ["NQ", "MNQ"], indices: ["^NDX"]),
        Market(text: "30", color: "#00737A", exchange: "CBOT", roots: ["YM", "MYM"], indices: ["^DJI"]),
        Market(text: "2K", color: "#7A3EA8", exchange: "CME", roots: ["RTY", "M2K"], indices: ["^RUT"]),
        Market(text: "225", color: "#AD1457", exchange: "CME", roots: ["NKD"], indices: ["^N225"]),
        Market(text: "40", color: "#8A5A00", indices: ["^GDAXI"]),
        Market(text: "50", color: "#3F51B5", indices: ["^STOXX50E"]),
        Market(text: "200", color: "#2E7D32", indices: ["^AXJO"]),
        Market(text: "2Y", color: rates, exchange: "CBOT", roots: ["ZT"]),
        Market(text: "5Y", color: rates, exchange: "CBOT", roots: ["ZF"], indices: ["^FVX"]),
        Market(text: "10Y", color: rates, exchange: "CBOT", roots: ["ZN", "TN"], indices: ["^TNX"]),
        Market(text: "30Y", color: rates, exchange: "CBOT", roots: ["ZB", "UB"], indices: ["^TYX"]),
    ]

    /// By `^GSPC`, and by `CME ES`.
    private static let byName: [String: MarketBadge] = {
        var out: [String: MarketBadge] = [:]
        for market in markets {
            let badge = MarketBadge(text: market.text, color: market.color)
            for index in market.indices { out[index] = badge }
            if let exchange = market.exchange {
                for root in market.roots { out["\(exchange) \(root)"] = badge }
            }
        }
        return out
    }()

    /// How a provider writes a future: the root, then which contract (as in
    /// crates/market/src/databento/catalog.rs and crates/market/src/exchange.rs).
    private enum Contract {
        /// `NQ1!`, behind the exchange
        nonisolated(unsafe) static let exchange = /^([A-Z0-9]+)[1-9]!$/
        /// `ES.c.0`, `ESZ6`
        nonisolated(unsafe) static let databento = /^([A-Z0-9]+)(?:\.[cvn]\.[0-9]|[FGHJKMNQUVXZ][0-9])$/
        /// `ES=F`
        nonisolated(unsafe) static let yahooFront = /^([A-Z0-9]+)=F$/
        /// `ESZ26.CME`
        nonisolated(unsafe) static let yahooMonth = /^([A-Z0-9]+)[FGHJKMNQUVXZ][0-9]{2}\.(CME|CBT)$/
    }

    /// The badge of a symbol; nil for whatever is not certain.
    static func of(_ symbol: String) -> MarketBadge? {
        let provider: Substring
        let ticker: Substring
        if let colon = symbol.firstIndex(of: ":") {
            provider = symbol[..<colon]
            ticker = symbol[symbol.index(after: colon)...]
        } else {
            provider = ""
            ticker = Substring(symbol)
        }
        func future(_ root: Substring?, _ exchange: String? = nil) -> MarketBadge? {
            guard let root else { return nil }
            if let exchange { return byName["\(exchange) \(root)"] }
            return byName["CME \(root)"] ?? byName["CBOT \(root)"]
        }
        switch provider {
        case "CME", "CBOT":
            return future(ticker.wholeMatch(of: Contract.exchange)?.1, String(provider))
        case "DATABENTO":
            return future(ticker.wholeMatch(of: Contract.databento)?.1)
        case "YAHOO":
            if ticker.hasPrefix("^") { return byName[String(ticker)] }
            if let month = ticker.wholeMatch(of: Contract.yahooMonth) {
                return future(month.1, month.2 == "CBT" ? "CBOT" : "CME")
            }
            return future(ticker.wholeMatch(of: Contract.yahooFront)?.1)
        default:
            return nil
        }
    }

    // MARK: drawing

    /// Side of the square a badge is drawn in; the disc fills it.
    static let box: Double = 36
    /// Line width of the characters, before the scale.
    static let stroke: Double = 3
    /// Centre lines run from 0 to 13, so with the stroke a character is 16 high.
    static let top = -stroke / 2
    static let bottom = 13 + stroke / 2
    /// Between the centre lines of two characters.
    static let gap: Double = 5

    struct Glyph {
        /// Between the centre lines at its left and right edge.
        let width: Double
        /// Lines of `stroke`, butt caps; `${TOP}` and `${BOTTOM}` as in the web file.
        let lines: String
        /// Filled: slanted strokes `(x1, y1, x2, y2)`, so that they end level with the others.
        var solid: [(Double, Double, Double, Double)] = []

        var linePath: String {
            lines.replacingOccurrences(of: "${TOP}", with: MarketBadge.number(MarketBadge.top))
                .replacingOccurrences(of: "${BOTTOM}", with: MarketBadge.number(MarketBadge.bottom))
        }
    }

    /// Our own narrow, heavy characters, drawn for 18 px.
    static let glyphs: [Character: Glyph] = [
        "0": Glyph(width: 6.2, lines: "M0 3.4A3.1 3.4 0 0 1 6.2 3.4V9.6A3.1 3.4 0 0 1 0 9.6z"),
        "1": Glyph(width: 3.4, lines: "M0 3.1L3.4 .4M3.4 ${TOP}V${BOTTOM}"),
        "2": Glyph(width: 6.2, lines: "M0 3.6V3.2A3.1 3.2 0 0 1 6.2 3.2C6.2 5.4 4.6 7 .4 12.6V13H7.4"),
        "3": Glyph(width: 6.2,
                   lines: "M.1 3.1A3 3 0 0 1 3 0A2.95 2.95 0 0 1 3 6H1.9M3 6A3.2 3.5 0 0 1 3 13A3.1 3.2 0 0 1 -.1 9.8"),
        "4": Glyph(width: 7, lines: "M.2 9H8.2M5.4 5.2V${BOTTOM}", solid: [(4.6, top, 0.2, 10.5)]),
        "5": Glyph(width: 6.2,
                   lines: "M6.3 0H1V6.7M1.6 6C2 5.4 2.5 5 3.1 5A3.1 3.5 0 0 1 6.2 8.5V9.6A3.1 3.4 0 0 1 3.1 13A3.1 3 0 0 1 .1 10.6"),
        "K": Glyph(width: 6.2, lines: "M0 ${TOP}V${BOTTOM}",
                   solid: [(6.1, top, 0.9, 7.6), (2.6, 4.6, 6.4, bottom)]),
        "Y": Glyph(width: 6.2, lines: "M3.1 6V${BOTTOM}",
                   solid: [(-0.2, top, 3.1, 7.6), (6.4, top, 3.1, 7.6)]),
    ]

    /// A straight stroke with horizontal ends, as `slant()` in the web file.
    static func slant(_ x1: Double, _ y1: Double, _ x2: Double, _ y2: Double) -> Path {
        let (dx, dy) = (x2 - x1, y2 - y1)
        let half = stroke / 2 * (dx * dx + dy * dy).squareRoot() / abs(dy)
        let round = { (v: Double) in (v * 100).rounded() / 100 }
        var path = Path()
        path.move(to: CGPoint(x: round(x1 - half), y: y1))
        path.addLine(to: CGPoint(x: round(x1 + half), y: y1))
        path.addLine(to: CGPoint(x: round(x2 + half), y: y2))
        path.addLine(to: CGPoint(x: round(x2 - half), y: y2))
        path.closeSubpath()
        return path
    }

    /// The way JavaScript prints a number: `-1.5`, `14.5`, `3`.
    static func number(_ v: Double) -> String {
        v == v.rounded() ? String(Int(v)) : String(v)
    }

    /// The characters as paths in a `box` square: (strokes, fills).
    static func paths(_ text: String) -> (lines: Path, solid: Path)? {
        let chars = text.compactMap { glyphs[$0] }
        guard chars.count == text.count, !chars.isEmpty else { return nil }
        let width = chars.reduce(-gap) { $0 + $1.width + gap }
        let scale = text.count > 2 ? 0.9 : 1.06
        var lines = Path()
        var solid = Path()
        var x = -width / 2
        for glyph in chars {
            let move = CGAffineTransform(translationX: x, y: -6.5)
            lines.addPath(SVGPath.parse(glyph.linePath), transform: move)
            for s in glyph.solid { solid.addPath(slant(s.0, s.1, s.2, s.3), transform: move) }
            x += glyph.width + gap
        }
        let place = CGAffineTransform(scaleX: scale, y: scale)
            .concatenating(CGAffineTransform(translationX: box / 2, y: box / 2))
        return (lines.applying(place), solid.applying(place))
    }
}

extension Color {
    /// `#RRGGBB`; black for anything else.
    init(badgeHex hex: String) {
        let value = UInt32(hex.dropFirst(), radix: 16) ?? 0
        self.init(red: Double(value >> 16 & 0xFF) / 255, green: Double(value >> 8 & 0xFF) / 255,
                  blue: Double(value & 0xFF) / 255)
    }
}

/// A market's badge: white characters on its coloured disc.
struct MarketBadgeView: View {
    let badge: MarketBadge
    var size: CGFloat = 32

    var body: some View {
        Canvas { ctx, canvas in
            let k = canvas.width / MarketBadge.box
            ctx.fill(Circle().path(in: CGRect(origin: .zero, size: canvas)), with: .color(Color(badgeHex: badge.color)))
            guard let drawn = MarketBadge.paths(badge.text) else { return }
            let scale = CGAffineTransform(scaleX: k, y: k)
            let glyphScale = badge.text.count > 2 ? 0.9 : 1.06
            ctx.stroke(drawn.lines.applying(scale), with: .color(.white),
                       style: StrokeStyle(lineWidth: MarketBadge.stroke * glyphScale * k, lineCap: .butt,
                                          lineJoin: .miter, miterLimit: 4))
            ctx.fill(drawn.solid.applying(scale), with: .color(.white))
        }
        .frame(width: size, height: size)
        .accessibilityHidden(true)
    }
}
