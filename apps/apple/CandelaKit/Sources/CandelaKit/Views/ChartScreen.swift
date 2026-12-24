import SwiftUI
import CandelaCore

/// Timeframes offered in the interval menu (Pine notation).
public let chartTimeframes: [String] = ["1", "5", "15", "30", "60", "240", "1D", "1W", "1M"]

/// The full-bleed chart. On iOS: an arrow on top to minimize it, one bar at the
/// bottom (symbol, interval, drawing, buy, sell, everything else); on the Mac a
/// dense toolbar row above it.
public struct ChartScreen: View {
    @Environment(AppModel.self) private var app
    @Bindable var chart: ChartModel
    /// Minimizes the chart (phone); `nil` where it cannot be minimized.
    let onMinimize: (() -> Void)?
    @State private var searching = false
    @State private var indicators = false
    @State private var tools = false
    @State private var drawing = false
    @State private var menu = false
    @State private var timeframes = false
    @State private var afterMenu: ChartMenuAction?
    @State private var alertDraft: AlertDraft?
    @State private var ticket: OrderTicketDraft?

    public init(chart: ChartModel, onMinimize: (() -> Void)? = nil) {
        self.chart = chart
        self.onMinimize = onMinimize
    }

    public var body: some View {
        VStack(spacing: 0) {
            #if os(macOS)
            ChartToolbarRow(chart: chart, searching: $searching, indicators: $indicators, tools: $tools,
                            order: order, alert: alert)
            Divider()
            #else
            if let onMinimize {
                ChartTopBar(chart: chart, minimize: onMinimize)
            }
            #endif
            ZStack {
                Color.Candela.bgChart
                ChartSurfaceView(model: chart)
                    .ignoresSafeArea(edges: .horizontal)
                overlay
            }
            .overlay(alignment: .bottom) { NoticeStack(notices: app.trade.notices) }
            #if os(iOS)
            if drawing {
                DrawingBar(chart: chart)
                    .transition(.move(edge: .bottom).combined(with: .opacity))
            }
            ChartBottomBar(chart: chart, drawing: $drawing,
                           search: { searching = true },
                           timeframes: { timeframes = true },
                           order: order,
                           more: { menu = true })
            #endif
        }
        #if os(iOS)
        .toolbar(.hidden, for: .navigationBar)
        .onChange(of: drawing) { _, on in
            if !on { chart.setDrawingTool(nil) }
        }
        .sheet(isPresented: $timeframes) {
            TimeframeSheet { timeframes = false }
                .presentationDetents([.height(300)])
        }
        .sheet(isPresented: $menu, onDismiss: runAfterMenu) {
            ChartMenuSheet(chart: chart) { action in
                afterMenu = action
                menu = false
            }
            .presentationDetents([.medium, .large])
        }
        #endif
        .sheet(isPresented: $searching) {
            SymbolSearchView { symbol in
                app.symbol = symbol
                searching = false
            }
        }
        .sheet(isPresented: $indicators) { IndicatorsSheet(chart: chart) }
        .sheet(isPresented: $tools) { DrawingToolsSheet(chart: chart) }
        .sheet(item: $ticket) { OrderTicketView(draft: $0) }
        .sheet(item: $alertDraft) { AlertEditorView(draft: $0) }
        .task(id: "\(app.symbol)|\(app.timeframe)|\(app.core.map { ObjectIdentifier($0).hashValue } ?? 0)") {
            guard let core = app.core else { return }
            chart.show(core: core, symbol: app.symbol, timeframe: app.timeframe)
        }
    }

    private func order(_ side: TradeSide) {
        ticket = OrderTicketDraft(symbol: app.symbol, side: side)
    }

    private func alert() {
        alertDraft = AlertDraft(symbol: app.symbol, timeframe: app.timeframe, price: chart.status?.lastPrice)
    }

    private func runAfterMenu() {
        guard let action = afterMenu else { return }
        afterMenu = nil
        switch action {
        case .indicators: indicators = true
        case .alert: alert()
        }
    }

    @ViewBuilder private var overlay: some View {
        if let failure = chart.failure {
            ContentUnavailableView("Chart Unavailable", systemImage: "exclamationmark.triangle", description: Text(failure))
        } else if let status = chart.status {
            if let error = status.error, status.lastPrice == nil {
                ContentUnavailableView {
                    Label("No Data", systemImage: "chart.xyaxis.line")
                } description: {
                    Text(error)
                } actions: {
                    Button("Try Again") { chart.reload() }
                        .buttonStyle(CandelaButtonStyle(.secondary, fullWidth: false))
                }
            } else if status.loading && status.lastPrice == nil {
                ProgressView()
            }
        }
    }
}

