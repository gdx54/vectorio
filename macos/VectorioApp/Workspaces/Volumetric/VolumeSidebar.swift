import SwiftUI

struct VolumeSidebar: View {
    let model: AppModel
    @State private var showStyles = false
    @State private var savingStyle = false
    @State private var styleName = ""
    private var volume: VolumeModel { model.volume }

    var body: some View {
        Form {
            Section(L("Escena")) {
                if let controls = volume.controls {
                    Button { showStyles.toggle() } label: {
                        LabeledContent(L("Estilo")) {
                            HStack(spacing: 5) {
                                Text(controls.styleName.isEmpty ? L("Personalizado") : L(controls.styleName))
                                Image(systemName: "chevron.up.chevron.down").font(.caption2)
                                    .accessibilityHidden(true)
                            }
                        }
                    }
                    .buttonStyle(.borderless)
                    .popover(isPresented: $showStyles, arrowEdge: .trailing) {
                        VolumeStylePicker(volume: volume, choose: { id in
                            volume.edit(.style(style: id))
                            showStyles = false
                        })
                    }
                    Button(L("Guardar estilo…"), systemImage: "bookmark") {
                        styleName = ""
                        savingStyle = true
                    }
                    .popover(isPresented: $savingStyle, arrowEdge: .trailing) {
                        HStack(spacing: 10) {
                            TextField(L("Nombre del estilo"), text: $styleName).onSubmit(saveStyle)
                            Button(L("Guardar"), action: saveStyle).disabled(styleName.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty)
                        }
                        .padding(14)
                        .frame(width: 290)
                    }
                }
                Button(L("Importar OBJ / STL…"), systemImage: "square.and.arrow.down") { model.openVolumePanel() }
                    .disabled(!model.canAct)
                Menu {
                    ForEach(VolumePrimitive.catalog, id: \.self) { primitive in
                        Button(primitive.label) { volume.open(.primitive(primitive: primitive)) }
                    }
                } label: {
                    LabeledContent(L("Modelo"), value: volume.controls.map { $0.primitive?.label ?? $0.name } ?? L("Elegir…"))
                }
                if let controls = volume.controls, let settings = volume.settings {
                    Picker(L("Calidad"), selection: binding(\.quality, settings)) {
                        Text(L("Interactiva")).tag(VolumeQuality.interactive)
                        Text(L("Detallada")).tag(VolumeQuality.detailed)
                        Text(L("Malla original")).tag(VolumeQuality.original)
                    }
                    meshReport(controls.report)
                }
            }
            if let settings = volume.settings {
                camera(settings)
                Section(L("Luz")) {
                    DisclosureGroup(L("Dirección de la luz")) {
                        slider(L("Azimut"), \.lightYaw, settings, -180...180, 1, "°")
                        slider(L("Elevación"), \.lightElevation, settings, 5...85, 1, "°")
                    }
                }
                paper(settings)
            }
        }
        .formStyle(.grouped)
        .disabled(volume.loading)
    }

    private func saveStyle() {
        let name = styleName.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !name.isEmpty else { return }
        volume.edit(.saveStyle(name: name))
        savingStyle = false
    }

    private func meshReport(_ report: VolumeMeshReport) -> some View {
        DisclosureGroup(L("Informe de malla")) {
            LabeledContent(L("Vértices"), value: report.vertices.formatted(.number.locale(AppLocalization.locale)))
            LabeledContent(L("Triángulos"), value: report.faces.formatted(.number.locale(AppLocalization.locale)))
            if let working = volume.result?.preview.workingFaces, working < report.faces {
                LabeledContent(L("Triángulos de trabajo"), value: working.formatted(.number.locale(AppLocalization.locale)))
            }
            if report.removed > 0 { LabeledContent(L("Caras omitidas"), value: report.removed.formatted(.number.locale(AppLocalization.locale))) }
            if report.boundaryEdges > 0 { LabeledContent(L("Aristas de frontera"), value: report.boundaryEdges.formatted(.number.locale(AppLocalization.locale))) }
            if report.nonManifoldEdges > 0 { LabeledContent(L("Aristas no manifold"), value: report.nonManifoldEdges.formatted(.number.locale(AppLocalization.locale))) }
        }
        .monospacedDigit()
    }

    private func camera(_ settings: VolumeSettings) -> some View {
        Section(L("Cámara")) {
            Menu(L("Orientación")) {
                preset("Superior", yaw: 0, elev: 89.99)
                preset("Frontal", yaw: -90, elev: 0.01)
                preset("Lateral", yaw: 0, elev: 0.01)
                preset("Isométrica", yaw: 45, elev: 35.26438968)
            }
            .disabled(volume.locked || settings.sheet == .orthographic)
            Toggle(L("Bloquear cámara"), isOn: Binding(get: { volume.locked }, set: { volume.locked = $0 }))
            Toggle(L("Mostrar ejes"), isOn: Binding(get: { volume.showAxes }, set: { volume.showAxes = $0 }))
            DisclosureGroup(L("Proyección y ángulos")) {
                Picker(L("Proyección"), selection: binding(\.perspective, settings)) {
                    Text(L("Ortográfica")).tag(false)
                    Text(L("Perspectiva")).tag(true)
                }
                if settings.perspective && settings.sheet != .orthographic {
                    slider(L("Distancia focal"), \.distance, settings, 0.6...20, 0.1)
                    slider(L("Plano cercano"), \.near, settings, 0.01...1, 0.01)
                }
                slider(L("Azimut"), \.yaw, settings, -180...180, 1, "°")
                slider(L("Elevación"), \.elevation, settings, 0.01...89.99, 0.01, "°")
            }
            .disabled(volume.locked || settings.sheet == .orthographic)
        }
    }

