import SwiftUI
import CandelaCore

/// Colours offered for drawings: Candela's own picks, readable on the dark and
/// the light chart.
let drawingPalette: [String] = [
    "#2962FFFF", "#089981FF", "#F23645FF", "#FF9800FF", "#FFEB3BFF",
    "#9C27B0FF", "#00BCD4FF", "#E91E63FF", "#787B86FF", "#FFFFFFFF", "#000000FF",
]

/// Floats over the top of the chart while a drawing is selected: colour, line,
/// settings, lock, delete. The quick things, as on the big platforms' phone apps.
struct DrawingStyleBar: View {
    let chart: ChartModel
    let drawing: DrawingSettings
    let openSettings: () -> Void
    @State private var colors = false
    @State private var line = false

    private var has: (String) -> Bool { { drawing.options.contains($0) } }

    var body: some View {
        GlassEffectContainer(spacing: 6) {
            HStack(spacing: 2) {
                if has("color") {
                    barButton(label: "Color") {
                        Circle()
                            .fill(Color(rgbaHex: drawing.color) ?? Color.Candela.accent)
                            .frame(width: 20, height: 20)
                            .overlay(Circle().stroke(Color.Candela.line, lineWidth: 1))
                    } action: { colors = true }
                    .popover(isPresented: $colors) {
                        ColorGrid(selected: drawing.color) { hex in
                            chart.updateSelectedStyle(["color": hex])
                        }
                        .padding(14)
                        .presentationCompactAdaptation(.popover)
                    }
                }
                if has("line") {
                    barButton(label: "Line") {
                        LineSample(width: drawing.width, style: drawing.lineStyle)
                            .frame(width: 22)
                    } action: { line = true }
                    .popover(isPresented: $line) {
                        LinePicker(drawing: drawing, chart: chart)
                            .padding(14)
                            .presentationCompactAdaptation(.popover)
                    }
                }
                if has("extend") {
                    barButton(label: "Extend right") {
                        Image(systemName: "arrow.right.to.line")
                            .foregroundStyle(drawing.extendRight ? Color.Candela.accent : Color.Candela.textPrimary)
                    } action: { chart.updateSelectedStyle(["extendRight": !drawing.extendRight]) }
                }
                barButton(label: "Settings") {
                    Image(systemName: "slider.horizontal.3")
                } action: { openSettings() }
                barButton(label: drawing.locked ? "Unlock" : "Lock") {
                    Image(systemName: drawing.locked ? "lock.fill" : "lock.open")
                        .foregroundStyle(drawing.locked ? Color.Candela.accent : Color.Candela.textPrimary)
                } action: { chart.updateSelectedDrawing(["locked": !drawing.locked]) }
                barButton(label: "Delete") {
                    Image(systemName: "trash").foregroundStyle(Color.Candela.down)
                } action: { chart.removeDrawing(drawing.id) }
            }
            .padding(.horizontal, 6)
            .frame(height: 48)
            .glassEffect(.regular, in: .capsule)
        }
        .foregroundStyle(Color.Candela.textPrimary)
    }

    private func barButton<Label: View>(label: LocalizedStringKey, @ViewBuilder content: () -> Label,
                                        action: @escaping () -> Void) -> some View {
        Button(action: action) {
            content()
                .font(.system(size: 17))
                .frame(width: 42, height: 42)
                .contentShape(Rectangle())
        }
        .buttonStyle(.plain)
        .accessibilityLabel(label)
    }
}

/// Swatches in a grid; the one in use has a ring.
struct ColorGrid: View {
    let selected: String
    let pick: (String) -> Void
    private let columns = Array(repeating: GridItem(.fixed(38), spacing: 8, alignment: .leading), count: 6)

    var body: some View {
        let current = RGBA(hex: selected)
        LazyVGrid(columns: columns, alignment: .leading, spacing: 10) {
            ForEach(drawingPalette, id: \.self) { hex in
                let on = current.map { RGBA(hex: hex)?.sameHue($0) ?? false } ?? false
                Button { pick(hex) } label: {
                    Circle()
                        .fill(Color(rgbaHex: hex) ?? .clear)
                        .frame(width: 30, height: 30)
                        .overlay(Circle().stroke(Color.Candela.line, lineWidth: 1))
                        .padding(2)
                        .overlay(Circle().stroke(on ? Color.Candela.accent : .clear, lineWidth: 2))
                }
                .buttonStyle(.plain)
                .accessibilityLabel(colorName(hex))
                .accessibilityAddTraits(on ? .isSelected : [])
            }
        }
    }
}

/// A short line in a width and pattern.
struct LineSample: View {
    let width: Double
    let style: String

    var body: some View {
        Canvas { ctx, size in
            var path = Path()
            path.move(to: CGPoint(x: 0, y: size.height / 2))
            path.addLine(to: CGPoint(x: size.width, y: size.height / 2))
            let dash: [CGFloat] = switch style {
            case "dashed": [6, 4]
            case "dotted": [max(width, 1.5), 3]
            default: []
            }
            ctx.stroke(path, with: .foreground, style: StrokeStyle(lineWidth: width, dash: dash))
        }
        .frame(height: 12)
        .accessibilityHidden(true)
    }
}

