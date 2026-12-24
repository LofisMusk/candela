import Foundation
import SwiftUI
import Testing
@testable import CandelaKit

/// The cases of `apps/web/src/ui/marketBadge.test.ts`, and a comparison with that
/// file's tables and characters.
struct MarketBadgeTests {
    static let badges: [(String, String)] = [
        ("500", "CME:ES1! CME:ES2! CME:MES1! YAHOO:^GSPC YAHOO:^SPX"),
        ("500", "DATABENTO:ES.c.0 DATABENTO:MES.v.1 DATABENTO:ES.n.0 DATABENTO:ESZ6"),
        ("500", "YAHOO:ES=F YAHOO:MES=F YAHOO:ESZ26.CME YAHOO:MESH27.CME"),
        ("100", "CME:NQ1! CME:MNQ1! DATABENTO:NQ.c.0 DATABENTO:MNQH7 YAHOO:NQ=F YAHOO:^NDX"),
        ("30", "CBOT:YM1! CBOT:MYM1! DATABENTO:YM.c.0 YAHOO:YM=F YAHOO:YMH27.CBT YAHOO:^DJI"),
        ("2K", "CME:RTY1! CME:M2K1! DATABENTO:M2K.c.0 DATABENTO:M2KZ6 YAHOO:M2K=F YAHOO:^RUT"),
        ("225", "YAHOO:NKD=F YAHOO:^N225"),
        ("40", "YAHOO:^GDAXI"),
        ("50", "YAHOO:^STOXX50E"),
        ("200", "YAHOO:^AXJO"),
        ("2Y", "CBOT:ZT1! DATABENTO:ZTZ6 YAHOO:ZT=F"),
        ("5Y", "CBOT:ZF1! DATABENTO:ZF.c.0 YAHOO:ZF=F YAHOO:^FVX"),
        ("10Y", "CBOT:ZN1! CBOT:TN1! YAHOO:ZNH27.CBT YAHOO:TN=F YAHOO:^TNX"),
        ("30Y", "CBOT:ZB1! CBOT:UB1! DATABENTO:UB.c.0 YAHOO:ZB=F YAHOO:^TYX"),
    ]

    static let letters: [String] = [
        // stocks and funds
        "NASDAQ:ESTC NYSE:ES YAHOO:ESTC YAHOO:ES YAHOO:NQ YAHOO:NQ.L ALPACA:NQ DATABENTO:NQ "
            + "ARCA:YMAB NASDAQ:YMAB YAHOO:YMAB DATABENTO:YMAB YAHOO:YMZ26 YAHOO:TN YAHOO:ZB.TO",
        // a pair
        "BINANCE:ES1USDT COINBASE:ES-USD BINANCE:NQ1! ALPACA:ES/USD",
        // indices without a number of their own
        "YAHOO:^IXIC YAHOO:^VIX YAHOO:^SOX YAHOO:^NYA YAHOO:^FTSE YAHOO:^FCHI YAHOO:^NSEI "
            + "YAHOO:^BSESN YAHOO:^HSI YAHOO:^STOXX YAHOO:^IRX YAHOO:DX-Y.NYB YAHOO:^OEX",
        // grains
        "CBOT:ZC1! CBOT:ZS1! CBOT:ZW1! CBOT:ZL1! CBOT:ZM1! YAHOO:ZC=F DATABENTO:ZS.c.0",
        // futures with a logo of their own
        "COMEX:GC1! NYMEX:CL1! CME:6E1! CME:BTC1! YAHOO:MET=F DATABENTO:ETHZ6",
        // what is no contract
        "CBOT:ES1! CME:YM1! CME:ES CME:ES0! CME:ES10! CME:es1! DATABENTO:ES.x.0 DATABENTO:ESA6 "
            + "DATABENTO:ES YAHOO:ESZ6.CME YAHOO:ESZ26.CBT YAHOO:ESZ26.NYM YAHOO:GSPC YAHOO:^ES "
            + "YAHOO:=F CME: :ES1! ES1! ^GSPC",
    ]

    @Test(arguments: badges)
    func marketsGetTheirBadge(_ badge: String, _ symbols: String) {
        for symbol in symbols.split(separator: " ") {
            #expect(MarketBadge.of(String(symbol))?.text == badge, "\(symbol)")
        }
    }

    @Test(arguments: letters)
    func everythingElseKeepsTheLetter(_ symbols: String) {
        for symbol in symbols.split(separator: " ") {
            #expect(MarketBadge.of(String(symbol)) == nil, "\(symbol)")
        }
        #expect(MarketBadge.of("") == nil)
    }

