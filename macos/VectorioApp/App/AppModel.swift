import AppKit
import Observation
import UniformTypeIdentifiers

enum Workspace: Int, CaseIterable, Identifiable {
    case design = 1, scenes, photo, model3D, output
    var id: Int { rawValue }
    var name: String {
        switch self {
        case .design: L("Diseño")
        case .scenes: L("Escenas")
        case .photo: L("Foto")
        case .model3D: L("Modelo 3D")
        case .output: L("Salida")
        }
    }

    var symbol: String {
        switch self {
        case .design: "pencil.and.outline"
        case .scenes: "square.on.square"
        case .photo: "photo"
        case .model3D: "cube"
        case .output: "point.topleft.down.to.point.bottomright.curvepath"
        }
    }
}

enum PaperTint: UInt8, CaseIterable {
    case white, ivory, kraft, gray, black

    var name: String {
        switch self {
        case .white: L("Blanco")
        case .ivory: L("Marfil")
        case .kraft: L("Kraft")
        case .gray: L("Gris")
        case .black: L("Negro")
        }
    }

    var rgba: UInt32 {
        switch self {
        case .white: 0xffffffff
        case .ivory: 0xffe8f5fa
        case .kraft: 0xff7daacd
        case .gray: 0xff807a78
        case .black: 0xff181616
        }
    }
}

extension NativeAppearance {
    var name: String {
        switch self {
        case .system: L("Sistema")
        case .light: L("Claro")
        case .dark: L("Oscuro")
        }
    }
}

@Observable @MainActor
final class AppModel {
    let camera = CanvasCamera()
    let interaction = DesignCanvasInteraction()
    let workshops: WorkshopModel
    let volume: VolumeModel
    let output: OutputModel
    private var queuedDesign: [DesignEdit] = []
    private(set) var preferences: NativePreferences?
    private(set) var language = NativeLanguage.system
    var locale: Locale {
        _ = language
        return AppLocalization.locale
    }
    private(set) var preferenceError: String?
    private var preferencesTask: Task<Void, Never>?
    var helpSheet: HelpTopic?
    var machineDialog: MachineDialog?
    private(set) var shapeNames: [String] = []
    private(set) var palettes: [PaletteInfo] = []
    var shapeIndex: UInt32 = 0
    var showsPalettes = false
    var focusText: UInt64?
    var design: DesignInfo? { document?.design }
    var selectedLayers: [UInt64] { design?.selected ?? [] }
    var inks: [InkInfo] { document?.inks ?? [] }
    var activeInk: InkInfo? {
        let index = Int(design?.activeInk ?? 0)
        return inks.indices.contains(index) ? inks[index] : nil
    }
    static let designPasteboard = NSPasteboard.PasteboardType("io.vectorio.layers")
    static let inkPasteboard = NSPasteboard.PasteboardType("io.vectorio.ink")

    private let client: EngineClient
    private let pasteboard: NSPasteboard
    private var lastPacket: UInt64 = 0
    private var refreshPending = false
    private var refreshing = false
    private var recoveryTimer: Task<Void, Never>?
    private var toastTimer: Task<Void, Never>?
    private var started = false
    private var exiting = false
    private var queuedURLs: [URL] = []
    private var openPanelWhenVisible: Bool?
    private var pendingRecovery: RecoveryInfo?
    private var currentAppearance = NativeAppearance.system
    private var metalIssueShown = false
    private(set) var document: DocumentInfo?
    private(set) var canvas: CanvasBuffer?
    private(set) var busy = true
    private(set) var presenting = false
    private(set) var recentURLs: [URL] = []
    private(set) var toast: (String, URL?)?
    weak var window: NSWindow?
    weak var designCanvas: PlotMTKView?
    var reopenWindow: (() -> Void)?

    var workspace = Workspace.design {
        didSet {
            guard workspace != oldValue else { return }
            if [.design, .scenes, .photo, .model3D, .output].contains(workspace) { camera.fit() }
            workshops.enter(workspace, from: oldValue)
            if oldValue == .model3D { volume.leave() }
            if workspace == .model3D { volume.enter() }
            if oldValue == .output || workspace == .output { output.visibility(workspace == .output) }
        }
    }
    var sidebarVisible = true
    var inspectorVisible = true
    var layersSelected = true
    var canAct: Bool { !busy && !presenting && !exiting }
    var canExport: Bool { canAct && document?.canExport == true }
    var tint: PaperTint { PaperTint(rawValue: document?.paperTint ?? 0) ?? .white }
    var appearance: NativeAppearance { currentAppearance }
    var projectURL: URL? { document?.path.map { URL(fileURLWithPath: $0) } }
    var title: String { projectURL?.deletingPathExtension().lastPathComponent ?? L("Sin título") }

