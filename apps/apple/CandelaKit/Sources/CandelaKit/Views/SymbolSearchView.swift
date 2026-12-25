import SwiftUI
import CandelaCore

/// Search across the server's providers; exchange symbols first.
public struct SymbolSearchView: View {
    @Environment(AppModel.self) private var app
    @Environment(\.dismiss) private var dismiss
    @State private var query = ""
    @State private var results: [InstrumentInfo] = []
    @State private var error: String?
    @State private var loading = false
    let onPick: (String) -> Void

    public init(onPick: @escaping (String) -> Void) {
        self.onPick = onPick
    }

    private var showsCredit: Bool { app.logos.anyElbstream(results.map(\.symbol)) }

    public var body: some View {
        NavigationStack {
            List(results, id: \.symbol) { item in
                Button {
                    onPick(item.symbol)
                } label: {
                    HStack(spacing: 12) {
                        SymbolLogoView(symbol: item.symbol, size: 32, exchange: item.exchange, freeOnly: true)
                        VStack(alignment: .leading, spacing: 2) {
                            Text(item.ticker)
                                .font(.body.weight(.semibold))
                                .foregroundStyle(Color.Candela.textPrimary)
                            Text(item.name)
                                .font(.caption)
                                .foregroundStyle(Color.Candela.textSecondary)
                                .lineLimit(1)
                        }
                        // The line between rows starts under the text, logo or letter.
                        .alignmentGuide(.listRowSeparatorLeading) { $0[.leading] }
                        Spacer()
                        VStack(alignment: .trailing, spacing: 2) {
                            Text(item.exchange).font(.caption).foregroundStyle(Color.Candela.textPrimary)
                            Text(kind(item.kind)).font(.caption2).foregroundStyle(Color.Candela.textSecondary)
                        }
                    }
                    .padding(.vertical, 6)
                    .contentShape(Rectangle())
                }
                .buttonStyle(.plain)
                .listRowBackground(Color.Candela.surface)
                .listRowSeparatorTint(Color.Candela.line)
            }
            .listStyle(.plain)
            .candelaList()
            .environment(\.elbstreamCredit, showsCredit)
            .safeAreaInset(edge: .bottom, spacing: 0) {
                if showsCredit { ElbstreamCredit() }
            }
            .overlay {
                if loading && results.isEmpty {
                    ProgressView()
                } else if let error {
                    ContentUnavailableView("Search Failed", systemImage: "exclamationmark.triangle", description: Text(error))
                } else if results.isEmpty && !query.isEmpty {
                    ContentUnavailableView.search(text: query)
                }
            }
            .searchable(text: $query, placement: .automatic, prompt: "Company, coin or ticker")
            .task(id: query) { await search() }
            .navigationTitle("Search")
            .candelaScreen()
            .toolbar {
                ToolbarItem(placement: .cancellationAction) {
                    Button("Cancel") { dismiss() }
                }
            }
        }
        #if os(macOS)
        .frame(minWidth: 420, minHeight: 480)
        #endif
    }

    private func search() async {
        let q = query.trimmingCharacters(in: .whitespaces)
        guard !q.isEmpty, let core = app.core else {
            results = []
            return
        }
        try? await Task.sleep(for: .milliseconds(250))
        if Task.isCancelled { return }
        loading = true
        defer { loading = false }
        do {
            results = try await core.searchSymbols(query: q)
            error = nil
        } catch is CancellationError {
        } catch {
            self.error = errorText(error)
        }
    }

    private func kind(_ k: AssetKind) -> String {
        switch k {
        case .stock: String(localized: "Stock")
        case .fund: String(localized: "Fund")
        case .index: String(localized: "Index")
        case .futures: String(localized: "Futures")
        case .forex: String(localized: "Forex")
        case .crypto: String(localized: "Crypto")
        case .other: ""
        }
    }
}
