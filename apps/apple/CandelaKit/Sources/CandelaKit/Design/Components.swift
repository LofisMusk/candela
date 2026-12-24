import SwiftUI

// Candela's own look on top of SwiftUI: flat surfaces in the design tokens, 6 pt
// corners, a 1 pt border, no system materials. System controls stay where people
// expect them to behave the same everywhere (keyboard, menus, sheets).

/// Corner radius of controls and fields.
public let candelaRadius: CGFloat = 6

/// Height of buttons and fields that people tap.
public let candelaControlHeight: CGFloat = 44

public extension View {
    /// A screen in Candela's colours: panel background, a flat bar on top with an
    /// inline title.
    func candelaScreen() -> some View {
        modifier(CandelaScreen())
    }

    /// A list or form drawn on the panel colour instead of the system's grey.
    func candelaList() -> some View {
        scrollContentBackground(.hidden)
            .background(Color.Candela.bgPanel)
    }
}

struct CandelaScreen: ViewModifier {
    func body(content: Content) -> some View {
        content
            .background(Color.Candela.bgPanel)
            #if os(iOS)
            .navigationBarTitleDisplayMode(.inline)
            .toolbarBackground(Color.Candela.bgToolbar, for: .navigationBar)
            .toolbarBackground(.visible, for: .navigationBar)
            #endif
    }
}

/// Buttons: a filled one per screen for the main action, plain ones beside it.
public struct CandelaButtonStyle: ButtonStyle {
    public enum Kind { case primary, secondary, buy, sell, plain }
    var kind: Kind
    var height: CGFloat = candelaControlHeight
    var fullWidth = true
    var padding: CGFloat = 14

    public init(_ kind: Kind = .primary, height: CGFloat = candelaControlHeight, fullWidth: Bool = true,
                padding: CGFloat = 14) {
        self.kind = kind
        self.height = height
        self.fullWidth = fullWidth
        self.padding = padding
    }

    public func makeBody(configuration: Configuration) -> some View {
        StyledButton(configuration: configuration, kind: kind, height: height, fullWidth: fullWidth, padding: padding)
    }

    private struct StyledButton: View {
        let configuration: Configuration
        let kind: Kind
        let height: CGFloat
        let fullWidth: Bool
        let padding: CGFloat
        @Environment(\.isEnabled) private var enabled

        var body: some View {
            configuration.label
                .font(kind == .plain ? .subheadline.weight(.medium) : .body.weight(.semibold))
                .lineLimit(1)
                .foregroundStyle(foreground)
                .padding(.horizontal, padding)
                .frame(maxWidth: fullWidth ? .infinity : nil, minHeight: height)
                .background(background, in: RoundedRectangle(cornerRadius: candelaRadius))
                .overlay {
                    if kind == .secondary {
                        RoundedRectangle(cornerRadius: candelaRadius).strokeBorder(Color.Candela.border)
                    }
                }
                .opacity(enabled ? (configuration.isPressed ? 0.75 : 1) : 0.45)
                .contentShape(RoundedRectangle(cornerRadius: candelaRadius))
        }

        private var foreground: Color {
            switch kind {
            case .primary, .buy, .sell: .white
            case .secondary: Color.Candela.textPrimary
            case .plain: Color.Candela.accent
            }
        }

        private var background: Color {
            switch kind {
            case .primary, .buy: Color.Candela.accent
            case .sell: Color.Candela.down
            case .secondary: configuration.isPressed ? Color.Candela.bgHover : .clear
            case .plain: .clear
            }
        }
    }
}

/// A text field in a flat box with its label above.
struct CandelaField<Field: View>: View {
    let label: LocalizedStringKey
    @ViewBuilder var field: () -> Field

    var body: some View {
        VStack(alignment: .leading, spacing: 6) {
            Text(label)
                .font(.footnote.weight(.medium))
                .foregroundStyle(Color.Candela.textSecondary)
            field()
                .font(.body)
                .foregroundStyle(Color.Candela.textPrimary)
                .padding(.horizontal, 12)
                .frame(minHeight: candelaControlHeight)
                .background(Color.Candela.bgHover, in: RoundedRectangle(cornerRadius: candelaRadius))
        }
    }
}

/// A message under a form: an error in red, else secondary text.
struct FormMessage: View {
    let text: String
    var isError = true

    var body: some View {
        Text(text)
            .font(.footnote)
            .foregroundStyle(isError ? Color.Candela.down : Color.Candela.textSecondary)
            .frame(maxWidth: .infinity, alignment: .leading)
            .fixedSize(horizontal: false, vertical: true)
    }
}

/// A 1 pt line in the border colour.
struct Hairline: View {
    var body: some View {
        Rectangle().fill(Color.Candela.border).frame(height: 1)
    }
}

/// Green for gains, red for losses, secondary for nothing.
func changeColor(_ change: Double?) -> Color {
    guard let change, change != 0 else { return Color.Candela.textSecondary }
    return change < 0 ? Color.Candela.down : Color.Candela.up
}

/// One item of the bottom bar.
struct BarItem<Value: Hashable>: Identifiable {
    let value: Value
    let title: LocalizedStringKey
    let icon: String
    var id: Value { value }
}

/// Candela's flat bottom bar: icons with a short title, the current one in the accent.
struct CandelaTabBar<Value: Hashable>: View {
    let items: [BarItem<Value>]
    @Binding var selection: Value

    var body: some View {
        VStack(spacing: 0) {
            Hairline()
            HStack(spacing: 0) {
                ForEach(items) { item in
                    Button { selection = item.value } label: {
                        VStack(spacing: 3) {
                            Image(systemName: item.icon)
                                .font(.system(size: 20, weight: .regular))
                                .frame(height: 24)
                            Text(item.title).font(.system(size: 11, weight: .medium))
                        }
                        .foregroundStyle(selection == item.value ? Color.Candela.accent : Color.Candela.textSecondary)
                        .frame(maxWidth: .infinity, minHeight: 50)
                        .contentShape(Rectangle())
                    }
                    .buttonStyle(.plain)
                    .accessibilityAddTraits(selection == item.value ? .isSelected : [])
                }
            }
        }
        .background(Color.Candela.bgToolbar.ignoresSafeArea(edges: .bottom))
    }
}

/// Tabs inside a screen: titles in a row, the current one underlined in the accent.
struct CandelaSegments<Value: Hashable>: View {
    let items: [(value: Value, title: String)]
    @Binding var selection: Value

    var body: some View {
        HStack(spacing: 20) {
            ForEach(items, id: \.value) { item in
                Button { selection = item.value } label: {
                    Text(item.title)
                        .font(.subheadline.weight(selection == item.value ? .semibold : .regular))
                        .foregroundStyle(selection == item.value ? Color.Candela.textPrimary : Color.Candela.textSecondary)
                        .padding(.vertical, 10)
                        .overlay(alignment: .bottom) {
                            Rectangle()
                                .fill(selection == item.value ? Color.Candela.accent : .clear)
                                .frame(height: 2)
                        }
                        .contentShape(Rectangle())
                }
                .buttonStyle(.plain)
                .accessibilityAddTraits(selection == item.value ? .isSelected : [])
            }
            Spacer()
        }
        .padding(.horizontal, 16)
        .overlay(alignment: .bottom) { Hairline() }
    }
}