    static let projectType = UTType(exportedAs: "io.vectorio.project", conformingTo: .data)

    init() {
        #if DEBUG
        if let name = ProcessInfo.processInfo.environment["VECTORIO_TEST_PASTEBOARD"] {
            pasteboard = NSPasteboard(name: NSPasteboard.Name(name))
        } else {
            pasteboard = .general
        }
        #else
        pasteboard = .general
        #endif
        let observer = NativeObserver()
        let client = EngineClient(observer: observer)
        self.client = client
        workshops = WorkshopModel(client: client)
        volume = VolumeModel(client: client)
        output = OutputModel(client: client)
        observer.model = self
        interaction.model = self
    }

    func start() {
        guard !started else { return }
        started = true
        // Admite un archivo como argumento, igual que el ejecutable de escritorio.
        if let file = CommandLine.arguments.dropFirst().first(where: {
            $0.lowercased().hasSuffix(".vectorio") && FileManager.default.fileExists(atPath: $0)
        }) {
            queuedURLs.append(URL(fileURLWithPath: file))
        }
        Task {
            let settings = await client.preferences()
            applyPreferences(settings)
            let (appearance, recovery, packet) = await client.bootstrap()
            applyAppearance(appearance)
            apply(packet)
            pendingRecovery = recovery
            recentURLs = NSDocumentController.shared.recentDocumentURLs
            busy = false
            drain()
        }
    }

    func scheduleRefresh() {
        guard started, !exiting else { return }
        refreshPending = true
        guard !refreshing else { return }
        refreshing = true
        Task {
            while refreshPending {
                refreshPending = false
                apply(await client.snapshot(known: document))
            }
            refreshing = false
        }
    }

    private func apply(_ packet: EnginePacket) {
        guard packet.order > lastPacket, !exiting else { return }
        lastPacket = packet.order
        document = packet.document
        output.update(packet.document)
        shapeNames = packet.shapes
        if let updated = packet.palettes { palettes = updated }
        if let canvas = packet.canvas { self.canvas = canvas }
        if packet.malformedCanvas {
            canvas = nil
            showError(L("No se pudo mostrar el lienzo."), detail: L("El búfer del dibujo no es válido."))
        }
        let url = projectURL
        if window?.representedURL != url { window?.representedURL = url }
        window?.isDocumentEdited = packet.document.modified
        recoveryTimer?.cancel()
        if let delay = packet.document.nextRecoveryMs {
            recoveryTimer = Task { [weak self] in
                do { try await Task.sleep(for: .milliseconds(Int(delay))) } catch { return }
                self?.scheduleRefresh()
            }
        }
    }

    func openPhotoPanel() {
        guard canAct, let window else { return }
        let panel = NSOpenPanel()
        panel.allowedContentTypes = PhotoFile.types
        panel.canChooseDirectories = false
        panel.allowsMultipleSelection = false
        presenting = true
        panel.beginSheetModal(for: window) { response in
            self.presenting = false
            if response == .OK, let url = panel.url { self.receivePhoto([url]) }
            self.drain()
        }
    }

    func receivePhoto(_ urls: [URL]) {
        guard canAct, let url = urls.first(where: PhotoFile.accepts) else { return }
        workspace = .photo
        workshops.loadPhoto(.file(url.path))
    }

    func reopenPhoto(_ id: UInt64) {
        guard canAct else { return }
        workspace = .photo
        workshops.loadPhoto(.live(id))
    }

    func addSceneToCanvas() {
        guard canAct else { return }
        workshops.finishScene { [weak self] request in
            guard let self, workspace == .scenes else { return }
            run(.addScene(request), failure: L("No se pudo añadir la escena."), then: {
                self.workspace = .design
                self.showToast(L("Escena añadida al lienzo."))
            })
        }
    }

