import SwiftUI

struct MainWindowView: View {
    @Bindable var model: AppModel
    @Environment(\.openWindow) private var openWindow

    var body: some View {
        NavigationSplitView(columnVisibility: Binding(
            get: { model.sidebarVisible ? .all : .detailOnly },
            set: { model.sidebarVisible = $0 != .detailOnly }
        )) {
            sidebarContent
                .accessibilityElement(children: .contain)
                .accessibilityLabel(L("Barra lateral"))
                .navigationSplitViewColumnWidth(min: 240, ideal: 250, max: 280)
        } detail: {
            viewport
                .inspector(isPresented: $model.inspectorVisible) {
                    inspectorContent
                        .accessibilityElement(children: .contain)
                        .accessibilityLabel(L("Inspector"))
                        .inspectorColumnWidth(min: 280, ideal: 290, max: 310)
                }
        }
        .id(model.language)
        .environment(\.locale, model.locale)
        .sheet(isPresented: $model.showsPalettes) { DesignPalettesSheet(model: model) }
        .sheet(item: $model.helpSheet) { HelpSheet(topic: $0, model: model) }
        .sheet(item: $model.machineDialog) { MachineActionSheet(kind: $0, model: model) }
        .onChange(of: model.output.status?.waitingPen) { _, pen in
            if pen != nil { model.machineDialog = .ink }
            else if model.machineDialog == .ink { model.machineDialog = nil }
        }
        .onChange(of: model.output.status?.dryingSeconds != nil) { _, drying in
            if drying && model.machineDialog == nil { model.machineDialog = .drying }
            else if !drying && model.machineDialog == .drying { model.machineDialog = nil }
        }
        .navigationTitle(model.title)
        .navigationSubtitle(model.document?.modified == true ? L("Sin guardar") : "")
        .toolbar {
            ToolbarItem(placement: .principal) {
                Picker(L("Espacio de trabajo"), selection: $model.workspace) {
                    ForEach(Workspace.allCases) { space in Text(space.name).tag(space) }
                }
                .id(model.language)
                .pickerStyle(.segmented)
                .labelsHidden()
                .accessibilityLabel(L("Espacio de trabajo"))
            }
            ToolbarItem(placement: .primaryAction) { primaryAction }
            if model.workspace == .scenes, model.workshops.sceneControls?.hasVolume == true {
                ToolbarItem(placement: .primaryAction) {
                    Menu {
                        Button(L("Abrir en Modelo 3D"), systemImage: "cube") { model.openSceneInModel3D() }
                            .disabled(model.workshops.sceneBusy)
                    } label: { Label(L("Acciones de escena"), systemImage: "ellipsis") }
                    .menuIndicator(.hidden)
                }
            }
            if model.workspace == .model3D {
                ToolbarItem(placement: .primaryAction) {
                    Menu {
                        Button(L("Exportar SVG del modelo 3D…")) { model.exportVolume() }
                            .disabled(!model.canAct || model.volume.placement == nil)
                        Button(L("Exportar un SVG por rotulador (modelo 3D)…")) { model.exportVolumePerPen() }
                            .disabled(!model.canAct || model.volume.placement == nil)
                    } label: { Label(L("Acciones del modelo 3D"), systemImage: "ellipsis") }
                    .menuIndicator(.hidden)
                }
            }
            ToolbarItem(placement: .primaryAction) {
                Button { model.inspectorVisible.toggle() } label: {
                    Label(L("Inspector"), systemImage: "sidebar.trailing")
                }
                .accessibilityLabel(model.inspectorVisible ? L("Ocultar inspector") : L("Mostrar inspector"))
                .help(model.inspectorVisible ? L("Ocultar inspector") : L("Mostrar inspector"))
            }
        }
        .background(WindowConnection(model: model))
        .frame(minWidth: 980, minHeight: 620)
        .onAppear {
            let open = openWindow
            model.reopenWindow = { open(id: "vectorio") }
            model.start()
            model.drain()
        }
    }

    @ViewBuilder private var primaryAction: some View {
        switch model.workspace {
        case .design:
            Menu {
                ProjectExportItems(model: model)
            } label: {
                Text(L("Exportar"))
            }
            .menuStyle(.button)
            .buttonStyle(.borderedProminent)
            .tint(.accentColor)
            .disabled(!model.canExport)
            .help(model.canExport ? L("Exportar el dibujo") : L("Abre o importa un dibujo con trazos para exportarlo."))
        case .scenes:
            Button(L("Añadir al lienzo")) { model.addSceneToCanvas() }
                .buttonStyle(.borderedProminent)
                .disabled(!model.canAct || !model.workshops.sceneReady || model.workshops.sceneBusy)
        case .photo:
            Button(model.workshops.photoSnapshot?.replacing == true ? L("Actualizar en el lienzo") : L("Añadir al lienzo")) {
                model.addPhotoToCanvas()
            }
            .buttonStyle(.borderedProminent)
            .disabled(!model.canAct || model.workshops.photoRequest == nil)
        case .model3D:
            Button(model.volume.controls?.replacing == true ? L("Actualizar en el lienzo") : L("Añadir al lienzo")) {
                model.placeVolume()
            }
            .buttonStyle(.borderedProminent)
            .disabled(!model.canAct || model.volume.placement == nil)
        case .output:
            if model.output.machinePhase == .ready {
                Button(L("Trazar")) { model.confirmPlot() }
                    .buttonStyle(.borderedProminent)
                    .disabled(!model.canAct || !model.output.canPlot)
            } else {
                Menu(L("Exportar salida")) { OutputExportButtons(model: model) }
                    .menuStyle(.button)
                    .buttonStyle(.borderedProminent)
                    .disabled(!model.canAct || !model.output.canExport)
            }
        }
    }

