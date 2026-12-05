import AppKit
import MetalKit
import SwiftUI

struct OutputCanvasOptions {
    var heat: MTLTexture?
    var heatSize = SIMD2<Float>.zero
    var segments: MTLBuffer?
    var times: MTLBuffer?
    var time: Float = 0
    var travels = false
    var showInk = true
}

struct MetalCanvasView: NSViewRepresentable {
    let buffer: CanvasBuffer?
    let camera: CanvasCamera
    let paperColor: UInt32
    let interaction: DesignCanvasInteraction?
    var photoFrame: PhotoFrame? = nil
    var photoDisplay: PhotoDisplay = .drawing
    var acceptsPhotos = false
    var acceptsModels = false
    var output: OutputCanvasOptions? = nil
    var onSpace: (() -> Void)? = nil
    var onRandomize: (() -> Void)? = nil
    let onDrop: ([URL]) -> Void
    let onFailure: () -> Void

    func makeNSView(context: Context) -> PlotMTKView {
        let view = PlotMTKView(camera: camera)
        if !view.configured {
            Task { @MainActor in onFailure() }
        }
        return view
    }

    func updateNSView(_ view: PlotMTKView, context: Context) {
        view.setAccessibilityLabel(output != nil ? L("Lienzo de salida") :
                                   interaction != nil ? L("Lienzo del proyecto") : L("Vista previa"))
        view.setAccessibilityHelp(output != nil ? L("Usa Espacio para reproducir el recorrido al enfocar el lienzo.") :
                                   L("Usa el trackpad para acercar o desplazar la vista."))
        view.openFiles = onDrop
        view.onSpace = onSpace
        view.onRandomize = onRandomize
        view.setOutput(output)
        view.interaction = interaction
        view.acceptsPhotos = acceptsPhotos
        view.acceptsModels = acceptsModels
        view.setPhoto(photoFrame, display: photoDisplay)
        interaction?.model?.designCanvas = view
        view.setCanvas(buffer, paperColor: paperColor, gpuSegments: output?.segments)
        // Leer la cámara también hace que SwiftUI invalide la vista al pulsar en la cápsula.
        view.updateCamera(scale: camera.scale, origin: camera.origin)
    }
}

/// Vista dirigida por eventos. Metal permanece en pausa entre invalidaciones.
@MainActor
final class PlotMTKView: MTKView, MTKViewDelegate {
    private struct PhotoUniforms {
        var rect: SIMD4<Float>
        var opacity: Float
    }

    private struct Uniforms {
        var viewport: SIMD2<Float>
        var origin: SIMD2<Float>
        var paper: SIMD2<Float>
        var scale: Float
        var paperColor: UInt32
        var margin: Float
        var routeTime: Float
        var routeFlags: UInt32
    }

    weak var interaction: DesignCanvasInteraction?
    var openFiles: (([URL]) -> Void)?
    var onSpace: (() -> Void)?
    var onRandomize: (() -> Void)?
    var acceptsPhotos = false
    var acceptsModels = false
    private(set) var configured = false
    private let camera: CanvasCamera
    private var queue: MTLCommandQueue?
    private var paperPipeline: MTLRenderPipelineState?
    private var inkPipeline: MTLRenderPipelineState?
    private var photoPipeline: MTLRenderPipelineState?
    private var heatPipeline: MTLRenderPipelineState?
    private var output: OutputCanvasOptions?
    private var photoTexture: MTLTexture?
    private var photoID: UInt64?
    private var photoRect = SIMD4<Float>.zero
    private var photoDisplay = PhotoDisplay.drawing
    private var segments: MTLBuffer?
    private var segmentCount = 0
    private var documentMargin: Float = 0
    private var pointerTracking: NSTrackingArea?
    private var documentPaper = SIMD2<Float>(210, 297)
    private var installed: Data?
    private var paperColor: UInt32 = 0xffffffff
    private var cameraScale: Float = 0
    private var cameraOrigin: SIMD2<Float> = .zero
    private var spaceDown = false
    private var lastMouse: SIMD2<Float>?

