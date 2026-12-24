import Foundation
import CandelaCore

/// Number formatting shared by every screen (tabular figures come from the views' font).
///
/// Numbers look the same as on the chart, whatever the device's region:
/// a point for decimals and a thin space between thousands (`48 243.01`).
public enum Format {
    /// The chart's thousands separator (`candela_chart::ticks::THOUSANDS_SEPARATOR`).
    static let thousands = "\u{2009}"

    /// `value` with `decimals` decimals, grouped like the chart (no sign).
    static func plain(_ value: Double, decimals: Int) -> String {
        let fixed = String(format: "%.\(max(0, decimals))f", abs(value))
        let parts = fixed.split(separator: ".", maxSplits: 1)
        var whole = String(parts[0])
        var grouped = ""
        while whole.count > 3 {
            grouped = thousands + whole.suffix(3) + grouped
            whole.removeLast(3)
        }
        grouped = whole + grouped
        return parts.count > 1 ? grouped + "." + parts[1] : grouped
    }

    /// A drawing level as the chart labels it: up to three decimals, no trailing
    /// zeros (`0.618`, `1`, `−0.272`).
    public static func level(_ value: Double) -> String {
        var text = String(format: "%.3f", abs(value))
        while text.hasSuffix("0") { text.removeLast() }
        if text.hasSuffix(".") { text.removeLast() }
        return (value < 0 && text != "0" ? "\u{2212}" : "") + text
    }

    /// A price with a fixed number of decimals (`48 243.01`, `−0.50`).
    public static func price(_ value: Double?, decimals: Int) -> String {
        guard let value, value.isFinite else { return "—" }
        return (value < 0 ? "\u{2212}" : "") + plain(value, decimals: decimals)
    }

    /// A signed change (`+12.30`, `−4.10`).
    public static func change(_ value: Double?, decimals: Int) -> String {
        guard let value, value.isFinite else { return "—" }
        return (value < 0 ? "\u{2212}" : "+") + plain(value, decimals: decimals)
    }

    /// A signed percentage with two decimals (`+1.25%`).
    public static func percent(_ value: Double?) -> String {
        guard let value, value.isFinite else { return "—" }
        return (value < 0 ? "\u{2212}" : "+") + plain(value, decimals: 2) + "%"
    }

    /// A decimal string from the server (`"10000.5"`) shown with `decimals` decimals.
    public static func money(_ text: String?, decimals: Int = 2) -> String {
        guard let text, let value = Double(text) else { return text ?? "—" }
        return price(value, decimals: decimals)
    }

    /// Decimals a typed level needs to show as typed (2 to 8).
    public static func decimalsFor(_ value: Double) -> Int {
        var d = 2
        while d < 8, abs(value * pow(10, Double(d)) - (value * pow(10, Double(d))).rounded()) > 1e-6 { d += 1 }
        return d
    }

    /// Decimals for prices with this tick size (the core's rule).
    public static func decimals(tickSize: Double) -> Int {
        Int(priceDecimals(tickSize: tickSize))
    }

    /// The ticker of `PROVIDER:TICKER` (`BTCUSDT`).
    public static func ticker(_ symbol: String) -> String {
        symbol.split(separator: ":", maxSplits: 1).last.map(String.init) ?? symbol
    }

    /// The prefix of `PROVIDER:TICKER` (`BINANCE`).
    public static func prefix(_ symbol: String) -> String {
        symbol.contains(":") ? String(symbol.split(separator: ":", maxSplits: 1)[0]) : ""
    }

    /// A short label for a timeframe in Pine notation (`60` → `1h`, `1D` → `1D`).
    /// A timeframe in words, for people: "1 minute", "4 hours", "1 day".
    public static func timeframeName(_ tf: String) -> String {
        if let minutes = Int(tf) {
            if minutes % 60 == 0 {
                let h = minutes / 60
                return h == 1 ? String(localized: "1 hour") : String(localized: "\(h) hours")
            }
            return minutes == 1 ? String(localized: "1 minute") : String(localized: "\(minutes) minutes")
        }
        switch tf {
        case "1D", "D": return String(localized: "1 day")
        case "1W", "W": return String(localized: "1 week")
        case "1M", "M": return String(localized: "1 month")
        default: return tf
        }
    }

    public static func timeframe(_ tf: String) -> String {
        if let minutes = Int(tf) {
            if minutes % 60 == 0 { return "\(minutes / 60)h" }
            return "\(minutes)m"
        }
        return tf
    }
}

/// Text to show for an error from the core.
public func errorText(_ error: Error) -> String {
    switch error {
    case let FfiError.NotSignedIn(message): return message
    case let FfiError.Transient(_, message): return message
    case let FfiError.Failed(_, message, _): return message
    default: return error.localizedDescription
    }
}

/// The server's code of an error from the core, if any.
public func errorCode(_ error: Error) -> String? {
    switch error {
    case FfiError.NotSignedIn: return "not_signed_in"
    case let FfiError.Transient(code, _): return code
    case let FfiError.Failed(code, _, _): return code
    default: return nil
    }
}
