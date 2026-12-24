import SwiftUI
import CandelaCore

/// Tabs on the iPhone; sidebar and chart on the iPad and the Mac.
public struct MainView: View {
    @Environment(AppModel.self) private var app
    @State private var chart = ChartModel()
    @State private var tab: AppTab = .chart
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

    private var tabs: some View {
        TabView(selection: $tab) {
            Tab("Watchlist", systemImage: "list.bullet", value: AppTab.watchlist) {
                NavigationStack {
                    WatchlistView { symbol in
                        app.symbol = symbol
                        tab = .chart
                    }
                }
            }
            Tab("Chart", systemImage: "chart.xyaxis.line", value: AppTab.chart) {
                NavigationStack { ChartScreen(chart: chart) }
            }
            Tab("Trade", systemImage: "briefcase", value: AppTab.trade) {
                NavigationStack { TradeView() }
            }
            Tab("Alerts", systemImage: "bell", value: AppTab.alerts) {
                NavigationStack { AlertsView() }
            }
            Tab("More", systemImage: "ellipsis", value: AppTab.more) {
                NavigationStack { MoreView() }
            }
        }
    }

    private var split: some View {
        NavigationSplitView {
            SidebarView()
                .navigationSplitViewColumnWidth(min: 260, ideal: 300, max: 400)
        } detail: {
            ChartScreen(chart: chart)
        }
    }
}

enum AppTab: Hashable {
    case watchlist, chart, trade, alerts, more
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
