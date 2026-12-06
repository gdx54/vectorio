import Foundation
import Observation
import Metal

enum VolumeLayout: CaseIterable, Identifiable {
    case paper, split
    var id: Self { self }
    var name: String { self == .paper ? L("Papel") : L("Dividida") }
}

// El buffer Metal queda inmutable desde su creación fuera del actor principal.
struct VolumeMeshBuffer: @unchecked Sendable {
    let gpu: MTLBuffer
    let indexOffset: Int
    let roleOffset: Int
    let indexCount: Int
    let radius: Float

    init?(_ data: Data) {
        guard data.count >= 20 else { return nil }
        let words = data.withUnsafeBytes { (bytes: UnsafeRawBufferPointer) in
            (0..<5).map { UInt32(littleEndian: bytes.loadUnaligned(fromByteOffset: $0 * 4, as: UInt32.self)) }
        }
        let vertices = Int(words[2])
        let faces = Int(words[3])
        let radius = Float(bitPattern: words[4])
        let indexOffset = 20 + vertices * 12
        let roleOffset = indexOffset + faces * 12
        guard words[0] == 0x53454D56, words[1] == 1, vertices >= 3, faces > 0,
              radius.isFinite, radius > 0, data.count == roleOffset + faces * 4 else { return nil }
        guard let device = MTLCreateSystemDefaultDevice(),
              let gpu = data.withUnsafeBytes({ (bytes: UnsafeRawBufferPointer) -> MTLBuffer? in
                  guard let base = bytes.baseAddress else { return nil }
                  return device.makeBuffer(bytes: base, length: bytes.count, options: .storageModeShared)
              }) else { return nil }
        self.gpu = gpu
        self.indexOffset = indexOffset
        self.roleOffset = roleOffset
        self.indexCount = faces * 3
        self.radius = radius
    }
}

struct VolumeRender: Sendable {
    let request: UInt64
    let preview: VolumeFrame
    let canvas: CanvasBuffer
    let refreshedMesh: VolumeMeshBuffer?
}

@Observable @MainActor
final class VolumeModel {
    private let client: EngineClient
    private var loadTask: Task<Void, Never>?
    private var renderTask: Task<Void, Never>?
    private var editTask: Task<Void, Never>?
    private var pending: [VolumeEdit] = []
    private var active = false
    private(set) var mesh: VolumeMeshBuffer?
    private(set) var meshVersion = 0
    private(set) var controls: VolumeControls?
    private(set) var settings: VolumeSettings?
    private(set) var result: VolumeRender?
    private(set) var loading = false
    private(set) var rendering = false
    private(set) var message: String?
    private(set) var papers: [VolumePaper] = []
    private(set) var passTypes: [WorkshopOption] = []
    private(set) var readingStyles: [WorkshopOption] = []
    private(set) var inkSets: [WorkshopOption] = []
    private(set) var thumbnails: [CanvasBuffer?] = []
    var layout = VolumeLayout.split
    var locked = false
    var showAxes = true
    var selectedPass: UInt64?

    var placement: UInt64? {
        guard !loading, !rendering, editTask == nil, let result, result.preview.canPlace else { return nil }
        return result.request
    }

    var selected: VolumePass? { controls?.passes.first { $0.id == selectedPass } }

    init(client: EngineClient) { self.client = client }

    func enter() {
        active = true
        if controls == nil { open(.primitive(primitive: .torus)) }
        else { render() }
    }

    func leave() {
        active = false
        loadTask?.cancel()
        renderTask?.cancel()
        loading = false
        rendering = false
    }

    func reset(reopen: Bool) {
        leave()
        editTask?.cancel()
        editTask = nil
        pending.removeAll()
        mesh = nil
        controls = nil
        settings = nil
        result = nil
        selectedPass = nil
        message = nil
        thumbnails = []
        if reopen { enter() }
    }