    private func preset(_ title: String, yaw: Double, elev: Double) -> some View {
        Button(L(title)) { volume.change { $0.yaw = yaw; $0.elevation = elev } }
    }

    private func paper(_ settings: VolumeSettings) -> some View {
        Section(L("Papel")) {
            DisclosureGroup(L("Composición del papel")) {
                Menu(L(settings.paper.name)) {
                    ForEach(volume.papers, id: \.name) { paper in
                        Button(L(paper.name)) { volume.change { $0.paper = paper } }
                    }
                }
                let margin = min(60, min(settings.paper.width, settings.paper.height) * 0.4)
                slider(L("Margen"), \.paper.margin, settings, 0...margin, 0.5, " mm")
                Picker(L("Vistas en la hoja"), selection: binding(\.sheet, settings)) {
                    Text(L("Una vista")).tag(VolumeSheet.single)
                    Text(L("Vistas ortográficas")).tag(VolumeSheet.orthographic)
                    Text(L("Giro completo")).tag(VolumeSheet.turntable)
                }
                if settings.sheet == .turntable {
                    Stepper(value: binding(\.viewCount, settings), in: 2...12) {
                        LabeledContent(L("Número de vistas"), value: settings.viewCount.formatted(.number.locale(AppLocalization.locale)))
                    }
                }
                if settings.sheet != .single {
                    slider(L("Separación de vistas"), \.viewGap, settings, 0...30, 0.5, " mm")
                }
                slider(L("Escala"), \.zoom, settings, 0.05...3, 0.01)
                slider(L("Giro en el papel"), \.paperRotation, settings, -180...180, 1, "°")
                DesignNumberRow(label: "Posición X (mm)", value: settings.positionX) { position in
                    volume.change { $0.positionX = position }
                }
                DesignNumberRow(label: "Posición Y (mm)", value: settings.positionY) { position in
                    volume.change { $0.positionY = position }
                }
                Button(L("Centrar dibujo")) {
                    volume.change { $0.zoom = 0.88; $0.paperRotation = 0; $0.positionX = 0; $0.positionY = 0 }
                }
            }
        }
    }

    private func slider(_ label: String, _ path: WritableKeyPath<VolumeSettings, Double>, _ settings: VolumeSettings,
                        _ range: ClosedRange<Double>, _ step: Double, _ suffix: String = "") -> some View {
        WorkshopSlider(title: label, value: settings[keyPath: path], range: range, step: step, suffix: suffix) { value in
            volume.change { $0[keyPath: path] = value }
        }
    }

    private func binding<Value>(_ path: WritableKeyPath<VolumeSettings, Value>, _ settings: VolumeSettings) -> Binding<Value> {
        Binding(get: { (volume.settings ?? settings)[keyPath: path] },
                set: { value in volume.change { $0[keyPath: path] = value } })
    }
}

private struct VolumeStylePicker: View {
    let volume: VolumeModel
    let choose: (UInt32) -> Void
    @State private var query = ""

    var body: some View {
        let styles = (volume.controls?.styles ?? []).filter {
            query.isEmpty || L($0.name).localizedStandardContains(query) || L($0.category).localizedStandardContains(query)
        }
        VStack(spacing: 8) {
            TextField(L("Buscar estilos"), text: $query).textFieldStyle(.roundedBorder)
            if styles.isEmpty {
                ContentUnavailableView.search(text: query)
            } else {
                ScrollView {
                    LazyVStack(alignment: .leading, spacing: 5) {
                        ForEach(Array(styles.enumerated()), id: \.element.id) { index, style in
                            if index == 0 || styles[index - 1].category != style.category {
                                Text(L(style.category)).font(.subheadline.weight(.semibold))
                                    .foregroundStyle(.secondary).padding(.top, 6)
                            }
                            Button { choose(style.id) } label: {
                                HStack(spacing: 10) {
                                    let i = Int(style.id)
                                    SceneThumbnail(buffer: volume.thumbnails.indices.contains(i) ? volume.thumbnails[i] : nil)
                                        .frame(width: 60, height: 42).clipShape(.rect(cornerRadius: 4))
                                        .accessibilityHidden(true)
                                    Text(style.saved ? style.name : L(style.name))
                                    Spacer()
                                    if volume.controls?.styleName == style.name { Image(systemName: "checkmark") }
                                }
                                .contentShape(.rect)
                            }
                            .buttonStyle(.plain)
                            .contextMenu {
                                if style.saved {
                                    Button(L("Eliminar estilo"), role: .destructive) { volume.edit(.deleteStyle(style: style.id)) }
                                }
                            }
                        }
                    }
                }
            }
        }
        .padding(12)
        .frame(width: 320, height: 435)
        .task(id: volume.controls?.styles.count) { await volume.loadThumbnails() }
    }
}

extension VolumePrimitive {
    static let catalog: [Self] = [.cube, .sphere, .cylinder, .cone, .plane, .torus, .assembly]

    var label: String {
        switch self {
        case .cube: L("Cubo / prisma")
        case .sphere: L("Esfera")
        case .cylinder: L("Cilindro")
        case .cone: L("Cono")
        case .plane: L("Plano")
        case .torus: L("Toroide")
        case .assembly: L("Composición de volúmenes")
        }
    }
}
