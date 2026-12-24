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

    /// The phone: a tab's screen with Candela's bar under it, and the chart over
    /// everything while it is open. Minimized, a slim bar above the tabs opens it again.
    private var tabs: some View {
        GeometryReader { geo in
            ZStack {
                VStack(spacing: 0) {
                    NavigationStack { tabContent }
                        .id(tab)
                    MiniChartBar(chart: chart) { setChartOpen(true) }
                    CandelaTabBar(items: Self.tabItems, selection: $tab)
                }
                .accessibilityHidden(chartOpen)
                ChartScreen(chart: chart, onMinimize: { setChartOpen(false) })
                    .background(Color.Candela.bgChart.ignoresSafeArea())
                    .offset(y: chartOpen ? 0 : geo.size.height + geo.safeAreaInsets.bottom + geo.safeAreaInsets.top)
                    .allowsHitTesting(chartOpen)
                    .accessibilityHidden(!chartOpen)
            }
        }
    }

    @ViewBuilder private var tabContent: some View {
        switch tab {
        case .watchlist, .chart:
            WatchlistView { symbol in
                app.symbol = symbol
                setChartOpen(true)
            }
        case .trade: TradeView()
        case .alerts: AlertsView()
        case .more: MoreView()
        }
    }

    private func setChartOpen(_ open: Bool) {
        withAnimation(.easeOut(duration: 0.15)) { chartOpen = open }
    }

    private static let tabItems: [BarItem<AppTab>] = [
        BarItem(value: .watchlist, title: "Watchlist", icon: "list.bullet"),
        BarItem(value: .trade, title: "Trade", icon: "briefcase"),
        BarItem(value: .alerts, title: "Alerts", icon: "bell"),
        BarItem(value: .more, title: "More", icon: "line.3.horizontal"),
    ]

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
    case watchlist, chart, trade, alerts, more
}

/// The open chart's symbol and price above the tabs; a tap opens the chart.
struct MiniChartBar: View {
    @Environment(AppModel.self) private var app
    let chart: ChartModel
    let open: () -> Void

    var body: some View {
        Button(action: open) {
            HStack(spacing: 10) {
                SymbolLogoView(symbol: app.symbol, size: 28)
                VStack(alignment: .leading, spacing: 1) {
                    Text(Format.ticker(app.symbol))
                        .font(.subheadline.weight(.semibold))
                        .foregroundStyle(Color.Candela.textPrimary)
                    Text(Format.timeframeName(app.timeframe))
                        .font(.caption)
                        .foregroundStyle(Color.Candela.textSecondary)
                }
                Spacer(minLength: 8)
                if let status = chart.status, let price = status.lastPrice {
                    let decimals = Int(status.priceDecimals)
                    VStack(alignment: .trailing, spacing: 1) {
                        Text(Format.price(price, decimals: decimals))
                            .font(.subheadline.weight(.semibold).monospacedDigit())
                            .foregroundStyle(Color.Candela.textPrimary)
                        Text(Format.change(status.change, decimals: decimals))
                            .font(.caption.monospacedDigit())
                            .foregroundStyle(changeColor(status.change))
                    }
                }
                Image(systemName: "chevron.up")
                    .font(.footnote.weight(.semibold))
                    .foregroundStyle(Color.Candela.textSecondary)
            }
            .padding(.horizontal, 16)
            .frame(height: 52)
            .contentShape(Rectangle())
        }
        .buttonStyle(.plain)
        .background(Color.Candela.bgToolbar)
        .overlay(alignment: .top) { Hairline() }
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
