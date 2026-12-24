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
    /// How the bars are drawn (`candles`, `line`, …).
    public private(set) var chartType = "candles"
    /// Every drawing is hidden.
    public private(set) var drawingsHidden = false
    /// The selected drawing's settings (`nil`: none selected).
    public private(set) var selectedDrawing: DrawingSettings?
    /// Snapping to the bars' open, high, low and close: `off`, `weak` or `strong`.
    public private(set) var magnet = UserDefaults.standard.string(forKey: "chart.magnet") ?? "off"
    /// Lines snap to 45° steps (horizontal, vertical, diagonal).
    public private(set) var angleSnap = UserDefaults.standard.bool(forKey: "chart.angleSnap")
    /// The tool stays after a drawing instead of going back to selecting.
    public private(set) var keepDrawing = UserDefaults.standard.bool(forKey: "chart.keepDrawing")
    /// The view could not start (no Metal device, …).
    public private(set) var failure: String?

    @ObservationIgnored public private(set) var view: ChartView?
    @ObservationIgnored private var shown: (core: CandelaCore, symbol: String, timeframe: String)?
    @ObservationIgnored private var revision: UInt64 = .max
    @ObservationIgnored private var account: PaperAccountInfo?
    /// Called with what the user did to trading lines (the Trade tab handles them).
    @ObservationIgnored public var onTradeLineActions: (([TradeLineAction]) -> Void)?
    /// The open order ticket: changes asked for by its draft lines on the chart.
    @ObservationIgnored var onDraftEdit: ((DraftEdit) -> Void)?

    public init() {}

    /// The host view made the core view.
    func attach(_ view: ChartView) {
        self.view = view
        failure = nil
        if let shown { try? view.show(core: shown.core, symbol: shown.symbol, timeframe: shown.timeframe) }
        view.setAccountLines(account: account)
        try? view.setMagnet(mode: magnet)
        view.setAngleSnap(on: angleSnap)
        view.setStayInDrawingMode(stay: keepDrawing)
        #if os(iOS)
        // A finger moves the chart like a map; no auto mode refitting prices under it.
        view.setFreeTouchScroll(on: true)
        // A moved order, TP or SL is sent only after its ✓, so a slip changes nothing.
        view.setConfirmLineMoves(on: true)
        #endif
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
        readSelection()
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
        let changes = view.takeDrawingChanges()
        if changes.selection || (changes.drawings && selectedDrawing != nil) {
            readSelection()
        }
        var actions = view.takeTradeLineActions()
        if !actions.isEmpty {
            // The ticket's draft lines change the ticket, the others the account.
            actions.removeAll { action in
                guard isDraftLine(id: action.lineId) else { return false }
                if let edit = draftEdit(action: action) { onDraftEdit?(edit) }
                return true
            }
            if !actions.isEmpty { onTradeLineActions?(actions) }
        }
    }

    func refresh() {
        guard let view else { return }
        indicators = view.indicators()
        afterFrame()
    }

    // MARK: - commands

    /// Shows the open order ticket's draft as preview lines (`nil`: closed).
    func setTicketDraft(_ draft: TicketDraft?) {
        view?.setTicketDraft(draft: draft)
    }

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
        readSelection()
    }

    private func readSelection() {
        let next = view?.selectedDrawing().flatMap { view?.drawingSettings(id: $0) }
        if next != selectedDrawing { selectedDrawing = next }
    }

    /// Changes the selected drawing with a JSON merge patch, e.g.
    /// `["style": ["extendRight": true]]`; `NSNull()` removes a field.
    public func updateSelectedDrawing(_ patch: [String: Any]) {
        guard let id = selectedDrawing?.id,
              let data = try? JSONSerialization.data(withJSONObject: patch),
              let json = String(data: data, encoding: .utf8)
        else { return }
        _ = try? view?.updateDrawing(id: id, patchJson: json)
        readSelection()
    }

    /// Changes the selected drawing's style.
    public func updateSelectedStyle(_ style: [String: Any]) {
        updateSelectedDrawing(["style": style])
    }

    /// A copy of the selected drawing, selected.
    public func cloneSelectedDrawing() {
        guard let id = selectedDrawing?.id else { return }
        _ = view?.cloneDrawing(id: id)
        readSelection()
    }

    /// Ends the selection (the style bar goes away).
    public func deselectDrawing() {
        view?.selectDrawing(id: nil)
        readSelection()
    }

    /// Off → weak → strong → off.
    public func cycleMagnet() {
        let next = ["off": "weak", "weak": "strong"][magnet] ?? "off"
        try? view?.setMagnet(mode: next)
        magnet = view?.magnet() ?? next
        UserDefaults.standard.set(magnet, forKey: "chart.magnet")
    }

    public func setAngleSnap(_ on: Bool) {
        view?.setAngleSnap(on: on)
        angleSnap = on
        UserDefaults.standard.set(on, forKey: "chart.angleSnap")
    }

    public func setKeepDrawing(_ on: Bool) {
        view?.setStayInDrawingMode(stay: on)
        keepDrawing = on
        UserDefaults.standard.set(on, forKey: "chart.keepDrawing")
    }

    public func setChartType(_ kind: String) {
        try? view?.setChartType(kind: kind)
        chartType = view?.chartType() ?? kind
    }

    public func setDrawingsHidden(_ hidden: Bool) {
        view?.setDrawingsHidden(hidden: hidden)
        drawingsHidden = view?.drawingsHidden() ?? hidden
    }

    /// The drawings on the chart, for the object tree.
    public func drawingList() -> [DrawingItem] {
        guard let json = view?.drawingsJson(), let data = json.data(using: .utf8),
              let list = try? JSONDecoder().decode([DrawingItem].self, from: data)
        else { return [] }
        return list
    }

    public func removeDrawing(_ id: String) {
        _ = view?.removeDrawing(id: id)
        readSelection()
    }

    public func selectDrawing(_ id: String?) {
        view?.selectDrawing(id: id)
        readSelection()
    }

    public func setTradingLines(json: String) {
        try? view?.setTradingLinesJson(json: json)
    }
}