/// What the "…" menu opens once it has closed.
enum ChartMenuAction {
    case indicators, alert
}

#if os(iOS)
/// The arrow that minimizes the chart, and the state of the data on the right.
struct ChartTopBar: View {
    @Environment(AppModel.self) private var app
    let chart: ChartModel
    let minimize: () -> Void

    var body: some View {
        HStack(spacing: 8) {
            Button(action: minimize) {
                Image(systemName: "chevron.down")
                    .font(.system(size: 17, weight: .semibold))
                    .foregroundStyle(Color.Candela.textPrimary)
                    .frame(width: 44, height: 44)
                    .contentShape(Rectangle())
            }
            .buttonStyle(.plain)
            .accessibilityLabel("Minimize chart")
            Spacer()
            if let status = chart.status {
                if let delay = status.delayMinutes, delay > 0 {
                    Text("Delayed \(delay) min")
                        .font(.caption)
                        .foregroundStyle(Color.Candela.textSecondary)
                } else if app.link == .connecting || app.link == .offline {
                    Text("Reconnecting…")
                        .font(.caption)
                        .foregroundStyle(Color.Candela.textSecondary)
                }
            }
        }
        .padding(.horizontal, 4)
        .padding(.trailing, 8)
        .frame(height: 44)
        .background(Color.Candela.bgChart)
    }
}

/// The one bar under the chart: symbol and price, interval, drawing, buy, sell, more.
struct ChartBottomBar: View {
    @Environment(AppModel.self) private var app
    let chart: ChartModel
    @Binding var drawing: Bool
    let search: () -> Void
    let timeframes: () -> Void
    let order: (TradeSide) -> Void
    let more: () -> Void

    var body: some View {
        HStack(spacing: 5) {
            Button(action: search) {
                HStack(spacing: 6) {
                    SymbolLogoView(symbol: app.symbol, size: 26)
                    Text(Format.ticker(app.symbol))
                        .font(.subheadline.weight(.semibold))
                        .foregroundStyle(Color.Candela.textPrimary)
                        .lineLimit(1)
                        .minimumScaleFactor(0.7)
                }
                .frame(maxWidth: .infinity, alignment: .leading)
                .frame(minHeight: 44)
                .contentShape(Rectangle())
            }
            .buttonStyle(.plain)
            .accessibilityLabel("Symbol \(Format.ticker(app.symbol)). Change symbol")

            BarButton(action: timeframes) {
                Text(Format.timeframe(app.timeframe))
                    .font(.subheadline.weight(.semibold).monospacedDigit())
            }
            .accessibilityLabel("Interval, \(Format.timeframeName(app.timeframe))")

            BarButton(active: drawing, action: {
                withAnimation(.easeOut(duration: 0.15)) { drawing.toggle() }
            }) {
                Image(systemName: "pencil")
                    .font(.system(size: 18, weight: .medium))
            }
            .accessibilityLabel(drawing ? "Close drawing tools" : "Draw")

            Button("Buy") { order(.buy) }
                .buttonStyle(CandelaButtonStyle(.buy, height: 36, fullWidth: false, padding: 10))
                .fixedSize()
            Button("Sell") { order(.sell) }
                .buttonStyle(CandelaButtonStyle(.sell, height: 36, fullWidth: false, padding: 10))
                .fixedSize()

            BarButton(action: more) {
                Image(systemName: "ellipsis")
                    .font(.system(size: 18, weight: .semibold))
            }
            .accessibilityLabel("More")
        }
        .padding(.horizontal, 10)
        .frame(height: 58)
        .background(Color.Candela.bgToolbar.ignoresSafeArea(edges: .bottom))
        .overlay(alignment: .top) { Hairline() }
    }
}

/// A square button of the chart's bars; `active` fills it in the accent.
struct BarButton<Label: View>: View {
    var active = false
    let action: () -> Void
    @ViewBuilder var label: () -> Label

