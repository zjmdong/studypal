#if DEBUG
import SwiftUI

/// Films the sidebar as it opens and closes, and checks that everything only slides.
extension Tour {
    static func sidebar(_ folder: URL) async throws {
        let library = AppModel.shared.library
        library.current.messages = [
            ChatMessage(body: ["role": "user", "text": "第 57 页第 2 题", "attachments": []]),
            ChatMessage(body: ["role": "assistant", "text": .string(sample), "timing": [:]]),
        ]
        library.current.title = "纸上学习"
        library.save()
        guard let window = NSApp.windows.first(where: { $0.isVisible && $0.canBecomeMain }) else { throw Unexpected(what: "no window") }
        for place in [nil, Place.files] {
            library.board = place
            for width in [760.0, 1000, 1300] {
                window.setFrame(NSRect(x: 60, y: 80, width: width, height: 640), display: true)
                await pause(0.6)
                for turn in ["close", "open"] {
                    let name = "\(place == nil ? "chat" : "files")-\(Int(width))-\(turn)"
                    let spots = try await film(window, folder.appendingPathComponent(name))
                    let buttons = place == nil ? 2 : 3
                    let steady = spots.allSatisfy { $0.pane == Int(width) && $0.buttons.count == buttons }
                    // The toolbar itself goes 4 points too far for a frame where the buttons come to rest.
                    let sliding = zip(spots, spots.dropFirst()).allSatisfy { a, b in
                        steady && zip(a.buttons, b.buttons).allSatisfy { turn == "open" ? $1 >= $0 - 4 : $1 <= $0 + 4 }
                    }
                    if place == nil { print("text", spots.filter { $0.time < 0.45 }.map { "\($0.text)/\($0.height)/\($0.hidden)" }.joined(separator: " ")) }
                    let hidden = spots.map(\.hidden).max() ?? 0
                    if !sliding { spots.forEach { print($0) } }
                    let gaps = zip(spots, spots.dropFirst()).filter { $0.0.time < 0.4 }.map { Int((($0.1.time - $0.0.time) * 1000).rounded()) }
                    print("frames", name, "first", Int(spots[0].time * 1000), "ms, then", gaps)
                    try check(spots.count > 15 && sliding, "\(name): the buttons are always there and only slide, \(spots.count) frames")
                    try check(place != nil || hidden <= 1, "\(name): the newest text stays in view")
                }
            }
        }
    }
    struct Spots { let time: Double, sidebar: Int, pane: Int, title: Int, buttons: [Int], text: Int, height: Int, hidden: Int }
    /// Where things are on screen in every frame.
    static func film(_ window: NSWindow, _ out: URL) async throws -> [Spots] {
        let split = try find(NSSplitView.self)
        guard let controller = split.delegate as? NSSplitViewController, let frame = window.contentView?.superview else { throw Unexpected(what: "no sidebar") }
        var pictures: [CGImage] = [], spots: [Spots] = [], start = CACurrentMediaTime()
        func all(_ name: String, _ view: NSView) -> [NSView] { "\(type(of: view))" == name ? [view] : view.subviews.flatMap { all(name, $0) } }
        func left(_ view: NSView) -> Int {
            guard let layer = view.layer?.presentation(), let root = frame.layer?.presentation() else { return -1 }
            return Int(layer.convert(layer.bounds, to: root).minX.rounded())
        }
        let scroll = all("HostingScrollView", split.arrangedSubviews[1]).first as? NSScrollView
        let photograph = dlsym(UnsafeMutableRawPointer(bitPattern: -2), "CGWindowListCreateImage")
        typealias Photograph = @convention(c) (CGRect, UInt32, UInt32, UInt32) -> Unmanaged<CGImage>?
        let timer = Timer(timeInterval: 1 / 60, repeats: true) { _ in
            MainActor.assumeIsolated {
                let panes = split.arrangedSubviews.map { Int(($0.layer?.presentation()?.frame ?? $0.frame).width.rounded()) }
                spots.append(Spots(time: CACurrentMediaTime() - start, sidebar: panes[0], pane: panes[1], title: all("NSToolbarTitleView", frame).first.map(left) ?? -1,
                                   buttons: all("NSToolbarPlatterView", frame).filter { !$0.isHidden }.map(left).sorted(),
                                   text: Int(scroll?.contentView.bounds.minY ?? 0), height: Int(scroll?.documentView?.frame.height ?? 0),
                                   hidden: scroll.map { Int(($0.documentView?.frame.height ?? 0) + $0.contentView.contentInsets.bottom - $0.contentView.bounds.maxY) } ?? 0))
                if let photograph, let image = unsafeBitCast(photograph, to: Photograph.self)(.null, 8, UInt32(window.windowNumber), 1 | 16)?.takeRetainedValue() { pictures.append(image) }
            }
        }
        RunLoop.main.add(timer, forMode: .common)
        start = CACurrentMediaTime()
        controller.toggleSidebar(nil)
        await pause(0.6)
        timer.invalidate()
        try? FileManager.default.createDirectory(at: out, withIntermediateDirectories: true)
        for (i, image) in pictures.enumerated() where spots[i].time < 0.4 {
            try? NSBitmapImageRep(cgImage: image).representation(using: .png, properties: [:])?.write(to: out.appendingPathComponent(String(format: "%02d.png", i)))
        }
        return spots
    }
}
#endif
