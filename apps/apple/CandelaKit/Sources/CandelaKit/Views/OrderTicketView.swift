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

/// The ticket's fields. Prices are text as typed; the chart's draft lines write
/// into them too (`apply`).
@MainActor @Observable
final class OrderTicketModel {
    let symbol: String
    var side: TradeSide
    var type: OrderType = .market
    var quantity = "1"
    var limit = ""
    var stop = ""
    var withTP = false
    var withSL = false
    var tp = ""
    var sl = ""
    var day = false
    /// Decimals of the symbol's prices.
    var decimals = 2

    init(draft: OrderTicketDraft) {
        symbol = draft.symbol
        side = draft.side
        if let p = draft.price {
            limit = Self.text(p, decimals: Format.decimalsFor(p))
            stop = limit
            type = .limit
        }
    }

    static func text(_ value: Double, decimals: Int) -> String {
        Format.plain(value, decimals: decimals).replacingOccurrences(of: Format.thousands, with: "")
    }

    static func number(_ text: String) -> Double? {
        let t = text.trimmingCharacters(in: .whitespaces).replacingOccurrences(of: ",", with: ".")
            .replacingOccurrences(of: Format.thousands, with: "").replacingOccurrences(of: " ", with: "")
        guard let v = Double(t), v.isFinite else { return nil }
        return v
    }

    func text(_ value: Double) -> String { Self.text(value, decimals: decimals) }

    var hasLimit: Bool { type == .limit || type == .stopLimit }
    var hasStop: Bool { type == .stop || type == .stopLimit }

    /// The price the order would fill around (limit, stop or the last trade).
    func entry(last: Double?) -> Double? {
        switch type {
        case .limit, .stopLimit: Self.number(limit)
        case .stop: Self.number(stop)
        case .market: last
        }
    }

    /// What the chart draws for this ticket.
    func draft(last: Double?) -> TicketDraft {
        TicketDraft(symbol: symbol, side: side, orderType: type, quantity: Self.number(quantity) ?? 0,
                    limit: hasLimit ? Self.number(limit) : nil, stop: hasStop ? Self.number(stop) : nil,
                    takeProfit: withTP ? Self.number(tp) : nil, stopLoss: withSL ? Self.number(sl) : nil,
                    last: last)
    }

    /// Picks a type; an entry price that is still empty starts at the last price.
    func setType(_ new: OrderType, last: Double?) {
        type = new
        if let last {
            if hasLimit, Self.number(limit) == nil { limit = text(last) }
            if hasStop, Self.number(stop) == nil { stop = text(last) }
        }
    }

    /// Turns the take profit or stop loss on (1 % from the entry, on its side) or off.
    func toggle(takeProfit: Bool, last: Double?) {
        let on = takeProfit ? !withTP : !withSL
        if on, let e = entry(last: last) {
            let up = (side == .buy) == takeProfit
            let price = text(e * (up ? 1.01 : 0.99))
            if takeProfit, Self.number(tp) == nil { tp = price }
            if !takeProfit, Self.number(sl) == nil { sl = price }
        }
        if takeProfit { withTP = on } else { withSL = on }
    }

    /// A change asked for by the chart (a draft line was dragged or its "×" tapped).
    func apply(_ edit: DraftEdit) {
        let value = edit.price.map { text($0) }
        switch edit.field {
        case .limit: if let value { limit = value }
        case .stop: if let value { stop = value }
        case .takeProfit:
            if let value { tp = value }
            withTP = value != nil
        case .stopLoss:
            if let value { sl = value }
            withSL = value != nil
        }
    }

    /// Steps the quantity by its own size (0.5 → 0.6, 3 → 4, 20 → 30).
    func step(_ direction: Double) {
        let q = Self.number(quantity) ?? 0
        let unit = q > 0 ? pow(10, floor(log10(q))) : 1
        let next = max(0, ((q + direction * unit) / unit).rounded() * unit)
        let decimals = max(0, -Int(floor(log10(unit))))
        quantity = next == 0 ? "" : String(format: "%.\(decimals)f", next)
    }

    func ticket() -> OrderTicket {
        let field = { (s: String) -> String? in
            let t = s.trimmingCharacters(in: .whitespaces)
            return t.isEmpty ? nil : t
        }
        return OrderTicket(
            symbol: symbol, side: side, quantity: quantity, orderType: type,
            limitPrice: hasLimit ? field(limit) : nil, stopPrice: hasStop ? field(stop) : nil,
            takeProfit: withTP ? field(tp) : nil, stopLoss: withSL ? field(sl) : nil,
            reduceOnly: false, day: day)
    }
}

/// The order ticket as a sheet (the Trade tab, the Mac): the whole form.
struct OrderTicketView: View {
    @State private var model: OrderTicketModel
    @Environment(\.dismiss) private var dismiss