    func addPhotoToCanvas() {
        guard let request = workshops.photoRequest else { return }
        let updating = workshops.photoSnapshot?.replacing == true
        run(.addPhoto(request), failure: L("No se pudo colocar la foto."), onFailure: {
            self.workshops.refreshPhoto()
        }, then: {
            self.workshops.clearPhoto()
            self.workspace = .design
            self.showToast(updating ? L("Foto actualizada en el lienzo.") : L("Foto añadida al lienzo."))
        })
    }

    func openSceneInModel3D() {
        workshops.openVolume { [weak self] in
            guard let self, workspace == .scenes else { return }
            guard let source = workshops.volumeSource else { return }
            workspace = .model3D
            volume.open(.scene(source: source))
        }
    }

    func openVolumePanel() {
        guard canAct, let window else { return }
        let panel = NSOpenPanel()
        panel.title = L("Importar OBJ / STL…")
        panel.allowedContentTypes = VolumeFile.types
        panel.canChooseDirectories = false
        panel.allowsMultipleSelection = false
        presenting = true
        panel.beginSheetModal(for: window) { response in
            self.presenting = false
            if response == .OK { self.receiveVolume(panel.urls) }
            self.drain()
        }
    }

    func receiveVolume(_ urls: [URL]) {
        guard canAct, let url = urls.first(where: VolumeFile.accepts) else { return }
        workspace = .model3D
        volume.open(.file(path: url.path))
    }

    func reopenVolume(_ group: UInt64) {
        guard canAct else { return }
        workspace = .model3D
        volume.open(.existing(group: group))
    }

    func placeVolume() {
        guard let request = volume.placement else { return }
        let replacing = volume.controls?.replacing == true
        run(.addVolume(request), failure: L("No se pudo colocar el modelo 3D."), then: {
            self.volume.reset(reopen: false)
            self.workspace = .design
            self.showToast(replacing ? L("Modelo 3D actualizado en el lienzo.") : L("Modelo 3D añadido al lienzo."))
        })
    }

    func exportVolume() {
        guard canAct, let window, volume.placement != nil else { return }
        let panel = NSSavePanel()
        panel.allowedContentTypes = [.svg]
        panel.nameFieldStringValue = volume.controls?.name ?? L("Modelo 3D")
        presenting = true
        panel.beginSheetModal(for: window) { response in
            self.presenting = false
            if response == .OK, let url = panel.url, let request = self.volume.placement {
                self.run(.exportVolume(request, url.path), failure: L("No se pudo exportar el SVG del modelo 3D."))
            } else {
                self.drain()
            }
        }
    }

    func exportVolumePerPen() {
        guard canAct, let window, volume.placement != nil else { return }
        let panel = NSOpenPanel()
        panel.canChooseFiles = false
        panel.canChooseDirectories = true
        panel.canCreateDirectories = true
        panel.prompt = L("Exportar aquí")
        presenting = true
        panel.beginSheetModal(for: window) { response in
            self.presenting = false
            if response == .OK, let url = panel.url, let request = self.volume.placement {
                self.run(.exportVolumePerPen(request, url.path), failure: L("No se pudo exportar el modelo 3D por rotulador."))
            } else {
                self.drain()
            }
        }
    }

    func changeOutput(_ options: OutputOptions) {
        output.changeOptions({ $0 = options }) { [weak self] value in
            guard let self else { return }
            let (packet, _) = try await client.execute(.outputOptions(value), known: document)
            apply(packet)
        }
    }

    private func applyPreferences(_ value: NativePreferences) {
        let code = switch value.language {
        case .system: nil as String?
        case .spanish: "es"
        case .english: "en"
        }
        AppLocalization.select(code)
        language = value.language
        preferences = value
    }

    func editPreferences(_ edit: PreferencesEdit) {
        preferenceError = nil
        let previous = preferencesTask
        preferencesTask = Task { [weak self, client] in
            await previous?.value
            do {
                let updated = try await client.editPreferences(edit)
                guard let self else { return }
                applyPreferences(updated)
                if case .machine = edit { output.refresh(force: true) }
            } catch {
                self?.preferenceError = self?.errorDetail(error)
            }
        }
    }

