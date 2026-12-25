import Foundation
import Observation
import CandelaCore

/// The latest price and the change against the previous daily close.
public struct Quote: Equatable, Sendable {
    public var last: Double?
    public var previousClose: Double?
    public var live: Bool = false
    public var error: String?

    /// Change in price.
    public var change: Double? {
        guard let last, let previousClose else { return nil }
        return last - previousClose
    }

    /// Change in percent.
    public var changePercent: Double? {
        guard let change, let previousClose, previousClose != 0 else { return nil }
        return change / previousClose * 100
    }
}

/// Live quotes for the symbols on screen, reference-counted.
@MainActor
@Observable
public final class QuoteStore {
    public private(set) var quotes: [String: Quote] = [:]
    /// Decimals per symbol, once resolved.
    public private(set) var decimals: [String: Int] = [:]
    /// Names per symbol, once resolved.
    public private(set) var names: [String: String] = [:]
    /// Exchanges per symbol, once resolved (for logos).
    public private(set) var exchanges: [String: String] = [:]

    @ObservationIgnored private var core: CandelaCore?
    @ObservationIgnored private var tasks: [String: Task<Void, Never>] = [:]
    @ObservationIgnored private var counts: [String: Int] = [:]

    func attach(_ core: CandelaCore) {
        guard self.core !== core else { return }
        reset()
        self.core = core
    }

    func reset() {
        for task in tasks.values { task.cancel() }
        tasks = [:]
        counts = [:]
        quotes = [:]
        core = nil
    }

    /// Starts live updates for `symbol` until a matching `release`.
    public func retain(_ symbol: String) {
        counts[symbol, default: 0] += 1
        guard counts[symbol] == 1, let core else { return }
        tasks[symbol] = Task { [weak self] in
            await self?.run(symbol, core: core)
        }
    }

    /// Ends one `retain`.
    public func release(_ symbol: String) {
        guard let n = counts[symbol] else { return }
        if n <= 1 {
            counts[symbol] = nil
            tasks.removeValue(forKey: symbol)?.cancel()
        } else {
            counts[symbol] = n - 1
        }
    }

    /// Keeps exactly `symbols` live (for a list that changed).
    public func keep(_ symbols: Set<String>) {
        for symbol in Set(counts.keys).subtracting(symbols) {
            counts[symbol] = 1
            release(symbol)
        }
        for symbol in symbols where counts[symbol] == nil { retain(symbol) }
    }

    private func run(_ symbol: String, core: CandelaCore) async {
        var failures = 0
        while !Task.isCancelled {
            do {
                async let details = core.resolveSymbol(symbol: symbol)
                async let daily = core.bars(symbol: symbol, timeframe: "1D", limit: 2, before: nil)
                let (info, bars) = try await (details, daily)
                decimals[symbol] = Int(info.instrument.priceDecimals)
                names[symbol] = info.instrument.name
                exchanges[symbol] = info.instrument.exchange
                var quote = Quote()
                quote.last = bars.last?.close
                quote.previousClose = bars.count >= 2 ? bars[bars.count - 2].close : bars.last?.open
                quotes[symbol] = quote
                let stream = try core.watchQuote(symbol: symbol)
                failures = 0
                streamLoop: while let update = await stream.next() {
                    if Task.isCancelled { return }
                    switch update {
                    case let .trade(price, _):
                        quotes[symbol]?.last = price
                        quotes[symbol]?.live = true
                    case let .bar(bar, _):
                        quotes[symbol]?.last = bar.close
                        quotes[symbol]?.live = true
                    case .lagged:
                        break streamLoop // reload the daily bars
                    case let .live(live):
                        quotes[symbol]?.live = live
                    case let .error(message):
                        quotes[symbol]?.error = message
                        return
                    }
                }
                if Task.isCancelled { return }
            } catch FfiError.NotSignedIn {
                return
            } catch FfiError.Failed(_, let message, _) {
                quotes[symbol, default: Quote()].error = message
                return
            } catch {
                failures += 1
                // Tried again below; say why while there is no price to show.
                if quotes[symbol]?.last == nil { quotes[symbol, default: Quote()].error = errorText(error) }
            }
            try? await Task.sleep(for: .seconds(min(30, 1 << min(failures, 5))))
        }
    }
}
