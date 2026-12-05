import Foundation
import Observation

enum PhotoInput: Sendable {
    case file(String), live(UInt64)
}

enum PhotoDisplay: CaseIterable, Identifiable {
    case original, drawing, overlay

    var id: Self { self }

    var title: String {
        switch self {
        case .original: L("Original")
        case .drawing: L("Dibujo")
        case .overlay: L("Superpuesto")
        }
    }
}

struct PhotoFrame: Sendable {
    let request: UInt64
    let canvas: CanvasBuffer
    let preview: PhotoPreview
}

@Observable @MainActor
final class WorkshopModel {
    private let client: EngineClient
    private var sceneTask: Task<Void, Never>?
    private var photoTask: Task<Void, Never>?
    private var sceneMemory: [String: SceneSettings] = [:]
    private(set) var sceneCatalog: [SceneChoice] = []
    private(set) var thumbnails: [String: CanvasBuffer] = [:]
    private(set) var sceneID: String?
    private(set) var sceneControls: SceneControls?
    private(set) var sceneCanvas: CanvasBuffer?
    private(set) var sceneBusy = false
    private(set) var sceneReady = false
    private(set) var sceneMessage: String?
    private(set) var volumeSource: SceneVolumeSource?

    private(set) var photoOptions: PhotoOptions?
    private(set) var photoSource: PhotoSourceInfo?
    private(set) var photoSettings: [PhotoSettings] = []
    private(set) var photoFrame: PhotoFrame?
    private(set) var photoBusy = false
    private(set) var photoLoading = false
    private(set) var photoMessage: String?
    private(set) var photoSize = 90.0
    var photoPass = 0 {
        didSet { if photoPass != oldValue { refreshPhoto() } }
    }
    var photoDisplay = PhotoDisplay.drawing

    var photoRequest: UInt64? {
        guard !photoBusy, !photoLoading, let frame = photoFrame, frame.preview.drawing.canPlace else { return nil }
        return frame.request
    }

    init(client: EngineClient) { self.client = client }

    func enter(_ workspace: Workspace, from previous: Workspace) {
        if previous == .scenes { sceneTask?.cancel(); sceneBusy = false }
        if previous == .photo { photoTask?.cancel(); photoBusy = false; photoLoading = false }
        switch workspace {
        case .scenes:
            if let sceneID { refreshScene(id: sceneID, settings: sceneControls?.settings ?? sceneMemory[sceneID]) }
            else {
                sceneTask = Task { [weak self, client] in
                    let catalog = await client.sceneCatalog()
                    guard let self, !Task.isCancelled else { return }
                    sceneCatalog = catalog
                    if let first = catalog.first { selectScene(first.id) }
                }
            }
        case .photo:
            if photoSource != nil { refreshPhoto() }
        default: break
        }
    }

    func reset(workspace: Workspace) {
        sceneTask?.cancel()
        sceneBusy = false
        sceneReady = false
        sceneCanvas = nil
        sceneMessage = nil
        volumeSource = nil
        clearPhoto()
        if workspace == .scenes, let sceneID { refreshScene(id: sceneID, settings: sceneMemory[sceneID]) }
    }

    func loadThumbnail(_ id: String) async {
        guard thumbnails[id] == nil else { return }
        if let result = try? await client.sceneThumbnail(id), !Task.isCancelled {
            thumbnails[id] = result
        }
    }

    func selectScene(_ id: String) {
        guard sceneID != id else { return }
        sceneID = id
        sceneControls = nil
        sceneCanvas = nil
        refreshScene(id: id, settings: sceneMemory[id])
    }

    func changeScene(_ edit: (inout SceneSettings) -> Void, redraw: Bool = true) {
        guard let sceneID, var controls = sceneControls else { return }
        edit(&controls.settings)
        sceneControls = controls
        sceneMemory[sceneID] = controls.settings
        if redraw { refreshScene(id: sceneID, settings: controls.settings, debounce: true) }
    }

    func randomScene() {
        guard let sceneID, let settings = sceneControls?.settings else { return }
        refreshScene(id: sceneID, settings: settings, randomize: true)
    }

