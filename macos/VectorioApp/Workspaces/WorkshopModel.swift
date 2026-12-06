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
    private var photoEditTask: Task<Void, Never>?
    private var pendingPhotoEdits: [PhotoEdit] = []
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

    private(set) var photoStyles: [PhotoStyleChoice] = []
    private(set) var photoSnapshot: PhotoSnapshot?
    private(set) var photoThumbnails: [String: CanvasBuffer] = [:]
    private(set) var photoThumbEpoch = 0
    private(set) var photoFrame: PhotoFrame?
    private(set) var photoBusy = false
    private(set) var photoLoading = false
    private(set) var photoMessage: String?
    var photoDisplay = PhotoDisplay.drawing

    var photoRequest: UInt64? {
        guard !photoBusy, !photoLoading, photoEditTask == nil, let frame = photoFrame, frame.preview.drawing.canPlace else { return nil }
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
            if photoSnapshot != nil { refreshPhoto() }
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
        photoEditTask?.cancel()
        photoEditTask = nil
        pendingPhotoEdits.removeAll()
        photoLoading = true
        photoBusy = false
        photoMessage = nil
        photoTask = Task { [weak self, client] in
            do {
                let styles = await client.photoStyles()
                let snapshot = try await client.photoSource(input)
                try Task.checkCancellation()
                guard let self else { return }
                photoStyles = styles
                photoSnapshot = snapshot
                photoThumbnails = [:]
                photoThumbEpoch += 1
                photoFrame = nil
                photoDisplay = .drawing
                photoLoading = false
                refreshPhoto()
            } catch is CancellationError {
                return
            } catch {
                guard !Task.isCancelled, let self else { return }
                photoLoading = false
                photoMessage = Self.detail(error)
                if photoSnapshot != nil { refreshPhoto(preserveMessage: true) }
            }
        }
    }

    func loadPhotoThumbnail(_ styleId: String) async {
        guard photoSnapshot != nil, photoThumbnails[styleId] == nil else { return }
        let epoch = photoThumbEpoch
        if let buffer = try? await client.photoThumbnail(styleId), !Task.isCancelled, epoch == photoThumbEpoch {
            photoThumbnails[styleId] = buffer
        }
    }

    func editPhoto(_ command: PhotoEdit, debounce: Bool = false) {
        guard photoSnapshot != nil, !photoLoading else { return }
        switch (command, pendingPhotoEdits.last) {
        case (.setNumber(let id, _), .setNumber(let lastID, _)) where id == lastID:
            pendingPhotoEdits[pendingPhotoEdits.count - 1] = command
        case (.setSize, .setSize):
            pendingPhotoEdits[pendingPhotoEdits.count - 1] = command
        case (.setAdjust, .setAdjust):
            pendingPhotoEdits[pendingPhotoEdits.count - 1] = command
        default:
            pendingPhotoEdits.append(command)
        }
        photoTask?.cancel()
        photoBusy = true
        guard photoEditTask == nil else { return }
        photoEditTask = Task { [weak self, client] in
            guard let self else { return }
            var invalidatesThumbs = false
            while !pendingPhotoEdits.isEmpty {
                let next = pendingPhotoEdits.removeFirst()
                switch next {
                case .setAdjust, .applyColorPreset, .selectPass:
                    invalidatesThumbs = true
                default: break
                }
                do {
                    let updated = try await client.editPhoto(next)
                    try Task.checkCancellation()
                    guard !photoLoading else { break }
                    photoSnapshot = updated
                    photoMessage = nil
                } catch is CancellationError {
                    return
                } catch {
                    photoMessage = Self.detail(error)
                }
            }
            if invalidatesThumbs {
                photoThumbnails = [:]
                photoThumbEpoch += 1
            }
            photoEditTask = nil
            if !photoLoading { refreshPhoto(debounce: debounce, preserveMessage: true) }
        }
    }

    func clearPhoto() {
        photoTask?.cancel()
        photoEditTask?.cancel()
        photoEditTask = nil
        pendingPhotoEdits.removeAll()
        photoSnapshot = nil
        photoThumbnails = [:]
        photoThumbEpoch += 1
        photoFrame = nil
        photoBusy = false
        photoLoading = false
        photoMessage = nil
    }

    func refreshPhoto(debounce: Bool = false, preserveMessage: Bool = false) {
        guard photoSnapshot != nil, !photoLoading else { return }
        photoTask?.cancel()
        photoBusy = true
        let message = preserveMessage ? photoMessage : nil
        photoMessage = message
        guard photoEditTask == nil else { return }
        photoTask = Task { [weak self, client] in
            do {
                if debounce { try await Task.sleep(for: .milliseconds(135)) }
                let frame = try await client.photoDraft()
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
