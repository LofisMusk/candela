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

    public var body: some View {
        NavigationStack {
            List(results, id: \.symbol) { item in
                Button {
                    onPick(item.symbol)
                } label: {
                    HStack {
                        VStack(alignment: .leading, spacing: 2) {
                            Text(item.ticker).font(.body.weight(.medium))
                            Text(item.name).font(.caption).foregroundStyle(.secondary).lineLimit(1)
                        }
                        Spacer()
                        VStack(alignment: .trailing, spacing: 2) {
                            Text(item.exchange).font(.caption)
                            Text(kind(item.kind)).font(.caption2).foregroundStyle(.secondary)
                        }
                    }
                    .contentShape(Rectangle())
                }
                .buttonStyle(.plain)
            }
            .listStyle(.plain)
            .overlay {
                if loading && results.isEmpty {
                    ProgressView()
                } else if let error {
                    ContentUnavailableView("Search Failed", systemImage: "exclamationmark.triangle", description: Text(error))
                } else if results.isEmpty && !query.isEmpty {
                    ContentUnavailableView.search(text: query)
                }
            }
            .searchable(text: $query, placement: .automatic, prompt: "Symbol or name")
            .task(id: query) { await search() }
            .navigationTitle("Symbol Search")
            #if os(iOS)
            .navigationBarTitleDisplayMode(.inline)
            #endif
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
