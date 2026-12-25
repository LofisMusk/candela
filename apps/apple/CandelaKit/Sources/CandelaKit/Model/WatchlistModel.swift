import Foundation
import Observation
import CandelaCore

/// The user's watchlist, synced through the server (offline copies by the core).
@MainActor
@Observable
public final class WatchlistModel {
    public private(set) var items: [WatchItem] = []
    public private(set) var saveState: SaveState = .loading
    public private(set) var error: String?

    @ObservationIgnored private var core: CandelaCore?
    @ObservationIgnored private weak var quotes: QuoteStore?
    @ObservationIgnored private var task: Task<Void, Never>?

    /// The symbols in order.
    public var symbols: [String] {
        items.compactMap { if case let .symbol(symbol) = $0 { symbol } else { nil } }
    }

    func attach(_ core: CandelaCore, quotes: QuoteStore) {
        guard self.core !== core else { return }
        self.core = core
        self.quotes = quotes
        task?.cancel()
        task = Task { [weak self] in
            await self?.reload()
            while let _ = await core.nextWatchlistChange() {
                guard let self, !Task.isCancelled else { return }
                await self.reload()
            }
        }
    }

    func reset() {
        task?.cancel()
        task = nil
        core = nil
        items = []
    }

    /// Reads the list again.
    public func reload() async {
        guard let core else { return }
        do {
            items = try await core.watchlist()
            saveState = try await core.watchlistState()
            error = nil
            quotes?.keep(Set(symbols))
        } catch {
            self.error = errorText(error)
        }
    }

    /// Adds `symbol` at the end (nothing if it is there already).
    public func add(_ symbol: String) {
        guard !symbols.contains(symbol) else { return }
        save(items + [.symbol(symbol: symbol)])
    }

    /// Removes the rows at `offsets`.
    public func remove(at offsets: IndexSet) {
        var next = items
        next.remove(atOffsets: offsets)
        save(next)
    }

    /// Removes `symbol`.
    public func remove(_ symbol: String) {
        save(items.filter { $0 != .symbol(symbol: symbol) })
    }

    /// Moves rows (drag to reorder).
    public func move(from source: IndexSet, to destination: Int) {
        var next = items
        next.move(fromOffsets: source, toOffset: destination)
        save(next)
    }

    /// Adds a section title at the end.
    public func addSection(_ title: String) {
        save(items + [.section(title: title)])
    }

    private func save(_ next: [WatchItem]) {
        items = next
        quotes?.keep(Set(symbols))
        guard let core else { return }
        Task {
            do {
                try await core.setWatchlist(items: next)
                saveState = try await core.watchlistState()
            } catch {
                self.error = errorText(error)
            }
        }
    }
}
