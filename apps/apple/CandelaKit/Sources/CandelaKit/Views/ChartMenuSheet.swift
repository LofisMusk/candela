import SwiftUI
import CandelaCore

/// Everything about the chart that is not on its bar: indicators, alert, chart
/// type, the objects on it and the price scale.
struct ChartMenuSheet: View {
    let chart: ChartModel
    /// Closes the menu and opens what was picked.
    let open: (ChartMenuAction) -> Void

    var body: some View {
        NavigationStack {
            ScrollView {
                VStack(spacing: 0) {
                    MenuRow(title: "Indicators", icon: "function") { open(.indicators) }
                    MenuRow(title: "Add Alert", icon: "bell") { open(.alert) }
                    MenuLink(title: "Chart Type", icon: "chart.bar.xaxis", detail: chartTypeTitle(chart.chartType)) {
                        ChartTypeList(chart: chart)
                    }
                    MenuLink(title: "Objects on Chart", icon: "square.stack.3d.up", detail: nil) {
                        ObjectTreeView(chart: chart)
                    }
                    MenuHeader(title: "Price Scale")
                    #if os(macOS)
                    MenuToggle(title: "Auto Scale", icon: "arrow.up.and.down",
                               isOn: chart.scale.autoScale) { chart.toggleAutoScale() }
                    #endif
                    MenuToggle(title: "Logarithmic", icon: "chart.line.uptrend.xyaxis",
                               isOn: chart.scale.mode == .log) { chart.setScaleMode(.log) }
                    MenuToggle(title: "Percent", icon: "percent",
                               isOn: chart.scale.mode == .percent) { chart.setScaleMode(.percent) }
                    MenuRow(title: "Fit Chart", icon: "arrow.counterclockwise") { chart.resetView() }
                }
            }
            .background(Color.Candela.surface)
            .navigationTitle("Chart")
            .candelaScreen()
        }
    }
}

/// The chart types offered on the phone.
let chartTypeChoices: [(id: String, title: String, icon: String)] = [
    ("candles", String(localized: "Candles"), "chart.bar.fill"),
    ("hollowCandles", String(localized: "Hollow Candles"), "chart.bar"),
    ("bars", String(localized: "Bars"), "chart.bar.doc.horizontal"),
    ("line", String(localized: "Line"), "chart.xyaxis.line"),
    ("area", String(localized: "Area"), "chart.line.uptrend.xyaxis"),
    ("baseline", String(localized: "Baseline"), "chart.line.flattrend.xyaxis"),
    ("heikinAshi", String(localized: "Heikin Ashi"), "chart.bar.fill"),
    ("renko", String(localized: "Renko"), "square.stack"),
]

func chartTypeTitle(_ id: String) -> String {
    chartTypeChoices.first { $0.id == id }?.title ?? id
}

struct ChartTypeList: View {
    let chart: ChartModel

    var body: some View {
        ScrollView {
            VStack(spacing: 0) {
                ForEach(chartTypeChoices, id: \.id) { choice in
                    MenuRow(title: LocalizedStringKey(choice.title), icon: choice.icon,
                            checked: chart.chartType == choice.id) {
                        chart.setChartType(choice.id)
                    }
                }
            }
        }
        .background(Color.Candela.surface)
        .navigationTitle("Chart Type")
        .candelaScreen()
    }
}

/// The drawings on the chart: select one, delete one, hide them all.
struct ObjectTreeView: View {
    let chart: ChartModel
    @State private var items: [DrawingItem] = []