/// One drawing as the object tree lists it (the rest of its JSON is not needed here).
public struct DrawingItem: Decodable, Identifiable, Sendable {
    public let id: String
    public let kind: String
    public let locked: Bool
    public let visible: Bool

    /// The kind in words.
    public var title: String {
        drawingTools.first { $0.id == kind }?.title
            ?? kind.replacingOccurrences(of: "_", with: " ").capitalized
    }

    enum CodingKeys: String, CodingKey { case id, kind, locked, visible }

    public init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        id = try c.decode(String.self, forKey: .id)
        kind = try c.decode(String.self, forKey: .kind)
        locked = try c.decodeIfPresent(Bool.self, forKey: .locked) ?? false
        visible = try c.decodeIfPresent(Bool.self, forKey: .visible) ?? true
    }
}

/// A drawing tool on the drawing bar.
public struct DrawingTool: Identifiable, Sendable {
    /// Wire name (`trend_line`, …).
    public let id: String
    public let title: String
    public let icon: String
}

/// The tools on the phone's drawing bar, most used first.
public let drawingTools: [DrawingTool] = [
    DrawingTool(id: "trend_line", title: String(localized: "Trend"), icon: "line.diagonal"),
    DrawingTool(id: "horizontal_line", title: String(localized: "Horizontal"), icon: "minus"),
    DrawingTool(id: "ray", title: String(localized: "Ray"), icon: "arrow.up.right"),
    DrawingTool(id: "vertical_line", title: String(localized: "Vertical"), icon: "poweron"),
    DrawingTool(id: "rectangle", title: String(localized: "Box"), icon: "rectangle"),
    DrawingTool(id: "fib_retracement", title: String(localized: "Fib"), icon: "line.3.horizontal.decrease"),
    DrawingTool(id: "text", title: String(localized: "Text"), icon: "textformat"),
    DrawingTool(id: "brush", title: String(localized: "Brush"), icon: "scribble"),
    DrawingTool(id: "long_position", title: String(localized: "Long"), icon: "arrow.up.square"),
    DrawingTool(id: "short_position", title: String(localized: "Short"), icon: "arrow.down.square"),
    DrawingTool(id: "measure", title: String(localized: "Measure"), icon: "ruler"),
]

extension TradeLineAction {
    /// The line the action is on.
    var lineId: String {
        switch self {
        case .move(let id, _), .cancel(let id), .createBracket(let id, _, _): id
        }
    }
}
