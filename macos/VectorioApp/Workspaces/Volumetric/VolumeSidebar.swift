import SwiftUI

struct VolumeSidebar: View {
    let model: AppModel
    @State private var showStyles = false
    @State private var savingStyle = false
    @State private var styleName = ""
    private var volume: VolumeModel { model.volume }

    var body: some View {
        Form {
            Section(L("Estilo")) {
                if let controls = volume.controls {
                    StyleSelectorRow(
                        title: L("Estilo"),
                        value: controls.styleName.isEmpty ? L("Personalizado") : L(controls.styleName),
                        isPresented: $showStyles
                    ) {
                        StyleCatalogPopover(
                            searchPrompt: L("Buscar estilos"),
                            entries: controls.styles.map { style in
                                StyleCatalogEntry(
                                    id: String(style.id),
                                    title: style.saved ? style.name : L(style.name),
                                    category: L(style.category),
                                    subtitle: nil,
                                    selected: controls.styleName == style.name,
                                    deletable: style.saved
                                )
                            },
                            thumbnail: { id in
                                guard let idx = Int(id), volume.thumbnails.indices.contains(idx) else { return nil }
                                return volume.thumbnails[idx]
                            },
                            onAppearEntry: { _ in await volume.loadThumbnails() },
                            onSelect: { id in
                                if let idx = UInt32(id) { volume.edit(.style(style: idx)) }
                                showStyles = false
                            },
                            onDelete: { id in
                                if let idx = UInt32(id) { volume.edit(.deleteStyle(style: idx)) }
                            }
                        )
                    }
                    Button(L("Guardar estilo…"), systemImage: "bookmark") {
                        styleName = ""
                        savingStyle = true
                    }
                    .popover(isPresented: $savingStyle, arrowEdge: .trailing) {
                        HStack(spacing: 10) {
                            TextField(L("Nombre del estilo"), text: $styleName).onSubmit(saveStyle)
                            Button(L("Guardar"), action: saveStyle)
                                .disabled(styleName.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty)
                        }
                        .padding(14)
                        .frame(width: 290)
                    }
                }
            }

            Section(L("Modelo")) {
                Button(L("Importar OBJ / STL…"), systemImage: "square.and.arrow.down") { model.openVolumePanel() }
                    .disabled(!model.canAct)
                Picker(L("Figura"), selection: Binding(
                    get: { volume.controls?.primitive.map { "prim:\($0)" } ?? "file" },
                    set: { tag in
                        if let primitive = VolumePrimitive.catalog.first(where: { "prim:\($0)" == tag }) {
                            volume.open(.primitive(primitive: primitive))
                        }
                    }
                )) {
                    if let controls = volume.controls, controls.primitive == nil {
                        Text(controls.name).tag("file")
                    }
                    ForEach(VolumePrimitive.catalog, id: \.self) { primitive in
                        Text(primitive.label).tag("prim:\(primitive)")
                    }
                }
                if let controls = volume.controls, let settings = volume.settings {
                    Picker(L("Calidad"), selection: binding(\.quality, settings)) {
                        Text(L("Interactiva")).tag(VolumeQuality.interactive)
                        Text(L("Detallada")).tag(VolumeQuality.detailed)
                        Text(L("Malla original")).tag(VolumeQuality.original)
                    }
                    meshReport(controls.report)
                    DisclosureGroup(L("Ajustes del modelo")) {
                        slider(L("Ancho"), \.modelScaleX, settings, 0.05...10, 0.05, logarithmic: true)
                        slider(L("Fondo"), \.modelScaleY, settings, 0.05...10, 0.05, logarithmic: true)
                        slider(L("Alto"), \.modelScaleZ, settings, 0.05...10, 0.05, logarithmic: true)
                        slider(L("Rotación X"), \.modelRotX, settings, -180...180, 1, "°")
                        slider(L("Rotación Y"), \.modelRotY, settings, -180...180, 1, "°")
                        slider(L("Rotación Z"), \.modelRotZ, settings, -180...180, 1, "°")
                        slider(L("Simplificar"), \.simplifyMm, settings, 0...1, 0.01, " mm")
                        VolumeSeedRow(seed: settings.seed) { next in
                            volume.change { $0.seed = next }
                        }
                    }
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
            LazyVGrid(columns: [GridItem(.flexible()), GridItem(.flexible())], spacing: 6) {
                preset("Superior", yaw: 0, elev: 89.99)
                preset("Frontal", yaw: -90, elev: 0.01)
                preset("Lateral", yaw: 0, elev: 0.01)
                preset("Isométrica", yaw: 45, elev: 35.26438968)
            }
            .buttonStyle(.bordered)
            .controlSize(.small)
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
        Button {
            volume.change { $0.yaw = yaw; $0.elevation = elev }
        } label: {
            Text(L(title)).frame(maxWidth: .infinity)
        }
    }

    private func paper(_ settings: VolumeSettings) -> some View {
        Section(L("Papel")) {
            DisclosureGroup(L("Composición del papel")) {
                PaperPresetPicker(currentName: settings.paper.name,
                                  presets: volume.papers.isEmpty ? PaperPresetPicker.standardPresets : volume.papers) { paper in
                    volume.change { $0.paper = paper }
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
                        _ range: ClosedRange<Double>, _ step: Double, _ suffix: String = "",
                        logarithmic: Bool = false) -> some View {
        WorkshopSlider(title: label, value: settings[keyPath: path], range: range, step: step,
                       suffix: suffix, logarithmic: logarithmic) { value in
            volume.change { $0[keyPath: path] = value }
        }
    }

    private func binding<Value>(_ path: WritableKeyPath<VolumeSettings, Value>, _ settings: VolumeSettings) -> Binding<Value> {
        Binding(get: { (volume.settings ?? settings)[keyPath: path] },
                set: { value in volume.change { $0[keyPath: path] = value } })
    }
}

private struct VolumeSeedRow: View {
    let seed: UInt64
    let change: (UInt64) -> Void
    @State private var text = ""
    @FocusState private var focused: Bool

    var body: some View {
        TextField(L("Semilla"), text: $text)
            .multilineTextAlignment(.trailing)
            .monospacedDigit()
            .focused($focused)
            .onAppear { text = String(seed) }
            .onChange(of: seed) { _, value in text = String(value) }
            .onSubmit(commit)
            .onChange(of: focused) { _, focused in if !focused { commit() } }
    }

    private func commit() {
        let value = UInt64(text) ?? seed
        text = String(value)
        if value != seed { change(value) }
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
