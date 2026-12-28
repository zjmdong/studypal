import SwiftUI

/// Light that travels around the composer: a long blue tail, an ice-blue crest, and the orange
/// accent from the dot of the StudyPal mark. The system animates it without work in this process.
struct EdgeLight: NSViewRepresentable {
    let radius: CGFloat
    var quick = false
    var still = false
    /// How far the light reaches outside the composer.
    static let reach: CGFloat = 30

    func makeNSView(context: Context) -> LightView { LightView(radius) }
    func updateNSView(_ view: LightView, context: Context) { view.set(quick: quick, still: still) }

    final class LightView: NSView {
        private let radius: CGFloat
        private let holder = CALayer(), light = CAGradientLayer(), glow = CALayer()
        private var quick = false, still = false
        private var drawn = CGSize.zero

        init(_ radius: CGFloat) {
            self.radius = radius
            super.init(frame: .zero)
            wantsLayer = true
            light.type = .conic
            light.startPoint = CGPoint(x: 0.5, y: 0.5)
            light.endPoint = CGPoint(x: 0.5, y: 0)
            let stops = (0...64).map { Self.colour(Double($0) / 64) }
            light.colors = stops
            holder.addSublayer(light)
            holder.mask = glow
            layer?.addSublayer(holder)
        }
        required init?(coder: NSCoder) { nil }
        override func hitTest(_ point: NSPoint) -> NSView? { nil }
        override var isFlipped: Bool { true }

        private static func colour(_ u: Double) -> CGColor {
            func lobe(_ centre: Double, _ width: Double) -> Double {
                let d = (u - centre + 1.5).truncatingRemainder(dividingBy: 1) - 0.5
                return exp(-0.5 * (d / width) * (d / width))
            }
            let tail = lobe(0.79, 0.18), crest = lobe(0.975, 0.082), ember = lobe(0.16, 0.055), tip = lobe(0.15, 0.019)
            let parts: [(Double, [Double])] = [(0.19 + 0.76 * tail, [57, 139, 255]), (0.82 * crest, [116, 216, 255]),
                                               (0.93 * ember, [255, 135, 61]), (0.34 * tip, [255, 194, 119])]
            let total = parts.reduce(0) { $0 + $1.0 }
            let rgb = (0..<3).map { c in CGFloat(parts.reduce(0) { $0 + $1.0 * $1.1[c] } / total / 255) }
            return CGColor(srgbRed: rgb[0], green: rgb[1], blue: rgb[2], alpha: CGFloat(min(1, 0.095 + 0.47 * tail + 0.52 * crest + 0.63 * ember)))
        }
        override func layout() {
            super.layout()
            guard bounds.size != drawn, bounds.width > 2 * EdgeLight.reach, bounds.height > 2 * EdgeLight.reach else { return }
            drawn = bounds.size
            CATransaction.begin()
            CATransaction.setDisableActions(true)
            holder.frame = bounds
            glow.frame = holder.bounds
            glow.contents = ring()
            let side = hypot(bounds.width, bounds.height)
            light.bounds = CGRect(x: 0, y: 0, width: side, height: side)
            light.position = CGPoint(x: bounds.midX, y: bounds.midY)
            CATransaction.commit()
            animate()
        }
        /// The soft outline that lets the light through.
        private func ring() -> CGImage? {
            let scale: CGFloat = 2, reach = EdgeLight.reach
            guard let page = CGContext(data: nil, width: Int(bounds.width * scale), height: Int(bounds.height * scale), bitsPerComponent: 8, bytesPerRow: 0,
                                       space: CGColorSpace(name: CGColorSpace.sRGB)!, bitmapInfo: CGImageAlphaInfo.premultipliedLast.rawValue) else { return nil }
            page.scaleBy(x: scale, y: scale)
            page.setBlendMode(.plusLighter)
            let box = bounds.insetBy(dx: reach, dy: reach), corner = min(radius, box.height / 2)
            func strength(_ d: Double) -> Double { 0.28 * exp(-0.5 * pow(d / 1.05, 2)) + 0.41 * exp(-0.5 * pow(d / 3.1, 2)) + 0.3 * exp(-0.5 * pow(d / 9.3, 2)) }
            var distances = [0.5, 1, 1.5, 2, 2.5, 3]
            distances += stride(from: 4.0, through: Double(reach) - 1, by: 1)
            for (i, d) in distances.enumerated() {
                let next = i + 1 < distances.count ? strength(distances[i + 1]) : 0
                page.addPath(CGPath(roundedRect: box, cornerWidth: corner, cornerHeight: corner, transform: nil))
                page.setLineWidth(2 * d)
                page.setStrokeColor(CGColor(srgbRed: 1, green: 1, blue: 1, alpha: strength(d) - next))
                page.strokePath()
            }
            return page.makeImage()
        }
        /// Angles that move the light along the outline at an even pace, although it is much wider than high.
        private func turns() -> [Double] {
            let w = bounds.width - 2 * EdgeLight.reach, h = bounds.height - 2 * EdgeLight.reach, around = 2 * (w + h)
            var last = 0.0
            return (0...96).map { i in
                var s = around * Double(i) / 96
                let x: Double, y: Double
                if s <= w { (x, y) = (s - w / 2, -h / 2) } else if s <= w + h { s -= w; (x, y) = (w / 2, s - h / 2) }
                else if s <= 2 * w + h { s -= w + h; (x, y) = (w / 2 - s, h / 2) } else { s -= 2 * w + h; (x, y) = (-w / 2, h / 2 - s) }
                var angle = atan2(x, -y)
                while angle < last - 1e-9 { angle += 2 * .pi }
                if i == 0 { angle = atan2(x, -y) }
                last = angle
                return angle
            }
        }
        private func animate() {
            guard drawn != .zero else { return }
            light.removeAnimation(forKey: "travel")
            let turns = turns()
            if still {
                light.setValue(turns[8], forKeyPath: "transform.rotation.z")
                return
            }
            let travel = CAKeyframeAnimation(keyPath: "transform.rotation.z")
            travel.values = turns
            travel.calculationMode = .linear
            travel.duration = 7.4
            travel.repeatCount = .infinity
            travel.isRemovedOnCompletion = false
            light.add(travel, forKey: "travel")
        }
        func set(quick: Bool, still: Bool) {
            if quick != self.quick {
                self.quick = quick
                // Changes pace without a jump.
                let now = light.convertTime(CACurrentMediaTime(), from: nil)
                light.speed = quick ? Float(7.4 / 4.9) : 1
                light.timeOffset = now
                light.beginTime = holder.convertTime(CACurrentMediaTime(), from: nil)
            }
            if still != self.still {
                self.still = still
                animate()
            }
        }
    }
}
