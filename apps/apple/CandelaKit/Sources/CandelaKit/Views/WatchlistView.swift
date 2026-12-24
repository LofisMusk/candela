import SwiftUI
import CandelaCore

/// The watchlist: quotes, swipe to delete, drag to reorder, tap opens the chart.
public struct WatchlistView: View {
    @Environment(AppModel.self) private var app
    @State private var searching = false
    @State private var newSection = false
    @State private var sectionTitle = ""
    /// Called with the symbol the user picked.
    var onOpen: (String) -> Void

    public init(onOpen: @escaping (String) -> Void) {
        self.onOpen = onOpen
    }

    public var body: some View {
        List {
            if let error = app.watchlist.error {
                Text(error).foregroundStyle(Color.Candela.down).font(.footnote)
            }
            ForEach(Array(app.watchlist.items.enumerated()), id: \.offset) { _, item in
                switch item {
                case let .section(title):
                    Text(title.uppercased())
                        .font(.caption.weight(.semibold))
                        .foregroundStyle(.secondary)
                        .listRowBackground(Color.clear)
                case let .symbol(symbol):
                    Button { onOpen(symbol) } label: {
                        QuoteRow(symbol: symbol, selected: symbol == app.symbol)
                    }
                    .buttonStyle(.plain)
                    .contextMenu {
                        Button("Open Chart", systemImage: "chart.xyaxis.line") { onOpen(symbol) }
                        Button("Remove", systemImage: "trash", role: .destructive) { app.watchlist.remove(symbol) }
                    }
                }
            }
            .onDelete { app.watchlist.remove(at: $0) }
            .onMove { app.watchlist.move(from: $0, to: $1) }
        }
        .listStyle(.plain)
        .overlay {
            if app.watchlist.items.isEmpty, app.watchlist.error == nil {
                ContentUnavailableView("No Symbols", systemImage: "list.bullet",
                                       description: Text("Add symbols with the search button."))
            }
        }
        .refreshable { await app.watchlist.reload() }
        .navigationTitle("Watchlist")
        .toolbar {
            ToolbarItem(placement: .primaryAction) {
                Button("Add Symbol", systemImage: "plus") { searching = true }
                    .keyboardShortcut("k", modifiers: .command)
            }
            ToolbarItem(placement: .secondaryAction) {
                Button("Add Section", systemImage: "text.badge.plus") { newSection = true }
            }
            #if os(iOS)
            ToolbarItem(placement: .topBarLeading) { EditButton() }
            #endif
        }
        .sheet(isPresented: $searching) {
            SymbolSearchView { symbol in
                app.watchlist.add(symbol)
                searching = false
            }
        }
        .alert("New Section", isPresented: $newSection) {
            TextField("Title", text: $sectionTitle)
            Button("Add") {
                let title = sectionTitle.trimmingCharacters(in: .whitespaces)
                if !title.isEmpty { app.watchlist.addSection(title) }
                sectionTitle = ""
            }
            Button("Cancel", role: .cancel) { sectionTitle = "" }
        }
    }
}

/// One symbol with its last price and change.
struct QuoteRow: View {
    @Environment(AppModel.self) private var app
    let symbol: String
    var selected = false

    var body: some View {
        let quote = app.quotes.quotes[symbol]
        let decimals = app.quotes.decimals[symbol] ?? 2
        HStack(alignment: .firstTextBaseline) {
            VStack(alignment: .leading, spacing: 2) {
                Text(Format.ticker(symbol))
                    .font(.body.weight(.medium))
                    .foregroundStyle(selected ? Color.Candela.accent : .primary)
                Text(app.quotes.names[symbol] ?? Format.prefix(symbol))
                    .font(.caption)
                    .foregroundStyle(.secondary)
                    .lineLimit(1)
            }
            Spacer(minLength: 8)
            VStack(alignment: .trailing, spacing: 2) {
                Text(Format.price(quote?.last, decimals: decimals))
                    .font(.body.monospacedDigit())
                if let error = quote?.error {
                    Text(error).font(.caption).foregroundStyle(.secondary).lineLimit(1)
                } else {
                    Text("\(Format.change(quote?.change, decimals: decimals))  \(Format.percent(quote?.changePercent))")
                        .font(.caption.monospacedDigit())
                        .foregroundStyle(color(quote?.change))
                }
            }
        }
        .contentShape(Rectangle())
        .accessibilityElement(children: .combine)
    }

    private func color(_ change: Double?) -> Color {
        guard let change else { return .secondary }
        return change < 0 ? Color.Candela.down : Color.Candela.up
    }
}
