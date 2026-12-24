import SwiftUI
import CandelaCore

/// The selected paper account: summary, positions, orders and history.
struct TradeView: View {
    @Environment(AppModel.self) private var app
    @State private var ticket: OrderTicketDraft?
    @State private var newAccount = false
    @State private var confirmReset = false
    @State private var confirmDelete = false
    @State private var tab: Tab = .positions
    @State private var editing: OrderInfo?

    enum Tab: Hashable { case positions, orders, history }

    var body: some View {
        let trade = app.trade
        List {
            if let error = trade.error {
                Text(error).foregroundStyle(Color.Candela.down).font(.footnote)
            }
            if let account = trade.account {
                SummaryGrid(account: account)
                    .listRowBackground(Color.Candela.bgPanel)
                    .listRowSeparator(.hidden)
                CandelaSegments(items: [
                    (Tab.positions, String(localized: "Positions \(account.positions.count)")),
                    (Tab.orders, String(localized: "Orders \(account.orders.count)")),
                    (Tab.history, String(localized: "History")),
                ], selection: $tab)
                .listRowBackground(Color.Candela.bgPanel)
                .listRowInsets(EdgeInsets())
                .listRowSeparator(.hidden)
                Group {
                    switch tab {
                    case .positions: positions(account)
                    case .orders: orders(account)
                    case .history: history()
                    }
                }
                .listRowBackground(Color.Candela.bgPanel)
                .listRowSeparatorTint(Color.Candela.border)
            }
        }
        .listStyle(.plain)
        .candelaList()
        .overlay {
            if trade.accounts.isEmpty && !trade.loading && trade.error == nil {
                ContentUnavailableView {
                    Label("Practise trading", systemImage: "briefcase")
                } description: {
                    Text("Trade with play money at real prices. Nothing you do here costs real money.")
                } actions: {
                    Button("Open Practice Account") { newAccount = true }
                        .buttonStyle(CandelaButtonStyle(.primary, fullWidth: false))
                }
            }
        }
        .refreshable { await trade.reload() }
        .navigationTitle(trade.account?.name ?? String(localized: "Trade"))
        .candelaScreen()
        .toolbar {
            ToolbarItem(placement: .primaryAction) {
                Button("New Order", systemImage: "plus") {
                    ticket = OrderTicketDraft(symbol: app.symbol, side: .buy)
                }
                .disabled(trade.account == nil)
            }
            .sharedBackgroundVisibility(.hidden)
            ToolbarItem(placement: .primaryAction) {
                Menu("Account", systemImage: "person.crop.circle") {
                    if trade.accounts.count > 1 {
                        Picker("Account", selection: Binding(get: { trade.account?.id ?? "" },
                                                             set: { trade.select($0) })) {
                            ForEach(trade.accounts, id: \.id) { Text($0.name).tag($0.id) }
                        }
                    }
                    Button("New Account…", systemImage: "plus.circle") { newAccount = true }
                    if trade.account != nil {
                        Button("Reset Account…", systemImage: "arrow.counterclockwise") { confirmReset = true }
                        Button("Delete Account…", systemImage: "trash", role: .destructive) { confirmDelete = true }
                    }
                }
            }
            .sharedBackgroundVisibility(.hidden)
        }
        .safeAreaInset(edge: .bottom) { NoticeStack(notices: trade.notices) }
        .sheet(item: $ticket) { draft in OrderTicketView(draft: draft) }
        .sheet(item: $editing) { order in ModifyOrderView(order: order) }
        .sheet(isPresented: $newAccount) { NewAccountView() }
        .confirmationDialog("Reset \(trade.account?.name ?? "")?", isPresented: $confirmReset, titleVisibility: .visible) {
            Button("Reset", role: .destructive) {
                Task { do { try await trade.resetAccount(balance: nil) } catch { trade.error = errorText(error) } }
            }
        } message: {
            Text("Positions, orders and history are removed; the balance starts again.")
        }
        .confirmationDialog("Delete \(trade.account?.name ?? "")?", isPresented: $confirmDelete, titleVisibility: .visible) {
            Button("Delete", role: .destructive) {
                Task { do { try await trade.deleteAccount() } catch { trade.error = errorText(error) } }
            }
        } message: {
            Text("The account and its history are deleted for good.")
        }
    }

