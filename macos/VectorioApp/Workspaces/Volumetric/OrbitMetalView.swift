import AppKit
import MetalKit
import SwiftUI
import simd

struct OrbitOrientation: Equatable {
    let right: SIMD3<Float>
    let up: SIMD3<Float>
    let away: SIMD3<Float>

    init(_ settings: VolumeSettings) {
        let multi = settings.sheet == .orthographic
        let yaw = Float(multi ? 0 : settings.yaw) * .pi / 180
        let elevation = Float(multi ? 89.99 : settings.elevation) * .pi / 180
        let sy = sin(yaw), cy = cos(yaw), se = sin(elevation), ce = cos(elevation)
        // Misma base que Camera::axes de Rust, con Y de pantalla hacia arriba.
        right = SIMD3(-sy, cy, 0)
        up = SIMD3(-se * cy, -se * sy, ce)
        away = SIMD3(-ce * cy, -ce * sy, -se)
    }
}

struct OrbitMetalView: NSViewRepresentable {
    let model: VolumeModel
    let camera: CanvasCamera
    let settings: VolumeSettings
    let onDrop: ([URL]) -> Void
    let onFailure: () -> Void

    func makeNSView(context: Context) -> OrbitMTKView {
        let view = OrbitMTKView()
        if !view.configured { Task { @MainActor in onFailure() } }
        return view
    }

    func updateNSView(_ view: OrbitMTKView, context: Context) {
        view.orbit = { dx, dy in model.orbit(dx, dy) }
        view.canOrbit = !model.locked && settings.sheet != .orthographic
        view.zoom = { camera.zoom($0) }
        view.openFiles = onDrop
        let viewport = camera.viewport
        let fit = min(max(1, viewport.x - 56) / camera.paper.x, max(1, viewport.y - 112) / camera.paper.y)
        view.update(mesh: model.mesh, revision: model.meshVersion, settings: settings,
                    zoom: camera.fitted || viewport.x == 0 ? 1 : camera.scale / fit)
    }
}

@MainActor
final class OrbitMTKView: MTKView, MTKViewDelegate {
    private struct Uniforms {
        var right: SIMD4<Float>
        var up: SIMD4<Float>
        var away: SIMD4<Float>
        var light: SIMD4<Float>
        var fit: SIMD4<Float>
        var depth: SIMD4<Float>
    }

    private var mesh: VolumeMeshBuffer?
    private var revision = -1
    private var settings: VolumeSettings?
    private var viewZoom: Float = 1
    private var queue: MTLCommandQueue?
    private var pipeline: MTLRenderPipelineState?
    private var depth: MTLDepthStencilState?
    #if DEBUG
    private(set) var submittedFrames = 0
    #endif
    var configured: Bool { queue != nil && pipeline != nil && depth != nil }
    var orbit: ((Double, Double) -> Void)?
    var zoom: ((Float) -> Void)?
    var openFiles: (([URL]) -> Void)?
    var canOrbit = true {
        didSet { if oldValue != canOrbit { window?.invalidateCursorRects(for: self) } }
    }

    init() {
        let device = MTLCreateSystemDefaultDevice()
        super.init(frame: .zero, device: device)
        colorPixelFormat = .bgra8Unorm
        depthStencilPixelFormat = .depth32Float
        clearDepth = 1
        isPaused = true
        enableSetNeedsDisplay = true
        registerForDraggedTypes([.fileURL])
        setAccessibilityElement(true)
        setAccessibilityRole(.group)
        setAccessibilityLabel(L("Visor orbital"))
        setAccessibilityHelp(L("Arrastra o usa las flechas para orbitar."))
        guard let device, let library = device.makeDefaultLibrary() else { return }
        let descriptor = MTLRenderPipelineDescriptor()
        descriptor.vertexFunction = library.makeFunction(name: "orbitVertex")
        descriptor.fragmentFunction = library.makeFunction(name: "orbitFragment")
        descriptor.colorAttachments[0].pixelFormat = colorPixelFormat
        descriptor.depthAttachmentPixelFormat = depthStencilPixelFormat
        sampleCount = device.supportsTextureSampleCount(4) ? 4 : 1
        descriptor.rasterSampleCount = sampleCount
        pipeline = try? device.makeRenderPipelineState(descriptor: descriptor)
        queue = device.makeCommandQueue()
        let depthDescriptor = MTLDepthStencilDescriptor()
        depthDescriptor.depthCompareFunction = .less
        depthDescriptor.isDepthWriteEnabled = true
        depth = device.makeDepthStencilState(descriptor: depthDescriptor)
        if configured { delegate = self }
    }

    required init(coder: NSCoder) { fatalError("Esta vista se crea desde SwiftUI.") }

    override var acceptsFirstResponder: Bool { true }
    override var isFlipped: Bool { true }

    func update(mesh: VolumeMeshBuffer?, revision: Int, settings: VolumeSettings, zoom: Float) {
        let changed = self.settings.map {
            $0.yaw != settings.yaw || $0.elevation != settings.elevation
                || $0.perspective != settings.perspective || $0.distance != settings.distance || $0.near != settings.near
                || $0.lightYaw != settings.lightYaw || $0.lightElevation != settings.lightElevation || $0.sheet != settings.sheet
        } ?? true
        guard self.revision != revision || changed || viewZoom != zoom else { return }
        self.mesh = mesh
        self.revision = revision
        self.settings = settings
        viewZoom = zoom
        needsDisplay = true
    }

