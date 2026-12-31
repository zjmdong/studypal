import SwiftUI

extension NSColor {
    private static func pair(_ light: UInt32, _ dark: UInt32) -> NSColor {
        func rgb(_ v: UInt32) -> NSColor {
            NSColor(srgbRed: CGFloat(v >> 16 & 255) / 255, green: CGFloat(v >> 8 & 255) / 255, blue: CGFloat(v & 255) / 255, alpha: 1)
        }
        let (day, night) = (rgb(light), rgb(dark))
        return NSColor(name: nil) { $0.bestMatch(from: [.aqua, .darkAqua]) == .darkAqua ? night : day }
    }
    static let studyBackground = pair(0xFFFFFF, 0x171719)
    static let studySurface = pair(0xF5F6F7, 0x232325)
    static let studyBubble = pair(0xE9F0F8, 0x242932)
    static let studyTint = pair(0xECEEF0, 0x2C2C2F)
    static let studyDivider = pair(0xDEE0E3, 0x39393D)
    static let studyBrand = pair(0x155ED0, 0x85B9FF)
    static let studyPoint = pair(0xFF873D, 0xFF9957)
    /// Behind white text.
    static let studyFill = pair(0x155ED0, 0x2A6FDB)
    static let studyParts: [String: NSColor] = [
        "history": pair(0x257DE0, 0x338CED), "summary": pair(0xF47230, 0xE76624), "memory": pair(0x00B894, 0x00A888),
        "scene": pair(0xF2A600, 0xD28E05), "input": pair(0xEE7FAC, 0xE24D8B), "system": pair(0x008A17, 0x0AAC23), "tools": pair(0x6A4CE2, 0x9887EF),
    ]
}
extension Color {
    static let brandBlue = Color(nsColor: .studyBrand)
    static let brandFill = Color(nsColor: .studyFill)
}

extension NSFont {
    /// The brand font for Latin letters and digits. Chinese comes from the system in the matching weight.
    @MainActor static func brand(_ size: CGFloat, _ weight: Weight = .regular, digits: Bool = false) -> NSFont {
        let key = "\(size) \(weight.rawValue) \(digits)"
        if let font = made[key] { return font }
        let system = systemFont(ofSize: size, weight: weight)
        guard let face else { return system }
        // The axes "wght" and "opsz" of the variable font.
        let axes: [NSNumber: NSNumber] = [0x77676874: strengths[weight] ?? 400, 0x6F70737A: NSNumber(value: min(96, max(12, Double(size))))]
        // Named, because the language of the Mac may lead to the traditional forms.
        let chinese = NSFontDescriptor(fontAttributes: [.name: "PingFangSC-" + (weight.rawValue < NSFont.Weight.medium.rawValue ? "Regular" : weight == .medium ? "Medium" : "Semibold")])
        var look: [NSFontDescriptor.AttributeName: Any] = [.variation: axes, .cascadeList: [system.fontDescriptor, chinese]]
        if digits { look[.featureSettings] = [[NSFontDescriptor.FeatureKey.typeIdentifier: kNumberSpacingType, .selectorIdentifier: kMonospacedNumbersSelector]] }
        let font = NSFont(descriptor: face.addingAttributes(look), size: size) ?? system
        made[key] = font
        return font
    }
    @MainActor private static var made: [String: NSFont] = [:]
    private static let strengths: [Weight: NSNumber] = [.light: 300, .regular: 400, .medium: 500, .semibold: 600, .bold: 700]
    @MainActor private static let face: NSFontDescriptor? = Bundle.main.url(forResource: "BricolageGrotesque", withExtension: "woff2", subdirectory: "brand")
        .flatMap {
            // Without this the system finds no other weight of it and takes Helvetica.
            CTFontManagerRegisterFontsForURL($0 as CFURL, .process, nil)
            return (CTFontManagerCreateFontDescriptorsFromURL($0 as CFURL) as? [NSFontDescriptor])?.first
        }
}
extension Font {
    /// `fontWeight` has no effect on a font of our own, so the weight is given here.
    @MainActor static func brand(_ size: CGFloat, _ weight: NSFont.Weight = .regular) -> Font { Font(NSFont.brand(size, weight) as CTFont) }
    @MainActor static func brand(_ style: NSFont.TextStyle, _ weight: NSFont.Weight? = nil) -> Font {
        brand(NSFont.preferredFont(forTextStyle: style).pointSize, weight ?? (style == .headline ? .bold : .regular))
    }
}

/// The system's button with our font: its own styles replace a font that is set around the button.
private struct GlassButton: PrimitiveButtonStyle {
    let prominent: Bool
    func makeBody(configuration: Configuration) -> some View {
        let button = Button(role: configuration.role, action: configuration.trigger) { configuration.label.font(.brand(.body)) }
        if #available(macOS 26, *) {
            if prominent { button.buttonStyle(.glassProminent).tint(.brandFill) } else { button.buttonStyle(.glass) }
        } else {
            if prominent { button.buttonStyle(.borderedProminent).tint(.brandFill) } else { button.buttonStyle(.bordered) }
        }
    }
}

/// Pictures that come with the app.
enum Brand {
    static func image(_ name: String) -> NSImage {
        Bundle.main.resourceURL.flatMap { NSImage(contentsOf: $0.appendingPathComponent("brand/" + name)) } ?? NSImage()
    }
    static let mark = image("mark.svg")
    static let loop = image("ink-loop.webp")
}

/// Liquid Glass where macOS has it (26 and later), the older translucent materials before that.
extension View {
    func glass<S: InsettableShape>(in shape: S, interactive: Bool = false) -> some View { modifier(GlassLook(shape: shape, interactive: interactive)) }
    func glass(cornerRadius: CGFloat) -> some View { glass(in: RoundedRectangle(cornerRadius: cornerRadius, style: .continuous)) }

