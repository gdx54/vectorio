import AppKit
import SwiftUI

extension DesignPoint {
    init(_ point: SIMD2<Float>) { self.init(x: Double(point.x), y: Double(point.y)) }
    var vector: SIMD2<Float> { SIMD2(Float(x), Float(y)) }
}

extension CGRect {
    init(between a: CGPoint, and b: CGPoint) {
        self.init(x: min(a.x, b.x), y: min(a.y, b.y), width: abs(a.x - b.x), height: abs(a.y - b.y))
    }

    var handles: [CGPoint] {
        [CGPoint(x: minX, y: minY), CGPoint(x: midX, y: minY), CGPoint(x: maxX, y: minY),
         CGPoint(x: maxX, y: midY), CGPoint(x: maxX, y: maxY), CGPoint(x: midX, y: maxY),
         CGPoint(x: minX, y: maxY), CGPoint(x: minX, y: midY)]
    }
    var pivot: CGPoint { CGPoint(x: midX, y: midY) }
    var rotationHandle: CGPoint { CGPoint(x: midX, y: minY - 22) }
}

@Observable @MainActor
final class DesignCanvasInteraction {
    enum Drag {
        case drawing, text, shape, select, translate, scale(CGPoint, CGPoint)
        case rotate(CGPoint), textResize(UInt64, CGPoint, CGPoint)
    }

    weak var model: AppModel?
    private(set) var drag: Drag?
    private(set) var start = CGPoint.zero
    private(set) var end = CGPoint.zero
    private(set) var drawing: [CGPoint] = []
    private var selectionOnDrag: UInt64?
    private var dragModifiers: NSEvent.ModifierFlags = []
    private var startedModifiers: NSEvent.ModifierFlags = []

    var rect: CGRect? {
        guard let model, let bounds = model.design?.bounds else { return nil }
        return CGRect(between: screen(bounds.min, camera: model.camera), and: screen(bounds.max, camera: model.camera))
    }

    func screen(_ point: DesignPoint, camera: CanvasCamera) -> CGPoint {
        let pos = point.vector * camera.scale + camera.origin
        return CGPoint(x: CGFloat(pos.x), y: CGFloat(pos.y))
    }

    private func mm(_ point: CGPoint, camera: CanvasCamera) -> DesignPoint {
        DesignPoint(camera.millimeters(at: SIMD2(Float(point.x), Float(point.y))))
    }

    func down(_ point: CGPoint, event: NSEvent) {
        guard let model, model.workspace == .design, let design = model.design else { return }
        start = point
        end = point
        startedModifiers = event.modifierFlags
        dragModifiers = event.modifierFlags
        selectionOnDrag = nil
        switch design.tool {
        case .draw:
            drag = .drawing
            drawing = [point]
        case .text: drag = .text
        case .shape: drag = .shape
        case .objects:
            drag = .select
            if let rect, design.hasUnlocked, let selected = design.properties {
                if near(point, rect.rotationHandle, slop: 7) {
                    drag = .rotate(rect.pivot)
                    return
                }
                if let i = rect.handles.firstIndex(where: { near(point, $0, slop: 7) }) {
                    let handle = rect.handles[i]
                    let opposite = rect.handles[(i + 4) % 8]
                    drag = design.selected.count == 1 && selected.textFrame
                        ? .textResize(selected.id, handle, rect.pivot)
                        : .scale(opposite, rect.pivot)
                    return
                }
                if rect.insetBy(dx: -4, dy: -4).contains(point),
                   event.modifierFlags.intersection([.shift, .command]).isEmpty {
                    drag = .translate
                    return
                }
            }
            if event.modifierFlags.intersection([.shift, .command]).isEmpty,
               let id = object(at: point), model.document?.layers.first(where: { $0.id == id })?.locked == false {
                selectionOnDrag = id
            }
        case .strokes:
            let touchesSelected = design.selectedStrokes.contains { stroke in
                zip(stroke.points, stroke.points.dropFirst()).contains { a, b in
                    distance(point, to: screen(a, camera: model.camera), screen(b, camera: model.camera)) < 6
                }
            }
            drag = touchesSelected && event.modifierFlags.intersection([.command, .shift]).isEmpty ? .translate : .select
        }
    }

    func moved(_ point: CGPoint, modifiers: NSEvent.ModifierFlags) {
        end = point
        dragModifiers = modifiers
        guard let drag else { return }
        if case .select = drag, let id = selectionOnDrag, !near(start, point, slop: 4) {
            model?.edit(.selectLayer(id: id, mode: .replace))
            selectionOnDrag = nil
            self.drag = .translate
        }
        if case .drawing = drag, let last = drawing.last, !near(last, point, slop: 1) {
            drawing.append(point)
        }
    }

