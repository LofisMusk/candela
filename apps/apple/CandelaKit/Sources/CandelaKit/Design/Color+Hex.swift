import SwiftUI

#if canImport(UIKit)
import UIKit
#else
import AppKit
#endif

extension Color {
    /// A colour that follows the light or dark appearance, from `0xRRGGBB` values.
    init(light: UInt32, dark: UInt32) {
        #if canImport(UIKit)
        self.init(uiColor: UIColor { traits in
            UIColor(rgb: traits.userInterfaceStyle == .dark ? dark : light)
        })
        #else
        self.init(nsColor: NSColor(name: nil) { appearance in
            let isDark = appearance.bestMatch(from: [.darkAqua, .aqua]) == .darkAqua
            return NSColor(rgb: isDark ? dark : light)
        })
        #endif
    }
}

#if canImport(UIKit)
extension UIColor {
    convenience init(rgb: UInt32) {
        self.init(red: CGFloat((rgb >> 16) & 0xFF) / 255, green: CGFloat((rgb >> 8) & 0xFF) / 255,
                  blue: CGFloat(rgb & 0xFF) / 255, alpha: 1)
    }
}
#else
extension NSColor {
    convenience init(rgb: UInt32) {
        self.init(srgbRed: CGFloat((rgb >> 16) & 0xFF) / 255, green: CGFloat((rgb >> 8) & 0xFF) / 255,
                  blue: CGFloat(rgb & 0xFF) / 255, alpha: 1)
    }
}
#endif

extension Color {
    /// A colour from the core's `"#RRGGBBAA"` (or `"#RRGGBB"`); `nil` when malformed.
    init?(rgbaHex hex: String) {
        guard let v = RGBA(hex: hex) else { return nil }
        self.init(.sRGB, red: v.r, green: v.g, blue: v.b, opacity: v.a)
    }
}

/// `"#RRGGBBAA"` split into parts from 0 to 1, and back.
struct RGBA: Equatable {
    var r: Double, g: Double, b: Double, a: Double

    init(r: Double, g: Double, b: Double, a: Double) {
        (self.r, self.g, self.b, self.a) = (r, g, b, a)
    }

    init?(hex: String) {
        var s = hex.trimmingCharacters(in: .whitespaces)
        if s.hasPrefix("#") { s.removeFirst() }
        guard s.count == 6 || s.count == 8, let n = UInt32(s, radix: 16) else { return nil }
        let v = s.count == 6 ? (n << 8) | 0xFF : n
        r = Double((v >> 24) & 0xFF) / 255
        g = Double((v >> 16) & 0xFF) / 255
        b = Double((v >> 8) & 0xFF) / 255
        a = Double(v & 0xFF) / 255
    }

    /// `"#RRGGBBAA"`, upper case like the core writes it.
    var hex: String {
        let byte = { (x: Double) in Int((min(max(x, 0), 1) * 255).rounded()) }
        return String(format: "#%02X%02X%02X%02X", byte(r), byte(g), byte(b), byte(a))
    }

    /// The same colour with another opacity.
    func with(alpha: Double) -> RGBA { RGBA(r: r, g: g, b: b, a: alpha) }

    /// Same colour, opacity ignored.
    func sameHue(_ other: RGBA) -> Bool {
        abs(r - other.r) < 0.01 && abs(g - other.g) < 0.01 && abs(b - other.b) < 0.01
    }
}
