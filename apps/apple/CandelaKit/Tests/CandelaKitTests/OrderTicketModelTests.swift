import Testing
import CandelaCore
@testable import CandelaKit

@MainActor
@Suite struct OrderTicketModelTests {
    private func model(_ side: TradeSide = .buy) -> OrderTicketModel {
        OrderTicketModel(draft: OrderTicketDraft(symbol: "BINANCE:ETHUSDT", side: side, price: nil))
    }

    @Test func quantityStepsByItsOwnSize() {
        let m = model()
        m.quantity = "0.5"; m.step(1)
        #expect(m.quantity == "0.6")
        m.quantity = "3"; m.step(1)
        #expect(m.quantity == "4")
        m.quantity = "20"; m.step(1)
        #expect(m.quantity == "30")
        m.quantity = "1"; m.step(-1)
        #expect(m.quantity == "")
    }

    @Test func exitsStartOnePercentFromTheEntryOnTheirSide() {
        let buy = model(.buy)
        buy.toggle(takeProfit: true, last: 100)
        buy.toggle(takeProfit: false, last: 100)
        #expect(buy.withTP && buy.withSL)
        #expect(buy.tp == "101.00" && buy.sl == "99.00")

        let sell = model(.sell)
        sell.toggle(takeProfit: true, last: 100)
        #expect(sell.tp == "99.00")
        sell.toggle(takeProfit: true, last: 100)
        #expect(!sell.withTP)
    }

    @Test func limitStartsAtTheLastPrice() {
        let m = model()
        m.setType(.limit, last: 1537.5)
        #expect(m.limit == "1537.50")
        #expect(m.draft(last: 1537.5).limit == 1537.5)
        #expect(m.draft(last: 1537.5).stop == nil)
    }

    @Test func chartEditsWriteTheFields() {
        let m = model()
        m.setType(.limit, last: 100)
        m.apply(DraftEdit(field: .limit, price: 95.25))
        m.apply(DraftEdit(field: .takeProfit, price: 110))
        #expect(m.limit == "95.25")
        #expect(m.withTP && m.tp == "110.00")
        m.apply(DraftEdit(field: .takeProfit, price: nil))
        #expect(!m.withTP)
        #expect(m.ticket().takeProfit == nil)
        #expect(m.ticket().limitPrice == "95.25")
    }
}
