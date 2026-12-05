import CoreGraphics
import Observation
import simd

@Observable @MainActor
final class CanvasCamera {
    static let actualSize = Float(72.0 / 25.4)
    private(set) var scale = actualSize
    private(set) var translation = SIMD2<Float>.zero
    private(set) var viewport = SIMD2<Float>.zero
    private(set) var paper = SIMD2<Float>(210, 297)
    private(set) var fitted = true

    var origin: SIMD2<Float> { (viewport - paper * scale) / 2 + translation }
    var percent: Int { Int((scale / Self.actualSize * 100).rounded()) }

    func resize(_ size: CGSize, paper: SIMD2<Float>) {
        let next = SIMD2(Float(size.width), Float(size.height))
        guard next != viewport || self.paper != paper else { return }
        let newPaper = self.paper != paper
        viewport = next
        self.paper = paper
        if newPaper || fitted { fit() }
    }

    func fit() {
        fitted = true
        translation = .zero
        guard viewport.x > 0, viewport.y > 0 else { return }
        let inset = SIMD2<Float>(56, 112)
        let available = simd_max(viewport - inset, SIMD2<Float>(repeating: 1))
        scale = max(0.005, min(available.x / paper.x, available.y / paper.y))
    }

    func actual() {
        zoom(Self.actualSize / scale, at: viewport / 2)
    }

    func zoom(_ factor: Float) {
        zoom(factor, at: viewport / 2)
    }

    func zoom(_ factor: Float, at point: SIMD2<Float>) {
        guard factor.isFinite && factor > 0 else { return }
        let position = millimeters(at: point)
        let next = min(Self.actualSize * 20, max(min(0.025, scale), scale * factor))
        translation = point - position * next - (viewport - paper * next) / 2
        scale = next
        fitted = false
    }

    func pan(_ delta: SIMD2<Float>) {
        translation += delta
        fitted = false
    }

    func millimeters(at point: SIMD2<Float>) -> SIMD2<Float> {
        (point - origin) / scale
    }
}
