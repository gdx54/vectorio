import Foundation
import Metal
import Observation

enum OutputMode: Int, CaseIterable, Identifiable {
    case ink, wet, prepared, route
    var id: Self { self }

    var name: String {
        switch self {
        case .ink: L("Tinta total")
        case .wet: L("Sin secado")
        case .prepared: L("Preparado")
        case .route: L("Recorrido")
        }
    }
}

// Metal permite leer estos recursos desde la vista una vez rellenados en el actor del puente.
struct OutputTextures: @unchecked Sendable {
    let maps: [MTLTexture?]
    let times: MTLBuffer?
    let segments: MTLBuffer?

    init(frame: OutputFrame, route: CanvasBuffer) {
        let device = MTLCreateSystemDefaultDevice()
        maps = frame.maps.map { grid in
            let width = Int(grid.width), height = Int(grid.height)
            guard (1...1200).contains(width), (1...1200).contains(height),
                  grid.rgba.count == width * height * 4 else { return nil }
            let descriptor = MTLTextureDescriptor.texture2DDescriptor(pixelFormat: .rgba8Unorm, width: width,
                                                                      height: height, mipmapped: false)
            descriptor.usage = .shaderRead
            guard let texture = device?.makeTexture(descriptor: descriptor) else { return nil }
            grid.rgba.withUnsafeBytes { bytes in
                guard let base = bytes.baseAddress else { return }
                texture.replace(region: MTLRegionMake2D(0, 0, width, height), mipmapLevel: 0,
                                withBytes: base, bytesPerRow: width * 4)
            }
            return texture
        }
        times = frame.times.withUnsafeBytes { bytes in
            guard let base = bytes.baseAddress, bytes.count == route.segmentCount * 8, !bytes.isEmpty else { return nil }
            return device?.makeBuffer(bytes: base, length: bytes.count, options: .storageModeShared)
        }
        segments = route.data.withUnsafeBytes { bytes in
            guard let base = bytes.baseAddress, route.segmentCount > 0 else { return nil }
            return device?.makeBuffer(bytes: base.advanced(by: CanvasBuffer.headerSize),
                                      length: route.segmentCount * CanvasBuffer.segmentStride, options: .storageModeShared)
        }
    }
}

struct PreparedOutput: Sendable {
    let route: CanvasBuffer
    let frame: OutputFrame
    let textures: OutputTextures

    init?(_ frame: OutputFrame) {
        guard let route = CanvasBuffer(data: frame.route), frame.maps.count == 3,
              frame.times.count == route.segmentCount * 8, frame.timeline.count == 768 * 5 else { return nil }
        self.route = route
        self.frame = frame
        self.textures = OutputTextures(frame: frame, route: route)
    }
}

@Observable @MainActor
final class OutputModel {
    private let client: EngineClient
    private var document: DocumentInfo?
    private var visible = false
    private var request: Task<Void, Never>?
    private var saveOptions: Task<Void, Never>?
    private var machinePoll: Task<Void, Never>?
    private var simulation: Task<Void, Never>?
    private var control: MachineControl?
    private var commandInProgress = false
    private var plotted: PreparedOutput?
    private(set) var options: OutputOptions?
    private(set) var result: PreparedOutput?
    private(set) var status: MachineSnapshot?
    private(set) var computing = false
    private(set) var changing = false
    private(set) var message: String?
    private(set) var machineError: String?
    private(set) var playing = false
    private(set) var time: Double = 0
    var speed = 5.0
    var showDrawing = true
    var showTravel = false
    var panelExpanded = true
    var mode: OutputMode = .ink {
        didSet { if mode != .route { pauseSimulation() } }
    }

    var machinePhase: MachinePhase { status?.phase ?? .offline }
    var isPlotting: Bool { machinePhase == .plotting || control != nil }
    var display: PreparedOutput? { isPlotting ? plotted ?? result : result }
    var duration: Double { display?.frame.summary.seconds ?? 0 }
    var displayTime: Double { isPlotting ? status?.positionSeconds ?? 0 : time }
    var canExport: Bool {
        guard !computing, !changing, let result else { return false }
        return result.frame.revision == document?.revision && result.frame.summary.strokes > 0
    }
    var canPlot: Bool { canExport && !commandInProgress && machinePhase == .ready }
    var canCommand: Bool { !commandInProgress }
    var heat: OutputHeat? { mode == .route ? nil : display?.frame.maps[mode.rawValue] }

    init(client: EngineClient) { self.client = client }