    /// `prominent` is for the one main action of a view.
    @ViewBuilder func glassButton(prominent: Bool = false) -> some View {
        let button = buttonStyle(GlassButton(prominent: prominent))
        if #available(macOS 26, *) { button.buttonBorderShape(.capsule) } else { button }
    }
    @ViewBuilder func circular() -> some View {
        if #available(macOS 14, *) { buttonBorderShape(.circle) } else { self }
    }
    /// Content softens below the toolbar.
    @ViewBuilder func softEdges() -> some View {
        if #available(macOS 26, *) { scrollEdgeEffectStyle(.soft, for: .top) } else { self }
    }
    /// Controls that float above scrolling content. It softens as it passes below them, or with
    /// `over` it stays as it is and shows through their glass as much as the system setting allows.
    @ViewBuilder func floatingBar<Bar: View>(over: Bool = false, @ViewBuilder _ bar: () -> Bar) -> some View {
        if #available(macOS 26, *) {
            if over {
                scrollEdgeEffectHidden(true, for: .bottom).safeAreaInset(edge: .bottom, spacing: 0, content: bar)
            } else {
                scrollEdgeEffectStyle(.soft, for: .all).safeAreaBar(edge: .bottom, spacing: 0, content: bar)
            }
        } else {
            safeAreaInset(edge: .bottom, spacing: 0) { bar().background(.bar) }
        }
    }
}
/// How clear the glass is, is up to the person: System Settings › Appearance › Liquid Glass. The system
/// applies that by itself, so nothing opaque may lie behind the glass.
private struct GlassLook<S: InsettableShape>: ViewModifier {
    let shape: S, interactive: Bool
    @Environment(\.colorScheme) private var scheme
    func body(content: Content) -> some View {
        if #available(macOS 26, *) {
            content.glassEffect(glass, in: shape)
                .background { if scheme == .light { edge } }
                .overlay { if scheme == .light { shape.strokeBorder(.black.opacity(interactive ? 0.14 : 0.1), lineWidth: 1).allowsHitTesting(false) } }
        } else {
            content.background(.regularMaterial, in: shape).overlay(shape.strokeBorder(Color(nsColor: .studyDivider)))
        }
    }
    /// Regular glass turns frosted by itself once it is taller than about 80 points, also at the clearest setting.
    /// That is wanted for the field: what passes below does not mix with the text in it.
    /// On white paper a button needs a little grey of its own.
    @available(macOS 26, *) private var glass: Glass {
        guard interactive else { return .regular }
        return Glass.regular.tint(scheme == .light ? .black.opacity(0.06) : nil).interactive()
    }
    /// A shadow around the glass, but none under it.
    private var edge: some View {
        shape.fill(.black).shadow(color: .black.opacity(interactive ? 0.28 : 0.2), radius: interactive ? 2.5 : 7, y: interactive ? 1 : 2)
            .overlay { shape.fill(.black).blendMode(.destinationOut) }
            .compositingGroup()
            .allowsHitTesting(false)
    }
}
/// The three dots that open the actions of a row.
struct MoreMenu<Items: View>: View {
    let label: String
    @ViewBuilder let items: () -> Items
    var body: some View {
        Menu(content: items) { Image("more").foregroundStyle(Color.primary.opacity(0.85)).frame(width: 22, height: 18).contentShape(Rectangle()) }
            .menuStyle(.button).buttonStyle(.plain).menuIndicator(.hidden).fixedSize()
            .help(label).accessibilityLabel(label)
    }
}
/// A line of a panel that opens from a button.
struct PanelRow<Label: View>: View {
    let action: () -> Void
    @ViewBuilder let label: () -> Label
    @State private var hovering = false
    @Environment(\.isEnabled) private var enabled
    var body: some View {
        Button(action: action) {
            label().frame(maxWidth: .infinity, alignment: .leading).padding(.horizontal, 10).padding(.vertical, 7)
                .background(hovering && enabled ? Color.primary.opacity(0.09) : .clear, in: RoundedRectangle(cornerRadius: 9, style: .continuous))
                .contentShape(Rectangle())
        }
        .buttonStyle(.plain)
        .opacity(enabled ? 1 : 0.45)
        .onHover { hovering = $0 }
    }
}
/// Glass shapes near each other blend, and are drawn together.
struct GlassGroup<Content: View>: View {
    var spacing: CGFloat = 8
    @ViewBuilder let content: () -> Content
    var body: some View {
        if #available(macOS 26, *) { GlassEffectContainer(spacing: spacing, content: content) } else { content() }
    }
}

/// Lets the app quit while this dialog is open. macOS refuses that by default.
struct QuitsWhileOpen: NSViewRepresentable {
    final class Probe: NSView {
        override func viewDidMoveToWindow() {
            super.viewDidMoveToWindow()
            window?.preventsApplicationTerminationWhenModal = false
        }
    }
    func makeNSView(context: Context) -> Probe { Probe() }
    func updateNSView(_ view: Probe, context: Context) {}
}

/// The body of a small dialog: a title, what it asks, and buttons at the end.
struct DialogBox<Content: View, Buttons: View>: View {
    let title: String
    var width: CGFloat = 380
    @ViewBuilder let content: () -> Content
    @ViewBuilder let buttons: () -> Buttons
    var body: some View {
        VStack(alignment: .leading, spacing: 14) {
            Text(title).font(.brand(.title3, .semibold))
            content()
            GlassGroup { HStack(spacing: 8) { buttons() } }.controlSize(.large).padding(.top, 4)
        }
        .padding(22)
        .frame(width: width)
        .background(QuitsWhileOpen())
    }
}
