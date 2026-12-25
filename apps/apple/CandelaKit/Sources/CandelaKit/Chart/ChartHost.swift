import SwiftUI
import QuartzCore
import CandelaCore

#if os(iOS)
import UIKit

/// The chart drawn into a `CAMetalLayer`. Touches go to the core as pointers,
/// so pan, pinch, long-press crosshair and drawing work as on every platform.
public final class ChartHostView: UIView {
    public override class var layerClass: AnyClass { CAMetalLayer.self }

    weak var model: ChartModel?
    private var chart: ChartView?
    private var link: CADisplayLink?
    private var touchIDs: [ObjectIdentifier: UInt64] = [:]
    private var nextID: UInt64 = 1

    public override init(frame: CGRect) {
        super.init(frame: frame)
        isMultipleTouchEnabled = true
        backgroundColor = .clear
        isAccessibilityElement = true
        accessibilityLabel = String(localized: "Chart")
        registerForTraitChanges([UITraitUserInterfaceStyle.self]) { (view: ChartHostView, _) in
            view.chart?.setDark(dark: view.traitCollection.userInterfaceStyle == .dark)
        }
    }

    public required init?(coder: NSCoder) { fatalError("not used") }

    public override func didMoveToWindow() {
        super.didMoveToWindow()
        if window == nil {
            link?.invalidate()
            link = nil
        } else if link == nil {
            let link = CADisplayLink(target: self, selector: #selector(step))
            link.preferredFrameRateRange = CAFrameRateRange(minimum: 30, maximum: 120, preferred: 120)
            link.add(to: .main, forMode: .common)
            self.link = link
        }
        setNeedsLayout()
    }

    public override func layoutSubviews() {
        super.layoutSubviews()
        guard window != nil, bounds.width > 0, bounds.height > 0 else { return }
        let scale = window?.screen.scale ?? traitCollection.displayScale
        (layer as? CAMetalLayer)?.contentsScale = scale
        if let chart {
            chart.resize(width: bounds.width, height: bounds.height, scale: scale)
            return
        }
        do {
            let address = UInt64(UInt(bitPattern: Unmanaged.passUnretained(layer).toOpaque()))
            let chart = try ChartView.newMetal(metalLayer: address, width: bounds.width, height: bounds.height,
                                               scale: scale, dark: traitCollection.userInterfaceStyle == .dark)
            self.chart = chart
            model?.attach(chart)
        } catch {
            model?.fail(errorText(error))
        }
    }

    @objc private func step(_ link: CADisplayLink) {
        guard let chart else { return }
        _ = chart.frame(nowMs: CACurrentMediaTime() * 1000)
        model?.afterFrame()
    }

    private func id(for touch: UITouch, begin: Bool = false) -> UInt64 {
        let key = ObjectIdentifier(touch)
        if begin || touchIDs[key] == nil {
            touchIDs[key] = nextID
            nextID += 1
        }
        return touchIDs[key]!
    }

    private func source(_ touch: UITouch) -> PointerSource {
        switch touch.type {
        case .pencil: .pen
        case .indirectPointer: .mouse
        default: .touch
        }
    }

    public override func touchesBegan(_ touches: Set<UITouch>, with event: UIEvent?) {
        for t in touches {
            let p = t.location(in: self)
            chart?.pointerDown(id: id(for: t, begin: true), source: source(t), x: p.x, y: p.y,
                               timeMs: t.timestamp * 1000, mods: mods(event))
        }
    }

    public override func touchesMoved(_ touches: Set<UITouch>, with event: UIEvent?) {
        for t in touches {
            let p = t.location(in: self)
            chart?.pointerMove(id: id(for: t), source: source(t), x: p.x, y: p.y,
                               timeMs: t.timestamp * 1000, mods: mods(event))
        }
    }

    public override func touchesEnded(_ touches: Set<UITouch>, with event: UIEvent?) {
        for t in touches {
            let p = t.location(in: self)
            chart?.pointerUp(id: id(for: t), source: source(t), x: p.x, y: p.y,
                             timeMs: t.timestamp * 1000, mods: mods(event))
            touchIDs[ObjectIdentifier(t)] = nil
        }
    }

    public override func touchesCancelled(_ touches: Set<UITouch>, with event: UIEvent?) {
        for t in touches {
            chart?.pointerCancel(id: id(for: t))
            touchIDs[ObjectIdentifier(t)] = nil
        }
    }

    private func mods(_ event: UIEvent?) -> KeyMods {
        let flags = event?.modifierFlags ?? []
        return KeyMods(shift: flags.contains(.shift), ctrl: flags.contains(.control),
                       alt: flags.contains(.alternate), meta: flags.contains(.command))
    }
}

/// SwiftUI wrapper of the chart.
public struct ChartSurfaceView: UIViewRepresentable {
    let model: ChartModel
    public init(model: ChartModel) { self.model = model }

