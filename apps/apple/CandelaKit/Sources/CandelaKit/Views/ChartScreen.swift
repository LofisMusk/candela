import SwiftUI
import CandelaCore

/// Timeframes offered in the interval menu (Pine notation).
public let chartTimeframes: [String] = ["1", "5", "15", "30", "60", "240", "1D", "1W", "1M"]

/// The full-bleed chart with a compact top bar.
public struct ChartScreen: View {
    @Environment(AppModel.self) private var app
    @Bindable var chart: ChartModel
    @State private var searching = false
    @State private var indicators = false
    @State private var tools = false
    @State private var alertDraft: AlertDraft?
    @State private var ticket: OrderTicketDraft?

    public init(chart: ChartModel) {
        self.chart = chart
    }

    public var body: some View {
        VStack(spacing: 0) {
            #if os(macOS)
            ChartToolbarRow(chart: chart, searching: $searching, indicators: $indicators, tools: $tools,
                            order: order, alert: alert)
            Divider()
            #endif
            ZStack {
                Color.Candela.bgChart
                ChartSurfaceView(model: chart)
                    .ignoresSafeArea(edges: .horizontal)
                overlay
            }
            .overlay(alignment: .bottom) { NoticeStack(notices: app.trade.notices) }
        }
        #if os(iOS)
        .toolbar { iosToolbar }
        .navigationBarTitleDisplayMode(.inline)
        .toolbarBackground(.visible, for: .navigationBar)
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
                }
            } else if status.loading && status.lastPrice == nil {
                ProgressView()
            }
        }
    }

    #if os(iOS)
    @ToolbarContentBuilder private var iosToolbar: some ToolbarContent {
        ToolbarItem(placement: .principal) {
            Button { searching = true } label: {
                VStack(spacing: 0) {
                    Text(Format.ticker(app.symbol)).font(.headline)
                    if let status = chart.status, let price = status.lastPrice {
                        let decimals = Int(status.priceDecimals)
                        Text("\(Format.price(price, decimals: decimals))  \(Format.change(status.change, decimals: decimals))")
                            .font(.caption2.monospacedDigit())
                            .foregroundStyle((status.change ?? 0) < 0 ? Color.Candela.down : Color.Candela.up)
                    }
                }
            }
            .buttonStyle(.plain)
            .accessibilityLabel("Symbol \(Format.ticker(app.symbol)). Change symbol")
        }
        ToolbarItem(placement: .topBarLeading) {
            IntervalMenu()
        }
        ToolbarItemGroup(placement: .topBarTrailing) {
            Button("Indicators", systemImage: "function") { indicators = true }
            Menu("More", systemImage: "ellipsis") {
                Section {
                    Button("Buy…", systemImage: "arrow.up.circle") { order(.buy) }
                    Button("Sell…", systemImage: "arrow.down.circle") { order(.sell) }
                    Button("Add Alert…", systemImage: "bell") { alert() }
                }
                Button("Drawing Tools", systemImage: "pencil.and.ruler") { tools = true }
                ScaleMenuItems(chart: chart)
            }
        }
    }
    #endif
}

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
