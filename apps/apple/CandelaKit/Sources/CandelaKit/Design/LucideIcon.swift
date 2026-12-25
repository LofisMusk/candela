import SwiftUI

/// Icons from Lucide (ISC licence, https://lucide.dev) that SF Symbols has no
/// match for, drawn from the same path data as the web app's `ui/lucide.ts`:
/// a 24 unit grid, stroke 2 units (1.5 pt on screen at 18 pt), round ends.
enum LucideGlyph: String {
    case magnet

    /// The icon's `d` attributes, one per `<path>`.
    var paths: [String] {
        switch self {
        case .magnet:
            [
                "m12 15 4 4",
                "M2.352 10.648a1.205 1.205 0 0 0 0 1.704l2.296 2.296a1.205 1.205 0 0 0 1.704 0l6.029-6.029a1 1 0 1 1 3 3l-6.029 6.029a1.205 1.205 0 0 0 0 1.704l2.296 2.296a1.205 1.205 0 0 0 1.704 0l6.365-6.367A1 1 0 0 0 8.716 4.282z",
                "m5 8 4 4",
            ]
        }
    }
}

/// A Lucide icon in the current foreground colour.
struct LucideIcon: View {
    let glyph: LucideGlyph
    var size: CGFloat = 18

    var body: some View {
        Canvas { ctx, canvas in
            let scale = canvas.width / 24
            let line = StrokeStyle(lineWidth: max(2 * scale, 1.5), lineCap: .round, lineJoin: .round)
            for d in glyph.paths {
                ctx.stroke(SVGPath.parse(d).applying(CGAffineTransform(scaleX: scale, y: scale)),
                           with: .foreground, style: line)
            }
        }
        .frame(width: size, height: size)
        .accessibilityHidden(true)
    }
}

/// The SVG path syntax Lucide uses (`M L H V C A Z`, absolute and relative),
/// read into a SwiftUI `Path`.
enum SVGPath {
    static func parse(_ d: String) -> Path {
        var path = Path()
        var reader = Reader(Array(d.utf8))
        var current = CGPoint.zero
        var start = CGPoint.zero
        var command: UInt8 = 0
        while true {
            reader.skipSeparators()
            if let c = reader.command() {
                command = c
            } else if reader.atEnd {
                break
            } else if command == 0 {
                break
            }
            let relative = command >= UInt8(ascii: "a")
            let base = relative ? current : .zero
            switch command | 0x20 {
            case UInt8(ascii: "m"):
                guard let p = reader.point() else { return path }
                current = CGPoint(x: base.x + p.x, y: base.y + p.y)
                start = current
                path.move(to: current)
                command = relative ? UInt8(ascii: "l") : UInt8(ascii: "L")
            case UInt8(ascii: "l"):
                guard let p = reader.point() else { return path }
                current = CGPoint(x: base.x + p.x, y: base.y + p.y)
                path.addLine(to: current)
            case UInt8(ascii: "h"):
                guard let x = reader.number() else { return path }
                current.x = base.x + x
                path.addLine(to: current)
            case UInt8(ascii: "v"):
                guard let y = reader.number() else { return path }
                current.y = base.y + y
                path.addLine(to: current)
            case UInt8(ascii: "c"):
                guard let c1 = reader.point(), let c2 = reader.point(), let p = reader.point() else { return path }
                let to = CGPoint(x: base.x + p.x, y: base.y + p.y)
                path.addCurve(to: to, control1: CGPoint(x: base.x + c1.x, y: base.y + c1.y),
                              control2: CGPoint(x: base.x + c2.x, y: base.y + c2.y))
                current = to
            case UInt8(ascii: "a"):
                guard let rx = reader.number(), let ry = reader.number(), let angle = reader.number(),
                      let large = reader.flag(), let sweep = reader.flag(), let p = reader.point()
                else { return path }
                let to = CGPoint(x: base.x + p.x, y: base.y + p.y)
                arc(&path, from: current, to: to, rx: rx, ry: ry, degrees: angle, large: large, sweep: sweep)
                current = to
            case UInt8(ascii: "z"):
                path.closeSubpath()
                current = start
                command = 0
            default:
                return path
            }
        }
        return path
    }