    public func makeUIView(context: Context) -> ChartHostView {
        let view = ChartHostView(frame: .zero)
        view.model = model
        return view
    }

    public func updateUIView(_ view: ChartHostView, context: Context) {
        view.model = model
    }
}

#elseif os(macOS)
import AppKit

/// The chart drawn into a `CAMetalLayer`, with mouse, trackpad and keyboard.
public final class ChartHostView: NSView {
    weak var model: ChartModel?
    private var chart: ChartView?
    private var link: CADisplayLink?
    private var tracking: NSTrackingArea?

    public override init(frame: NSRect) {
        super.init(frame: frame)
        wantsLayer = true
        layerContentsRedrawPolicy = .never
        setAccessibilityLabel(String(localized: "Chart"))
        setAccessibilityRole(.image)
    }

    public required init?(coder: NSCoder) { fatalError("not used") }

    public override func makeBackingLayer() -> CALayer { CAMetalLayer() }
    public override var acceptsFirstResponder: Bool { true }
    public override var isFlipped: Bool { true }

    public override func viewDidMoveToWindow() {
        super.viewDidMoveToWindow()
        if window == nil {
            link?.invalidate()
            link = nil
        } else if link == nil {
            let link = displayLink(target: self, selector: #selector(step))
            link.add(to: .main, forMode: .common)
            self.link = link
        }
        needsLayout = true
    }

    public override func viewDidChangeEffectiveAppearance() {
        super.viewDidChangeEffectiveAppearance()
        chart?.setDark(dark: isDark)
    }

    private var isDark: Bool {
        effectiveAppearance.bestMatch(from: [.darkAqua, .aqua]) == .darkAqua
    }

    public override func layout() {
        super.layout()
        guard window != nil, bounds.width > 0, bounds.height > 0 else { return }
        let scale = window?.backingScaleFactor ?? 2
        layer?.contentsScale = scale
        if let chart {
            chart.resize(width: bounds.width, height: bounds.height, scale: scale)
            return
        }
        guard let layer else { return }
        do {
            let address = UInt64(UInt(bitPattern: Unmanaged.passUnretained(layer).toOpaque()))
            let chart = try ChartView.newMetal(metalLayer: address, width: bounds.width, height: bounds.height,
                                               scale: scale, dark: isDark)
            self.chart = chart
            model?.attach(chart)
        } catch {
            model?.fail(errorText(error))
        }
    }

    public override func viewDidChangeBackingProperties() {
        super.viewDidChangeBackingProperties()
        needsLayout = true
    }

    public override func updateTrackingAreas() {
        super.updateTrackingAreas()
        if let tracking { removeTrackingArea(tracking) }
        let area = NSTrackingArea(rect: bounds, options: [.mouseMoved, .mouseEnteredAndExited, .activeInKeyWindow, .inVisibleRect],
                                  owner: self, userInfo: nil)
        addTrackingArea(area)
        tracking = area
    }

    @objc private func step(_ link: CADisplayLink) {
        guard let chart else { return }
        _ = chart.frame(nowMs: CACurrentMediaTime() * 1000)
        model?.afterFrame()
    }

    private func point(_ e: NSEvent) -> CGPoint { convert(e.locationInWindow, from: nil) }
    private func time(_ e: NSEvent) -> Double { e.timestamp * 1000 }
    private func mods(_ e: NSEvent) -> KeyMods {
        let f = e.modifierFlags
        return KeyMods(shift: f.contains(.shift), ctrl: f.contains(.control), alt: f.contains(.option), meta: f.contains(.command))
    }

    public override func mouseDown(with e: NSEvent) {
        window?.makeFirstResponder(self)
        let p = point(e)
        chart?.pointerDown(id: 1, source: .mouse, x: p.x, y: p.y, timeMs: time(e), mods: mods(e))
    }
    public override func mouseDragged(with e: NSEvent) {
        let p = point(e)
        chart?.pointerMove(id: 1, source: .mouse, x: p.x, y: p.y, timeMs: time(e), mods: mods(e))
    }
    public override func mouseUp(with e: NSEvent) {
        let p = point(e)
        chart?.pointerUp(id: 1, source: .mouse, x: p.x, y: p.y, timeMs: time(e), mods: mods(e))
    }
    public override func mouseMoved(with e: NSEvent) {
        let p = point(e)
        chart?.pointerMove(id: 1, source: .mouse, x: p.x, y: p.y, timeMs: time(e), mods: mods(e))
        NSCursor.forChart(chart?.cursorAt(x: p.x, y: p.y)).set()
    }
    public override func mouseExited(with e: NSEvent) {
        chart?.pointerLeave()
        NSCursor.arrow.set()
    }
    public override func rightMouseDown(with e: NSEvent) {
        let p = point(e)
        chart?.pointerDown(id: 2, source: .mouseSecondary, x: p.x, y: p.y, timeMs: time(e), mods: mods(e))
    }
    public override func rightMouseUp(with e: NSEvent) {
        let p = point(e)
        chart?.pointerUp(id: 2, source: .mouseSecondary, x: p.x, y: p.y, timeMs: time(e), mods: mods(e))
    }
    public override func scrollWheel(with e: NSEvent) {
        let p = point(e)
        let k: Double = e.hasPreciseScrollingDeltas ? 1 : 40
        chart?.wheel(x: p.x, y: p.y, dx: -e.scrollingDeltaX * k, dy: -e.scrollingDeltaY * k, mods: mods(e))
    }
    public override func magnify(with e: NSEvent) {
        let p = point(e)
        chart?.pinch(x: p.x, y: p.y, scale: 1 + e.magnification)
    }
    public override func keyDown(with e: NSEvent) {
        let name: String? = switch e.keyCode {
        case 123: "left"
        case 124: "right"
        case 126: "up"
        case 125: "down"
        case 53: "escape"
        case 117: "delete"
        case 51: "backspace"
        default: e.charactersIgnoringModifiers
        }
        if let name, chart?.key(key: name, mods: mods(e)) == true { return }
        super.keyDown(with: e)
    }
}

extension NSCursor {
    static func forChart(_ css: String?) -> NSCursor {
        switch css {
        case "pointer": .pointingHand
        case "crosshair": .crosshair
        case "move", "grab": .openHand
        case "grabbing": .closedHand
        case "ns-resize", "row-resize": .resizeUpDown
        case "ew-resize", "col-resize": .resizeLeftRight
        default: .arrow
        }
    }
}

/// SwiftUI wrapper of the chart.
public struct ChartSurfaceView: NSViewRepresentable {
    let model: ChartModel
    public init(model: ChartModel) { self.model = model }

    public func makeNSView(context: Context) -> ChartHostView {
        let view = ChartHostView(frame: .zero)
        view.model = model
        return view
    }

    public func updateNSView(_ view: ChartHostView, context: Context) {
        view.model = model
    }
}
#endif
