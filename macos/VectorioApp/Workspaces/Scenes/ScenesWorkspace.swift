import SwiftUI

struct ScenesSidebar: View {
    let drafts: WorkshopModel
    @State private var search = ""

    private var filtered: [SceneChoice] {
        drafts.sceneCatalog.filter {
            search.isEmpty || sceneName($0.name).localizedStandardContains(search) || L($0.category).localizedStandardContains(search)
        }
    }

    private func sceneName(_ title: String) -> String {
        title.components(separatedBy: " · ").map(L).joined(separator: " · ")
    }

    var body: some View {
        VStack(spacing: 0) {
            TextField(L("Buscar escenas"), text: $search)
                .textFieldStyle(.roundedBorder)
                .padding(12)
            if filtered.isEmpty && !search.isEmpty {
                ContentUnavailableView.search(text: search)
            } else {
                ScrollView {
                    LazyVStack(alignment: .leading, spacing: 5) {
                        ForEach(Array(filtered.enumerated()), id: \.element.id) { index, scene in
                            if index == 0 || filtered[index - 1].category != scene.category {
                                Text(L(scene.category))
                                    .font(.subheadline.weight(.semibold))
                                    .foregroundStyle(.secondary)
                                    .padding(.top, index == 0 ? 2 : 12)
                                    .padding(.leading, 7)
                            }
                            Button { drafts.selectScene(scene.id) } label: {
                                HStack(spacing: 9) {
                                    SceneThumbnail(buffer: drafts.thumbnails[scene.id])
                                        .frame(width: 60, height: 42)
                                        .clipShape(.rect(cornerRadius: 4))
                                        .accessibilityHidden(true)
                                    Text(sceneName(scene.name))
                                        .font(.callout)
                                        .frame(maxWidth: .infinity, alignment: .leading)
                                        .fixedSize(horizontal: false, vertical: true)
                                }
                                .padding(5)
                                .background(drafts.sceneID == scene.id ? Color.accentColor.opacity(0.17) : .clear,
                                            in: .rect(cornerRadius: 7))
                                .contentShape(.rect)
                            }
                            .buttonStyle(.plain)
                            .accessibilityAddTraits(drafts.sceneID == scene.id ? [.isSelected] : [])
                            .task(id: scene.id) { await drafts.loadThumbnail(scene.id) }
                        }
                    }
                    .padding([.horizontal, .bottom], 9)
                }
            }
        }
        .accessibilityLabel(L("Catálogo de escenas"))
    }
}

struct SceneThumbnail: View {
    let buffer: CanvasBuffer?

    var body: some View {
        Canvas { context, size in
            context.fill(Path(CGRect(origin: .zero, size: size)), with: .color(.white))
            guard let buffer else { return }
            let scale = min(size.width / CGFloat(buffer.paper.x), size.height / CGFloat(buffer.paper.y))
            let stride = max(1, buffer.segmentCount / 3_000)
            let paths = buffer.data.withUnsafeBytes { (bytes: UnsafeRawBufferPointer) in
                var paths: [UInt32: Path] = [:]
                func component(_ offset: Int) -> CGFloat {
                    CGFloat(Float(bitPattern: UInt32(littleEndian: bytes.loadUnaligned(fromByteOffset: offset, as: UInt32.self)))) * scale
                }
                for index in Swift.stride(from: 0, to: buffer.segmentCount, by: stride) {
                    let offset = CanvasBuffer.headerSize + index * CanvasBuffer.segmentStride
                    let rgba = UInt32(littleEndian: bytes.loadUnaligned(fromByteOffset: offset + 20, as: UInt32.self))
                    paths[rgba, default: Path()].move(to: CGPoint(x: component(offset), y: component(offset + 4)))
                    paths[rgba, default: Path()].addLine(to: CGPoint(x: component(offset + 8), y: component(offset + 12)))
                }
                return paths
            }
            for (rgba, path) in paths {
                context.stroke(path, with: .color(workshopInkColor(rgba)), lineWidth: 0.45)
            }
        }
    }
}

func workshopInkColor(_ rgba: UInt32) -> Color {
    Color(red: Double(rgba & 255) / 255, green: Double((rgba >> 8) & 255) / 255,
          blue: Double((rgba >> 16) & 255) / 255)
}

struct ScenesInspector: View {
    let model: AppModel
    private var drafts: WorkshopModel { model.workshops }