    func up(_ point: CGPoint, event: NSEvent) {
        defer { cancel() }
        guard let drag, let model else { return }
        let camera = model.camera
        let first = mm(start, camera: camera)
        let last = mm(point, camera: camera)
        let click = near(start, point, slop: 4)
        switch drag {
        case .drawing:
            if !click || drawing.count > 2 {
                model.edit(.draw(points: (drawing + [point]).map { mm($0, camera: camera) }))
            }
        case .text: model.edit(.textBox(start: first, end: click ? nil : last))
        case .shape: model.edit(.createShape(index: model.shapeIndex, start: first, end: last))
        case .select:
            let mode = selectionMode(marquee: !click)
            if click { model.edit(.pick(point: last, tolerance: 6 / Double(camera.scale), mode: mode)) }
            else { model.edit(.marquee(start: first, end: last, mode: mode)) }
        case .translate where click:
            model.edit(.pick(point: last, tolerance: 6 / Double(camera.scale), mode: selectionMode(marquee: false)))
        case .translate:
            model.edit(.translate(delta: DesignPoint(x: last.x - first.x, y: last.y - first.y)))
        case .scale(let opposite, let center):
            let (anchor, factor) = scale(from: opposite, center: center, to: point, modifiers: event.modifierFlags)
            model.edit(.transform(anchor: mm(anchor, camera: camera), factor: Double(factor), angle: 0))
        case .rotate(let center):
            let angle = rotation(around: center, to: point, modifiers: event.modifierFlags)
            model.edit(.transform(anchor: mm(center, camera: camera), factor: 1, angle: Double(angle * 180 / .pi)))
        case .textResize(let id, let handle, let center):
            let delta = textResizeDelta(to: point, handle: handle, center: center, modifiers: event.modifierFlags)
            model.edit(.resizeText(id: id, anchor: mm(handle, camera: camera),
                                   delta: DesignPoint(x: Double(delta.x) / Double(camera.scale),
                                                      y: Double(delta.y) / Double(camera.scale)),
                                   centered: event.modifierFlags.contains(.option)))
        }
    }

    func updateModifiers(_ modifiers: NSEvent.ModifierFlags) {
        if drag != nil { dragModifiers = modifiers }
    }

    private func scale(from opposite: CGPoint, center: CGPoint, to point: CGPoint,
                       modifiers: NSEvent.ModifierFlags) -> (CGPoint, CGFloat) {
        let anchor = modifiers.contains(.option) ? center : opposite
        let a = hypot(start.x - anchor.x, start.y - anchor.y)
        let b = hypot(point.x - anchor.x, point.y - anchor.y)
        guard a > 0 else { return (anchor, 1) }
        let factor = modifiers.contains(.shift) ? max(0.1, (b / a * 10).rounded() / 10) : b / a
        if let oldScale = model?.design?.properties?.scale, oldScale > 0 {
            return (anchor, min(100 / oldScale, max(0.01 / oldScale, factor)))
        }
        return (anchor, factor)
    }

    private func rotation(around center: CGPoint, to point: CGPoint, modifiers: NSEvent.ModifierFlags) -> CGFloat {
        let angle = atan2(point.y - center.y, point.x - center.x) - atan2(start.y - center.y, start.x - center.x)
        let step = CGFloat.pi / 12
        return modifiers.contains(.shift) ? (angle / step).rounded() * step : angle
    }

    private func textResizeDelta(to point: CGPoint, handle: CGPoint, center: CGPoint,
                                 modifiers: NSEvent.ModifierFlags) -> CGPoint {
        let delta = CGPoint(x: point.x - start.x, y: point.y - start.y)
        guard modifiers.contains(.shift), let rect, rect.width > 0, rect.height > 0 else { return delta }
        let ratio = rect.width / rect.height
        let length = max(abs(delta.x), abs(delta.y) * ratio)
        let horizontal: CGFloat = handle.x < center.x ? -1 : 1
        let vertical: CGFloat = handle.y < center.y ? -1 : 1
        let direction = abs(delta.x) >= abs(delta.y) * ratio ? delta.x * horizontal : delta.y * vertical
        let sign: CGFloat = direction < 0 ? -1 : 1
        return CGPoint(x: length * horizontal * sign, y: length / ratio * vertical * sign)
    }

