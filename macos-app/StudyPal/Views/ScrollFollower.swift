import SwiftUI

/// Keeps the newest message in view until the person scrolls up to read something earlier.
@MainActor final class ScrollFollower: ObservableObject {
    private weak var scroll: NSScrollView?
    private var following = true
    private var moving = false
    private var slid = Date.distantPast
    private var observers: [NSObjectProtocol] = []

    func attach(_ view: NSView) {
        guard let scroll = view.enclosingScrollView, scroll !== self.scroll, let document = scroll.documentView else { return }
        self.scroll = scroll
        observers.forEach(NotificationCenter.default.removeObserver)
        scroll.contentView.postsBoundsChangedNotifications = true
        scroll.contentView.postsFrameChangedNotifications = true
        document.postsFrameChangedNotifications = true
        let center = NotificationCenter.default
        observers = [
            center.addObserver(forName: NSView.boundsDidChangeNotification, object: scroll.contentView, queue: nil) { [weak self] _ in
                MainActor.assumeIsolated { self?.scrolled() }
            },
            // Formulas, tables and a growing answer change the height after it is drawn.
            center.addObserver(forName: NSView.frameDidChangeNotification, object: document, queue: nil) { [weak self] _ in
                MainActor.assumeIsolated { self?.settle() }
            },
            center.addObserver(forName: NSView.frameDidChangeNotification, object: scroll.contentView, queue: nil) { [weak self] _ in
                MainActor.assumeIsolated { self?.settle() }
            },
            center.addObserver(forName: NSSplitView.didResizeSubviewsNotification, object: nil, queue: nil) { [weak self] _ in
                MainActor.assumeIsolated { self?.slid = Date() }
            },
        ]
        settle()
    }
    func follow() {
        following = true
        settle()
    }
    /// Something earlier was opened to be read, so it stays where it is.
    func pause() { following = false }
    private var distance: CGFloat {
        guard let scroll, let document = scroll.documentView else { return 0 }
        // The composer floats over the end of the content.
        return document.frame.height + scroll.contentView.contentInsets.bottom - scroll.contentView.bounds.maxY
    }
    private func scrolled() {
        // Only the person's own scrolling changes whether the end is followed.
        if !moving, let type = NSApp.currentEvent?.type, [.scrollWheel, .leftMouseDragged, .leftMouseDown, .keyDown].contains(type) {
            following = distance < 40
        } else if !moving, slid.timeIntervalSinceNow > -0.5 {
            // When the sidebar has slid, SwiftUI moves the text a little up by itself.
            settle()
        }
    }
    private func settle() {
        guard following, let scroll, distance > 0.5 else { return }
        moving = true
        scroll.contentView.scroll(to: NSPoint(x: 0, y: scroll.contentView.bounds.minY + distance))
        scroll.reflectScrolledClipView(scroll.contentView)
        moving = false
    }
}

struct FollowerProbe: NSViewRepresentable {
    let follower: ScrollFollower
    final class Probe: NSView {
        var found: (NSView) -> Void = { _ in }
        override func viewDidMoveToWindow() {
            super.viewDidMoveToWindow()
            if window != nil { DispatchQueue.main.async { [weak self] in _ = self.map { $0.found($0) } } }
        }
    }
    func makeNSView(context: Context) -> Probe {
        let probe = Probe()
        probe.found = { [weak follower] view in follower?.attach(view) }
        return probe
    }
    func updateNSView(_ view: Probe, context: Context) {}
}
