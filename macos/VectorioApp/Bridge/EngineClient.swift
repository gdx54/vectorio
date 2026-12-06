import Foundation

@MainActor
final class NativeObserver: EngineObserver {
    weak var model: AppModel?

    nonisolated func engineDidChange() {
        Task { @MainActor [weak self] in self?.model?.scheduleRefresh() }
    }
}

struct EnginePacket: Sendable {
    let order: UInt64
    let document: DocumentInfo
    let canvas: CanvasBuffer?
    let malformedCanvas: Bool
    let shapes: [String]
    let palettes: [PaletteInfo]?
}

enum EngineAction: Sendable {
    case new, open(String), importSVG(String), save(String), undo, redo
    case paper(UInt8), appearance(NativeAppearance), restore(String), discard(String)
    case export(ExportKind, String, UInt64?)
    case design(DesignEdit)
    case addScene(UInt64), addPhoto(UInt64)
    case addVolume(UInt64), exportVolume(UInt64, String), exportVolumePerPen(UInt64, String)
    case outputOptions(OutputOptions), exportOutput(OutputExport, String)
}

actor EngineClient {
    private let observer: NativeObserver
    private lazy var engine = VectorioEngine(observer: observer)
    private var order: UInt64 = 0
    private lazy var shapeNames = engine.shapeNames()

    init(observer: NativeObserver) { self.observer = observer }

    func bootstrap() -> (NativeAppearance, RecoveryInfo?, EnginePacket) {
        (engine.appearance(), engine.recoveryCandidate(), snapshot(known: nil, includePalettes: true))
    }

    func snapshot(known: DocumentInfo?, includePalettes: Bool = false) -> EnginePacket {
        let doc = engine.refresh()
        let needsBuffer = known?.revision != doc.revision || known?.renderedRevision != doc.renderedRevision
        let canvas = needsBuffer ? CanvasBuffer(data: engine.canvasRenderBuffer()) : nil
        order += 1
        return EnginePacket(order: order, document: doc, canvas: canvas, malformedCanvas: needsBuffer && canvas == nil, shapes: shapeNames,
                            palettes: includePalettes ? engine.designPalettes() : nil)
    }

    func execute(_ action: EngineAction, known: DocumentInfo?) throws -> (EnginePacket, String?) {
        var exportedPath: String?
        var palettesChanged = false
        switch action {
        case .new: engine.newDocument()
        case .open(let path): try engine.openProject(path: path)
        case .importSVG(let path): try engine.importSvg(path: path)
        case .save(let path): try engine.saveProject(path: path)
        case .undo: engine.undo()
        case .redo: engine.redo()
        case .paper(let index): try engine.setPaperTint(index: index)
        case .appearance(let value): try engine.setAppearance(appearance: value)
        case .restore(let path): try engine.restoreRecovery(path: path)
        case .discard(let path): try engine.discardRecovery(path: path)
        case .outputOptions(let options): try engine.configureOutput(options: options)
        case .exportOutput(let kind, let path):
            try engine.exportOutput(kind: kind, path: path)
            exportedPath = path
        case .addVolume(let request): try engine.placeVolume(request: request)
        case .exportVolume(let request, let path):
            try engine.exportVolumeSvg(request: request, path: path)
            exportedPath = path
        case .exportVolumePerPen(let request, let dir):
            exportedPath = try engine.exportVolumePerPen(request: request, dir: dir)
        case .addScene(let request): try engine.placeScene(request: request)
        case .addPhoto(let request): try engine.placePhoto(request: request)
        case .design(let edit):
            switch edit {
            case .applyPalette, .savePalette, .deletePalette: palettesChanged = true
            default: break
            }
            engine.beginDesignEdit()
            do {
                try engine.designEdit(edit: edit)
                engine.commitDesignEdit()
            } catch {
                engine.cancelDesignEdit()
                throw error
            }
        case .export(let kind, let path, let id):
            exportedPath = try engine.export(kind: kind, path: path, textId: id)
        }
        return (snapshot(known: known, includePalettes: palettesChanged), exportedPath)
    }

    func clipboard() -> String? { engine.designClipboard() }

    func sceneCatalog() -> [SceneChoice] { engine.sceneCatalog() }

    func sceneControls(_ id: String, _ input: SceneSettings?, randomize: Bool) throws -> SceneControls {
        try engine.sceneControls(id: id, input: input, randomize: randomize)
    }

    func sceneThumbnail(_ id: String) async throws -> CanvasBuffer? {
        for _ in 0..<200 {
            try Task.checkCancellation()
            if let data = try engine.sceneThumbnail(id: id) { return CanvasBuffer(data: data) }
            try await Task.sleep(for: .milliseconds(90))
        }
        return nil
    }

    func sceneDraft(_ id: String, _ settings: SceneSettings, final: Bool) async throws -> (UInt64, DraftResult, CanvasBuffer?) {
        try Task.checkCancellation()
        let request = try engine.requestScene(id: id, input: settings, finalDetail: final)
        do {
            while true {
                try Task.checkCancellation()
                if let result = try engine.pollScene(request: request) {
                    return (request, result, CanvasBuffer(data: result.canvas))
                }
                try await Task.sleep(for: .milliseconds(40))
            }
        } catch {
            engine.cancelScene(request: request)
            throw error
        }
    }

    func volumeSource(_ id: String, _ settings: SceneSettings) throws -> SceneVolumeSource {
        try engine.sceneVolumeSource(id: id, input: settings)
    }

    func photoStyles() -> [PhotoStyleChoice] { engine.photoStyles() }

    func photoSource(_ input: PhotoInput) async throws -> PhotoSnapshot {
        try Task.checkCancellation()
        let request: UInt64
        switch input {
        case .file(let path): request = engine.loadPhoto(path: path)
        case .live(let id): request = try engine.reopenPhoto(id: id)
        }
        do {
            while true {
                try Task.checkCancellation()
                if let source = try engine.pollPhotoSource(request: request) { return source }
                try await Task.sleep(for: .milliseconds(40))
            }
        } catch {
            engine.cancelPhoto(request: request, loading: true)
            throw error
        }
    }

    func editPhoto(_ edit: PhotoEdit) throws -> PhotoSnapshot { try engine.editPhoto(edit: edit) }

    func photoThumbnail(_ styleId: String) async throws -> CanvasBuffer? {
        for _ in 0..<240 {
            try Task.checkCancellation()
            if let data = try engine.photoThumbnail(styleId: styleId) { return CanvasBuffer(data: data) }
            try await Task.sleep(for: .milliseconds(90))
        }
        return nil
    }

    func photoDraft() async throws -> PhotoFrame {
        try Task.checkCancellation()
        let request = try engine.requestPhoto()
        do {
            while true {
                try Task.checkCancellation()
                if let result = try engine.pollPhoto(request: request) {
                    guard let canvas = CanvasBuffer(data: result.drawing.canvas) else {
                        throw EngineError.Operation(detail: L("El búfer del borrador no es válido."))
                    }
                    return PhotoFrame(request: request, canvas: canvas, preview: result)
                }
                try await Task.sleep(for: .milliseconds(40))
            }
        } catch {
            engine.cancelPhoto(request: request, loading: false)
            throw error
        }
    }

    func volumeMenus() -> ([VolumePaper], [WorkshopOption], [WorkshopOption], [WorkshopOption]) {
        (engine.volumePaperPresets(), engine.volumePassTypes(), engine.volumeReadingStyles(), engine.volumeInkSets())
    }

    func openVolume(_ input: VolumeInput) async throws -> (VolumeSourceFrame, VolumeMeshBuffer) {
        try Task.checkCancellation()
        let request = try engine.loadVolume(input: input)
        do {
            while true {
                try Task.checkCancellation()
                if let source = try engine.pollVolumeSource(request: request) {
                    guard let mesh = VolumeMeshBuffer(source.mesh) else {
                        throw EngineError.Operation(detail: L("El búfer del modelo 3D no es válido."))
                    }
                    return (source, mesh)
                }
                try await Task.sleep(for: .milliseconds(30))
            }
        } catch {
            engine.cancelVolume(request: request, loading: true)
            throw error
        }
    }

    func editVolume(_ edit: VolumeEdit) throws -> VolumeControls { try engine.editVolume(edit: edit) }

    func renderVolume(_ settings: VolumeSettings) async throws -> VolumeRender {
        try Task.checkCancellation()
        let request = try engine.requestVolume(settings: settings)
        do {
            while true {
                try Task.checkCancellation()
                if let frame = try engine.pollVolume(request: request) {
                    guard let canvas = CanvasBuffer(data: frame.canvas) else {
                        throw EngineError.Operation(detail: L("El búfer del borrador no es válido."))
                    }
                    let refreshedMesh = frame.mesh.flatMap(VolumeMeshBuffer.init)
                    return VolumeRender(request: request, preview: frame, canvas: canvas, refreshedMesh: refreshedMesh)
                }
                try await Task.sleep(for: .milliseconds(30))
            }
        } catch {
            engine.cancelVolume(request: request, loading: false)
            throw error
        }
    }

    func volumeThumbnails() async throws -> [CanvasBuffer?] {
        for _ in 0..<240 {
            try Task.checkCancellation()
            if let items = try engine.volumeThumbnails() { return items.map(CanvasBuffer.init(data:)) }
            try await Task.sleep(for: .milliseconds(100))
        }
        return []
    }

    func outputOptions() -> OutputOptions { engine.outputOptions() }
    func preferences() -> NativePreferences { engine.preferences() }
    func editPreferences(_ edit: PreferencesEdit) throws -> NativePreferences { try engine.editPreferences(edit: edit) }

    func prepareOutput(_ revision: UInt64) async throws -> PreparedOutput? {
        try Task.checkCancellation()
        guard let request = try engine.requestOutput(revision: revision) else { return nil }
        do {
            while true {
                try Task.checkCancellation()
                if let frame = try engine.pollOutput(request: request) {
                    guard let result = PreparedOutput(frame) else {
                        throw EngineError.Operation(detail: L("El búfer de salida no es válido."))
                    }
                    return result
                }
                try await Task.sleep(for: .milliseconds(35))
            }
        } catch {
            engine.cancelOutput(request: request)
            throw error
        }
    }

    func machineAction(_ action: MachineAction) throws -> MachineSnapshot { try engine.machineAction(action: action) }
    func machineStatus() -> MachineSnapshot { engine.machineStatus() }
    func startPlot() throws -> MachineControl { try engine.startMachinePlot() }

    func finish() { engine.finishRecovery() }
}