    init(draft: OrderTicketDraft) {
        _model = State(initialValue: OrderTicketModel(draft: draft))
    }

    var body: some View {
        ScrollView {
            OrderTicketForm(model: model, chart: nil, expanded: true) { dismiss() }
                .padding(.horizontal, 16)
                .padding(.vertical, 14)
        }
        .scrollDismissesKeyboard(.interactively)
        .presentationDetents([.medium, .large])
        .presentationDragIndicator(.visible)
        .presentationBackground(Color.Candela.surface)
        #if os(macOS)
        .frame(minWidth: 380, minHeight: 420)
        #endif
    }
}

#if os(iOS)
/// The order ticket on the chart (phone): a low panel in place of the chart's
/// bottom bar, so the chart above stays usable and the ticket's entry, take profit
/// and stop loss can be dragged there. Pulled up (handle or swipe) it shows the
/// exact prices and the rest; pulled down it goes low again, then closes.
struct TradePanel: View {
    @State private var model: OrderTicketModel
    @State private var expanded = false
    @GestureState private var pull: CGFloat = 0
    let chart: ChartModel
    let close: () -> Void

    init(draft: OrderTicketDraft, chart: ChartModel, close: @escaping () -> Void) {
        _model = State(initialValue: OrderTicketModel(draft: draft))
        self.chart = chart
        self.close = close
    }

    var body: some View {
        VStack(spacing: 0) {
            handle
            if expanded {
                ScrollView {
                    form
                }
                .scrollDismissesKeyboard(.interactively)
                .frame(maxHeight: 520)
            } else {
                form
            }
        }
        .background {
            UnevenRoundedRectangle(topLeadingRadius: 22, topTrailingRadius: 22)
                .fill(Color.Candela.surface)
                .overlay {
                    UnevenRoundedRectangle(topLeadingRadius: 22, topTrailingRadius: 22)
                        .stroke(Color.Candela.line)
                }
                .ignoresSafeArea(edges: .bottom)
        }
        .offset(y: max(0, pull))
        .animation(.snappy(duration: 0.25), value: expanded)
    }

    private var form: some View {
        OrderTicketForm(model: model, chart: chart, expanded: expanded, close: close)
            .padding(.horizontal, 16)
            .padding(.bottom, 10)
    }

    /// The grabber: a tap or an upward swipe pulls the panel up, a downward one
    /// lowers it, and from low it closes.
    private var handle: some View {
        Capsule().fill(Color.Candela.textSecondary.opacity(0.5))
            .frame(width: 36, height: 5)
            .frame(maxWidth: .infinity, minHeight: 22)
            .contentShape(Rectangle())
            .onTapGesture { expanded.toggle() }
            .gesture(
                DragGesture(minimumDistance: 8)
                    .updating($pull) { value, state, _ in
                        if !expanded { state = value.translation.height }
                    }
                    .onEnded { value in
                        let dy = value.predictedEndTranslation.height
                        if dy < -40 {
                            expanded = true
                        } else if dy > 60 {
                            if expanded { expanded = false } else { close() }
                        }
                    })
            .accessibilityLabel(expanded ? "Show less" : "Show more")
            .accessibilityAddTraits(.isButton)
    }
}
#endif

/// The ticket's controls: header, side, type, quantity, take profit and stop loss,
/// send; `expanded` adds the exact prices and the day order. With a `chart`, the
/// entry, take profit and stop loss are draft lines there (dragged to set them).
struct OrderTicketForm: View {
    @Environment(AppModel.self) private var app
    @Bindable var model: OrderTicketModel
    @State private var busy = false
    @State private var error: String?
    let chart: ChartModel?
    let expanded: Bool
    let close: () -> Void

    init(model: OrderTicketModel, chart: ChartModel?, expanded: Bool, close: @escaping () -> Void) {
        self.model = model
        self.chart = chart
        self.expanded = expanded
        self.close = close
    }

    private var last: Double? {
        if let chart, chart.status?.symbol == model.symbol, let p = chart.status?.lastPrice { return p }
        return app.quotes.quotes[model.symbol]?.last
    }

    var body: some View {
        VStack(spacing: 12) {
            header
            sides
            HStack(spacing: 10) {
                types
                Spacer(minLength: 4)
                quantity
            }
            HStack(spacing: 8) {
                if model.hasStop { priceChip("STP", model.stop) }
                if model.hasLimit { priceChip("LMT", model.limit) }
                exitChip(takeProfit: true)
                exitChip(takeProfit: false)
                Spacer(minLength: 0)
            }
            send
            if let error {
                Text(error).font(.footnote).foregroundStyle(Color.Candela.down)
                    .frame(maxWidth: .infinity, alignment: .leading)
            }
            if expanded { more }
        }
        .task { app.quotes.retain(model.symbol) }
        .onAppear {
            model.decimals = app.quotes.decimals[model.symbol] ?? model.decimals
            chart?.onDraftEdit = { [model] edit in model.apply(edit) }
            publish()
        }
        .onChange(of: model.draft(last: last)) { publish() }
        .onDisappear {
            app.quotes.release(model.symbol)
            chart?.onDraftEdit = nil
            chart?.setTicketDraft(nil)
        }
    }

