import SwiftUI
import CandelaCore

/// The user's alerts and the log of what fired.
struct AlertsView: View {
    @Environment(AppModel.self) private var app
    @State private var tab: Tab = .alerts
    @State private var editor: AlertDraft?

    enum Tab: Hashable { case alerts, log }

    var body: some View {
        let model = app.alerts
        List {
            if let error = model.error {
                Text(error).foregroundStyle(Color.Candela.down).font(.footnote)
            }
            CandelaSegments(items: [(Tab.alerts, String(localized: "My Alerts")),
                                    (Tab.log, String(localized: "History"))],
                            selection: $tab)
            .listRowBackground(Color.Candela.bgPanel)
            .listRowInsets(EdgeInsets())
            .listRowSeparator(.hidden)
            Group {
            switch tab {
            case .alerts:
                if model.alerts.isEmpty {
                    Text("No alerts yet. Tap + to be told when a price is reached.")
                        .foregroundStyle(Color.Candela.textSecondary)
                }
                ForEach(model.alerts) { alert in
                    AlertRow(alert: alert)
                        .contentShape(Rectangle())
                        .onTapGesture {
                            if alert.rule != .script { editor = AlertDraft(alert: alert) }
                        }
                        .swipeActions(edge: .trailing) {
                            Button("Delete", role: .destructive) { Task { await model.delete(alert) } }
                            Button(alert.status == .active ? "Pause" : "Resume") {
                                Task { await model.togglePause(alert) }
                            }
                            .tint(Color.Candela.accent)
                        }
                        .contextMenu {
                            Button(alert.status == .active ? "Pause" : "Resume",
                                   systemImage: alert.status == .active ? "pause" : "play") {
                                Task { await model.togglePause(alert) }
                            }
                            Button("Show Chart", systemImage: "chart.xyaxis.line") {
                                app.symbol = alert.symbol
                                app.timeframe = alert.timeframe
                            }
                            Button("Delete", systemImage: "trash", role: .destructive) {
                                Task { await model.delete(alert) }
                            }
                        }
                }
            case .log:
                if model.log.isEmpty {
                    Text("Nothing fired yet.").foregroundStyle(.secondary)
                }
                ForEach(model.log, id: \.id) { fired in
                    VStack(alignment: .leading, spacing: 2) {
                        HStack {
                            Text(fired.message.isEmpty ? String(localized: "Alert") : fired.message)
                                .lineLimit(2)
                            Spacer()
                            Text(Date(timeIntervalSince1970: Double(fired.firedAt) / 1000),
                                 format: .dateTime.day().month().hour().minute())
                                .font(.caption).foregroundStyle(.secondary)
                        }
                        if !fired.delivery.isEmpty {
                            Text(fired.delivery.joined(separator: " · ")).font(.caption).foregroundStyle(.secondary)
                        }
                    }
                }
                if model.moreLog {
                    Button("Load Older") { Task { await model.loadOlderLog() } }
                }
            }
            }
            .listRowBackground(Color.Candela.bgPanel)
            .listRowSeparatorTint(Color.Candela.border)
        }
        .listStyle(.plain)
        .candelaList()
        .refreshable { await model.reload() }
        .navigationTitle("Alerts")
        .candelaScreen()
        .toolbar {
            ToolbarItem(placement: .primaryAction) {
                Button("New Alert", systemImage: "plus") {
                    editor = AlertDraft(symbol: app.symbol, timeframe: app.timeframe,
                                        price: app.quotes.quotes[app.symbol]?.last)
                }
            }
            .sharedBackgroundVisibility(.hidden)
        }
        .sheet(item: $editor) { draft in AlertEditorView(draft: draft) }
    }
}

struct AlertRow: View {
    let alert: AlertInfo

