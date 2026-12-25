import Testing
import CandelaCore
@testable import CandelaKit

@Suite struct TradingTextTests {
    @Test func decimalStringsKeepTheirPlaces() {
        #expect(TradeModel.decimals("48275.49") == 2)
        #expect(TradeModel.decimals("0.78881") == 5)
        #expect(TradeModel.decimals("100") == 2)
        #expect(TradeModel.decimals("1.5") == 2)
    }

    @Test func typedLevelsShowAsTyped() {
        #expect(Format.decimalsFor(48294.66) == 2)
        #expect(Format.decimalsFor(0.0001234) == 7)
        #expect(Format.decimalsFor(100) == 2)
        #expect(Format.decimalsFor(1.0 / 3.0) == 8)
    }

    @MainActor @Test func alertConditionsInWords() {
        #expect(AlertsModel.describe(.crossingUp(value: 48294.66)) == "Crossing up 48\u{2009}294.66")
        #expect(AlertsModel.describe(.enteringChannel(lower: 1.5, upper: 2)) == "Entering 1.50–2.00")
        #expect(AlertsModel.describe(.movingDown(percent: 3, bars: 10)) == "Moving down 3.00% in 10 bars")
    }
}