    override func viewDidChangeEffectiveAppearance() {
        super.viewDidChangeEffectiveAppearance()
        needsDisplay = true
    }

    override func resetCursorRects() {
        super.resetCursorRects()
        if canOrbit { addCursorRect(bounds, cursor: .openHand) }
    }

    override func mouseDown(with event: NSEvent) {
        window?.makeFirstResponder(self)
        if canOrbit { NSCursor.closedHand.set() }
    }

    override func mouseDragged(with event: NSEvent) {
        if canOrbit { orbit?(event.deltaX, event.deltaY) }
    }

    override func mouseUp(with event: NSEvent) {
        if canOrbit { NSCursor.openHand.set() }
    }

    override func magnify(with event: NSEvent) {
        zoom?(max(0.1, 1 + Float(event.magnification)))
    }

    override func scrollWheel(with event: NSEvent) {
        if event.modifierFlags.contains(.command) {
            zoom?(exp(Float(event.scrollingDeltaY) * 0.012))
        } else if canOrbit {
            orbit?(event.scrollingDeltaX * 0.55, event.scrollingDeltaY * 0.55)
        }
    }

    override func keyDown(with event: NSEvent) {
        switch (event.keyCode, canOrbit) {
        case (123, true): orbit?(-10, 0)
        case (124, true): orbit?(10, 0)
        case (125, true): orbit?(0, -10)
        case (126, true): orbit?(0, 10)
        default: super.keyDown(with: event)
        }
    }

    override func draggingEntered(_ sender: any NSDraggingInfo) -> NSDragOperation {
        files(sender).isEmpty ? [] : .copy
    }

    override func performDragOperation(_ sender: any NSDraggingInfo) -> Bool {
        let dropped = files(sender)
        guard !dropped.isEmpty, let openFiles else { return false }
        openFiles(dropped)
        return true
    }

    private func files(_ sender: any NSDraggingInfo) -> [URL] {
        let urls = sender.draggingPasteboard.readObjects(forClasses: [NSURL.self], options: [.urlReadingFileURLsOnly: true])
        return (urls as? [URL] ?? []).filter(VolumeFile.accepts)
    }

    func mtkView(_ view: MTKView, drawableSizeWillChange size: CGSize) { needsDisplay = true }

    func draw(in view: MTKView) {
        guard let settings, let mesh, let queue, let pipeline, let depth, bounds.width > 0, bounds.height > 0 else { return }
        let dark = effectiveAppearance.bestMatch(from: [.darkAqua, .aqua]) == .darkAqua
        clearColor = dark ? MTLClearColor(red: 0.115, green: 0.121, blue: 0.139, alpha: 1) :
                           MTLClearColor(red: 0.867, green: 0.877, blue: 0.902, alpha: 1)
        guard let command = queue.makeCommandBuffer(), let pass = currentRenderPassDescriptor,
              let drawable = currentDrawable, let encoder = command.makeRenderCommandEncoder(descriptor: pass) else { return }
        let basis = OrbitOrientation(settings)
        let yaw = Float(settings.lightYaw) * .pi / 180
        let elev = Float(settings.lightElevation) * .pi / 180
        let light = SIMD3(cos(yaw) * cos(elev), sin(yaw) * cos(elev), sin(elev))
        let radius = mesh.radius
        let distance = 2 * radius * Float(settings.distance)
        let near = radius * Float(settings.near)
        let width = Float(bounds.width), height = Float(bounds.height)
        let fit = min(width, height * 0.86) * 0.76 * min(12, max(0.05, viewZoom)) / radius
        let perspective = settings.perspective && settings.sheet != .orthographic
        var uniforms = Uniforms(right: SIMD4(basis.right, 0), up: SIMD4(basis.up, 0), away: SIMD4(basis.away, 0),
                                light: SIMD4(light, dark ? 1 : 0), fit: SIMD4(fit / width, fit / height, distance, radius),
                                depth: SIMD4(near, distance + 4 * radius, perspective ? 1 : 0, 0))
        encoder.setRenderPipelineState(pipeline)
        encoder.setDepthStencilState(depth)
        encoder.setVertexBuffer(mesh.gpu, offset: 20, index: 0)
        encoder.setVertexBytes(&uniforms, length: MemoryLayout<Uniforms>.stride, index: 1)
        encoder.setFragmentBytes(&uniforms, length: MemoryLayout<Uniforms>.stride, index: 1)
        encoder.setFragmentBuffer(mesh.gpu, offset: mesh.roleOffset, index: 2)
        encoder.drawIndexedPrimitives(type: .triangle, indexCount: mesh.indexCount, indexType: .uint32,
                                      indexBuffer: mesh.gpu, indexBufferOffset: mesh.indexOffset)
        encoder.endEncoding()
        command.present(drawable)
        command.commit()
        #if DEBUG
        submittedFrames += 1
        #endif
    }
}