    private func publish() {
        chart?.setTicketDraft(model.draft(last: last))
    }

    // MARK: - compact part

    private var header: some View {
        HStack(spacing: 8) {
            Text(Format.ticker(model.symbol)).font(.headline)
            if let account = app.trade.account {
                Text("\(account.name) · \(Format.money(account.freeMargin)) \(account.currency)")
                    .font(.caption).foregroundStyle(Color.Candela.textSecondary).lineLimit(1)
            }
            Spacer()
            Button(action: close) {
                Image(systemName: "xmark").font(.system(size: 14, weight: .semibold))
                    .foregroundStyle(Color.Candela.textSecondary)
                    .frame(width: 30, height: 30)
                    .background(Color.Candela.surfaceRaised, in: Circle())
            }
            .buttonStyle(.plain)
            .accessibilityLabel("Close")
        }
    }

    private var sides: some View {
        HStack(spacing: 8) {
            sideButton(.sell)
            sideButton(.buy)
        }
    }

    private func sideButton(_ side: TradeSide) -> some View {
        let on = model.side == side
        let color = side == .buy ? Color.Candela.accent : Color.Candela.down
        return Button { model.side = side } label: {
            VStack(spacing: 1) {
                Text(side == .buy ? "Buy" : "Sell").font(.subheadline.weight(.semibold))
                Text(Format.price(last, decimals: model.decimals)).font(.caption).monospacedDigit()
                    .opacity(0.85)
            }
            .foregroundStyle(on ? Color.white : color)
            .frame(maxWidth: .infinity, minHeight: 46)
            .background(on ? color : Color.Candela.surfaceRaised, in: RoundedRectangle(cornerRadius: candelaRadius))
            .contentShape(RoundedRectangle(cornerRadius: candelaRadius))
        }
        .buttonStyle(.plain)
        .accessibilityLabel(side == .buy ? "Buy" : "Sell")
        .accessibilityAddTraits(on ? .isSelected : [])
    }

    private var types: some View {
        HStack(spacing: 4) {
            ForEach([(OrderType.market, "Market"), (.limit, "Limit"), (.stop, "Stop")], id: \.0) { type, title in
                chip(title, on: model.type == type) { model.setType(type, last: last) }
            }
        }
    }

    private var quantity: some View {
        HStack(spacing: 0) {
            stepButton("minus", "Less") { model.step(-1) }
            TextField("Qty", text: $model.quantity)
                .multilineTextAlignment(.center)
                .monospacedDigit()
                .font(.subheadline.weight(.medium))
                .frame(width: 64)
                #if os(iOS)
                .keyboardType(.decimalPad)
                #endif
                .accessibilityLabel("Quantity")
            stepButton("plus", "More") { model.step(1) }
        }
        .frame(height: 34)
        .background(Color.Candela.surfaceRaised, in: RoundedRectangle(cornerRadius: candelaRadius))
    }

    private func stepButton(_ icon: String, _ label: String, action: @escaping () -> Void) -> some View {
        Button(action: action) {
            Image(systemName: icon).font(.system(size: 13, weight: .semibold))
                .frame(width: 34, height: 34).contentShape(Rectangle())
        }
        .buttonStyle(.plain)
        .foregroundStyle(Color.Candela.textPrimary)
        .accessibilityLabel(label)
    }

    private func chip(_ title: String, on: Bool, action: @escaping () -> Void) -> some View {
        Button(action: action) {
            Text(title).font(.subheadline.weight(on ? .semibold : .regular))
                .foregroundStyle(on ? Color.Candela.textPrimary : Color.Candela.textSecondary)
                .padding(.horizontal, 10)
                .frame(height: 34)
                .background(on ? Color.Candela.surfaceRaised : .clear, in: RoundedRectangle(cornerRadius: candelaRadius))
                .overlay {
                    if !on { RoundedRectangle(cornerRadius: candelaRadius).strokeBorder(Color.Candela.line) }
                }
                .contentShape(Rectangle())
        }
        .buttonStyle(.plain)
        .accessibilityAddTraits(on ? .isSelected : [])
    }

