import SwiftUI
import CandelaCore

extension OrderInfo: @retroactive Identifiable {}
extension AlertInfo: @retroactive Identifiable {}

/// What the ticket opens with.
struct OrderTicketDraft: Identifiable {
    let id = UUID()
    var symbol: String
    var side: TradeSide
    var price: Double?
}

/// The order ticket: side, type, quantity, prices, take profit and stop loss.
struct OrderTicketView: View {
    @Environment(AppModel.self) private var app
    @Environment(\.dismiss) private var dismiss
    @State private var side: TradeSide
    @State private var type: OrderType = .market
    @State private var quantity = ""
    @State private var limit = ""
    @State private var stop = ""
    @State private var withTP = false
    @State private var withSL = false
    @State private var tp = ""
    @State private var sl = ""
    @State private var day = false
    @State private var busy = false
    @State private var error: String?
    let symbol: String
    let price: Double?

    init(draft: OrderTicketDraft) {
        symbol = draft.symbol
        price = draft.price
        _side = State(initialValue: draft.side)
        if let p = draft.price {
            let text = Format.plain(p, decimals: Format.decimalsFor(p)).replacingOccurrences(of: Format.thousands, with: "")
            _limit = State(initialValue: text)
            _stop = State(initialValue: text)
            _type = State(initialValue: .limit)
        }
    }

    var body: some View {
        NavigationStack {
            Form {
                Section {
                    Picker("Side", selection: $side) {
                        Text("Buy").tag(TradeSide.buy)
                        Text("Sell").tag(TradeSide.sell)
                    }
                    .pickerStyle(.segmented)
                    Picker("Type", selection: $type) {
                        Text("Market").tag(OrderType.market)
                        Text("Limit").tag(OrderType.limit)
                        Text("Stop").tag(OrderType.stop)
                        Text("Stop Limit").tag(OrderType.stopLimit)
                    }
                    number("Quantity", $quantity)
                    if type == .stop || type == .stopLimit { number("Stop Price", $stop) }
                    if type == .limit || type == .stopLimit { number("Limit Price", $limit) }
                } header: {
                    HStack {
                        Text(Format.ticker(symbol))
                        Spacer()
                        if let last = app.quotes.quotes[symbol]?.last {
                            Text(Format.price(last, decimals: app.quotes.decimals[symbol] ?? 2)).monospacedDigit()
                        }
                    }
                }
                Section("Exits") {
                    Toggle("Take Profit", isOn: $withTP)
                    if withTP { number("Take Profit Price", $tp) }
                    Toggle("Stop Loss", isOn: $withSL)
                    if withSL { number("Stop Loss Price", $sl) }
                }
                Section {
                    Toggle("Day Order", isOn: $day)
                } footer: {
                    if let account = app.trade.account {
                        Text("\(account.name): \(Format.money(account.freeMargin)) \(account.currency) free margin")
                    }
                }
                if let error {
                    Section { Text(error).foregroundStyle(Color.Candela.down) }
                }
            }
            .navigationTitle(side == .buy ? "Buy" : "Sell")
            #if os(iOS)
            .navigationBarTitleDisplayMode(.inline)
            #endif
            .toolbar {
                ToolbarItem(placement: .cancellationAction) { Button("Cancel") { dismiss() } }
                ToolbarItem(placement: .confirmationAction) {
                    Button(side == .buy ? "Buy" : "Sell", action: place)
                        .disabled(busy || quantity.isEmpty)
                        .tint(side == .buy ? Color.Candela.accent : Color.Candela.down)
                }
            }
            .task { app.quotes.retain(symbol) }
            .onDisappear { app.quotes.release(symbol) }
        }
        #if os(macOS)
        .frame(minWidth: 380, minHeight: 520)
        #endif
        .presentationDetents([.large])
    }

    private func number(_ title: LocalizedStringKey, _ text: Binding<String>) -> some View {
        LabeledContent(title) {
            TextField("0", text: text)
                .multilineTextAlignment(.trailing)
                .monospacedDigit()
                #if os(iOS)
                .keyboardType(.decimalPad)
                #endif
        }
    }

    private func place() {
        let field = { (s: String) -> String? in
            let t = s.trimmingCharacters(in: .whitespaces)
            return t.isEmpty ? nil : t
        }
        let ticket = OrderTicket(
            symbol: symbol, side: side, quantity: quantity, orderType: type,
            limitPrice: type == .limit || type == .stopLimit ? field(limit) : nil,
            stopPrice: type == .stop || type == .stopLimit ? field(stop) : nil,
            takeProfit: withTP ? field(tp) : nil,
            stopLoss: withSL ? field(sl) : nil,
            reduceOnly: false, day: day)
        busy = true
        error = nil
        Task {
            defer { busy = false }
            do {
                try await app.trade.place(ticket)
                dismiss()
            } catch {
                self.error = errorText(error)
            }
        }
    }
}