    private func refreshScene(id: String, settings: SceneSettings?, randomize: Bool = false, debounce: Bool = false) {
        sceneTask?.cancel()
        sceneReady = false
        sceneBusy = true
        sceneMessage = nil
        sceneTask = Task { [weak self, client] in
            do {
                if debounce { try await Task.sleep(for: .milliseconds(135)) }
                var controls = try await client.sceneControls(id, settings, randomize: randomize)
                try Task.checkCancellation()
                if let locks = self?.sceneControls?.settings.locks { controls.settings.locks = locks }
                self?.sceneControls = controls
                self?.sceneMemory[id] = controls.settings
                let (_, result, canvas) = try await client.sceneDraft(id, controls.settings, final: false)
                try Task.checkCancellation()
                self?.sceneCanvas = canvas
                self?.sceneReady = result.canPlace && canvas != nil
                self?.sceneMessage = result.message.map(L)
                self?.sceneBusy = false
            } catch is CancellationError {
                return
            } catch {
                guard !Task.isCancelled else { return }
                self?.sceneMessage = Self.detail(error)
                self?.sceneBusy = false
            }
        }
    }

    func finishScene(_ place: @escaping (UInt64) -> Void) {
        guard sceneReady, !sceneBusy, let sceneID, let settings = sceneControls?.settings else { return }
        sceneTask?.cancel()
        sceneBusy = true
        sceneMessage = nil
        sceneTask = Task { [weak self, client] in
            do {
                let (request, result, _) = try await client.sceneDraft(sceneID, settings, final: true)
                try Task.checkCancellation()
                self?.sceneMessage = result.message.map(L)
                self?.sceneBusy = false
                if result.canPlace { place(request) }
            } catch is CancellationError {
                return
            } catch {
                guard !Task.isCancelled else { return }
                self?.sceneMessage = Self.detail(error)
                self?.sceneBusy = false
            }
        }
    }

    func openVolume(_ open: @escaping () -> Void) {
        guard let sceneID, let settings = sceneControls?.settings else { return }
        Task { [weak self, client] in
            do {
                self?.volumeSource = try await client.volumeSource(sceneID, settings)
                guard self?.sceneID == sceneID else { return }
                open()
            } catch {
                self?.sceneMessage = Self.detail(error)
            }
        }
    }

    func loadPhoto(_ input: PhotoInput) {
        photoTask?.cancel()
        photoLoading = true
        photoBusy = false
        photoMessage = nil
        photoTask = Task { [weak self, client] in
            do {
                let options = await client.photoOptions()
                let source = try await client.photoSource(input)
                try Task.checkCancellation()
                guard let self else { return }
                photoOptions = options
                photoSource = source
                photoFrame = nil
                photoSettings = source.settings
                photoSize = source.sizePercent
                photoPass = 0
                photoDisplay = .original
                photoLoading = false
                refreshPhoto()
            } catch is CancellationError {
                return
            } catch {
                guard !Task.isCancelled, let self else { return }
                photoLoading = false
                photoMessage = Self.detail(error)
                if photoSource != nil { refreshPhoto(preserveMessage: true) }
            }
        }
    }

    func changePhoto(_ edit: (inout PhotoSettings) -> Void) {
        guard photoSettings.indices.contains(photoPass), !photoLoading else { return }
        edit(&photoSettings[photoPass])
        refreshPhoto(debounce: true)
    }

    func resizePhoto(_ size: Double) {
        photoSize = size
        refreshPhoto(debounce: true)
    }

    func clearPhoto() {
        photoTask?.cancel()
        photoSource = nil
        photoSettings = []
        photoFrame = nil
        photoBusy = false
        photoLoading = false
        photoMessage = nil
    }

    func refreshPhoto(debounce: Bool = false, preserveMessage: Bool = false) {
        guard photoSource != nil, !photoLoading else { return }
        photoTask?.cancel()
        photoBusy = true
        let message = preserveMessage ? photoMessage : nil
        photoMessage = message
        let settings = photoSettings
        let size = photoSize
        let pass = photoPass
        photoTask = Task { [weak self, client] in
            do {
                if debounce { try await Task.sleep(for: .milliseconds(135)) }
                let frame = try await client.photoDraft(settings, size: size, selectedPass: pass)
                try Task.checkCancellation()
                self?.photoFrame = frame
                self?.photoMessage = message ?? frame.preview.drawing.message.map(L)
                self?.photoBusy = false
            } catch is CancellationError {
                return
            } catch {
                guard !Task.isCancelled else { return }
                self?.photoFrame = nil
                self?.photoMessage = Self.detail(error)
                self?.photoBusy = false
            }
        }
    }

    private static func detail(_ error: Error) -> String {
        if case EngineError.Operation(let detail) = error { return L(detail) }
        return error.localizedDescription
    }
}