    func visibility(_ visible: Bool) {
        self.visible = visible
        if visible {
            refresh(force: true)
        } else {
            request?.cancel()
            computing = false
            pauseSimulation()
        }
    }

    func update(_ document: DocumentInfo) {
        let changed = self.document?.revision != document.revision
            || self.document?.renderedRevision != document.renderedRevision
            || self.document?.canExport != document.canExport
        self.document = document
        if changed { refresh() }
    }

    func refresh(force: Bool = false) {
        guard visible, !changing, let document else { return }
        request?.cancel()
        if !document.canExport {
            result = nil
            computing = document.computing || document.revision != document.renderedRevision
        } else if !force && document.revision == result?.frame.revision {
            computing = false
            return
        } else {
            computing = true
        }
        message = nil
        pauseSimulation()
        let revision = document.revision
        request = Task { [weak self, client] in
            do {
                let options = await client.outputOptions()
                try Task.checkCancellation()
                self?.options = options
                guard document.canExport else { return }
                let result = try await client.prepareOutput(revision)
                try Task.checkCancellation()
                guard let self else { return }
                let first = self.result == nil
                self.result = result
                self.computing = false
                time = first ? duration : min(time, duration)
            } catch is CancellationError {
                return
            } catch {
                guard !Task.isCancelled else { return }
                self?.computing = false
                self?.result = nil
                self?.message = Self.detail(error)
            }
        }
    }

    func changeOptions(_ update: (inout OutputOptions) -> Void,
                       apply: @escaping (OutputOptions) async throws -> Void) {
        guard var options else { return }
        update(&options)
        self.options = options
        request?.cancel()
        saveOptions?.cancel()
        changing = true
        saveOptions = Task { [weak self] in
            do {
                try await Task.sleep(for: .milliseconds(170))
                try await apply(options)
                try Task.checkCancellation()
                self?.changing = false
                self?.refresh(force: true)
            } catch is CancellationError {
                return
            } catch {
                guard !Task.isCancelled else { return }
                self?.changing = false
                self?.refresh(force: true)
                self?.message = Self.detail(error)
            }
        }
    }

    func seek(_ newTime: Double) {
        guard !isPlotting else { return }
        time = min(duration, max(0, newTime))
    }

    func togglePlayback() {
        guard mode == .route, duration > 0, !isPlotting else { return }
        if playing {
            pauseSimulation()
            return
        }
        if time >= duration { time = 0 }
        playing = true
        simulation = Task { [weak self] in
            let clock = ContinuousClock()
            var last = clock.now
            while !Task.isCancelled, let self {
                do { try await Task.sleep(for: .milliseconds(16)) } catch { return }
                let now = clock.now
                let delta = last.duration(to: now).components
                last = now
                seek(time + (Double(delta.seconds) + Double(delta.attoseconds) / 1e18) * speed)
                if time >= duration {
                    playing = false
                    return
                }
            }
        }
    }

    private func pauseSimulation() {
        simulation?.cancel()
        playing = false
    }

    func act(_ action: MachineAction) {
        guard !commandInProgress else { return }
        commandInProgress = true
        machineError = nil
        Task { [weak self, client] in
            do {
                self?.status = try await client.machineAction(action)
                self?.observeMachine()
            } catch {
                self?.machineError = Self.detail(error)
            }
            self?.commandInProgress = false
        }
    }

    func startPlot() {
        guard canPlot else { return }
        pauseSimulation()
        commandInProgress = true
        machineError = nil
        plotted = result
        Task { [weak self, client] in
            do {
                let control = try await client.startPlot()
                guard let self else { control.stop(); return }
                self.control = control
                mode = .route
                panelExpanded = true
                observeMachine()
            } catch {
                self?.machineError = Self.detail(error)
                self?.plotted = nil
            }
            self?.commandInProgress = false
        }
    }

    func pausePlot() { control?.pause() }
    func resumePlot() { control?.resume() }
    func stopPlot() { control?.stop() }

    private func observeMachine() {
        guard machinePoll == nil else { return }
        machinePoll = Task { [weak self, client] in
            while !Task.isCancelled {
                let snapshot = await client.machineStatus()
                guard let self else { return }
                status = snapshot
                if snapshot.phase != .plotting, control != nil {
                    control = nil
                    plotted = nil
                }
                if snapshot.phase == .offline {
                    machinePoll = nil
                    return
                }
                do { try await Task.sleep(for: .milliseconds(140)) } catch { return }
            }
        }
    }

    private static func detail(_ error: Error) -> String {
        if case EngineError.Operation(let detail) = error { return L(detail) }
        return error.localizedDescription
    }
}
