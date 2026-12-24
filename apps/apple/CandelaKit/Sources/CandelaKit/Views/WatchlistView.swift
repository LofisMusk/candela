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

    private var symbols: [String] {
        app.watchlist.items.compactMap { if case let .symbol(s) = $0 { s } else { nil } }
    }

    private var showsCredit: Bool { app.logos.anyElbstream(symbols) }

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
                        .foregroundStyle(Color.Candela.textSecondary)
                        .padding(.top, 8)
                        .listRowBackground(Color.Candela.surface)
                        .listRowSeparator(.hidden)
                case let .symbol(symbol):
                    Button { onOpen(symbol) } label: {
                        QuoteRow(symbol: symbol, selected: symbol == app.symbol)
                    }
                    .buttonStyle(.plain)
                    .listRowBackground(Color.Candela.surface)
                    .listRowSeparatorTint(Color.Candela.line)
                    .listRowInsets(EdgeInsets(top: 0, leading: 16, bottom: 0, trailing: 16))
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
        .candelaList()
        .environment(\.elbstreamCredit, showsCredit)
        .safeAreaInset(edge: .bottom, spacing: 0) {
            if showsCredit { ElbstreamCredit() }
        }
        .overlay {
            if app.watchlist.items.isEmpty, app.watchlist.error == nil {
                ContentUnavailableView {
                    Label("Your list is empty", systemImage: "list.bullet")
                } description: {
                    Text("Add the stocks and coins you follow.")
                } actions: {
                    Button("Add Symbol") { searching = true }
                        .buttonStyle(CandelaButtonStyle(.primary, fullWidth: false))
                }
            }
        }
        .refreshable { await app.watchlist.reload() }
        .navigationTitle("Watchlist")
        .candelaScreen()
        .toolbar {
            ToolbarItem(placement: .primaryAction) {
                Menu("Add", systemImage: "plus") {
                    Button("Add Symbol", systemImage: "magnifyingglass") { searching = true }
                    Button("Add Section", systemImage: "text.badge.plus") { newSection = true }
                }
                .tint(Color.Candela.accent)
            }
            #if os(iOS)
            ToolbarItem(placement: .topBarLeading) { EditButton().tint(Color.Candela.accent) }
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

/// One symbol with its logo, name, last price and the day's change.
struct QuoteRow: View {
    @Environment(AppModel.self) private var app
    let symbol: String
    var selected = false

    var body: some View {
        let quote = app.quotes.quotes[symbol]
        let decimals = app.quotes.decimals[symbol] ?? 2
        HStack(spacing: 12) {
            SymbolLogoView(symbol: symbol, size: 34)
            VStack(alignment: .leading, spacing: 2) {
                Text(Format.ticker(symbol))
                    .font(.body.weight(.semibold))
                    .foregroundStyle(selected ? Color.Candela.accent : Color.Candela.textPrimary)
                Text(app.quotes.names[symbol] ?? Format.prefix(symbol))
                    .font(.caption)
                    .foregroundStyle(Color.Candela.textSecondary)
                    .lineLimit(1)
            }
            // The line between rows starts under the text, logo or letter.
            .alignmentGuide(.listRowSeparatorLeading) { $0[.leading] }
            Spacer(minLength: 8)
            VStack(alignment: .trailing, spacing: 4) {
                Text(Format.price(quote?.last, decimals: decimals))
                    .font(.body.weight(.medium).monospacedDigit())
                    .foregroundStyle(Color.Candela.textPrimary)
                if let error = quote?.error, quote?.last == nil {
                    Text(error).font(.caption).foregroundStyle(Color.Candela.textSecondary).lineLimit(1)
                } else {
                    ChangeTag(percent: quote?.changePercent)
                }
            }
        }
        .padding(.vertical, 10)
        .contentShape(Rectangle())
        .accessibilityElement(children: .combine)
    }
}

/// The day's change as a small filled tag: green up, red down.
struct ChangeTag: View {
    let percent: Double?

    var body: some View {
        Text(Format.percent(percent))
            .font(.caption.weight(.semibold).monospacedDigit())
            .foregroundStyle(percent == nil ? Color.Candela.textSecondary : .white)
            .padding(.horizontal, 6)
            .frame(minWidth: 64, minHeight: 22)
            .background(percent == nil ? Color.Candela.surfaceRaised : changeColor(percent),
                        in: RoundedRectangle(cornerRadius: 4))
    }
}