    var body: some View {
        if let controls = drafts.sceneControls {
            Form {
                Section(L("Variación")) {
                    SceneSeedField(seed: controls.settings.seed) { seed in
                        drafts.changeScene { $0.seed = seed }
                    }
                    Button(L("Aleatorio"), systemImage: "dice") { drafts.randomScene() }
                        .help(L("Genera otra semilla y cambia los parámetros sin candado."))
                }
                ForEach(Array(sections(controls.parameters).enumerated()), id: \.offset) { _, section in
                    Section(section.name.isEmpty ? L("Parámetros") : L(section.name)) {
                        ForEach(section.parameters, id: \.id) { parameter in parameterRow(parameter, controls: controls) }
                    }
                }
                Section(L("Tintas")) {
                    Picker(L("Juego de tintas"), selection: Binding(
                        get: { controls.settings.palette },
                        set: { palette in drafts.changeScene { $0.palette = palette } }
                    )) {
                        Text(L("Tintas del documento")).tag("")
                        ForEach(controls.palettes, id: \.id) { Text(L($0.label)).tag($0.id) }
                    }
                    if controls.maxInks > 0 {
                        Stepper(value: Binding(
                            get: { Int(controls.settings.inkCount) },
                            set: { count in drafts.changeScene { $0.inkCount = UInt32(count) } }
                        ), in: 1...Int(controls.maxInks)) {
                            LabeledContent(L("Rotuladores"), value: controls.settings.inkCount.formatted(.number.locale(AppLocalization.locale)))
                        }
                        ForEach(Array(controls.inks.enumerated()), id: \.offset) { _, ink in
                            Label {
                                LabeledContent(L(ink.name), value: ink.widthMm.formatted(.number.locale(AppLocalization.locale).precision(.fractionLength(0...2))) + " mm")
                            } icon: {
                                Circle().fill(workshopInkColor(ink.rgba)).overlay(Circle().strokeBorder(.primary.opacity(0.2)))
                                    .frame(width: 12, height: 12)
                            }
                        }
                    }
                }
                if controls.hasVolume {
                    Section {
                        Button(L("Abrir en Modelo 3D"), systemImage: "cube") { model.openSceneInModel3D() }
                            .disabled(drafts.sceneBusy)
                    }
                }
            }
            .formStyle(.grouped)
        }
    }

    private func sections(_ parameters: [SceneParameter]) -> [(name: String, parameters: [SceneParameter])] {
        var sections: [(name: String, parameters: [SceneParameter])] = []
        for parameter in parameters {
            if sections.last?.name != parameter.section { sections.append((parameter.section, [])) }
            sections[sections.count - 1].parameters.append(parameter)
        }
        return sections
    }

    private func parameterRow(_ parameter: SceneParameter, controls: SceneControls) -> some View {
        let locked = controls.settings.locks.contains(parameter.id)
        return HStack(alignment: .center, spacing: 8) {
            parameterControl(parameter, value: controls.settings.values[parameter.id] ?? parameter.value)
            Button {
                drafts.changeScene({ settings in
                    if locked { settings.locks.removeAll { $0 == parameter.id } }
                    else { settings.locks.append(parameter.id) }
                }, redraw: false)
            } label: {
                Image(systemName: locked ? "lock.fill" : "lock.open")
                    .foregroundStyle(locked ? Color.accentColor : .secondary)
            }
            .buttonStyle(.borderless)
            .help(locked ? L("Desbloquear en Aleatorio") : L("Bloquear en Aleatorio"))
            .accessibilityLabel((locked ? L("Desbloquear") : L("Bloquear")) + " " + L(parameter.label))
        }
        .help(L(parameter.hint ?? parameter.label))
    }

    @ViewBuilder private func parameterControl(_ parameter: SceneParameter, value: SceneValue) -> some View {
        switch value {
        case .number(let value):
            WorkshopSlider(title: L(parameter.label), value: value, range: parameter.min...parameter.max,
                           step: parameter.step) { set(parameter, .number(value: $0)) }
        case .text(let value):
            Picker(L(parameter.label), selection: Binding(get: { value }, set: { set(parameter, .text(value: $0)) })) {
                ForEach(parameter.options, id: \.id) { Text(L($0.label)).tag($0.id) }
            }
        case .toggle(let value):
            Toggle(L(parameter.label), isOn: Binding(get: { value }, set: { set(parameter, .toggle(value: $0)) }))
        }
    }

    private func set(_ parameter: SceneParameter, _ value: SceneValue) {
        drafts.changeScene { $0.values[parameter.id] = value }
    }
}

private struct SceneSeedField: View {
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

struct WorkshopSlider: View {
    let title: String
    let value: Double
    let range: ClosedRange<Double>
    let step: Double
    var suffix = ""
    let change: (Double) -> Void

    var body: some View {
        VStack(spacing: 2) {
            LabeledContent {
                Text(value.formatted(.number.locale(AppLocalization.locale).precision(.fractionLength(0...2))) + suffix)
                    .monospacedDigit()
                    .foregroundStyle(.secondary)
            } label: { Text(title) }
            slider
                .labelsHidden()
                .accessibilityLabel(title)
        }
    }

    private var increment: Double { max(step, 0.001) }

    private var selection: Binding<Double> {
        Binding(get: { min(max(value, range.lowerBound), range.upperBound) }, set: { change($0) })
    }

    @ViewBuilder private var slider: some View {
        if (range.upperBound - range.lowerBound) / increment <= 24 {
            Slider(value: selection, in: range, step: increment) { Text(title) }
        } else {
            // SwiftUI crea una marca por paso. En controles como Facetas esto
            // bloquearía el layout de AppKit con miles de marcas invisibles.
            Slider(value: Binding(get: { selection.wrappedValue }, set: { snap($0) }), in: range) {
                Text(title)
            }
            .accessibilityAdjustableAction { direction in
                switch direction {
                case .increment: snap(value + increment)
                case .decrement: snap(value - increment)
                @unknown default: break
                }
            }
        }
    }

    private func snap(_ newValue: Double) {
        let lower = range.lowerBound
        let stepped = lower + ((newValue - lower) / increment).rounded() * increment
        change(min(max(stepped, lower), range.upperBound))
    }
}