    /// The entry price, set on the chart or in the fields below.
    private func priceChip(_ title: String, _ value: String) -> some View {
        Text("\(title) \(OrderTicketModel.number(value).map { Format.price($0, decimals: model.decimals) } ?? "—")")
            .font(.caption.weight(.medium)).monospacedDigit()
            .foregroundStyle(Color.Candela.textPrimary)
            .padding(.horizontal, 8).frame(height: 30)
            .background(Color.Candela.surfaceRaised, in: RoundedRectangle(cornerRadius: candelaRadius))
    }

    private func exitChip(takeProfit: Bool) -> some View {
        let on = takeProfit ? model.withTP : model.withSL
        let value = OrderTicketModel.number(takeProfit ? model.tp : model.sl)
        let color = takeProfit ? Color.Candela.up : Color.Candela.down
        let name = takeProfit ? "TP" : "SL"
        return Button { model.toggle(takeProfit: takeProfit, last: last) } label: {
            HStack(spacing: 4) {
                Image(systemName: on ? "checkmark" : "plus").font(.system(size: 10, weight: .bold))
                Text(on ? "\(name) \(value.map { Format.price($0, decimals: model.decimals) } ?? "—")" : name)
                    .monospacedDigit()
            }
            .font(.caption.weight(.medium))
            .foregroundStyle(on ? color : Color.Candela.textSecondary)
            .padding(.horizontal, 8).frame(height: 30)
            .background(on ? color.opacity(0.14) : .clear, in: RoundedRectangle(cornerRadius: candelaRadius))
            .overlay {
                if !on { RoundedRectangle(cornerRadius: candelaRadius).strokeBorder(Color.Candela.line) }
            }
            .contentShape(Rectangle())
        }
        .buttonStyle(.plain)
        .accessibilityLabel(takeProfit ? "Take Profit" : "Stop Loss")
        .accessibilityAddTraits(on ? .isSelected : [])
    }

    private var sendTitle: String {
        let verb = model.side == .buy ? "Buy" : "Sell"
        let qty = model.quantity.trimmingCharacters(in: .whitespaces)
        let kind: String
        switch model.type {
        case .market: kind = "Market"
        case .limit: kind = "Limit"
        case .stop: kind = "Stop"
        case .stopLimit: kind = "Stop Limit"
        }
        return "\(verb) \(qty.isEmpty ? "" : qty + " ")\(Format.ticker(model.symbol)) · \(kind)"
    }

    private var send: some View {
        Button(action: place) {
            if busy { ProgressView().tint(.white) } else { Text(sendTitle) }
        }
        .buttonStyle(CandelaButtonStyle(model.side == .buy ? .buy : .sell, height: 46))
        .disabled(busy || OrderTicketModel.number(model.quantity) ?? 0 <= 0)
    }

    // MARK: - pulled up

    private var more: some View {
        VStack(spacing: 0) {
            Hairline().padding(.vertical, 8)
            row("Type") {
                Picker("Type", selection: Binding(get: { model.type }, set: { model.setType($0, last: last) })) {
                    Text("Market").tag(OrderType.market)
                    Text("Limit").tag(OrderType.limit)
                    Text("Stop").tag(OrderType.stop)
                    Text("Stop Limit").tag(OrderType.stopLimit)
                }
                .labelsHidden()
            }
            if model.hasStop { priceRow("Stop Price", $model.stop) }
            if model.hasLimit { priceRow("Limit Price", $model.limit) }
            row("Take Profit") { Toggle("", isOn: exitBinding(true)).labelsHidden() }
            if model.withTP { priceRow("Take Profit Price", $model.tp) }
            row("Stop Loss") { Toggle("", isOn: exitBinding(false)).labelsHidden() }
            if model.withSL { priceRow("Stop Loss Price", $model.sl) }
            row("Day Order") { Toggle("", isOn: $model.day).labelsHidden() }
        }
    }

    private func exitBinding(_ takeProfit: Bool) -> Binding<Bool> {
        Binding(get: { takeProfit ? model.withTP : model.withSL },
                set: { on in
                    if on != (takeProfit ? model.withTP : model.withSL) {
                        model.toggle(takeProfit: takeProfit, last: last)
                    }
                })
    }

    private func row(_ title: LocalizedStringKey, @ViewBuilder content: () -> some View) -> some View {
        HStack {
            Text(title).font(.subheadline)
            Spacer()
            content()
        }
        .frame(minHeight: 46)
        .overlay(alignment: .bottom) { Hairline() }
    }

    private func priceRow(_ title: LocalizedStringKey, _ text: Binding<String>) -> some View {
        row(title) {
            TextField("0", text: text)
                .multilineTextAlignment(.trailing)
                .monospacedDigit()
                #if os(iOS)
                .keyboardType(.decimalPad)
                #endif
        }
    }

    private func place() {
        busy = true
        error = nil
        let ticket = model.ticket()
        Task {
            defer { busy = false }
            do {
                try await app.trade.place(ticket)
                close()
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
