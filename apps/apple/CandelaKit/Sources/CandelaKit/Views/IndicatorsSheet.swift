import SwiftUI
import CandelaCore

/// Built-in indicators, the ones on the chart, and pasting a Pine script.
struct IndicatorsSheet: View {
    let chart: ChartModel
    @Environment(\.dismiss) private var dismiss
    @State private var query = ""
    @State private var error: String?
    @State private var pasting = false
    private let builtins = builtinScripts()

    var body: some View {
        NavigationStack {
            List {
                if let error {
                    Text(error).foregroundStyle(Color.Candela.down).font(.footnote)
                }
                if !chart.indicators.isEmpty && query.isEmpty {
                    Section("On Chart") {
                        ForEach(chart.indicators, id: \.id) { ind in
                            HStack {
                                VStack(alignment: .leading) {
                                    Text(ind.title)
                                    if let e = ind.error { Text(e).font(.caption).foregroundStyle(Color.Candela.down) }
                                }
                                Spacer()
                                Button(ind.visible ? "Hide" : "Show", systemImage: ind.visible ? "eye" : "eye.slash") {
                                    chart.setIndicatorVisible(ind.id, !ind.visible)
                                }
                                .labelStyle(.iconOnly)
                                .buttonStyle(.borderless)
                            }
                            .swipeActions {
                                Button("Remove", role: .destructive) { chart.removeIndicator(ind.id) }
                            }
                            .contextMenu {
                                Button("Remove", systemImage: "trash", role: .destructive) { chart.removeIndicator(ind.id) }
                            }
                        }
                    }
                }
                ForEach(categories, id: \.self) { category in
                    Section(category) {
                        ForEach(filtered.filter { $0.category == category }, id: \.id) { script in
                            Button {
                                error = chart.addBuiltin(script.id)
                                if error == nil { dismiss() }
                            } label: {
                                HStack {
                                    Text(script.title)
                                    Spacer()
                                    Text(script.shortTitle).font(.caption).foregroundStyle(.secondary)
                                }
                                .contentShape(Rectangle())
                            }
                            .buttonStyle(.plain)
                        }
                    }
                }
            }
            .searchable(text: $query, prompt: "Search")
            .navigationTitle("Indicators")
            #if os(iOS)
            .navigationBarTitleDisplayMode(.inline)
            #endif
            .toolbar {
                ToolbarItem(placement: .cancellationAction) { Button("Done") { dismiss() } }
                ToolbarItem(placement: .primaryAction) {
                    Button("Paste Script", systemImage: "doc.on.clipboard") { pasting = true }
                }
            }
            .sheet(isPresented: $pasting) {
                PasteScriptSheet { source in
                    error = chart.addScript(source)
                    if error == nil { dismiss() }
                }
            }
        }
        #if os(macOS)
        .frame(minWidth: 440, minHeight: 520)
        #endif
        .presentationDetents([.medium, .large])
    }

    private var filtered: [BuiltinScriptInfo] {
        let q = query.lowercased()
        return builtins.filter {
            q.isEmpty || $0.title.lowercased().contains(q) || $0.shortTitle.lowercased().contains(q)
        }
    }

    private var categories: [String] {
        var seen: [String] = []
        for s in filtered where !seen.contains(s.category) { seen.append(s.category) }
        return seen
    }
}

/// A text field for a Pine script's source.
struct PasteScriptSheet: View {
    @Environment(\.dismiss) private var dismiss
    @State private var source = ""
    let onAdd: (String) -> Void

    var body: some View {
        NavigationStack {
            TextEditor(text: $source)
                .font(.system(.footnote, design: .monospaced))
                .autocorrectionDisabled()
                #if os(iOS)
                .textInputAutocapitalization(.never)
                #endif
                .padding(8)
                .navigationTitle("Pine Script")
                .toolbar {
                    ToolbarItem(placement: .cancellationAction) { Button("Cancel") { dismiss() } }
                    ToolbarItem(placement: .confirmationAction) {
                        Button("Add to Chart") {
                            onAdd(source)
                            dismiss()
                        }
                        .disabled(source.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty)
                    }
                }
        }
        #if os(macOS)
        .frame(minWidth: 520, minHeight: 420)
        #endif
    }
}

/// Drawing tools; the chart goes back to the cursor after one drawing.
struct DrawingToolsSheet: View {
    let chart: ChartModel
    @Environment(\.dismiss) private var dismiss

    private let groups: [(String, [(String, String, String)])] = [
        ("Lines", [("trend_line", "Trend Line", "line.diagonal"),
                   ("ray", "Ray", "arrow.up.right"),
                   ("extended_line", "Extended Line", "arrow.left.and.right"),
                   ("horizontal_line", "Horizontal Line", "minus"),
                   ("horizontal_ray", "Horizontal Ray", "arrow.right"),
                   ("vertical_line", "Vertical Line", "line.3.vertical")]),
        ("Fibonacci", [("fib_retracement", "Fib Retracement", "line.3.horizontal")]),
        ("Shapes", [("rectangle", "Rectangle", "rectangle"),
                    ("text", "Text", "textformat")]),
        ("Measure", [("measure", "Measure", "ruler")]),
    ]

    var body: some View {
        NavigationStack {
            List {
                Section {
                    Button { chart.setDrawingTool(nil); dismiss() } label: {
                        Label("Cursor", systemImage: "cursorarrow")
                    }
                    Button(role: .destructive) { chart.deleteSelectedDrawing(); dismiss() } label: {
                        Label("Delete Selected Drawing", systemImage: "trash")
                    }
                }
                ForEach(groups, id: \.0) { group in
                    Section(group.0) {
                        ForEach(group.1, id: \.0) { tool in
                            Button { chart.setDrawingTool(tool.0); dismiss() } label: {
                                HStack {
                                    Label(tool.1, systemImage: tool.2)
                                    Spacer()
                                    if chart.drawingTool == tool.0 {
                                        Image(systemName: "checkmark").foregroundStyle(Color.Candela.accent)
                                    }
                                }
                                .contentShape(Rectangle())
                            }
                            .buttonStyle(.plain)
                        }
                    }
                }
            }
            .navigationTitle("Drawing Tools")
            #if os(iOS)
            .navigationBarTitleDisplayMode(.inline)
            #endif
            .toolbar { ToolbarItem(placement: .cancellationAction) { Button("Done") { dismiss() } } }
        }
        #if os(macOS)
        .frame(minWidth: 360, minHeight: 460)
        #endif
        .presentationDetents([.medium, .large])
    }
}