    var body: some View {
        Button(action: action) {
            label()
                .foregroundStyle(active ? Color.white : Color.Candela.textPrimary)
                .frame(minWidth: 38, minHeight: 36)
                .padding(.horizontal, 1)
                .background(active ? Color.Candela.accent : Color.Candela.bgHover,
                            in: RoundedRectangle(cornerRadius: candelaRadius))
                .contentShape(Rectangle())
        }
        .buttonStyle(.plain)
        .accessibilityAddTraits(active ? .isSelected : [])
    }
}

/// The drawing tools in one row over the bottom bar, with hide all and delete.
struct DrawingBar: View {
    let chart: ChartModel

    var body: some View {
        HStack(spacing: 0) {
            ScrollView(.horizontal, showsIndicators: false) {
                HStack(spacing: 4) {
                    tool(id: nil, title: String(localized: "Cursor"), icon: "hand.point.up.left")
                    ForEach(drawingTools) { t in
                        tool(id: t.id, title: t.title, icon: t.icon)
                    }
                }
                .padding(.horizontal, 8)
            }
            Rectangle().fill(Color.Candela.border).frame(width: 1, height: 36)
            HStack(spacing: 4) {
                ToolButton(title: chart.drawingsHidden ? String(localized: "Show") : String(localized: "Hide"),
                           icon: chart.drawingsHidden ? "eye.slash" : "eye",
                           active: chart.drawingsHidden) {
                    chart.setDrawingsHidden(!chart.drawingsHidden)
                }
                ToolButton(title: String(localized: "Delete"), icon: "trash", active: false) {
                    chart.deleteSelectedDrawing()
                }
            }
            .padding(.horizontal, 6)
        }
        .frame(height: 60)
        .background(Color.Candela.bgToolbar)
        .overlay(alignment: .top) { Hairline() }
    }

    private func tool(id: String?, title: String, icon: String) -> some View {
        ToolButton(title: title, icon: icon, active: chart.drawingTool == id) {
            chart.setDrawingTool(id)
        }
    }
}

/// One tool: an icon with a short name under it.
struct ToolButton: View {
    let title: String
    let icon: String
    let active: Bool
    let action: () -> Void

    var body: some View {
        Button(action: action) {
            VStack(spacing: 3) {
                Image(systemName: icon).font(.system(size: 18)).frame(height: 22)
                Text(title).font(.system(size: 10, weight: .medium)).lineLimit(1)
            }
            .foregroundStyle(active ? Color.Candela.accent : Color.Candela.textPrimary)
            .frame(width: 58, height: 50)
            .background(active ? Color.Candela.accent.opacity(0.14) : .clear,
                        in: RoundedRectangle(cornerRadius: candelaRadius))
            .contentShape(Rectangle())
        }
        .buttonStyle(.plain)
        .accessibilityLabel(title)
        .accessibilityAddTraits(active ? .isSelected : [])
    }
}

/// Intervals as buttons, with their names.
struct TimeframeSheet: View {
    @Environment(AppModel.self) private var app
    let done: () -> Void
    private let columns = [GridItem(.adaptive(minimum: 96), spacing: 8)]

    var body: some View {
        VStack(alignment: .leading, spacing: 16) {
            Text("Interval")
                .font(.headline)
                .foregroundStyle(Color.Candela.textPrimary)
            LazyVGrid(columns: columns, spacing: 8) {
                ForEach(chartTimeframes, id: \.self) { tf in
                    Button {
                        app.timeframe = tf
                        done()
                    } label: {
                        Text(Format.timeframeName(tf))
                            .font(.subheadline.weight(app.timeframe == tf ? .semibold : .regular))
                            .foregroundStyle(app.timeframe == tf ? Color.white : Color.Candela.textPrimary)
                            .frame(maxWidth: .infinity, minHeight: 44)
                            .background(app.timeframe == tf ? Color.Candela.accent : Color.Candela.bgHover,
                                        in: RoundedRectangle(cornerRadius: candelaRadius))
                    }
                    .buttonStyle(.plain)
                }
            }
            Spacer(minLength: 0)
        }
        .padding(20)
        .frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .top)
        .background(Color.Candela.bgPanel)
    }
}
#endif

/// The interval picker.
struct IntervalMenu: View {
    @Environment(AppModel.self) private var app