    init(camera: CanvasCamera) {
        self.camera = camera
        let device = MTLCreateSystemDefaultDevice()
        super.init(frame: .zero, device: device)
        isPaused = true
        enableSetNeedsDisplay = true
        framebufferOnly = true
        colorPixelFormat = .bgra8Unorm
        registerForDraggedTypes([.fileURL, AppModel.inkPasteboard])
        setAccessibilityElement(true)
        setAccessibilityRole(.group)
        setAccessibilityLabel(L("Lienzo del proyecto"))
        guard let device, let library = device.makeDefaultLibrary() else { return }
        // El límite del dispositivo solo afecta a los Mac sin soporte de MSAA 4×.
        sampleCount = device.supportsTextureSampleCount(4) ? 4 : 1
        queue = device.makeCommandQueue()
        paperPipeline = makePipeline(device, library, vertex: "paperVertex", fragment: "paperFragment", blend: true)
        inkPipeline = makePipeline(device, library, vertex: "strokeVertex", fragment: "strokeFragment")
        photoPipeline = makePipeline(device, library, vertex: "photoVertex", fragment: "photoFragment", blend: true)
        heatPipeline = makePipeline(device, library, vertex: "photoVertex", fragment: "heatFragment", blend: true)
        configured = queue != nil && paperPipeline != nil && inkPipeline != nil && photoPipeline != nil && heatPipeline != nil
        if configured { delegate = self }
    }

    required init(coder: NSCoder) { fatalError("Esta vista se crea desde SwiftUI.") }

    override var isFlipped: Bool { true }
    override var acceptsFirstResponder: Bool { true }

    override func viewDidMoveToWindow() {
        super.viewDidMoveToWindow()
        if window == nil { resetPan() }
    }

    override func layout() {
        super.layout()
        updateViewport()
    }

    override func viewDidChangeEffectiveAppearance() {
        super.viewDidChangeEffectiveAppearance()
        needsDisplay = true
    }

    func setOutput(_ options: OutputCanvasOptions?) {
        guard output?.time != options?.time || output?.showInk != options?.showInk
                || output?.travels != options?.travels || output?.heatSize != options?.heatSize
                || output?.heat !== options?.heat || output?.times !== options?.times else { return }
        output = options
        needsDisplay = true
    }

    func setCanvas(_ buffer: CanvasBuffer?, paperColor: UInt32, gpuSegments: MTLBuffer? = nil) {
        if self.paperColor != paperColor {
            self.paperColor = paperColor
            needsDisplay = true
        }
        guard installed != buffer?.data else { return }
        installed = buffer?.data
        documentPaper = buffer?.paper ?? documentPaper
        documentMargin = buffer?.margin ?? 0
        segmentCount = buffer?.segmentCount ?? 0
        segments = gpuSegments
        if gpuSegments == nil, let buffer, segmentCount > 0 {
            segments = buffer.data.withUnsafeBytes { bytes in
                guard let base = bytes.baseAddress else { return nil }
                return device?.makeBuffer(bytes: base.advanced(by: CanvasBuffer.headerSize),
                                          length: buffer.segmentCount * CanvasBuffer.segmentStride,
                                          options: .storageModeShared)
            }
        }
        updateViewport()
        needsDisplay = true
    }