    func open(_ input: VolumeInput) {
        loadTask?.cancel()
        renderTask?.cancel()
        pending.removeAll()
        loading = true
        rendering = false
        message = nil
        loadTask = Task { [weak self, client] in
            do {
                let menu = await client.volumeMenus()
                let (frame, mesh) = try await client.openVolume(input)
                try Task.checkCancellation()
                guard let self else { return }
                papers = menu.0
                passTypes = menu.1
                readingStyles = menu.2
                inkSets = menu.3
                self.mesh = mesh
                meshVersion += 1
                controls = frame.controls
                settings = frame.controls.settings
                selectedPass = frame.controls.passes.first?.id
                thumbnails = []
                result = nil
                loading = false
                render()
            } catch is CancellationError {
                return
            } catch {
                guard let self, active, !Task.isCancelled else { return }
                loading = false
                message = Self.detail(error)
                if controls != nil { render(preservingMessage: true) }
            }
        }
    }

    func change(_ update: (inout VolumeSettings) -> Void) {
        guard var settings, !loading else { return }
        update(&settings)
        self.settings = settings
        render(debounce: true)
    }

    func orbit(_ deltaX: Double, _ deltaY: Double) {
        guard !locked, settings?.sheet != .orthographic else { return }
        change {
            $0.yaw = ($0.yaw - deltaX * 0.48 + 540).truncatingRemainder(dividingBy: 360) - 180
            $0.elevation = min(89.99, max(0.01, $0.elevation + deltaY * 0.40))
        }
    }

    func edit(_ command: VolumeEdit) {
        guard controls != nil, !loading else { return }
        if case .setNumber(let id, let field, _) = command,
           case .setNumber(let lastID, let lastField, _) = pending.last,
           id == lastID, field == lastField {
            pending[pending.count - 1] = command
        } else {
            pending.append(command)
        }
        renderTask?.cancel()
        rendering = true
        guard editTask == nil else { return }
        editTask = Task { [weak self, client] in
            guard let self else { return }
            while !pending.isEmpty {
                let next = pending.removeFirst()
                do {
                    let updated = try await client.editVolume(next)
                    try Task.checkCancellation()
                    guard !loading else { break }
                    controls = updated
                    switch next {
                    case .add, .addReadingStyle, .duplicate:
                        selectedPass = updated.passes.last?.id
                    case .saveStyle, .deleteStyle:
                        thumbnails = []
                    default:
                        if !updated.passes.contains(where: { $0.id == selectedPass }) {
                            selectedPass = updated.passes.first?.id
                        }
                    }
                    message = nil
                } catch is CancellationError {
                    return
                } catch {
                    message = Self.detail(error)
                }
            }
            editTask = nil
            if !loading { render(preservingMessage: true) }
        }
    }

    func loadThumbnails() async {
        guard thumbnails.isEmpty else { return }
        if let result = try? await client.volumeThumbnails(), !Task.isCancelled { thumbnails = result }
    }

    func render(debounce: Bool = false, preservingMessage: Bool = false) {
        guard active, !loading, let settings else { return }
        renderTask?.cancel()
        rendering = true
        let status = preservingMessage ? message : nil
        message = status
        guard editTask == nil else { return }
        renderTask = Task { [weak self, client] in
            do {
                if debounce { try await Task.sleep(for: .milliseconds(110)) }
                let result = try await client.renderVolume(settings)
                try Task.checkCancellation()
                if let refreshed = result.refreshedMesh {
                    self?.mesh = refreshed
                    self?.meshVersion += 1
                }
                self?.result = result
                self?.rendering = false
                self?.message = status ?? (!result.preview.canPlace ? L("El modelo no tiene trazos visibles.") : nil)
            } catch is CancellationError {
                return
            } catch {
                guard !Task.isCancelled else { return }
                self?.result = nil
                self?.message = Self.detail(error)
                self?.rendering = false
            }
        }
    }

    private static func detail(_ error: Error) -> String {
        if case EngineError.Operation(let detail) = error { return L(detail) }
        return error.localizedDescription
    }
}