    var transformedOutline: Path? {
        guard let drag, let rect else { return nil }
        switch drag {
        case .translate:
            return Path(rect.offsetBy(dx: end.x - start.x, dy: end.y - start.y))
        case .scale(let opposite, let center):
            let (anchor, factor) = scale(from: opposite, center: center, to: end, modifiers: dragModifiers)
            return Path(rect).applying(around(anchor, by: .init(scaleX: factor, y: factor)))
        case .rotate(let center):
            let angle = rotation(around: center, to: end, modifiers: dragModifiers)
            return Path(rect).applying(around(center, by: .init(rotationAngle: angle)))
        case .textResize(_, let handle, let center):
            return textResizeOutline(handle: handle, center: center)
        default:
            return nil
        }
    }

    private func around(_ anchor: CGPoint, by transform: CGAffineTransform) -> CGAffineTransform {
        CGAffineTransform(translationX: -anchor.x, y: -anchor.y)
            .concatenating(transform)
            .concatenating(CGAffineTransform(translationX: anchor.x, y: anchor.y))
    }

    private func textResizeOutline(handle: CGPoint, center: CGPoint) -> Path? {
        guard let model, let properties = model.design?.properties else { return nil }
        func measure(_ key: String) -> Double? {
            guard case .number(let value)? = properties.text.first(where: { $0.key == key })?.value else { return nil }
            return value
        }
        guard let w = measure("wrap_mm"), let h = measure("frame_height_mm") else { return nil }
        let scale = CGFloat(model.camera.scale) * properties.scale
        guard scale > 0 else { return nil }
        let size = CGSize(width: w * scale, height: h * scale)
        let origin = screen(properties.position, camera: model.camera)
        let forward = CGAffineTransform(translationX: origin.x, y: origin.y)
            .rotated(by: properties.rotation * .pi / 180)
        let anchor = handle.applying(forward.inverted())
        let delta = textResizeDelta(to: end, handle: handle, center: center, modifiers: dragModifiers)
            .applying(CGAffineTransform(rotationAngle: -properties.rotation * .pi / 180))
        let centered = dragModifiers.contains(.option)
        let multiplier: CGFloat = centered ? 2 : 1
        func axis(_ size: CGFloat, _ anchor: CGFloat, _ delta: CGFloat) -> (origin: CGFloat, length: CGFloat) {
            let direction: CGFloat = anchor < size * 0.25 ? 1 : (anchor > size * 0.75 ? -1 : 0)
            let length = min(2000 * scale, max(8 * scale, size + direction * delta * multiplier))
            let origin = centered ? (size - length) / 2 : (direction < 0 ? size - length : 0)
            return (origin, length)
        }
        let x = axis(size.width, anchor.x, delta.x)
        let y = axis(size.height, anchor.y, delta.y)
        return Path(CGRect(x: x.origin, y: y.origin, width: x.length, height: y.length)).applying(forward)
    }

    func cursor(at point: CGPoint) -> NSCursor {
        if case .translate? = drag { return .closedHand }
        if case .rotate? = drag { return .crosshair }
        guard let design = model?.design else { return .arrow }
        switch design.tool {
        case .objects:
            guard let rect, design.hasUnlocked, design.properties != nil else { return .arrow }
            if near(point, rect.rotationHandle, slop: 7) { return .crosshair }
            if let index = rect.handles.firstIndex(where: { near(point, $0, slop: 7) }) {
                let positions: [NSCursor.FrameResizePosition] = [
                    .topLeft, .top, .topRight, .right, .bottomRight, .bottom, .bottomLeft, .left
                ]
                return .frameResize(position: positions[index], directions: .all)
            }
            return rect.contains(point) ? .openHand : .arrow
        case .text: return .iBeam
        case .strokes, .draw, .shape: return .crosshair
        }
    }

    func cancel() {
        drag = nil
        drawing = []
        selectionOnDrag = nil
    }

    func key(_ event: NSEvent) -> Bool {
        guard let model, model.workspace == .design else { return false }
        let modifiers = event.modifierFlags.intersection([.command, .control, .option, .shift])
        let key = event.charactersIgnoringModifiers?.lowercased()
        if modifiers.contains(.command), !modifiers.contains(.option) {
            switch key {
            case "c": model.copySelection(); return true
            case "x": model.copySelection(cut: true); return true
            case "v": model.pasteSelection(); return true
            case "a": model.edit(modifiers.contains(.shift) ? .clearSelection : .selectAll); return true
            default: return false
            }
        }
        if modifiers.isEmpty {
            switch key {
            case "v": model.edit(.tool(tool: .objects)); return true
            case "a": model.edit(.tool(tool: .strokes)); return true
            case "p": model.edit(.tool(tool: .draw)); return true
            case "t": model.edit(.tool(tool: .text)); return true
            case "s": model.edit(.tool(tool: .shape)); return true
            default: break
            }
        }
        if event.keyCode == 53 { if drag != nil { cancel() } else { model.edit(.clearSelection) }; return true }
        if event.keyCode == 48 { model.edit(.cycle(backwards: modifiers.contains(.shift))); return true }
        if event.keyCode == 51 || event.keyCode == 117 { model.edit(.delete); return true }
        let step = modifiers.contains(.shift) ? 10.0 : 1.0
        let delta: DesignPoint
        switch event.keyCode {
        case 123: delta = DesignPoint(x: -step, y: 0)
        case 124: delta = DesignPoint(x: step, y: 0)
        case 125: delta = DesignPoint(x: 0, y: step)
        case 126: delta = DesignPoint(x: 0, y: -step)
        default: return false
        }
        model.edit(.translate(delta: delta))
        return true
    }