    func setPhoto(_ frame: PhotoFrame?, display: PhotoDisplay) {
        if photoDisplay != display {
            photoDisplay = display
            needsDisplay = true
        }
        guard photoID != frame?.request else { return }
        photoID = frame?.request
        photoTexture = nil
        needsDisplay = true
        guard let photo = frame?.preview,
              photo.width > 0, photo.height > 0, photo.width <= 720, photo.height <= 720,
              photo.rgba.count == Int(photo.width) * Int(photo.height) * 4 else { return }
        let width = Int(photo.width)
        let height = Int(photo.height)
        let descriptor = MTLTextureDescriptor.texture2DDescriptor(pixelFormat: .rgba8Unorm, width: width,
                                                                  height: height, mipmapped: false)
        descriptor.usage = .shaderRead
        guard let texture = device?.makeTexture(descriptor: descriptor) else { return }
        photo.rgba.withUnsafeBytes { bytes in
            guard let base = bytes.baseAddress else { return }
            texture.replace(region: MTLRegionMake2D(0, 0, width, height), mipmapLevel: 0,
                            withBytes: base, bytesPerRow: width * 4)
        }
        photoRect = SIMD4(Float(photo.xMm), Float(photo.yMm), Float(photo.widthMm), Float(photo.heightMm))
        photoTexture = texture
    }

    func updateCamera(scale: Float, origin: SIMD2<Float>) {
        guard cameraScale != scale || cameraOrigin != origin else { return }
        cameraScale = scale
        cameraOrigin = origin
        needsDisplay = true
    }

    private func updateViewport() {
        let size = bounds.size
        let paper = documentPaper
        // layout() y updateNSView() pueden ejecutarse durante una actualización de SwiftUI.
        Task { @MainActor [weak self] in
            guard let self, size == bounds.size, paper == documentPaper else { return }
            camera.resize(size, paper: paper)
            updateCamera(scale: camera.scale, origin: camera.origin)
        }
    }

    func mtkView(_ view: MTKView, drawableSizeWillChange size: CGSize) {
        needsDisplay = true
    }

    func draw(in view: MTKView) {
        guard configured, bounds.width > 0, bounds.height > 0,
              let command = queue?.makeCommandBuffer(), let pass = currentRenderPassDescriptor,
              let drawable = currentDrawable, let paperPipeline, let inkPipeline else { return }
        let dark = effectiveAppearance.bestMatch(from: [.darkAqua, .aqua]) == .darkAqua
        let surround = dark ? 0.105 : 0.90
        pass.colorAttachments[0].clearColor = MTLClearColor(red: surround, green: surround, blue: surround, alpha: 1)
        guard let encoder = command.makeRenderCommandEncoder(descriptor: pass) else { return }
        var uniforms = Uniforms(viewport: SIMD2(Float(bounds.width), Float(bounds.height)),
                                origin: cameraOrigin, paper: documentPaper, scale: cameraScale, paperColor: paperColor, margin: documentMargin,
                                routeTime: output?.time ?? 0,
                                routeFlags: output?.times == nil ? 0 : (output?.travels == true ? 3 : 1))
        encoder.setVertexBytes(&uniforms, length: MemoryLayout<Uniforms>.stride, index: 0)
        encoder.setFragmentBytes(&uniforms, length: MemoryLayout<Uniforms>.stride, index: 0)
        encoder.setRenderPipelineState(paperPipeline)
        encoder.drawPrimitives(type: .triangleStrip, vertexStart: 0, vertexCount: 4)
        if let photoTexture, let photoPipeline, photoDisplay != .drawing {
            var photo = PhotoUniforms(rect: photoRect, opacity: photoDisplay == .overlay ? 0.45 : 1)
            encoder.setRenderPipelineState(photoPipeline)
            encoder.setVertexBytes(&photo, length: MemoryLayout<PhotoUniforms>.stride, index: 1)
            encoder.setFragmentBytes(&photo, length: MemoryLayout<PhotoUniforms>.stride, index: 1)
            encoder.setFragmentTexture(photoTexture, index: 0)
            encoder.drawPrimitives(type: .triangleStrip, vertexStart: 0, vertexCount: 4)
        }
        if let output, let heat = output.heat, let heatPipeline {
            var photo = PhotoUniforms(rect: SIMD4(0, 0, output.heatSize.x, output.heatSize.y), opacity: 0.9)
            encoder.setRenderPipelineState(heatPipeline)
            encoder.setVertexBytes(&photo, length: MemoryLayout<PhotoUniforms>.stride, index: 1)
            encoder.setFragmentBytes(&photo, length: MemoryLayout<PhotoUniforms>.stride, index: 1)
            encoder.setFragmentTexture(heat, index: 0)
            encoder.drawPrimitives(type: .triangleStrip, vertexStart: 0, vertexCount: 4)
        }
        if let segments, segmentCount > 0, output?.showInk != false, photoID == nil || photoDisplay != .original {
            encoder.setRenderPipelineState(inkPipeline)
            encoder.setVertexBuffer(segments, offset: 0, index: 1)
            if let timing = output?.times { encoder.setVertexBuffer(timing, offset: 0, index: 2) }
            else {
                var untimed = SIMD2<Float>.zero
                encoder.setVertexBytes(&untimed, length: MemoryLayout<SIMD2<Float>>.stride, index: 2)
            }
            encoder.drawPrimitives(type: .triangleStrip, vertexStart: 0, vertexCount: 4, instanceCount: segmentCount)
        }
        encoder.endEncoding()
        command.present(drawable)
        command.commit()
    }