/// Width 1 to 4 and solid, dashed or dotted.
struct LinePicker: View {
    let drawing: DrawingSettings
    let chart: ChartModel

    var body: some View {
        VStack(alignment: .leading, spacing: 12) {
            HStack(spacing: 8) {
                ForEach([1.0, 2.0, 3.0, 4.0], id: \.self) { w in
                    choice(on: drawing.width == w, label: "Width \(Int(w))") {
                        LineSample(width: w, style: "solid")
                    } action: { chart.updateSelectedStyle(["width": w]) }
                }
            }
            HStack(spacing: 8) {
                ForEach(lineStyles, id: \.id) { s in
                    choice(on: drawing.lineStyle == s.id, label: LocalizedStringKey(s.title)) {
                        LineSample(width: 2, style: s.id)
                    } action: { chart.updateSelectedStyle(["lineStyle": s.id]) }
                }
            }
        }
        .foregroundStyle(Color.Candela.textPrimary)
    }

    private func choice<Label: View>(on: Bool, label: LocalizedStringKey, @ViewBuilder content: () -> Label,
                                     action: @escaping () -> Void) -> some View {
        Button(action: action) {
            content()
                .padding(.horizontal, 10)
                .frame(width: 56, height: 40)
                .background(on ? Color.Candela.accent.opacity(0.16) : Color.Candela.surfaceRaised,
                            in: RoundedRectangle(cornerRadius: candelaRadius))
                .overlay(RoundedRectangle(cornerRadius: candelaRadius)
                    .stroke(on ? Color.Candela.accent : .clear, lineWidth: 1))
        }
        .buttonStyle(.plain)
        .accessibilityLabel(label)
        .accessibilityAddTraits(on ? .isSelected : [])
    }
}

let lineStyles: [(id: String, title: String)] = [
    ("solid", String(localized: "Solid")),
    ("dashed", String(localized: "Dashed")),
    ("dotted", String(localized: "Dotted")),
]

private func colorName(_ hex: String) -> String {
    switch hex {
    case "#2962FFFF": String(localized: "Blue")
    case "#089981FF": String(localized: "Green")
    case "#F23645FF": String(localized: "Red")
    case "#FF9800FF": String(localized: "Orange")
    case "#FFEB3BFF": String(localized: "Yellow")
    case "#9C27B0FF": String(localized: "Purple")
    case "#00BCD4FF": String(localized: "Cyan")
    case "#E91E63FF": String(localized: "Pink")
    case "#787B86FF": String(localized: "Gray")
    case "#FFFFFFFF": String(localized: "White")
    default: String(localized: "Black")
    }
}

/// Every setting of the selected drawing: style, background, extending,
/// text, levels, labels, lock and visibility.
struct DrawingSettingsSheet: View {
    let chart: ChartModel
    @Environment(\.dismiss) private var dismiss
    @State private var text = ""

    var body: some View {
        NavigationStack {
            Group {
                if let d = chart.selectedDrawing {
                    content(d)
                } else {
                    ContentUnavailableView("No Drawing Selected", systemImage: "scribble")
                }
            }
            .background(Color.Candela.surface)
            .navigationTitle(chart.selectedDrawing.map { drawingTitle($0.kind) } ?? "")
            .candelaScreen()
            .toolbar {
                ToolbarItem(placement: .confirmationAction) {
                    Button("Done") { dismiss() }
                }
            }
        }
        .onAppear { text = chart.selectedDrawing?.text ?? "" }
    }