    /// SVG's endpoint arc as a centre arc (SVG 1.1, appendix F.6.5).
    static func arc(_ path: inout Path, from p0: CGPoint, to p1: CGPoint, rx: Double, ry: Double,
                    degrees: Double, large: Bool, sweep: Bool) {
        var (rx, ry) = (abs(rx), abs(ry))
        guard rx > 0, ry > 0, p0 != p1 else {
            path.addLine(to: p1)
            return
        }
        let phi = degrees * .pi / 180
        let (cosP, sinP) = (cos(phi), sin(phi))
        let dx = (p0.x - p1.x) / 2, dy = (p0.y - p1.y) / 2
        let x1 = cosP * dx + sinP * dy
        let y1 = -sinP * dx + cosP * dy
        // radii too small for the two points grow until they fit
        let lambda = (x1 * x1) / (rx * rx) + (y1 * y1) / (ry * ry)
        if lambda > 1 { rx *= lambda.squareRoot(); ry *= lambda.squareRoot() }
        let num = rx * rx * ry * ry - rx * rx * y1 * y1 - ry * ry * x1 * x1
        let den = rx * rx * y1 * y1 + ry * ry * x1 * x1
        var k = (max(num, 0) / den).squareRoot()
        if large == sweep { k = -k }
        let cx1 = k * rx * y1 / ry
        let cy1 = -k * ry * x1 / rx
        let cx = cosP * cx1 - sinP * cy1 + (p0.x + p1.x) / 2
        let cy = sinP * cx1 + cosP * cy1 + (p0.y + p1.y) / 2
        let angle = { (ux: Double, uy: Double, vx: Double, vy: Double) -> Double in
            atan2(ux * vy - uy * vx, ux * vx + uy * vy)
        }
        let theta = angle(1, 0, (x1 - cx1) / rx, (y1 - cy1) / ry)
        var delta = angle((x1 - cx1) / rx, (y1 - cy1) / ry, (-x1 - cx1) / rx, (-y1 - cy1) / ry)
        if !sweep && delta > 0 { delta -= 2 * .pi }
        if sweep && delta < 0 { delta += 2 * .pi }
        let transform = CGAffineTransform(translationX: cx, y: cy).rotated(by: phi).scaledBy(x: rx, y: ry)
        path.addRelativeArc(center: .zero, radius: 1, startAngle: .radians(theta), delta: .radians(delta),
                            transform: transform)
    }

    private struct Reader {
        let bytes: [UInt8]
        var i = 0

        init(_ bytes: [UInt8]) { self.bytes = bytes }

        var atEnd: Bool { i >= bytes.count }

        mutating func skipSeparators() {
            while i < bytes.count, bytes[i] == 0x20 || bytes[i] == 0x2C || bytes[i] == 0x0A || bytes[i] == 0x09 {
                i += 1
            }
        }

        mutating func command() -> UInt8? {
            guard i < bytes.count else { return nil }
            let c = bytes[i] | 0x20
            guard "mlhvcaz".utf8.contains(c) else { return nil }
            defer { i += 1 }
            return bytes[i]
        }

        /// An arc flag: a single `0` or `1`, which may touch the next number.
        mutating func flag() -> Bool? {
            skipSeparators()
            guard i < bytes.count, bytes[i] == 0x30 || bytes[i] == 0x31 else { return nil }
            defer { i += 1 }
            return bytes[i] == 0x31
        }

        mutating func number() -> Double? {
            skipSeparators()
            let from = i
            if i < bytes.count, bytes[i] == 0x2D || bytes[i] == 0x2B { i += 1 }
            var dot = false
            while i < bytes.count {
                let b = bytes[i]
                if b >= 0x30 && b <= 0x39 {
                    i += 1
                } else if b == 0x2E && !dot {
                    dot = true
                    i += 1
                } else {
                    break
                }
            }
            guard i > from, let s = String(bytes: bytes[from..<i], encoding: .ascii) else { return nil }
            return Double(s)
        }

        mutating func point() -> CGPoint? {
            guard let x = number(), let y = number() else { return nil }
            return CGPoint(x: x, y: y)
        }
    }
}