    var body: some View {
        HStack {
            VStack(alignment: .leading, spacing: 2) {
                Text(AlertsModel.title(alert)).font(.body.weight(.medium)).lineLimit(1)
                Text("\(Format.ticker(alert.symbol)) · \(Format.timeframe(alert.timeframe)) · \(AlertsModel.describe(alert.rule))")
                    .font(.caption).foregroundStyle(.secondary).lineLimit(1)
                if let error = alert.error {
                    Text(error).font(.caption).foregroundStyle(Color.Candela.down).lineLimit(2)
                }
            }
            Spacer()
            VStack(alignment: .trailing, spacing: 2) {
                Text(status).font(.caption.weight(.semibold)).foregroundStyle(statusColor)
                if alert.triggerCount > 0 {
                    Text("\(alert.triggerCount)×").font(.caption.monospacedDigit()).foregroundStyle(.secondary)
                }
            }
        }
        .accessibilityElement(children: .combine)
    }

    private var status: String {
        switch alert.status {
        case .active: String(localized: "Active")
        case .paused: alert.error == nil ? String(localized: "Paused") : String(localized: "Error")
        case .triggered: String(localized: "Triggered")
        case .expired: String(localized: "Expired")
        case .other: ""
        }
    }

    private var statusColor: Color {
        switch alert.status {
        case .active: Color.Candela.up
        case .paused: alert.error == nil ? .secondary : Color.Candela.down
        default: .secondary
        }
    }
}

/// What the alert editor opens with.
struct AlertDraft: Identifiable {
    let id = UUID()
    var existing: AlertInfo?
    var symbol: String
    var timeframe: String
    var price: Double?

    init(symbol: String, timeframe: String, price: Double?) {
        self.symbol = symbol
        self.timeframe = timeframe
        self.price = price
    }

    init(alert: AlertInfo) {
        existing = alert
        symbol = alert.symbol
        timeframe = alert.timeframe
    }
}

/// Create or edit a price alert.
struct AlertEditorView: View {
    enum Operator: String, CaseIterable, Identifiable {
        case crossing, crossingUp, crossingDown, greaterThan, lessThan, enteringChannel, exitingChannel, movingUp, movingDown
        var id: String { rawValue }
        var title: LocalizedStringKey {
            switch self {
            case .crossing: "Crossing"
            case .crossingUp: "Crossing Up"
            case .crossingDown: "Crossing Down"
            case .greaterThan: "Greater Than"
            case .lessThan: "Less Than"
            case .enteringChannel: "Entering Channel"
            case .exitingChannel: "Exiting Channel"
            case .movingUp: "Moving Up %"
            case .movingDown: "Moving Down %"
            }
        }
        var channel: Bool { self == .enteringChannel || self == .exitingChannel }
        var moving: Bool { self == .movingUp || self == .movingDown }
    }

    @Environment(AppModel.self) private var app
    @Environment(\.dismiss) private var dismiss
    let draft: AlertDraft
    @State private var op: Operator = .crossing
    @State private var value = ""
    @State private var upper = ""
    @State private var bars = "10"
    @State private var repeatMode: AlertRepeat = .once
    @State private var name = ""
    @State private var message = ""
    @State private var expires = false
    @State private var expiry = Date().addingTimeInterval(30 * 86_400)
    @State private var error: String?
    @State private var busy = false

    var body: some View {
        NavigationStack {
            Form {
                Section("\(Format.ticker(draft.symbol)) · \(Format.timeframe(draft.timeframe))") {
                    Picker("Condition", selection: $op) {
                        ForEach(Operator.allCases) { Text($0.title).tag($0) }
                    }
                    numeric(op.channel ? "Lower" : op.moving ? "Percent" : "Price", $value)
                    if op.channel { numeric("Upper", $upper) }
                    if op.moving { numeric("Within Bars", $bars) }
                }
                Section {
                    Picker("Trigger", selection: $repeatMode) {
                        Text("Once").tag(AlertRepeat.once)
                        Text("Once Per Bar").tag(AlertRepeat.oncePerBar)
                        Text("Once Per Bar Close").tag(AlertRepeat.oncePerBarClose)
                        Text("Once Per Minute").tag(AlertRepeat.oncePerMinute)
                    }
                    Toggle("Expires", isOn: $expires)
                    if expires {
                        DatePicker("Expiry", selection: $expiry, in: Date()...)
                    }
                }
                Section {
                    TextField("Name", text: $name)
                    TextField("Message", text: $message, axis: .vertical).lineLimit(2...5)
                } footer: {
                    Text("Notifications go to every channel set up under More → Notifications.")
                }
                if let error {
                    Section { Text(error).foregroundStyle(Color.Candela.down) }
                }
            }
            .navigationTitle(draft.existing == nil ? "New Alert" : "Edit Alert")
            #if os(iOS)
            .navigationBarTitleDisplayMode(.inline)
            #endif
            .toolbar {
                ToolbarItem(placement: .cancellationAction) { Button("Cancel") { dismiss() } }
                ToolbarItem(placement: .confirmationAction) {
                    Button(draft.existing == nil ? "Create" : "Save", action: save).disabled(busy || value.isEmpty)
                }
            }
            .onAppear(perform: fill)
        }
        #if os(macOS)
        .frame(minWidth: 420, minHeight: 520)
        #endif
    }