/// Changes an order's quantity and prices.
struct ModifyOrderView: View {
    @Environment(AppModel.self) private var app
    @Environment(\.dismiss) private var dismiss
    let order: OrderInfo
    @State private var quantity = ""
    @State private var limit = ""
    @State private var stop = ""
    @State private var error: String?

    var body: some View {
        NavigationStack {
            Form {
                Section("\(Format.ticker(order.symbol)) · \(OrderText.kind(order))") {
                    field("Quantity", $quantity, order.quantity)
                    if order.stopPrice != nil { field("Stop Price", $stop, order.stopPrice ?? "") }
                    if order.limitPrice != nil { field("Limit Price", $limit, order.limitPrice ?? "") }
                }
                if let error {
                    Section { Text(error).foregroundStyle(Color.Candela.down) }
                }
            }
            .navigationTitle("Modify Order")
            .toolbar {
                ToolbarItem(placement: .cancellationAction) { Button("Cancel") { dismiss() } }
                ToolbarItem(placement: .confirmationAction) {
                    Button("Save") {
                        Task {
                            do {
                                try await app.trade.modify(order,
                                                           quantity: changed(quantity, order.quantity),
                                                           limit: changed(limit, order.limitPrice),
                                                           stop: changed(stop, order.stopPrice))
                                dismiss()
                            } catch {
                                self.error = errorText(error)
                            }
                        }
                    }
                }
            }
            .onAppear {
                quantity = order.quantity
                limit = order.limitPrice ?? ""
                stop = order.stopPrice ?? ""
            }
        }
        .presentationDetents([.medium])
    }

    private func changed(_ text: String, _ old: String?) -> String? {
        let t = text.trimmingCharacters(in: .whitespaces)
        return t.isEmpty || t == old ? nil : t
    }

    private func field(_ title: LocalizedStringKey, _ text: Binding<String>, _ placeholder: String) -> some View {
        LabeledContent(title) {
            TextField(placeholder, text: text)
                .multilineTextAlignment(.trailing)
                .monospacedDigit()
                #if os(iOS)
                .keyboardType(.decimalPad)
                #endif
        }
    }
}

/// A new paper account.
struct NewAccountView: View {
    @Environment(AppModel.self) private var app
    @Environment(\.dismiss) private var dismiss
    @State private var name = ""
    @State private var currency = "USD"
    @State private var balance = "10000"
    @State private var leverage = "1"
    @State private var commission = "0"
    @State private var allowShort = true
    @State private var error: String?
    @State private var busy = false

    var body: some View {
        NavigationStack {
            Form {
                Section {
                    TextField("Name", text: $name)
                    LabeledContent("Currency") {
                        TextField("USD", text: $currency).multilineTextAlignment(.trailing)
                            .autocorrectionDisabled()
                            #if os(iOS)
                            .textInputAutocapitalization(.characters)
                            #endif
                    }
                    numeric("Starting Balance", $balance)
                    numeric("Leverage", $leverage)
                    numeric("Commission %", $commission)
                    Toggle("Allow Short Positions", isOn: $allowShort)
                } footer: {
                    Text("Commission is a percent of the traded value; 0.1 means 0.1 %.")
                }
                if let error {
                    Section { Text(error).foregroundStyle(Color.Candela.down) }
                }
            }
            .navigationTitle("New Paper Account")
            .toolbar {
                ToolbarItem(placement: .cancellationAction) { Button("Cancel") { dismiss() } }
                ToolbarItem(placement: .confirmationAction) {
                    Button("Open") {
                        busy = true
                        Task {
                            defer { busy = false }
                            do {
                                try await app.trade.create(NewPaperAccount(
                                    name: name, currency: currency, startingBalance: balance,
                                    leverage: leverage, commissionPercent: commission, allowShort: allowShort))
                                dismiss()
                            } catch {
                                self.error = errorText(error)
                            }
                        }
                    }
                    .disabled(busy || name.trimmingCharacters(in: .whitespaces).isEmpty)
                }
            }
        }
        #if os(macOS)
        .frame(minWidth: 380, minHeight: 380)
        #endif
    }

    private func numeric(_ title: LocalizedStringKey, _ text: Binding<String>) -> some View {
        LabeledContent(title) {
            TextField("0", text: text)
                .multilineTextAlignment(.trailing)
                .monospacedDigit()
                #if os(iOS)
                .keyboardType(.decimalPad)
                #endif
        }
    }
}