    func exportOutput(_ kind: OutputExport) {
        guard canAct, output.canExport, let window else { return }
        let panel = NSSavePanel()
        panel.allowedContentTypes = kind == .plan ? [.json] : [.svg]
        panel.nameFieldStringValue = title + " · " + (kind == .plan ? L("Plan con esperas") : L("Ruta"))
        presenting = true
        panel.beginSheetModal(for: window) { response in
            self.presenting = false
            if response == .OK, let url = panel.url {
                self.run(.exportOutput(kind, url.path), failure: L("No se pudo exportar la salida."))
            } else { self.drain() }
        }
    }

    func confirmPlot() {
        guard canAct, output.canPlot, let window else { return }
        let alert = NSAlert()
        alert.messageText = L("¿Empezar el trazado?")
        alert.informativeText = L("Coloca el papel y comprueba la primera tinta y el origen del carro.")
        alert.addButton(withTitle: L("Trazar"))
        alert.addButton(withTitle: L("Cancelar"))
        presenting = true
        alert.beginSheetModal(for: window) { response in
            self.presenting = false
            if response == .alertFirstButtonReturn { self.output.startPlot() }
            self.drain()
        }
    }

    func setAppearance(_ value: NativeAppearance) {
        guard value != currentAppearance else { return }
        run(.appearance(value), failure: L("No se pudo cambiar la apariencia."),
            then: { self.applyAppearance(value) })
    }

    private func applyAppearance(_ value: NativeAppearance) {
        currentAppearance = value
        switch value {
        case .system: NSApp.appearance = nil
        case .light: NSApp.appearance = NSAppearance(named: .aqua)
        case .dark: NSApp.appearance = NSAppearance(named: .darkAqua)
        }
    }

    func setTint(_ value: PaperTint) { run(.paper(value.rawValue), failure: L("No se pudo cambiar el papel.")) }

    func showMetalFailure() {
        guard !metalIssueShown else { return }
        metalIssueShown = true
        showError(L("No se pudo iniciar Metal."), detail: L("El lienzo necesita un dispositivo Metal y sus shaders."))
    }

    func receive(_ urls: [URL]) {
        queuedURLs.append(contentsOf: urls)
        if window?.isVisible != true { reopenWindow?() }
        drain()
    }

    func drain() {
        guard canAct, let window, window.isVisible else { return }
        if !queuedDesign.isEmpty {
            let edit = queuedDesign.removeFirst()
            run(.design(edit), failure: L("No se pudo aplicar el cambio."), then: {
                if case .textBox = edit {
                    self.inspectorVisible = true
                    self.focusText = self.design?.properties?.id
                } else if case .tool = edit, let canvas = self.designCanvas {
                    canvas.window?.makeFirstResponder(canvas)
                }
            })
            return
        }
        if let recovery = pendingRecovery {
            pendingRecovery = nil
            askToRecover(recovery, in: window)
            return
        }
        if let svgOnly = openPanelWhenVisible {
            openPanelWhenVisible = nil
            openPanel(svgOnly: svgOnly)
            return
        }
        guard !queuedURLs.isEmpty else { return }
        let url = queuedURLs.removeFirst()
        switch url.pathExtension.lowercased() {
        case "obj", "stl":
            receiveVolume([url])
            drain()
        case "svg":
            run(.importSVG(url.path), failure: L("No se pudo importar el SVG."), then: {
                self.workspace = .design
            })
        case "vectorio", "json":
            confirmChange {
                self.run(.open(url.path), failure: L("No se pudo abrir el proyecto."), then: {
                    self.noteRecent(url)
                    self.workspace = .design
                    self.camera.fit()
                })
            }
        default: drain()
        }
    }

    func openPanel(svgOnly: Bool = false) {
        guard canAct else { return }
        guard let window, window.isVisible else {
            openPanelWhenVisible = svgOnly
            reopenWindow?()
            return
        }
        let panel = NSOpenPanel()
        panel.title = svgOnly ? L("Importar SVG…") : L("Abrir proyecto…")
        panel.allowedContentTypes = svgOnly ? [.svg] : [Self.projectType, .json]
        panel.directoryURL = projectURL?.deletingLastPathComponent()
        panel.allowsMultipleSelection = svgOnly
        presenting = true
        panel.beginSheetModal(for: window) { response in
            self.presenting = false
            if response == .OK { self.receive(panel.urls) } else { self.drain() }
        }
    }

