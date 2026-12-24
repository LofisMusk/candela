import Foundation
import Observation
import CandelaCore

/// The chart on screen: the core's `ChartView` plus what the toolbar shows.
@MainActor
@Observable
public final class ChartModel {
    public private(set) var status: ChartStatus?
    public private(set) var scale = ScaleState(mode: .normal, inverted: false, autoScale: true)
    public private(set) var indicators: [ChartIndicator] = []
    public private(set) var drawingTool: String?
    /// The view could not start (no Metal device, …).
    public private(set) var failure: String?

    @ObservationIgnored public private(set) var view: ChartView?
    @ObservationIgnored private var shown: (core: CandelaCore, symbol: String, timeframe: String)?
    @ObservationIgnored private var revision: UInt64 = .max
    @ObservationIgnored private var account: PaperAccountInfo?
    /// Called with what the user did to trading lines (the Trade tab handles them).
    @ObservationIgnored public var onTradeLineActions: (([TradeLineAction]) -> Void)?

    public init() {}

    /// The host view made the core view.
    func attach(_ view: ChartView) {
        self.view = view
        failure = nil
        if let shown { try? view.show(core: shown.core, symbol: shown.symbol, timeframe: shown.timeframe) }
        view.setAccountLines(account: account)
        refresh()
    }

    func fail(_ message: String) {
        failure = message
    }

    /// Shows `symbol` in `timeframe` (again only when something changed).
    public func show(core: CandelaCore, symbol: String, timeframe: String) {
        if let shown, shown.core === core, shown.symbol == symbol, shown.timeframe == timeframe { return }
        shown = (core, symbol, timeframe)
        try? view?.show(core: core, symbol: symbol, timeframe: timeframe)
        view?.setAccountLines(account: account)
    }

    /// Shows `account`'s position and orders in the chart's symbol (none: hides them).
    public func setAccount(_ account: PaperAccountInfo?) {
        self.account = account
        view?.setAccountLines(account: account)
    }

    /// Loads the latest bars again.
    public func reload() {
        guard let shown else { return }
        try? view?.reload(core: shown.core)
    }

    /// Called after every frame by the host: copies what changed.
    func afterFrame() {
        guard let view else { return }
        let next = view.status()
        if next.revision != revision {
            revision = next.revision
            status = next
        }
        let s = view.scaleState()
        if s != scale { scale = s }
        let tool = view.drawingTool()
        if tool != drawingTool { drawingTool = tool }
        let actions = view.takeTradeLineActions()
        if !actions.isEmpty { onTradeLineActions?(actions) }
    }

    func refresh() {
        guard let view else { return }
        indicators = view.indicators()
        afterFrame()
    }

    // MARK: - commands

    public func setScaleMode(_ mode: ScaleMode) {
        view?.setScaleMode(mode: scale.mode == mode ? .normal : mode)
    }

    public func toggleAutoScale() {
        view?.setAutoScale(enabled: !scale.autoScale)
    }

    public func resetView() {
        view?.resetView()
    }

    public func showSince(_ date: Date) {
        view?.showSince(fromMs: Int64(date.timeIntervalSince1970 * 1000))
    }

    @discardableResult
    public func addBuiltin(_ id: String) -> String? {
        guard let view else { return nil }
        do {
            _ = try view.addBuiltin(id: id)
            indicators = view.indicators()
            return nil
        } catch {
            return errorText(error)
        }
    }

    @discardableResult
    public func addScript(_ source: String) -> String? {
        guard let view else { return nil }
        do {
            _ = try view.addScript(source: source)
            indicators = view.indicators()
            return nil
        } catch {
            return errorText(error)
        }
    }

    public func removeIndicator(_ id: UInt32) {
        _ = view?.removeIndicator(id: id)
        indicators = view?.indicators() ?? []
    }

    public func setIndicatorVisible(_ id: UInt32, _ visible: Bool) {
        _ = view?.setIndicatorVisible(id: id, visible: visible)
        indicators = view?.indicators() ?? []
    }

    public func setDrawingTool(_ tool: String?) {
        try? view?.setDrawingTool(tool: tool)
        drawingTool = view?.drawingTool()
    }

    public func deleteSelectedDrawing() {
        _ = view?.deleteSelectedDrawing()
    }

    public func setTradingLines(json: String) {
        try? view?.setTradingLinesJson(json: json)
    }
}