    @ViewBuilder private func content(_ d: DrawingSettings) -> some View {
        let has = { (o: String) in d.options.contains(o) }
        ScrollView {
            VStack(spacing: 0) {
                if has("color") || has("line") {
                    MenuHeader(title: "Style")
                    if has("color") {
                        ColorGrid(selected: d.color) { chart.updateSelectedStyle(["color": $0]) }
                            .padding(16)
                            .frame(maxWidth: .infinity, alignment: .leading)
                    }
                    if has("line") {
                        LinePicker(drawing: d, chart: chart)
                            .padding(.horizontal, 16)
                            .padding(.bottom, 12)
                            .frame(maxWidth: .infinity, alignment: .leading)
                    }
                }
                if has("fill") {
                    fill(d)
                }
                if has("extend") {
                    MenuHeader(title: "Extend")
                    MenuToggle(title: "Extend Left", icon: "arrow.left.to.line", isOn: d.extendLeft) {
                        chart.updateSelectedStyle(["extendLeft": !d.extendLeft])
                    }
                    MenuToggle(title: "Extend Right", icon: "arrow.right.to.line", isOn: d.extendRight) {
                        chart.updateSelectedStyle(["extendRight": !d.extendRight])
                    }
                }
                if has("text") {
                    MenuHeader(title: "Text")
                    TextField("Text", text: $text, axis: .vertical)
                        .lineLimit(1...6)
                        .padding(12)
                        .background(Color.Candela.surfaceRaised, in: RoundedRectangle(cornerRadius: candelaRadius))
                        .padding(.horizontal, 16)
                        .onChange(of: text) { _, t in
                            if t != d.text { chart.updateSelectedStyle(["text": t]) }
                        }
                    Stepper(value: Binding(get: { d.fontSize },
                                           set: { chart.updateSelectedStyle(["fontSize": $0]) }),
                            in: 8...48, step: 2) {
                        Text("Font Size \(Int(d.fontSize))").foregroundStyle(Color.Candela.textPrimary)
                    }
                    .padding(.horizontal, 16)
                    .frame(minHeight: 48)
                }
                if has("levels"), !d.levels.isEmpty {
                    MenuHeader(title: "Levels")
                    ForEach(Array(d.levels.enumerated()), id: \.offset) { i, level in
                        MenuToggle(title: LocalizedStringKey(Format.level(level.value)), icon: "line.horizontal.3",
                                   isOn: level.visible) {
                            var levels = d.levels.map { ["value": $0.value, "visible": $0.visible] as [String: Any] }
                            levels[i]["visible"] = !level.visible
                            chart.updateSelectedStyle(["levels": levels])
                        }
                    }
                }
                if has("closed") {
                    MenuToggle(title: "Closed Shape", icon: "pentagon", isOn: d.closed) {
                        chart.updateSelectedStyle(["closed": !d.closed])
                    }
                }
                MenuHeader(title: "Drawing")
                if has("labels") {
                    MenuToggle(title: "Show Labels", icon: "textformat.size", isOn: !d.hideLabels) {
                        chart.updateSelectedStyle(["hideLabels": !d.hideLabels])
                    }
                }
                MenuToggle(title: "Lock", icon: "lock", isOn: d.locked) {
                    chart.updateSelectedDrawing(["locked": !d.locked])
                }
                MenuToggle(title: "Hide", icon: "eye.slash", isOn: !d.visible) {
                    chart.updateSelectedDrawing(["visible": !d.visible])
                }
                MenuRow(title: "Clone", icon: "plus.square.on.square") { chart.cloneSelectedDrawing() }
                MenuRow(title: "Reset Style", icon: "arrow.counterclockwise") {
                    chart.updateSelectedStyle(["color": NSNull(), "fillColor": NSNull(), "width": 1,
                                               "lineStyle": "solid", "levels": NSNull()])
                }
                Button(role: .destructive) {
                    chart.removeDrawing(d.id)
                    dismiss()
                } label: {
                    HStack(spacing: 12) {
                        Image(systemName: "trash").font(.system(size: 17)).frame(width: 24)
                        Text("Delete")
                        Spacer()
                    }
                    .foregroundStyle(Color.Candela.down)
                    .padding(.horizontal, 16)
                    .frame(minHeight: 48)
                    .contentShape(Rectangle())
                }
                .buttonStyle(.plain)
            }
            .padding(.bottom, 24)
        }
    }

    @ViewBuilder private func fill(_ d: DrawingSettings) -> some View {
        let rgba = RGBA(hex: d.fillColor) ?? RGBA(r: 0.16, g: 0.38, b: 1, a: 0.2)
        MenuHeader(title: "Background")
        MenuToggle(title: "Fill", icon: "square.fill", isOn: rgba.a > 0) {
            let line = RGBA(hex: d.color) ?? rgba
            chart.updateSelectedStyle(["fillColor": (rgba.a > 0 ? rgba.with(alpha: 0) : line.with(alpha: 0.2)).hex])
        }
        if rgba.a > 0 {
            ColorGrid(selected: d.fillColor) { hex in
                let picked = RGBA(hex: hex) ?? rgba
                chart.updateSelectedStyle(["fillColor": picked.with(alpha: rgba.a).hex])
            }
            .padding(16)
            .frame(maxWidth: .infinity, alignment: .leading)
            HStack(spacing: 12) {
                Text("Opacity").foregroundStyle(Color.Candela.textPrimary)
                Slider(value: Binding(get: { rgba.a },
                                      set: { chart.updateSelectedStyle(["fillColor": rgba.with(alpha: max($0, 0.02)).hex]) }),
                       in: 0.02...1)
                    .tint(Color.Candela.accent)
                Text("\(Int((rgba.a * 100).rounded())) %")
                    .monospacedDigit()
                    .foregroundStyle(Color.Candela.textSecondary)
                    .frame(width: 48, alignment: .trailing)
            }
            .padding(.horizontal, 16)
            .frame(minHeight: 48)
        }
    }
}

/// A drawing kind in words.
func drawingTitle(_ kind: String) -> String {
    drawingTools.first { $0.id == kind }?.title ?? kind.replacingOccurrences(of: "_", with: " ").capitalized
}