    func newDocument() {
        guard canAct else { return }
        if window?.isVisible != true { reopenWindow?() }
        confirmChange {
            self.run(.new, failure: L("No se pudo crear el proyecto."), then: {
                self.workspace = .design
                self.camera.fit()
            })
        }
    }

    func save(asNewFile: Bool = false) {
        guard canAct else { return }
        saveProject(asNewFile: asNewFile) {}
    }

    private func saveProject(asNewFile: Bool = false, then completion: @escaping () -> Void,
                             cancel: @escaping () -> Void = {}) {
        func write(_ url: URL) {
            run(.save(url.path), failure: L("No se pudo guardar el proyecto."), onFailure: cancel, then: {
                self.noteRecent(url)
                self.showToast(L("Proyecto guardado"), url: url)
                completion()
            })
        }
        if let url = projectURL, !asNewFile { write(url); return }
        guard let window else { cancel(); return }
        let panel = NSSavePanel()
        panel.allowedContentTypes = [Self.projectType]
        panel.nameFieldStringValue = title
        panel.directoryURL = projectURL?.deletingLastPathComponent()
        presenting = true
        panel.beginSheetModal(for: window) { response in
            self.presenting = false
            if response == .OK, let url = panel.url { write(url) } else { cancel(); self.drain() }
        }
    }

    func export(_ kind: ExportKind, textID: UInt64? = nil) {
        guard canExport, let window else { return }
        let result: (URL) -> Void = { url in
            self.run(.export(kind, url.path, textID), failure: L("No se pudo exportar el dibujo."))
        }
        presenting = true
        if kind == .svg {
            let panel = NSSavePanel()
            panel.allowedContentTypes = [.svg]
            panel.nameFieldStringValue = title
            panel.directoryURL = projectURL?.deletingLastPathComponent()
            panel.beginSheetModal(for: window) { response in
                self.presenting = false
                if response == .OK, let url = panel.url { result(url) } else { self.drain() }
            }
        } else {
            let panel = NSOpenPanel()
            panel.canChooseDirectories = true
            panel.canChooseFiles = false
            panel.canCreateDirectories = true
            panel.prompt = L("Exportar")
            panel.directoryURL = projectURL?.deletingLastPathComponent()
            panel.beginSheetModal(for: window) { response in
                self.presenting = false
                if response == .OK, let url = panel.url { result(url) } else { self.drain() }
            }
        }
    }

    func edit(_ edit: DesignEdit) {
        guard workspace == .design, !exiting else { return }
        if case .tool = edit { focusText = nil }
        queuedDesign.append(edit)
        drain()
    }

    func copySelection(cut: Bool = false) {
        guard canAct, workspace == .design else { return }
        busy = true
        Task {
            let data = await client.clipboard()
            busy = false
            if let data {
                pasteboard.clearContents()
                if pasteboard.setString(data, forType: Self.designPasteboard), cut { edit(.delete) }
            }
            drain()
        }
    }

    func pasteSelection() {
        guard let data = pasteboard.string(forType: Self.designPasteboard) else { return }
        edit(.paste(data: data))
    }

    var focusedTextResponder: NSResponder? {
        let responder = NSApp.keyWindow?.firstResponder
        return responder is NSTextView || responder is NSTextField ? responder : nil
    }

    func undo() {
        if let editor = focusedTextResponder { editor.undoManager?.undo() }
        else if document?.canUndo == true { run(.undo, failure: L("No se pudo deshacer el cambio.")) }
    }

    func redo() {
        if let editor = focusedTextResponder { editor.undoManager?.redo() }
        else if document?.canRedo == true { run(.redo, failure: L("No se pudo rehacer el cambio.")) }
    }

    func reveal(_ url: URL? = nil) {
        guard let target = url ?? projectURL else { return }
        NSWorkspace.shared.activateFileViewerSelecting([target])
    }

    func closeWindow(_ close: @escaping () -> Void) {
        guard canAct else { return }
        confirmChange {
            self.run(.new, failure: L("No se pudo cerrar el proyecto."), then: close)
        }
    }

    func requestTermination() -> NSApplication.TerminateReply {
        guard canAct else { return .terminateCancel }
        confirmChange(then: {
            self.exiting = true
            self.recoveryTimer?.cancel()
            Task {
                await self.client.finish()
                NSApp.reply(toApplicationShouldTerminate: true)
            }
        }, cancel: {
            NSApp.reply(toApplicationShouldTerminate: false)
        })
        return .terminateLater
    }