    private var viewport: some View {
        Group {
            if model.workspace == .model3D { VolumeViewport(model: model) }
            else if model.workspace == .output { OutputViewport(model: model) }
            else { flatViewport }
        }
        .overlay(alignment: .topLeading) {
            if model.workspace == .design { DesignToolStrip(model: model).padding(12) }
        }
        .overlay(alignment: .bottom) {
            VStack(spacing: 8) {
                if model.workspace == .photo || model.workspace == .scenes || model.workspace == .model3D {
                    workshopStatus
                }
                if model.workspace == .output, model.output.display != nil {
                    OutputPlaybackPanel(output: model.output)
                }
                ZoomCapsule(model: model)
            }
        }
        .overlay(alignment: .top) {
            VStack(spacing: 8) {
                if model.workspace == .photo, model.workshops.photoSnapshot != nil {
                    PhotoModePicker(drafts: model.workshops)
                }
                if model.workspace == .output {
                    OutputModePicker(output: model.output)
                }
                if model.workspace == .model3D, model.volume.mesh != nil {
                    VolumeModePicker(volume: model.volume)
                }
                if let (message, url) = model.toast {
                    HStack(spacing: 10) {
                        Text(message)
                        if let url {
                            Button(L("Mostrar en Finder")) { model.reveal(url) }.buttonStyle(.borderless)
                        }
                    }
                    .font(.callout)
                    .padding(.vertical, 7)
                    .padding(.horizontal, 12)
                    .modifier(CanvasGlass())
                }
            }
            .padding(.top, 12)
        }
    }

    private var flatViewport: some View {
        ZStack {
            ZStack {
                flatCanvas
                if model.workspace == .design { DesignOverlay(model: model) }
            }
            .ignoresSafeArea(edges: .top)
            if model.workspace == .design {
                if model.document?.layers.isEmpty == true && model.design?.tool == .objects {
                    DesignEmptyState(model: model)
                }
            } else if model.workspace == .photo {
                if model.workshops.photoSnapshot == nil && !model.workshops.photoLoading {
                    PhotoEmptyState(model: model)
                }
            } else if model.workspace != .scenes {
                Label(model.workspace.name, systemImage: model.workspace.symbol)
                    .font(.headline)
                    .foregroundStyle(.secondary)
                    .padding(.vertical, 10)
                    .padding(.horizontal, 14)
                    .background(.regularMaterial, in: .capsule)
            }
        }
    }

    private var flatCanvas: MetalCanvasView {
        let photo = model.workspace == .photo
        let design = model.workspace == .design
        let randomize: (() -> Void)? = model.workspace == .scenes ? { model.workshops.randomScene() } : nil
        return MetalCanvasView(buffer: viewportBuffer, camera: model.camera, paperColor: model.tint.rgba,
                               interaction: design ? model.interaction : nil,
                               photoFrame: photo ? model.workshops.photoFrame : nil,
                               photoDisplay: model.workshops.photoDisplay, acceptsPhotos: photo,
                               onRandomize: randomize, onDrop: { urls in
                                   if photo { model.receivePhoto(urls) } else { model.receive(urls) }
                               }, onFailure: { model.showMetalFailure() })
    }

    private var viewportBuffer: CanvasBuffer? {
        switch model.workspace {
        case .design: model.canvas
        case .scenes: model.workshops.sceneCanvas
        case .photo: model.workshops.photoFrame?.canvas
        default: nil
        }
    }

    @ViewBuilder private var workshopStatus: some View {
        let photo = model.workspace == .photo
        let spatial = model.workspace == .model3D
        let busy = spatial ? model.volume.loading || model.volume.rendering
            : photo ? model.workshops.photoBusy || model.workshops.photoLoading : model.workshops.sceneBusy
        let message = spatial ? model.volume.message : photo ? model.workshops.photoMessage : model.workshops.sceneMessage
        let pending = spatial && model.volume.loading ? L("Abriendo modelo 3D…")
            : photo && model.workshops.photoLoading ? L("Abriendo imagen…") : L("Calculando el borrador…")
        if busy || message != nil {
            HStack(spacing: 7) {
                if busy { ProgressView().controlSize(.small).accessibilityLabel(L("Calculando el borrador")) }
                Text(message ?? pending)
                    .font(.callout)
            }
            .padding(.horizontal, 12)
            .padding(.vertical, 7)
            .modifier(CanvasGlass())
        }
    }

    @ViewBuilder private var sidebarContent: some View {
        switch model.workspace {
        case .design: DesignSidebar(model: model)
        case .scenes: ScenesSidebar(drafts: model.workshops)
        case .photo: PhotoSidebar(model: model)
        case .model3D: VolumeSidebar(model: model)
        case .output: OutputSidebar(model: model)
        }
    }

    @ViewBuilder private var inspectorContent: some View {
        switch model.workspace {
        case .design: DesignInspector(model: model)
        case .scenes: ScenesInspector(model: model)
        case .photo: PhotoInspector(drafts: model.workshops)
        case .model3D: VolumeInspector(volume: model.volume)
        case .output: OutputInspector(model: model)
        }
    }
}