    var body: some View {
        @Bindable var app = app
        Menu {
            Picker("Interval", selection: $app.timeframe) {
                ForEach(chartTimeframes, id: \.self) { tf in
                    Text(Format.timeframe(tf)).tag(tf)
                }
            }
        } label: {
            Text(Format.timeframe(app.timeframe))
                .font(.subheadline.weight(.semibold).monospacedDigit())
                .frame(minWidth: 32)
        }
        .accessibilityLabel("Interval \(Format.timeframe(app.timeframe))")
    }
}

/// Price scale commands, for menus.
struct ScaleMenuItems: View {
    let chart: ChartModel

    var body: some View {
        Section("Price Scale") {
            Toggle("Auto Scale", isOn: Binding(get: { chart.scale.autoScale }, set: { _ in chart.toggleAutoScale() }))
            Toggle("Logarithmic", isOn: Binding(get: { chart.scale.mode == .log }, set: { _ in chart.setScaleMode(.log) }))
            Toggle("Percent", isOn: Binding(get: { chart.scale.mode == .percent }, set: { _ in chart.setScaleMode(.percent) }))
            Button("Reset View", systemImage: "arrow.counterclockwise") { chart.resetView() }
        }
    }
}

#if os(macOS)
/// The dense toolbar row above the chart on the Mac.
struct ChartToolbarRow: View {
    @Environment(AppModel.self) private var app
    let chart: ChartModel
    @Binding var searching: Bool
    @Binding var indicators: Bool
    @Binding var tools: Bool
    let order: (TradeSide) -> Void
    let alert: () -> Void

    var body: some View {
        HStack(spacing: 8) {
            Button { searching = true } label: {
                Label(Format.ticker(app.symbol), systemImage: "magnifyingglass").font(.headline)
            }
            .buttonStyle(.borderless)
            .help("Symbol search (⌘K)")
            .keyboardShortcut("k", modifiers: .command)
            Divider().frame(height: 18)
            HStack(spacing: 2) {
                ForEach(chartTimeframes, id: \.self) { tf in
                    Button(Format.timeframe(tf)) { app.timeframe = tf }
                        .buttonStyle(.borderless)
                        .font(.subheadline.monospacedDigit())
                        .padding(.horizontal, 4)
                        .foregroundStyle(app.timeframe == tf ? Color.Candela.accent : .primary)
                }
            }
            Divider().frame(height: 18)
            Button("Indicators", systemImage: "function") { indicators = true }
                .buttonStyle(.borderless)
                .keyboardShortcut("/", modifiers: [])
            Button("Drawing Tools", systemImage: "pencil.and.ruler") { tools = true }
                .buttonStyle(.borderless)
            Button("Alert", systemImage: "bell") { alert() }
                .buttonStyle(.borderless)
                .keyboardShortcut("a", modifiers: .option)
            Spacer()
            if let status = chart.status {
                if let delay = status.delayMinutes, delay > 0 {
                    Text("Delayed \(delay) min").font(.caption).foregroundStyle(.secondary)
                }
                if let price = status.lastPrice {
                    let decimals = Int(status.priceDecimals)
                    Text(Format.price(price, decimals: decimals)).font(.headline.monospacedDigit())
                    Text(Format.change(status.change, decimals: decimals))
                        .font(.subheadline.monospacedDigit())
                        .foregroundStyle((status.change ?? 0) < 0 ? Color.Candela.down : Color.Candela.up)
                }
            }
            Button("Buy") { order(.buy) }
                .buttonStyle(.borderedProminent).tint(Color.Candela.accent).controlSize(.small)
                .keyboardShortcut("b", modifiers: .shift)
            Button("Sell") { order(.sell) }
                .buttonStyle(.borderedProminent).tint(Color.Candela.down).controlSize(.small)
                .keyboardShortcut("s", modifiers: .shift)
            Toggle("auto", isOn: Binding(get: { chart.scale.autoScale }, set: { _ in chart.toggleAutoScale() }))
                .toggleStyle(.button).controlSize(.small)
            Toggle("log", isOn: Binding(get: { chart.scale.mode == .log }, set: { _ in chart.setScaleMode(.log) }))
                .toggleStyle(.button).controlSize(.small)
            Toggle("%", isOn: Binding(get: { chart.scale.mode == .percent }, set: { _ in chart.setScaleMode(.percent) }))
                .toggleStyle(.button).controlSize(.small)
        }
        .padding(.horizontal, 8)
        .frame(height: 38)
        .background(Color.Candela.bgToolbar)
    }
}
#endif