    @ViewBuilder private func positions(_ account: PaperAccountInfo) -> some View {
        if account.positions.isEmpty {
            Text("No open positions.").foregroundStyle(.secondary)
        }
        ForEach(account.positions, id: \.symbol) { p in
            let long = !p.quantity.hasPrefix("-")
            HStack {
                VStack(alignment: .leading, spacing: 2) {
                    HStack(spacing: 6) {
                        SideTag(buy: long, text: long ? "LONG" : "SHORT")
                        Text(Format.ticker(p.symbol)).font(.body.weight(.medium))
                    }
                    Text("\(p.quantity.trimmingCharacters(in: ["-"])) @ \(Format.money(p.averagePrice, decimals: TradeModel.decimals(p.averagePrice)))")
                        .font(.caption.monospacedDigit()).foregroundStyle(.secondary)
                }
                Spacer()
                VStack(alignment: .trailing, spacing: 2) {
                    PnL(text: p.unrealizedPnl)
                    Text(Format.money(p.markPrice, decimals: TradeModel.decimals(p.markPrice)))
                        .font(.caption.monospacedDigit()).foregroundStyle(.secondary)
                }
            }
            .swipeActions {
                Button("Close") { Task { await app.trade.close(p) } }.tint(Color.Candela.down)
            }
            .contextMenu {
                Button("Show Chart", systemImage: "chart.xyaxis.line") { app.symbol = p.symbol }
                Button("Close Position", systemImage: "xmark.circle", role: .destructive) {
                    Task { await app.trade.close(p) }
                }
            }
        }
    }

    @ViewBuilder private func orders(_ account: PaperAccountInfo) -> some View {
        if account.orders.isEmpty {
            Text("No working orders.").foregroundStyle(.secondary)
        }
        ForEach(account.orders, id: \.id) { o in
            HStack {
                VStack(alignment: .leading, spacing: 2) {
                    HStack(spacing: 6) {
                        SideTag(buy: o.side == .buy, text: o.side == .buy ? "BUY" : "SELL")
                        Text(Format.ticker(o.symbol)).font(.body.weight(.medium))
                    }
                    Text(OrderText.kind(o)).font(.caption).foregroundStyle(.secondary)
                }
                Spacer()
                VStack(alignment: .trailing, spacing: 2) {
                    Text(OrderText.price(o)).font(.body.monospacedDigit())
                    Text(o.quantity).font(.caption.monospacedDigit()).foregroundStyle(.secondary)
                }
            }
            .swipeActions {
                Button("Cancel") { Task { await app.trade.cancel(o) } }.tint(Color.Candela.down)
                if o.orderType != .market {
                    Button("Modify") { editing = o }.tint(Color.Candela.accent)
                }
            }
            .contextMenu {
                if o.orderType != .market {
                    Button("Modify…", systemImage: "slider.horizontal.3") { editing = o }
                }
                Button("Cancel Order", systemImage: "xmark.circle", role: .destructive) {
                    Task { await app.trade.cancel(o) }
                }
            }
        }
    }

    @ViewBuilder private func history() -> some View {
        if app.trade.fills.isEmpty {
            Text("No trades yet.").foregroundStyle(.secondary)
        }
        ForEach(app.trade.fills, id: \.id) { f in
            HStack {
                VStack(alignment: .leading, spacing: 2) {
                    HStack(spacing: 6) {
                        SideTag(buy: f.side == .buy, text: f.side == .buy ? "BUY" : "SELL")
                        Text(Format.ticker(f.symbol)).font(.body.weight(.medium))
                    }
                    Text(Date(timeIntervalSince1970: Double(f.time) / 1000), format: .dateTime.day().month().hour().minute())
                        .font(.caption).foregroundStyle(.secondary)
                }
                Spacer()
                VStack(alignment: .trailing, spacing: 2) {
                    Text("\(f.quantity) @ \(Format.money(f.price, decimals: TradeModel.decimals(f.price)))")
                        .font(.body.monospacedDigit())
                    if Double(f.realizedPnl) != 0 { PnL(text: f.realizedPnl).font(.caption) }
                }
            }
        }
        if app.trade.moreFills {
            Button("Load Older") { Task { await app.trade.loadFills() } }
        }
    }
}