    @Test func everyBadgeCanBeDrawnAndReads() {
        for market in MarketBadge.markets {
            let drawn = MarketBadge.paths(market.text)
            #expect(drawn != nil, "\(market.text)")
            // inside the disc, with room to spare
            if let box = drawn?.lines.boundingRect {
                #expect(box.minX > 4 && box.maxX < 32 && box.minY > 6 && box.maxY < 30, "\(market.text): \(box)")
            }
            // white on the disc: WCAG AA
            let value = UInt32(market.color.dropFirst(), radix: 16) ?? 0
            let channel = { (shift: UInt32) -> Double in
                let v = Double(value >> shift & 0xFF) / 255
                return v <= 0.04045 ? v / 12.92 : pow((v + 0.055) / 1.055, 2.4)
            }
            let luminance = 0.2126 * channel(16) + 0.7152 * channel(8) + 0.0722 * channel(0)
            #expect(1.05 / (luminance + 0.05) >= 4.5, "\(market.text)")
        }
    }

    // MARK: the same as the web app

    static func webSource() throws -> String {
        let apps = URL(fileURLWithPath: #filePath)
            .deletingLastPathComponent().deletingLastPathComponent().deletingLastPathComponent()
            .deletingLastPathComponent().deletingLastPathComponent()
        return try String(contentsOf: apps.appending(path: "web/src/ui/marketBadge.ts"), encoding: .utf8)
    }

    @Test func theTablesAreTheWebApps() throws {
        let source = try Self.webSource()
        let start = try #require(source.range(of: "export const MARKETS"))
        let end = try #require(source.range(of: "\n];", range: start.upperBound..<source.endIndex))
        let table = String(source[start.upperBound..<end.lowerBound])
        let rates = try #require(source.firstMatch(of: /const RATES = "(#[0-9A-F]{6})"/)?.1)
        let strings = { (text: Substring) in text.matches(of: /"([^"]+)"/).map { String($0.1) } }

        let entries = table.components(separatedBy: "text: ").dropFirst()
        #expect(entries.count == MarketBadge.markets.count)
        for (entry, market) in zip(entries, MarketBadge.markets) {
            let text = try #require(entry.firstMatch(of: /^"([^"]+)"/)?.1)
            #expect(String(text) == market.text)
            let color = try #require(entry.firstMatch(of: /color: (?:"(#[0-9A-F]{6})"|RATES)/))
            #expect(String(color.1 ?? rates) == market.color, "\(market.text)")
            let exchange = entry.firstMatch(of: /exchange: "(\w+)"/)?.1
            #expect(exchange.map(String.init) == market.exchange, "\(market.text)")
            let roots = entry.firstMatch(of: /roots: \[([^\]]*)\]/).map { strings($0.1) } ?? []
            #expect(roots == market.roots, "\(market.text)")
            let indices = entry.firstMatch(of: /indices: \[([^\]]*)\]/).map { strings($0.1) } ?? []
            #expect(indices == market.indices, "\(market.text)")
        }
    }

    @Test func theCharactersAreTheWebApps() throws {
        let source = try Self.webSource()
        let start = try #require(source.range(of: "export const GLYPHS"))
        let end = try #require(source.range(of: "\n};", range: start.upperBound..<source.endIndex))
        let glyphs = String(source[start.upperBound..<end.upperBound])
        var seen = 0
        for match in glyphs.matches(of: /\n  "?([0-9A-Z])"?: \{([\s\S]*?)(?=\n  "?[0-9A-Z]"?: \{|\n\};)/) {
            seen += 1
            let char = Character(String(match.1))
            let body = match.2
            let glyph = try #require(MarketBadge.glyphs[char], "\(char)")
            let width = try #require(body.firstMatch(of: /width: ([0-9.]+)/)?.1)
            #expect(Double(width) == glyph.width, "\(char)")
            let lines = try #require(body.firstMatch(of: /lines:\s*(?:"([^"]*)"|`([^`]*)`)/))
            #expect(String(lines.1 ?? lines.2 ?? "") == glyph.lines, "\(char)")
            let slants = body.matches(of: /slant\(([^)]*)\)/).map { call in
                call.1.split(separator: ",").map { part -> Double in
                    switch part.trimmingCharacters(in: .whitespaces) {
                    case "TOP": MarketBadge.top
                    case "BOTTOM": MarketBadge.bottom
                    case let number: Double(number) ?? .nan
                    }
                }
            }
            #expect(slants == glyph.solid.map { [$0.0, $0.1, $0.2, $0.3] }, "\(char)")
        }
        #expect(seen == MarketBadge.glyphs.count)
        #expect(source.contains("export const BADGE_BOX = \(MarketBadge.number(MarketBadge.box));"))
        #expect(source.contains("export const BADGE_STROKE = \(MarketBadge.number(MarketBadge.stroke));"))
        #expect(source.contains("const GAP = \(MarketBadge.number(MarketBadge.gap));"))
    }
}
