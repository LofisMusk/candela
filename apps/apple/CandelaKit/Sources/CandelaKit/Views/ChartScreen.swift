import SwiftUI
import CandelaCore

/// Timeframes offered in the interval menu (Pine notation).
public let chartTimeframes: [String] = ["1", "5", "15", "30", "60", "240", "1D", "1W", "1M"]

/// The full-bleed chart. On iOS: on top the arrow that minimizes it with the
/// symbol's logo and name, at the bottom one glass bar (symbol, interval, drawing,
/// trade, everything else); on the Mac a dense toolbar row above it.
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
    @State private var drawingSettings = false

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
            .overlay(alignment: .top) {
                if let selected = chart.selectedDrawing {
                    // Under the status lines, so OHLC stays readable while editing.
                    DrawingStyleBar(chart: chart, drawing: selected) { drawingSettings = true }
                        .padding(.top, 64)
                        .transition(.opacity)
                }
            }
            .animation(.easeOut(duration: 0.15), value: chart.selectedDrawing?.id)
            #endif
            #if os(iOS)
            if drawing {
                DrawingBar(chart: chart)
                    .transition(.move(edge: .bottom).combined(with: .opacity))
            }
            if let draft = ticket {
                TradePanel(draft: draft, chart: chart) { ticket = nil }
                    .id(draft.id)
                    .transition(.move(edge: .bottom))
            } else {
                ChartBottomBar(chart: chart, drawing: $drawing,
                               search: { searching = true },
                               timeframes: { timeframes = true },
                               trade: { drawing = false; order(.buy) },
                               more: { menu = true })
            }
            #endif
        }
        #if os(iOS)
        .animation(.snappy(duration: 0.25), value: ticket?.id)
        .toolbar(.hidden, for: .navigationBar)
        .onChange(of: drawing) { _, on in
            if !on { chart.setDrawingTool(nil) }
        }
        .sheet(isPresented: $drawingSettings) {
            DrawingSettingsSheet(chart: chart)
                .presentationDetents([.medium, .large])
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
        #if os(macOS)
        .sheet(item: $ticket) { OrderTicketView(draft: $0) }
        #endif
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
/// The arrow that minimizes the chart, then the symbol as on the website's status
/// line (logo, ticker, interval, exchange); the state of the data on the right.
/// The chart's own status line under it carries the prices and the indicators.
struct ChartTopBar: View {
    @Environment(AppModel.self) private var app
    let chart: ChartModel
    let minimize: () -> Void

    var body: some View {
        HStack(spacing: 10) {
            Button(action: minimize) {
                Image(systemName: "chevron.down")
                    .font(.system(size: 16, weight: .semibold))
                    .foregroundStyle(Color.Candela.textPrimary)
                    .frame(width: 40, height: 40)
                    .contentShape(Circle())
            }
            .buttonStyle(.plain)
            .glassEffect(.regular.interactive(), in: .circle)
            .accessibilityLabel("Minimize chart")

            SymbolLogoView(symbol: app.symbol, size: 22)
            (Text(Format.ticker(app.symbol)).foregroundStyle(Color.Candela.textPrimary).fontWeight(.semibold)
             + Text(subtitle).foregroundStyle(Color.Candela.textSecondary))
                .font(.subheadline)
                .lineLimit(1)
                .minimumScaleFactor(0.8)
            Spacer(minLength: 4)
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
        .padding(.horizontal, 10)
        .frame(height: 50)
        .background(Color.Candela.bgChart)
    }

    private var subtitle: String {
        let venue = app.quotes.exchanges[app.symbol] ?? Format.prefix(app.symbol)
        let parts = [Format.timeframe(app.timeframe), venue].filter { !$0.isEmpty }
        return "  " + parts.joined(separator: " · ")
    }
}

/// What a long press on the symbol or the interval slides through.
enum ChartSlide: Equatable {
    case symbol, timeframe
}

/// The one bar under the chart, in glass: symbol, interval, drawing, trade, more.
/// Holding the symbol or the interval turns it into a slider: move left or right
/// through the watchlist or the intervals, let go to switch.
struct ChartBottomBar: View {
    @Environment(AppModel.self) private var app
    let chart: ChartModel
    @Binding var drawing: Bool
    let search: () -> Void
    let timeframes: () -> Void
    let trade: () -> Void
    let more: () -> Void

    @State private var slide: ChartSlide?
    @State private var slideStart = 0
    @State private var slideIndex = 0

    /// Finger travel that moves the slider by one item.
    private let step: CGFloat = 28

    var body: some View {
        GlassEffectContainer(spacing: 8) {
            HStack(spacing: 8) {
                symbolButton
                timeframeButton
                GlassIconButton(icon: "pencil", active: drawing,
                                label: drawing ? "Close drawing tools" : "Draw") {
                    withAnimation(.easeOut(duration: 0.15)) { drawing.toggle() }
                }
                Button(action: trade) {
                    Text("Trade")
                        .font(.body.weight(.semibold))
                        .foregroundStyle(.white)
                        .padding(.horizontal, 16)
                        .frame(height: 44)
                        .contentShape(Capsule())
                }
                .buttonStyle(.plain)
                .glassEffect(.regular.tint(Color.Candela.accent).interactive(), in: .capsule)
                .fixedSize()
                .accessibilityHint("Buy or sell \(Format.ticker(app.symbol))")
                GlassIconButton(icon: "ellipsis", active: false, label: "More", action: more)
            }
        }
        .padding(.horizontal, 12)
        .padding(.top, 6)
        .padding(.bottom, 4)
        .frame(maxWidth: .infinity)
        .overlay(alignment: .top) {
            if let slide {
                SlideStrip(kind: slide, items: items(slide), index: slideIndex)
                    .padding(.horizontal, 12)
                    .offset(y: -62)
                    .transition(.opacity.combined(with: .scale(scale: 0.96)))
                    .allowsHitTesting(false)
            }
        }
        .sensoryFeedback(.selection, trigger: slideIndex)
        .sensoryFeedback(.impact(weight: .light), trigger: slide)
    }

    private var symbolButton: some View {
        let symbol = slide == .symbol ? items(.symbol)[slideIndex] : app.symbol
        return HStack(spacing: 7) {
            SymbolLogoView(symbol: symbol, size: 24)
            Text(Format.ticker(symbol))
                .font(.subheadline.weight(.semibold))
                .foregroundStyle(Color.Candela.textPrimary)
                .lineLimit(1)
                .minimumScaleFactor(0.7)
        }
        .padding(.leading, 8)
        .padding(.trailing, 12)
        .frame(maxWidth: .infinity, alignment: .leading)
        .frame(height: 44)
        .contentShape(Capsule())
        .glassEffect(.regular.interactive(), in: .capsule)
        .onTapGesture(perform: search)
        .gesture(hold(.symbol))
        .accessibilityElement(children: .ignore)
        .accessibilityLabel("Symbol \(Format.ticker(app.symbol))")
        .accessibilityHint("Opens the search. Hold and move left or right to switch between your symbols.")
        .accessibilityAddTraits(.isButton)
        .accessibilityAction(named: "Next symbol") { shift(.symbol, by: 1) }
        .accessibilityAction(named: "Previous symbol") { shift(.symbol, by: -1) }
    }

    private var timeframeButton: some View {
        let timeframe = slide == .timeframe ? items(.timeframe)[slideIndex] : app.timeframe
        return Text(Format.timeframe(timeframe))
            .font(.subheadline.weight(.semibold).monospacedDigit())
            .foregroundStyle(Color.Candela.textPrimary)
            .frame(minWidth: 44, minHeight: 44)
            .padding(.horizontal, 2)
            .contentShape(Capsule())
            .glassEffect(.regular.interactive(), in: .capsule)
            .onTapGesture(perform: timeframes)
            .gesture(hold(.timeframe))
            .accessibilityElement(children: .ignore)
            .accessibilityLabel("Interval, \(Format.timeframeName(app.timeframe))")
            .accessibilityHint("Opens the intervals. Hold and move left or right to switch.")
            .accessibilityAddTraits(.isButton)
            .accessibilityAction(named: "Next interval") { shift(.timeframe, by: 1) }
            .accessibilityAction(named: "Previous interval") { shift(.timeframe, by: -1) }
    }

    /// The symbols or intervals a slide goes through; the current one is always there.
    private func items(_ kind: ChartSlide) -> [String] {
        switch kind {
        case .timeframe:
            chartTimeframes.contains(app.timeframe) ? chartTimeframes : [app.timeframe] + chartTimeframes
        case .symbol:
            app.watchlist.symbols.contains(app.symbol) ? app.watchlist.symbols : [app.symbol] + app.watchlist.symbols
        }
    }

    private func current(_ kind: ChartSlide) -> String {
        kind == .symbol ? app.symbol : app.timeframe
    }

    private func hold(_ kind: ChartSlide) -> some Gesture {
        LongPressGesture(minimumDuration: 0.3)
            .sequenced(before: DragGesture(minimumDistance: 0))
            .onChanged { value in
                guard case let .second(true, drag) = value else { return }
                let list = items(kind)
                if slide != kind {
                    slideStart = list.firstIndex(of: current(kind)) ?? 0
                    slideIndex = slideStart
                    withAnimation(.easeOut(duration: 0.12)) { slide = kind }
                }
                if let drag {
                    let moved = Int((drag.translation.width / step).rounded())
                    slideIndex = min(max(slideStart + moved, 0), list.count - 1)
                }
            }
            .onEnded { _ in
                guard slide == kind else { return }
                apply(kind, items(kind)[slideIndex])
                withAnimation(.easeOut(duration: 0.12)) { slide = nil }
            }
    }

    private func shift(_ kind: ChartSlide, by delta: Int) {
        let list = items(kind)
        guard let at = list.firstIndex(of: current(kind)) else { return }
        apply(kind, list[min(max(at + delta, 0), list.count - 1)])
    }

    private func apply(_ kind: ChartSlide, _ value: String) {
        guard value != current(kind) else { return }
        switch kind {
        case .symbol: app.symbol = value
        case .timeframe: app.timeframe = value
        }
    }
}

/// The row of symbols or intervals shown while sliding, the picked one centred.
struct SlideStrip: View {
    let kind: ChartSlide
    let items: [String]
    let index: Int

    private var width: CGFloat { kind == .symbol ? 84 : 56 }

    var body: some View {
        GeometryReader { geo in
            HStack(spacing: 0) {
                ForEach(Array(items.enumerated()), id: \.offset) { i, item in
                    cell(item, picked: i == index)
                        .frame(width: width)
                }
            }
            .offset(x: geo.size.width / 2 - (CGFloat(index) + 0.5) * width)
            .animation(.spring(duration: 0.2), value: index)
            .frame(width: geo.size.width, height: geo.size.height, alignment: .leading)
        }
        .frame(height: 52)
        .clipShape(Capsule())
        .glassEffect(.regular, in: .capsule)
        .accessibilityHidden(true)
    }

    @ViewBuilder private func cell(_ item: String, picked: Bool) -> some View {
        Group {
            if kind == .symbol {
                VStack(spacing: 2) {
                    SymbolLogoView(symbol: item, size: 20)
                    Text(Format.ticker(item)).font(.system(size: 10, weight: .semibold)).lineLimit(1)
                }
            } else {
                Text(Format.timeframe(item)).font(.subheadline.weight(.semibold).monospacedDigit())
            }
        }
        .foregroundStyle(picked ? Color.white : Color.Candela.textPrimary)
        .padding(.horizontal, 6)
        .frame(height: 44)
        .frame(maxWidth: .infinity)
        .background(picked ? Color.Candela.accent : .clear, in: Capsule())
        .opacity(picked ? 1 : 0.7)
    }
}

/// A round glass button of the chart's bar; `active` tints it in the accent.
struct GlassIconButton: View {
    let icon: String
    let active: Bool
    let label: LocalizedStringKey
    let action: () -> Void

    var body: some View {
        Button(action: action) {
            Image(systemName: icon)
                .font(.system(size: 17, weight: .semibold))
                .foregroundStyle(active ? Color.white : Color.Candela.textPrimary)
                .frame(width: 44, height: 44)
                .contentShape(Circle())
        }
        .buttonStyle(.plain)
        .glassEffect(active ? .regular.tint(Color.Candela.accent).interactive() : .regular.interactive(), in: .circle)
        .accessibilityLabel(label)
        .accessibilityAddTraits(active ? .isSelected : [])
    }
}

/// The drawing tools in one glass row over the bottom bar: select and the tools,
/// then keep drawing and hide all; magnet and 45° snapping stay in reach on the right.
struct DrawingBar: View {
    let chart: ChartModel

    var body: some View {
        HStack(spacing: 0) {
            ScrollView(.horizontal, showsIndicators: false) {
                HStack(spacing: 2) {
                    tool(id: nil, title: String(localized: "Select"), icon: "hand.tap")
                    ForEach(drawingTools) { t in
                        tool(id: t.id, title: t.title, icon: t.icon)
                    }
                    Rectangle().fill(Color.Candela.line).frame(width: 1, height: 34).padding(.horizontal, 4)
                    ToolButton(title: String(localized: "Keep"), icon: chart.keepDrawing ? "pin.fill" : "pin",
                               active: chart.keepDrawing) {
                        chart.setKeepDrawing(!chart.keepDrawing)
                    }
                    .accessibilityHint("Keeps the tool after a drawing")
                    ToolButton(title: chart.drawingsHidden ? String(localized: "Show") : String(localized: "Hide"),
                               icon: chart.drawingsHidden ? "eye.slash" : "eye",
                               active: chart.drawingsHidden) {
                        chart.setDrawingsHidden(!chart.drawingsHidden)
                    }
                }
                .padding(.horizontal, 4)
            }
            Rectangle().fill(Color.Candela.line).frame(width: 1, height: 34)
            HStack(spacing: 2) {
                ToolButton(title: magnetTitle, icon: "", glyph: .magnet, active: chart.magnet != "off") {
                    chart.cycleMagnet()
                }
                .accessibilityLabel(chart.magnet == "off" ? "Magnet off" : "Magnet, \(magnetTitle)")
                ToolButton(title: "45°", icon: "angle", active: chart.angleSnap) {
                    chart.setAngleSnap(!chart.angleSnap)
                }
                .accessibilityLabel("Snap angles to 45 degrees")
            }
            .padding(.horizontal, 4)
        }
        .frame(height: 58)
        .clipShape(RoundedRectangle(cornerRadius: 22))
        .glassEffect(.regular, in: RoundedRectangle(cornerRadius: 22))
        .padding(.horizontal, 12)
        .padding(.top, 6)
    }

    private var magnetTitle: String {
        switch chart.magnet {
        case "weak": String(localized: "Weak")
        case "strong": String(localized: "Strong")
        default: String(localized: "Magnet")
        }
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
    /// Drawn instead of the SF Symbol `icon` where SF Symbols has nothing that fits.
    var glyph: LucideGlyph?
    let active: Bool
    let action: () -> Void

    var body: some View {
        Button(action: action) {
            VStack(spacing: 3) {
                Group {
                    if let glyph {
                        LucideIcon(glyph: glyph, size: 20)
                    } else {
                        Image(systemName: icon).font(.system(size: 18))
                    }
                }
                .frame(height: 22)
                Text(title).font(.system(size: 10, weight: .medium)).lineLimit(1)
            }
            .foregroundStyle(active ? Color.Candela.accent : Color.Candela.textPrimary)
            .frame(width: 58, height: 50)
            // 4 pt inside the bar, so the radius is the bar's (22) minus 4: the
            // highlight follows the bar's corners instead of poking into them
            .background(active ? Color.Candela.accent.opacity(0.14) : .clear,
                        in: RoundedRectangle(cornerRadius: 18))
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
                            .background(app.timeframe == tf ? Color.Candela.accent : Color.Candela.surfaceRaised,
                                        in: RoundedRectangle(cornerRadius: candelaRadius))
                    }
                    .buttonStyle(.plain)
                }
            }
            Spacer(minLength: 0)
        }
        .padding(20)
        .frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .top)
        .background(Color.Candela.surface)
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
        .background(Color.Candela.surface)
    }
}
#endif