    private func makePipeline(_ device: MTLDevice, _ library: MTLLibrary, vertex: String, fragment: String,
                              blend: Bool = false) -> MTLRenderPipelineState? {
        let descriptor = MTLRenderPipelineDescriptor()
        descriptor.vertexFunction = library.makeFunction(name: vertex)
        descriptor.fragmentFunction = library.makeFunction(name: fragment)
        descriptor.rasterSampleCount = sampleCount
        let attachment = descriptor.colorAttachments[0]!
        attachment.pixelFormat = colorPixelFormat
        if blend {
            attachment.isBlendingEnabled = true
            attachment.sourceRGBBlendFactor = .sourceAlpha
            attachment.destinationRGBBlendFactor = .oneMinusSourceAlpha
            attachment.sourceAlphaBlendFactor = .one
            attachment.destinationAlphaBlendFactor = .oneMinusSourceAlpha
        }
        return try? device.makeRenderPipelineState(descriptor: descriptor)
    }

    private func location(_ event: NSEvent) -> SIMD2<Float> {
        let point = convert(event.locationInWindow, from: nil)
        return SIMD2(Float(point.x), Float(point.y))
    }

    override func magnify(with event: NSEvent) {
        camera.zoom(1 + Float(event.magnification), at: location(event))
        updateCamera(scale: camera.scale, origin: camera.origin)
    }

    override func scrollWheel(with event: NSEvent) {
        if event.modifierFlags.contains(.command) {
            let sensitivity: Float = event.hasPreciseScrollingDeltas ? 0.012 : 0.16
            let delta = max(-0.7, min(0.7, Float(event.scrollingDeltaY) * sensitivity))
            camera.zoom(exp(delta), at: location(event))
        } else {
            camera.pan(SIMD2(Float(event.scrollingDeltaX), Float(event.scrollingDeltaY)))
        }
        updateCamera(scale: camera.scale, origin: camera.origin)
    }

    override func updateTrackingAreas() {
        super.updateTrackingAreas()
        if let pointerTracking { removeTrackingArea(pointerTracking) }
        let area = NSTrackingArea(rect: .zero,
                                  options: [.inVisibleRect, .activeInKeyWindow, .mouseMoved, .cursorUpdate],
                                  owner: self, userInfo: nil)
        pointerTracking = area
        addTrackingArea(area)
    }

    override func cursorUpdate(with event: NSEvent) { updateCursor(at: event) }
    override func mouseMoved(with event: NSEvent) { updateCursor(at: event) }

    private func updateCursor(at event: NSEvent) {
        if spaceDown {
            (lastMouse == nil ? NSCursor.openHand : .closedHand).set()
        } else {
            (interaction?.cursor(at: locationInView(event)) ?? .arrow).set()
        }
    }

