import Foundation
import Observation
import CandelaCore

/// Paper trading: the user's accounts, the selected one live, its fills, and
/// what the chart's trading lines ask for.
@MainActor
@Observable
public final class TradeModel {
    public private(set) var accounts: [PaperAccountInfo] = []
    public private(set) var fills: [FillInfo] = []
    public private(set) var moreFills = false
    public private(set) var loading = false
    public var error: String?
    /// One-line messages (fills, cancels, refused line moves); the newest last.
    public private(set) var notices: [String] = []

    /// The selected account's id (kept on the device, per server and user).
    public private(set) var selectedID: String? {
        didSet { if let selectedID { defaults.set(selectedID, forKey: key) } }
    }

    @ObservationIgnored private var core: CandelaCore?
    @ObservationIgnored private var live: Task<Void, Never>?
    @ObservationIgnored private var nextBefore: UInt64?
    @ObservationIgnored private let defaults: UserDefaults
    @ObservationIgnored private var key = "candela.paper.v1"
    /// Called with the selected account whenever it changes (for the chart).
    @ObservationIgnored public var onAccount: ((PaperAccountInfo?) -> Void)?

    init(defaults: UserDefaults = .standard) {
        self.defaults = defaults
    }

    /// The selected account.
    public var account: PaperAccountInfo? {
        accounts.first { $0.id == selectedID } ?? accounts.first
    }

    func attach(_ core: CandelaCore, scope: String) {
        guard self.core !== core else { return }
        reset()
        self.core = core
        key = "candela.paper.v1.\(scope)"
        selectedID = defaults.string(forKey: key)
        Task { await reload() }
    }

    func reset() {
        live?.cancel()
        live = nil
        core = nil
        accounts = []
        fills = []
        notices = []
        selectedID = nil
        onAccount?(nil)
    }

    /// Reads the accounts again and follows the selected one.
    public func reload() async {
        guard let core else { return }
        loading = true
        defer { loading = false }
        do {
            accounts = try await core.paperAccounts()
            error = nil
            if account?.id != selectedID { selectedID = account?.id }
            follow()
            await loadFills(again: true)
        } catch {
            self.error = errorText(error)
        }
    }

    /// Picks another account.
    public func select(_ id: String) {
        guard id != selectedID else { return }
        selectedID = id
        fills = []
        follow()
        Task { await loadFills(again: true) }
    }

    /// Opens an account and selects it.
    public func create(_ new: NewPaperAccount) async throws {
        guard let core else { return }
        let account = try await core.createPaperAccount(account: new)
        accounts.append(account)
        select(account.id)
    }

    /// Starts the selected account again.
    public func resetAccount(balance: String?) async throws {
        guard let core, let id = account?.id else { return }
        let fresh = try await core.resetPaperAccount(account: id, startingBalance: balance)
        replace(fresh)
        fills = []
        await loadFills(again: true)
    }

    /// Deletes the selected account.
    public func deleteAccount() async throws {
        guard let core, let id = account?.id else { return }
        try await core.deletePaperAccount(account: id)
        accounts.removeAll { $0.id == id }
        selectedID = accounts.first?.id
        follow()
    }

    /// Places an order in the selected account.
    public func place(_ ticket: OrderTicket) async throws {
        guard let core, let id = account?.id else {
            throw FfiError.Failed(code: "no_account", message: String(localized: "Open a paper account first."), fields: [])
        }
        let order = try await core.placeOrder(account: id, ticket: ticket)
        guard order.orderType == .market else { return }
        // A market order fills at the next trade: while the market is closed it waits,
        // drawn on the chart at the last price. Say so instead of leaving it unexplained.
        Task { [weak self] in
            try? await Task.sleep(for: .seconds(3))
            guard let self, self.account?.id == id,
                  self.account?.orders.contains(where: { $0.id == order.id }) == true else { return }
            self.notify(String(localized: "No trades right now (market closed?). The order fills at the next trade."))
        }
    }

