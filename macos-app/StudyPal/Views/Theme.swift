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
    @ViewBuilder func glass<S: InsettableShape>(in shape: S, interactive: Bool = false) -> some View {
        if #available(macOS 26, *) {
            glassEffect(interactive ? .regular.interactive() : .regular, in: shape)
        } else {
            background(.regularMaterial, in: shape).overlay(shape.strokeBorder(Color(nsColor: .studyDivider)))
        }
    }
    func glass(cornerRadius: CGFloat) -> some View { glass(in: RoundedRectangle(cornerRadius: cornerRadius, style: .continuous)) }

    /// `prominent` is for the one main action of a view.
    @ViewBuilder func glassButton(prominent: Bool = false) -> some View {
        if #available(macOS 26, *) {
            if prominent { buttonStyle(.glassProminent).buttonBorderShape(.capsule).tint(.brandFill) } else { buttonStyle(.glass).buttonBorderShape(.capsule) }
        } else {
            if prominent { buttonStyle(.borderedProminent).tint(.brandFill) } else { buttonStyle(.bordered) }
        }
    }
    @ViewBuilder func circular() -> some View {
        if #available(macOS 14, *) { buttonBorderShape(.circle) } else { self }
    }
    /// Controls that float above scrolling content, which softens as it passes below them.
    @ViewBuilder func floatingBar<Bar: View>(@ViewBuilder _ bar: () -> Bar) -> some View {
        if #available(macOS 26, *) {
            scrollEdgeEffectStyle(.soft, for: .all).safeAreaBar(edge: .bottom, spacing: 0, content: bar)
        } else {
            safeAreaInset(edge: .bottom, spacing: 0) { bar().background(.bar) }
        }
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
            Text(title).font(.title3.weight(.semibold))
            content()
            GlassGroup { HStack(spacing: 8) { buttons() } }.controlSize(.large).padding(.top, 4)
        }
        .padding(22)
        .frame(width: width)
        .background(QuitsWhileOpen())
    }
}
