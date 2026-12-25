import Testing
@testable import CandelaKit

@Suite struct FormatTests {
    @Test func pricesAreGroupedLikeTheChart() {
        #expect(Format.price(48243.014, decimals: 2) == "48\u{2009}243.01")
        #expect(Format.price(1234567.5, decimals: 1) == "1\u{2009}234\u{2009}567.5")
        #expect(Format.price(999, decimals: 0) == "999")
        #expect(Format.price(-0.5, decimals: 2) == "\u{2212}0.50")
        #expect(Format.price(nil, decimals: 2) == "—")
        #expect(Format.price(.nan, decimals: 2) == "—")
    }

    @Test func changesAndPercentsAreSigned() {
        #expect(Format.change(19.84, decimals: 2) == "+19.84")
        #expect(Format.change(-4.1, decimals: 2) == "\u{2212}4.10")
        #expect(Format.percent(0.0412) == "+0.04%")
        #expect(Format.percent(-12.345) == "\u{2212}12.35%" || Format.percent(-12.345) == "\u{2212}12.34%")
    }

    @Test func moneyReadsServerDecimals() {
        #expect(Format.money("10000.5") == "10\u{2009}000.50")
        #expect(Format.money("abc") == "abc")
        #expect(Format.money(nil) == "—")
    }

    @Test func symbolsAndTimeframes() {
        #expect(Format.ticker("BINANCE:BTCUSDT") == "BTCUSDT")
        #expect(Format.prefix("BINANCE:BTCUSDT") == "BINANCE")
        #expect(Format.ticker("AAPL") == "AAPL")
        #expect(Format.prefix("AAPL") == "")
        #expect(Format.timeframe("60") == "1h")
        #expect(Format.timeframe("15") == "15m")
        #expect(Format.timeframe("240") == "4h")
        #expect(Format.timeframe("1D") == "1D")
    }

    @Test func timeframesInWords() {
        #expect(Format.timeframeName("1") == "1 minute")
        #expect(Format.timeframeName("15") == "15 minutes")
        #expect(Format.timeframeName("60") == "1 hour")
        #expect(Format.timeframeName("240") == "4 hours")
        #expect(Format.timeframeName("1D") == "1 day")
        #expect(Format.timeframeName("1W") == "1 week")
        #expect(Format.timeframeName("1M") == "1 month")
    }

    @Test func drawingLevels() {
        #expect(Format.level(0.618) == "0.618")
        #expect(Format.level(1) == "1")
        #expect(Format.level(0.5) == "0.5")
        #expect(Format.level(-0.272) == "\u{2212}0.272")
        #expect(Format.level(0) == "0")
    }
}