    public func cancel(_ order: OrderInfo) async {
        guard let core, let id = account?.id else { return }
        await run { try await core.cancelOrder(account: id, orderId: order.id) }
    }

    public func close(_ position: PositionInfo) async {
        guard let core, let id = account?.id else { return }
        await run { _ = try await core.closePosition(account: id, symbol: position.symbol) }
    }

    /// Changes an order's prices or quantity (empty strings stay).
    public func modify(_ order: OrderInfo, quantity: String?, limit: String?, stop: String?) async throws {
        guard let core, let id = account?.id else { return }
        _ = try await core.modifyOrder(account: id, orderId: order.id, quantity: quantity,
                                       limitPrice: limit, stopPrice: stop)
    }

    /// Carries out what the user did to trading lines on the chart.
    public func handle(_ actions: [TradeLineAction]) {
        guard let core, let account else { return }
        for action in actions {
            let request = lineRequest(account: account, action: action)
            Task {
                do {
                    if let reason = try await core.applyLineRequest(account: account.id, request: request) {
                        notify(reason)
                        onAccount?(self.account)
                    }
                } catch {
                    notify(errorText(error))
                    onAccount?(self.account) // the line goes back
                }
            }
        }
    }

    /// The next, older page of fills.
    public func loadFills(again: Bool = false) async {
        guard let core, let id = account?.id else { return }
        if !again && nextBefore == nil { return }
        do {
            let page = try await core.paperFills(account: id, before: again ? nil : nextBefore, limit: 100)
            guard id == account?.id else { return }
            fills = again ? page.fills : fills + page.fills
            nextBefore = page.nextBefore
            moreFills = page.nextBefore != nil
        } catch {
            self.error = errorText(error)
        }
    }

    public func dismissNotice() {
        if !notices.isEmpty { notices.removeFirst() }
    }

    // MARK: - private

    private func follow() {
        live?.cancel()
        onAccount?(account)
        guard let core, let id = account?.id else { return }
        let stream = core.watchAccount(account: id)
        live = Task { [weak self] in
            while let update = await stream.next() {
                guard let self, !Task.isCancelled else { return }
                switch update {
                case let .state(account):
                    self.replace(account)
                case let .fills(new):
                    self.fills = new.reversed() + self.fills.filter { f in !new.contains { $0.id == f.id } }
                    for fill in new { self.notify(Self.describe(fill)) }
                case let .cancelled(_, reason):
                    self.notify(reason)
                case .reload:
                    await self.loadFills(again: true)
                case .deleted:
                    self.accounts.removeAll { $0.id == id }
                    self.selectedID = self.accounts.first?.id
                    self.follow()
                    return
                case let .error(message):
                    self.error = message
                }
            }
        }
    }

    private func replace(_ fresh: PaperAccountInfo) {
        if let i = accounts.firstIndex(where: { $0.id == fresh.id }) {
            accounts[i] = fresh
        } else {
            accounts.append(fresh)
        }
        if fresh.id == account?.id { onAccount?(fresh) }
    }

    private func run(_ work: () async throws -> Void) async {
        do {
            try await work()
        } catch {
            notify(errorText(error))
        }
    }

    private func notify(_ text: String) {
        notices.append(text)
        if notices.count > 3 { notices.removeFirst() }
        Task {
            try? await Task.sleep(for: .seconds(6))
            if notices.first == text { notices.removeFirst() }
        }
    }

    nonisolated static func describe(_ fill: FillInfo) -> String {
        let side = fill.side == .buy ? String(localized: "Bought") : String(localized: "Sold")
        return "\(side) \(fill.quantity) \(Format.ticker(fill.symbol)) @ \(Format.money(fill.price, decimals: decimals(fill.price)))"
    }

    /// Decimals a decimal string has (at least 2), to show it as sent.
    nonisolated static func decimals(_ text: String) -> Int {
        guard let dot = text.firstIndex(of: ".") else { return 2 }
        return max(2, text.distance(from: dot, to: text.endIndex) - 1)
    }
}