    override func mouseDown(with event: NSEvent) {
        interaction?.model?.focusText = nil
        window?.makeFirstResponder(self)
        if spaceDown { lastMouse = location(event) }
        else { interaction?.down(locationInView(event), event: event) }
        updateCursor(at: event)
    }

    override func mouseDragged(with event: NSEvent) {
        guard let last = lastMouse, spaceDown else {
            interaction?.moved(locationInView(event), modifiers: event.modifierFlags)
            updateCursor(at: event)
            return
        }
        let point = location(event)
        camera.pan(point - last)
        lastMouse = point
        updateCamera(scale: camera.scale, origin: camera.origin)
    }

    override func mouseUp(with event: NSEvent) {
        if lastMouse == nil { interaction?.up(locationInView(event), event: event) }
        lastMouse = nil
        updateCursor(at: event)
    }

    private func locationInView(_ event: NSEvent) -> CGPoint { convert(event.locationInWindow, from: nil) }

    @objc func copy(_ sender: Any?) { interaction?.model?.copySelection() }
    @objc func cut(_ sender: Any?) { interaction?.model?.copySelection(cut: true) }
    @objc func paste(_ sender: Any?) { interaction?.model?.pasteSelection() }
    override func selectAll(_ sender: Any?) { interaction?.model?.edit(.selectAll) }

    override func keyDown(with event: NSEvent) {
        if let onRandomize, event.charactersIgnoringModifiers?.lowercased() == "n",
           event.modifierFlags.intersection([.command, .control, .option]).isEmpty {
            if !event.isARepeat { onRandomize() }
            return
        }
        guard event.keyCode == 49, event.modifierFlags.intersection([.command, .control, .option]).isEmpty else {
            if interaction?.key(event) != true { super.keyDown(with: event) }
            return
        }
        if let onSpace, !event.modifierFlags.contains(.shift) {
            if !event.isARepeat { onSpace() }
            return
        }
        if !spaceDown {
            spaceDown = true
            NSCursor.openHand.push()
        }
    }

    override func flagsChanged(with event: NSEvent) {
        interaction?.updateModifiers(event.modifierFlags)
        super.flagsChanged(with: event)
    }

    override func keyUp(with event: NSEvent) {
        if event.keyCode == 49 { resetPan() } else { super.keyUp(with: event) }
    }

    override func resignFirstResponder() -> Bool {
        resetPan()
        interaction?.cancel()
        return super.resignFirstResponder()
    }

    private func resetPan() {
        if spaceDown { NSCursor.pop() }
        spaceDown = false
        lastMouse = nil
    }

    override func draggingEntered(_ sender: any NSDraggingInfo) -> NSDragOperation {
        if interaction != nil, sender.draggingPasteboard.availableType(from: [AppModel.inkPasteboard]) != nil { return .copy }
        return files(in: sender).isEmpty ? [] : .copy
    }

    override func performDragOperation(_ sender: any NSDraggingInfo) -> Bool {
        let board = sender.draggingPasteboard
        if let data = board.data(forType: AppModel.inkPasteboard),
           let text = String(data: data, encoding: .utf8), let ink = UInt32(text) {
            let at = convert(sender.draggingLocation, from: nil)
            let fill = NSEvent.modifierFlags.contains(.option)
            return interaction?.dropInk(ink, at: at, fill: fill) == true
        }
        let urls = files(in: sender)
        guard !urls.isEmpty, let openFiles else { return false }
        openFiles(urls)
        return true
    }

    private func files(in sender: any NSDraggingInfo) -> [URL] {
        let items = sender.draggingPasteboard.readObjects(forClasses: [NSURL.self], options: [.urlReadingFileURLsOnly: true])
        return (items as? [URL] ?? []).filter {
            if acceptsModels { return VolumeFile.accepts($0) }
            if acceptsPhotos { return PhotoFile.accepts($0) }
            return ["svg", "vectorio"].contains($0.pathExtension.lowercased())
        }
    }
}