/// Balance, equity, P&L and margin in two columns.
struct SummaryGrid: View {
    let account: PaperAccountInfo

    var body: some View {
        Grid(alignment: .leading, horizontalSpacing: 16, verticalSpacing: 8) {
            GridRow {
                cell("Equity", Format.money(account.equity))
                cell("Balance", Format.money(account.balance))
            }
            GridRow {
                VStack(alignment: .leading, spacing: 2) {
                    Text("Open P&L").font(.caption).foregroundStyle(.secondary)
                    PnL(text: account.unrealizedPnl)
                }
                VStack(alignment: .leading, spacing: 2) {
                    Text("Closed P&L").font(.caption).foregroundStyle(.secondary)
                    PnL(text: account.realizedPnl)
                }
            }
            GridRow {
                cell("Margin Used", Format.money(account.marginUsed))
                cell("Free Margin", Format.money(account.freeMargin))
            }
        }
        .frame(maxWidth: .infinity, alignment: .leading)
        .accessibilityElement(children: .combine)
    }

    private func cell(_ title: LocalizedStringKey, _ value: String) -> some View {
        VStack(alignment: .leading, spacing: 2) {
            Text(title).font(.caption).foregroundStyle(.secondary)
            Text("\(value) \(account.currency)").font(.body.monospacedDigit())
        }
    }
}

/// A signed amount in the profit or loss colour.
struct PnL: View {
    let text: String
    var body: some View {
        let v = Double(text) ?? 0
        Text(Format.change(v, decimals: 2))
            .font(.body.monospacedDigit())
            .foregroundStyle(v < 0 ? Color.Candela.down : v > 0 ? Color.Candela.up : .secondary)
    }
}

/// A small flat BUY/SELL tag.
struct SideTag: View {
    let buy: Bool
    let text: String
    var body: some View {
        Text(text)
            .font(.caption2.weight(.semibold))
            .padding(.horizontal, 4)
            .padding(.vertical, 1)
            .foregroundStyle(buy ? Color.Candela.accent : Color.Candela.down)
            .overlay(RoundedRectangle(cornerRadius: 4).stroke(buy ? Color.Candela.accent : Color.Candela.down, lineWidth: 1))
    }
}

/// Short messages over the bottom of a screen.
struct NoticeStack: View {
    let notices: [String]
    var body: some View {
        if !notices.isEmpty {
            VStack(spacing: 4) {
                ForEach(Array(notices.enumerated()), id: \.offset) { _, text in
                    Text(text)
                        .font(.footnote)
                        .padding(.horizontal, 12)
                        .padding(.vertical, 8)
                        .frame(maxWidth: .infinity, alignment: .leading)
                        .background(Color.Candela.bgPanel, in: RoundedRectangle(cornerRadius: 6))
                        .overlay(RoundedRectangle(cornerRadius: 6).stroke(Color.Candela.border))
                }
            }
            .padding(.horizontal)
            .padding(.bottom, 4)
            .accessibilityElement(children: .combine)
        }
    }
}

enum OrderText {
    static func kind(_ o: OrderInfo) -> String {
        let role: String = switch o.role {
        case .takeProfit: String(localized: "Take profit")
        case .stopLoss: String(localized: "Stop loss")
        case .entry: ""
        }
        let type: String = switch o.orderType {
        case .market: String(localized: "Market")
        case .limit: String(localized: "Limit")
        case .stop: String(localized: "Stop")
        case .stopLimit: String(localized: "Stop limit")
        }
        return role.isEmpty ? type : "\(role) · \(type)"
    }

    static func price(_ o: OrderInfo) -> String {
        let p = o.orderType == .stop || (o.orderType == .stopLimit && !o.triggered) ? o.stopPrice : o.limitPrice
        guard let p else { return String(localized: "Market") }
        return Format.money(p, decimals: TradeModel.decimals(p))
    }
}
