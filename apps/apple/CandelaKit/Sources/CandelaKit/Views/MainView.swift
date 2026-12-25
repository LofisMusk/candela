import SwiftUI
import CandelaCore

/// Tabs on the iPhone; sidebar and chart on the iPad and the Mac.
public struct MainView: View {
    @Environment(AppModel.self) private var app
    @State private var chart = ChartModel()
    @State private var tab: AppTab = .watchlist
    @State private var chartOpen = true
    #if os(iOS)
    @Environment(\.horizontalSizeClass) private var sizeClass
    #endif

    public init() {}

    public var body: some View {
        Group {
            #if os(iOS)
            if sizeClass == .regular {
                split
            } else {
                tabs
            }
            #else
            split
            #endif
        }
        .environment(chart)
        .onAppear {
            let trade = app.trade
            trade.onAccount = { [weak chart] in chart?.setAccount($0) }
            chart.onTradeLineActions = { [weak trade] in trade?.handle($0) }
            chart.setAccount(trade.account)
        }
    }

    /// The phone: the system's glass tab bar, the minimized chart in its accessory
    /// above the tabs, and the chart over everything while it is open.
    private var tabs: some View {
        GeometryReader { geo in
            ZStack {
                TabView(selection: $tab) {
                    Tab("Watchlist", systemImage: "list.bullet", value: AppTab.watchlist) {
                        NavigationStack {
                            WatchlistView { symbol in
                                app.symbol = symbol
                                setChartOpen(true)
                            }
                        }
                    }
                    Tab("Trade", systemImage: "briefcase", value: AppTab.trade) {
                        NavigationStack { TradeView() }
                    }
                    Tab("Alerts", systemImage: "bell", value: AppTab.alerts) {
                        NavigationStack { AlertsView() }
                    }
                    Tab("More", systemImage: "line.3.horizontal", value: AppTab.more) {
                        NavigationStack { MoreView() }
                    }
                }
                .tint(Color.Candela.accent)
                #if os(iOS)
                .tabViewBottomAccessory {
                    MiniChartBar(chart: chart) { setChartOpen(true) }
                }
                #endif
                .accessibilityHidden(chartOpen)
                ChartScreen(chart: chart, onMinimize: { setChartOpen(false) })
                    .background(Color.Candela.bgChart.ignoresSafeArea())
                    .offset(y: chartOpen ? 0 : geo.size.height + geo.safeAreaInsets.bottom + geo.safeAreaInsets.top)
                    .allowsHitTesting(chartOpen)
                    .accessibilityHidden(!chartOpen)
            }
        }
    }

    private func setChartOpen(_ open: Bool) {
        withAnimation(.easeOut(duration: 0.18)) { chartOpen = open }
    }

    private var split: some View {
        NavigationSplitView {
            SidebarView()
                .navigationSplitViewColumnWidth(min: 260, ideal: 300, max: 400)
        } detail: {
            ChartScreen(chart: chart, onMinimize: nil)
        }
    }
}

enum AppTab: Hashable {
    case watchlist, trade, alerts, more
}

/// The open chart's symbol and price in the tab bar's accessory; a tap opens the chart.
struct MiniChartBar: View {
    @Environment(AppModel.self) private var app
    let chart: ChartModel
    let open: () -> Void

    var body: some View {
        Button(action: open) {
            HStack(spacing: 10) {
                SymbolLogoView(symbol: app.symbol, size: 26)
                Text(Format.ticker(app.symbol))
                    .font(.subheadline.weight(.semibold))
                    .foregroundStyle(Color.Candela.textPrimary)
                Text(Format.timeframe(app.timeframe))
                    .font(.caption.weight(.medium))
                    .foregroundStyle(Color.Candela.textSecondary)
                Spacer(minLength: 8)
                if let status = chart.status, let price = status.lastPrice {
                    let decimals = Int(status.priceDecimals)
                    Text(Format.price(price, decimals: decimals))
                        .font(.subheadline.weight(.semibold).monospacedDigit())
                        .foregroundStyle(changeColor(status.change))
                }
            }
            .padding(.horizontal, 14)
            .frame(maxHeight: .infinity)
            .contentShape(Rectangle())
        }
        .buttonStyle(.plain)
        .accessibilityLabel("Open chart, \(Format.ticker(app.symbol))")
    }
}

/// The sidebar on wide screens: watchlist, trading, alerts and more.
struct SidebarView: View {
    @Environment(AppModel.self) private var app
    @State private var section: Section = .watchlist

    enum Section: String, CaseIterable, Identifiable {
        case watchlist, trade, alerts, more
        var id: String { rawValue }
        var title: LocalizedStringKey {
            switch self {
            case .watchlist: "Watchlist"
            case .trade: "Trade"
            case .alerts: "Alerts"
            case .more: "More"
            }
        }
        var icon: String {
            switch self {
            case .watchlist: "list.bullet"
            case .trade: "briefcase"
            case .alerts: "bell"
            case .more: "ellipsis"
            }
        }
    }

    var body: some View {
        NavigationStack {
            Group {
                switch section {
                case .watchlist: WatchlistView { app.symbol = $0 }
                case .trade: TradeView()
                case .alerts: AlertsView()
                case .more: MoreView()
                }
            }
            .safeAreaInset(edge: .top) {
                Picker("Section", selection: $section) {
                    ForEach(Section.allCases) { s in
                        Label(s.title, systemImage: s.icon).labelStyle(.iconOnly).tag(s)
                    }
                }
                .pickerStyle(.segmented)
                .labelsHidden()
                .padding(.horizontal, 12)
                .padding(.vertical, 6)
            }
        }
    }
}