    private func confirmChange(then completion: @escaping () -> Void, cancel: @escaping () -> Void = {}) {
        guard document?.modified == true, let window else { completion(); return }
        let alert = NSAlert()
        alert.alertStyle = .warning
        alert.messageText = L("¿Guardar los cambios?")
        alert.informativeText = String(format: L("Los cambios de «%@» se perderán si no los guardas."), title)
        alert.addButton(withTitle: L("Guardar"))
        alert.addButton(withTitle: L("Cancelar"))
        alert.addButton(withTitle: L("Descartar cambios"))
        presenting = true
        alert.beginSheetModal(for: window) { response in
            self.presenting = false
            switch response {
            case .alertFirstButtonReturn: self.saveProject(then: completion, cancel: cancel)
            case .alertThirdButtonReturn: completion()
            default: cancel(); self.drain()
            }
        }
    }

    private func askToRecover(_ copy: RecoveryInfo, in window: NSWindow) {
        let name = copy.documentPath.map { URL(fileURLWithPath: $0).deletingPathExtension().lastPathComponent } ?? L("Sin título")
        let when = Date(timeIntervalSince1970: TimeInterval(copy.timestamp)).formatted(.dateTime.year().month(.abbreviated).day().hour().minute().locale(AppLocalization.locale))
        let alert = NSAlert()
        alert.messageText = L("Recuperar proyecto")
        alert.informativeText = String(format: L("Hay una copia de «%@» guardada el %@."), name, when)
        alert.addButton(withTitle: L("Recuperar"))
        alert.addButton(withTitle: L("Más tarde"))
        alert.addButton(withTitle: L("Descartar"))
        presenting = true
        alert.beginSheetModal(for: window) { response in
            self.presenting = false
            if response == .alertFirstButtonReturn {
                self.run(.restore(copy.path), failure: L("No se pudo recuperar el proyecto."), then: { self.camera.fit() })
            } else if response == .alertThirdButtonReturn {
                self.run(.discard(copy.path), failure: L("No se pudo descartar la copia."))
            } else {
                self.drain()
            }
        }
    }

    private func run(_ action: EngineAction, failure: String,
                     onFailure: @escaping () -> Void = {}, then completion: @escaping () -> Void = {}) {
        guard canAct else { return }
        busy = true
        Task {
            defer { busy = false; drain() }
            do {
                let (packet, exported) = try await client.execute(action, known: document)
                apply(packet)
                switch action {
                case .new, .open, .restore:
                    workshops.reset(workspace: workspace)
                    volume.reset(reopen: false)
                default: break
                }
                if let exported { showToast(L("Dibujo exportado"), url: URL(fileURLWithPath: exported)) }
                completion()
            } catch {
                onFailure()
                showError(failure, detail: errorDetail(error))
            }
        }
    }

    private func errorDetail(_ error: Error) -> String {
        switch error {
        case EngineError.Operation(let detail): L(detail)
        case EngineError.EmptySvg: L("El SVG no contiene trazados.")
        case EngineError.ExportUnavailable: L("El dibujo no está listo para exportar.")
        case EngineError.MissingRecovery: L("La copia de recuperación ya no está disponible.")
        default: error.localizedDescription
        }
    }

    private func showError(_ title: String, detail: String) {
        guard let window else { return }
        let alert = NSAlert()
        alert.alertStyle = .warning
        alert.messageText = title
        alert.informativeText = detail
        alert.addButton(withTitle: L("Aceptar"))
        presenting = true
        alert.beginSheetModal(for: window) { _ in
            self.presenting = false
            self.drain()
        }
    }

    private func noteRecent(_ url: URL) {
        NSDocumentController.shared.noteNewRecentDocumentURL(url)
        recentURLs = NSDocumentController.shared.recentDocumentURLs
    }

    func clearRecent() {
        NSDocumentController.shared.clearRecentDocuments(nil)
        recentURLs = []
    }

    private func showToast(_ string: String, url: URL? = nil) {
        toast = (string, url)
        toastTimer?.cancel()
        toastTimer = Task { [weak self] in
            do { try await Task.sleep(for: .seconds(3.5)) } catch { return }
            self?.toast = nil
        }
    }
}