    func dropInk(_ ink: UInt32, at point: CGPoint, fill: Bool) -> Bool {
        guard let id = object(at: point), let model, model.workspace == .design else { return false }
        model.edit(.applyInk(ids: [id], ink: ink, fill: fill))
        return true
    }

    private func object(at point: CGPoint) -> UInt64? {
        guard let model else { return nil }
        let camera = model.camera
        return model.canvas?.bounds.reversed().first { box in
            CGRect(between: screen(DesignPoint(box.min), camera: camera), and: screen(DesignPoint(box.max), camera: camera))
                .insetBy(dx: -5, dy: -5).contains(point)
        }?.id
    }

    private func selectionMode(marquee: Bool) -> SelectionMode {
        if startedModifiers.contains(.command) { return marquee ? .subtract : .toggle }
        if startedModifiers.contains(.shift) { return marquee ? .add : .toggle }
        return .replace
    }

    private func near(_ a: CGPoint, _ b: CGPoint, slop: CGFloat) -> Bool {
        hypot(a.x - b.x, a.y - b.y) <= slop
    }

    private func distance(_ point: CGPoint, to a: CGPoint, _ b: CGPoint) -> CGFloat {
        let dx = b.x - a.x, dy = b.y - a.y
        let divisor = dx * dx + dy * dy
        let t = divisor > 0 ? min(1, max(0, ((point.x - a.x) * dx + (point.y - a.y) * dy) / divisor)) : 0
        return hypot(point.x - a.x - t * dx, point.y - a.y - t * dy)
    }
}

struct DesignOverlay: View {
    let model: AppModel

    var body: some View {
        let interaction = model.interaction
        Canvas { context, _ in
            if let rect = interaction.rect, let design = model.design {
                var outline = Path()
                outline.addRect(rect)
                if design.hasUnlocked && design.tool == .objects {
                    outline.move(to: CGPoint(x: rect.midX, y: rect.minY))
                    outline.addLine(to: rect.rotationHandle)
                    for point in rect.handles + [rect.rotationHandle] {
                        let handle = Path(ellipseIn: CGRect(x: point.x - 3.5, y: point.y - 3.5, width: 7, height: 7))
                        context.fill(handle, with: .color(.white))
                        context.stroke(handle, with: .color(.accentColor), lineWidth: 1.5)
                    }
                }
                context.stroke(outline, with: .color(.accentColor), lineWidth: 1)
            }
            if let strokes = model.design?.selectedStrokes {
                for stroke in strokes {
                    var path = Path()
                    path.addLines(stroke.points.map { interaction.screen($0, camera: model.camera) })
                    context.stroke(path, with: .color(.accentColor), style: StrokeStyle(lineWidth: 2, lineCap: .round))
                }
            }
            if let drag = interaction.drag {
                if case .drawing = drag {
                    var path = Path()
                    path.addLines(interaction.drawing)
                    let ink = model.activeInk
                    let width = CGFloat(ink?.widthMm ?? 0.4) * CGFloat(model.camera.scale)
                    context.stroke(path, with: .color(ink.map { inkColor($0.rgba) } ?? .primary),
                                   style: StrokeStyle(lineWidth: max(1, width), lineCap: .round, lineJoin: .round))
                } else {
                    switch drag {
                    case .select, .text, .shape:
                        let path = Path(CGRect(between: interaction.start, and: interaction.end))
                        context.fill(path, with: .color(.accentColor.opacity(0.08)))
                        context.stroke(path, with: .color(.accentColor), style: StrokeStyle(lineWidth: 1, dash: [4, 3]))
                    default:
                        if let outline = interaction.transformedOutline {
                            context.stroke(outline, with: .color(.accentColor), style: StrokeStyle(lineWidth: 1.5, dash: [4, 3]))
                        }
                    }
                }
            }
        }
        .allowsHitTesting(false)
        .accessibilityHidden(true)
    }
}