    var body: some View {
        ScrollView {
            VStack(spacing: 0) {
                MenuToggle(title: "Hide All Drawings", icon: "eye.slash", isOn: chart.drawingsHidden) {
                    chart.setDrawingsHidden(!chart.drawingsHidden)
                }
                MenuHeader(title: "Drawings")
                if items.isEmpty {
                    Text("Nothing drawn yet. Tap the pencil under the chart to draw.")
                        .font(.footnote)
                        .foregroundStyle(Color.Candela.textSecondary)
                        .frame(maxWidth: .infinity, alignment: .leading)
                        .padding(16)
                }
                ForEach(items) { item in
                    HStack(spacing: 12) {
                        Image(systemName: drawingTools.first { $0.id == item.kind }?.icon ?? "scribble")
                            .frame(width: 24)
                            .foregroundStyle(Color.Candela.textSecondary)
                        Text(item.title)
                            .foregroundStyle(Color.Candela.textPrimary)
                        if item.locked {
                            Image(systemName: "lock").font(.caption).foregroundStyle(Color.Candela.textSecondary)
                        }
                        Spacer()
                        Button {
                            chart.removeDrawing(item.id)
                            items = chart.drawingList()
                        } label: {
                            Image(systemName: "trash")
                                .foregroundStyle(Color.Candela.down)
                                .frame(width: 44, height: 44)
                        }
                        .buttonStyle(.plain)
                        .accessibilityLabel("Delete \(item.title)")
                    }
                    .padding(.leading, 16)
                    .frame(minHeight: 48)
                    .contentShape(Rectangle())
                    .onTapGesture { chart.selectDrawing(item.id) }
                    .overlay(alignment: .bottom) { Hairline().padding(.leading, 52) }
                }
            }
        }
        .background(Color.Candela.surface)
        .navigationTitle("Objects on Chart")
        .candelaScreen()
        .onAppear { items = chart.drawingList() }
    }
}

// MARK: - rows

struct MenuHeader: View {
    let title: LocalizedStringKey

    var body: some View {
        Text(title)
            .font(.footnote.weight(.semibold))
            .foregroundStyle(Color.Candela.textSecondary)
            .frame(maxWidth: .infinity, alignment: .leading)
            .padding(.horizontal, 16)
            .padding(.top, 20)
            .padding(.bottom, 6)
    }
}

struct MenuRowLabel: View {
    let title: LocalizedStringKey
    let icon: String
    var detail: String?
    var checked = false
    var chevron = false

    var body: some View {
        HStack(spacing: 12) {
            Image(systemName: icon)
                .font(.system(size: 17))
                .frame(width: 24)
                .foregroundStyle(Color.Candela.textSecondary)
            Text(title).foregroundStyle(Color.Candela.textPrimary)
            Spacer()
            if let detail {
                Text(detail).foregroundStyle(Color.Candela.textSecondary)
            }
            if checked {
                Image(systemName: "checkmark").foregroundStyle(Color.Candela.accent)
            }
            if chevron {
                Image(systemName: "chevron.right")
                    .font(.footnote.weight(.semibold))
                    .foregroundStyle(Color.Candela.textSecondary)
            }
        }
        .padding(.horizontal, 16)
        .frame(minHeight: 48)
        .contentShape(Rectangle())
        .overlay(alignment: .bottom) { Hairline().padding(.leading, 52) }
    }
}

struct MenuRow: View {
    let title: LocalizedStringKey
    let icon: String
    var checked = false
    let action: () -> Void

    var body: some View {
        Button(action: action) {
            MenuRowLabel(title: title, icon: icon, checked: checked)
        }
        .buttonStyle(.plain)
    }
}

struct MenuLink<Destination: View>: View {
    let title: LocalizedStringKey
    let icon: String
    let detail: String?
    @ViewBuilder var destination: () -> Destination

    var body: some View {
        NavigationLink(destination: destination) {
            MenuRowLabel(title: title, icon: icon, detail: detail, chevron: true)
        }
        .buttonStyle(.plain)
    }
}

struct MenuToggle: View {
    let title: LocalizedStringKey
    let icon: String
    let isOn: Bool
    let toggle: () -> Void

    var body: some View {
        HStack(spacing: 12) {
            Image(systemName: icon)
                .font(.system(size: 17))
                .frame(width: 24)
                .foregroundStyle(Color.Candela.textSecondary)
            Toggle(title, isOn: Binding(get: { isOn }, set: { _ in toggle() }))
                .tint(Color.Candela.accent)
                .foregroundStyle(Color.Candela.textPrimary)
        }
        .padding(.horizontal, 16)
        .frame(minHeight: 48)
        .overlay(alignment: .bottom) { Hairline().padding(.leading, 52) }
    }
}