    private func numeric(_ title: LocalizedStringKey, _ text: Binding<String>) -> some View {
        LabeledContent(title) {
            TextField("0", text: text)
                .multilineTextAlignment(.trailing)
                .monospacedDigit()
                #if os(iOS)
                .keyboardType(.decimalPad)
                #endif
        }
    }

    private func text(_ v: Double) -> String { String(v) }

    private func fill() {
        guard let alert = draft.existing else {
            if let p = draft.price { value = Format.plain(p, decimals: Format.decimalsFor(p)).replacingOccurrences(of: Format.thousands, with: "") }
            return
        }
        name = alert.name
        message = alert.message
        repeatMode = alert.repeat == .other ? .once : alert.repeat
        if let e = alert.expiresAt {
            expires = true
            expiry = Date(timeIntervalSince1970: Double(e) / 1000)
        }
        switch alert.rule {
        case let .crossing(v): op = .crossing; value = text(v)
        case let .crossingUp(v): op = .crossingUp; value = text(v)
        case let .crossingDown(v): op = .crossingDown; value = text(v)
        case let .greaterThan(v): op = .greaterThan; value = text(v)
        case let .lessThan(v): op = .lessThan; value = text(v)
        case let .enteringChannel(l, u): op = .enteringChannel; value = text(l); upper = text(u)
        case let .exitingChannel(l, u): op = .exitingChannel; value = text(l); upper = text(u)
        case let .movingUp(p, b): op = .movingUp; value = text(p); bars = String(b)
        case let .movingDown(p, b): op = .movingDown; value = text(p); bars = String(b)
        case .script, .other: break
        }
    }

    private func parse(_ s: String) -> Double? {
        Double(s.replacingOccurrences(of: ",", with: ".").filter { !$0.isWhitespace })
    }

    private func rule() -> AlertRule? {
        guard let v = parse(value) else { return nil }
        switch op {
        case .crossing: return .crossing(value: v)
        case .crossingUp: return .crossingUp(value: v)
        case .crossingDown: return .crossingDown(value: v)
        case .greaterThan: return .greaterThan(value: v)
        case .lessThan: return .lessThan(value: v)
        case .enteringChannel, .exitingChannel:
            guard let u = parse(upper) else { return nil }
            let (lo, hi) = (min(v, u), max(v, u))
            return op == .enteringChannel ? .enteringChannel(lower: lo, upper: hi) : .exitingChannel(lower: lo, upper: hi)
        case .movingUp, .movingDown:
            guard let n = UInt32(bars), n > 0 else { return nil }
            return op == .movingUp ? .movingUp(percent: v, bars: n) : .movingDown(percent: v, bars: n)
        }
    }

    private func save() {
        guard let rule = rule() else {
            error = String(localized: "Fill in the numbers of the condition.")
            return
        }
        let expiresAt = expires ? Int64(expiry.timeIntervalSince1970 * 1000) : nil
        busy = true
        error = nil
        Task {
            defer { busy = false }
            do {
                if let alert = draft.existing {
                    try await app.alerts.update(alert.id, AlertEdit(
                        rule: rule, repeat: repeatMode, name: name, message: message,
                        expiresAt: expiresAt, neverExpires: !expires))
                } else {
                    try await app.alerts.create(NewPriceAlert(
                        symbol: draft.symbol, timeframe: draft.timeframe, rule: rule, repeat: repeatMode,
                        name: name, message: message, expiresAt: expiresAt))
                }
                dismiss()
            } catch {
                self.error = errorText(error)
            }
        }
    }
}
