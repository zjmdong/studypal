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
    static let studyComposer = pair(0xF5F6F7, 0x121419)
}
extension Color {
    static let brandBlue = Color(nsColor: .studyBrand)
}

/// Pictures that come with the app.
enum Brand {
    static func image(_ name: String) -> NSImage {
        Bundle.main.resourceURL.flatMap { NSImage(contentsOf: $0.appendingPathComponent("brand/" + name)) } ?? NSImage()
    }
    static let mark = image("mark.svg")
    static let loop = image("ink-loop.webp")
}

extension View {
    /// Liquid Glass where macOS has it, a translucent material before that.
    @ViewBuilder func glass(cornerRadius: CGFloat) -> some View {
        let shape = RoundedRectangle(cornerRadius: cornerRadius, style: .continuous)
        if #available(macOS 26, *) {
            glassEffect(.regular, in: shape)
        } else {
            background(.regularMaterial, in: shape).overlay(shape.strokeBorder(Color(nsColor: .studyDivider)))
        }
    }
}
