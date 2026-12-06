import SwiftUI
import UniformTypeIdentifiers

enum PhotoFile {
    static let extensions = ["jpg", "jpeg", "png", "tif", "tiff", "webp", "bmp", "gif"]
    static var types: [UTType] { extensions.compactMap { UTType(filenameExtension: $0) } }

    static func accepts(_ url: URL) -> Bool {
        url.isFileURL && extensions.contains(url.pathExtension.lowercased())
    }
}

struct PhotoEmptyState: View {
    let model: AppModel

    var body: some View {
        EmptyCanvasState(
            symbol: "photo.badge.plus",
            title: L("Convierte una foto en trazos"),
            subtitle: L("Suelta una imagen sobre el lienzo o ábrela para probar los estilos con miniaturas en vivo."),
            tint: model.tint
        ) {
            Button(L("Abrir imagen…"), systemImage: "photo") { model.openPhotoPanel() }
        }
    }
}

struct PhotoModePicker: View {
    @Bindable var drafts: WorkshopModel

    var body: some View {
        Picker(L("Vista de la foto"), selection: $drafts.photoDisplay) {
            ForEach(PhotoDisplay.allCases) { mode in Text(mode.title).tag(mode) }
        }
        .pickerStyle(.segmented)
        .labelsHidden()
        .accessibilityLabel(L("Vista de la foto"))
        .fixedSize()
        .padding(5)
        .modifier(CanvasGlass())
    }
}

struct PhotoSidebar: View {
    let model: AppModel
    @State private var showStyles = false
    @State private var colorExpanded = false
    private var drafts: WorkshopModel { model.workshops }

    var body: some View {
        if let snapshot = drafts.photoSnapshot {
            Form {
                Section(L("Estilo")) {
                    StyleSelectorRow(
                        title: L("Estilo"),
                        value: L(snapshot.styleLabel),
                        isPresented: $showStyles
                    ) {
                        StyleCatalogPopover(
                            searchPrompt: L("Buscar estilos"),
                            entries: drafts.photoStyles.map { style in
                                StyleCatalogEntry(
                                    id: style.id,
                                    title: L(style.name),
                                    category: L(style.category),
                                    subtitle: L(style.help),
                                    selected: style.id == snapshot.styleId,
                                    deletable: false
                                )
                            },
                            thumbnail: { id in drafts.photoThumbnails[id] },
                            onAppearEntry: { id in await drafts.loadPhotoThumbnail(id) },
                            onSelect: { id in
                                drafts.editPhoto(.selectStyle(styleId: id))
                                showStyles = false
                            },
                            onDelete: nil
                        )
                    }
                    Text(L(snapshot.styleHelp))
                        .font(.caption)
                        .foregroundStyle(.secondary)
                    if let mixHelp = snapshot.mixHelp {
                        Text(L(mixHelp))
                            .font(.caption)
                            .foregroundStyle(.secondary)
                    }
                    if snapshot.passes.count > 1 {
                        ForEach(Array(snapshot.passes.enumerated()), id: \.offset) { index, pass in
                            passRow(pass, index: index, selected: Int(snapshot.selectedPass) == index,
                                    canRemove: snapshot.passes.count > 1)
                        }
                    }
                    Button(L("Añadir otro estilo encima"), systemImage: "plus") {
                        drafts.editPhoto(.addPass)
                    }
                    .help(L("Dibuja otro estilo sobre este con la misma foto: por ejemplo, tinta sobre manchas de color."))
                }

                Section(L("Imagen")) {
                    Label(snapshot.name, systemImage: "photo").lineLimit(2)
                    Button(L("Abrir otra imagen…"), systemImage: "photo.on.rectangle") { model.openPhotoPanel() }
                    WorkshopSlider(
                        title: L("Área útil"),
                        value: snapshot.sizePercent,
                        range: 10...100,
                        step: 1,
                        suffix: " %"
                    ) { value in
                        drafts.editPhoto(.setSize(percent: value), debounce: true)
                    }
                }

                Section {
                    DisclosureGroup(isExpanded: $colorExpanded) {
                        HistogramView(values: drafts.photoFrame?.preview.histogram ?? [])
                        Toggle(L("Niveles automáticos"), isOn: adjustBinding(\.autoLevels, snapshot.adjust))
                            .help(L("Estira la luz para que lo más oscuro sea negro y lo más claro blanco"))
                        adjustSlider(L("Brillo"), \.brightness, snapshot.adjust, -1...1)
                        adjustSlider(L("Contraste"), \.contrast, snapshot.adjust, -1...1)
                        adjustSlider(L("Tonos medios"), \.midtones, snapshot.adjust, -1...1)
                        adjustSlider(L("Saturación"), \.saturation, snapshot.adjust, 0...2, percent: true)
                        adjustSlider(L("Tono"), \.hue, snapshot.adjust, -180...180, step: 1, suffix: "°")
                        adjustSlider(L("Temperatura"), \.warmth, snapshot.adjust, -1...1)
                        HStack(spacing: 6) {
                            Button(L("B/N")) { drafts.editPhoto(.applyColorPreset(preset: "bw")) }
                            Button(L("Vivo")) { drafts.editPhoto(.applyColorPreset(preset: "vivid")) }
                            Button(L("Suave")) { drafts.editPhoto(.applyColorPreset(preset: "soft")) }
                        }
                        .buttonStyle(.bordered)
                        .controlSize(.small)
                        Button(L("Restablecer")) { drafts.editPhoto(.applyColorPreset(preset: "reset")) }
                            .disabled(snapshot.adjust.isIdentity)
                    } label: {
                        HStack(spacing: 6) {
                            Text(L("Color de la foto"))
                            if !snapshot.adjust.isIdentity {
                                Circle().fill(Color.accentColor).frame(width: 6, height: 6)
                            }
                        }
                    }
                }
            }
            .formStyle(.grouped)
            .disabled(drafts.photoLoading)
        }
    }

    private func passRow(_ pass: PhotoPassSummary, index: Int, selected: Bool, canRemove: Bool) -> some View {
        HStack(spacing: 8) {
            Button {
                drafts.editPhoto(.togglePass(index: UInt32(index)))
            } label: {
                Image(systemName: pass.visible ? "eye" : "eye.slash")
                    .foregroundStyle(pass.visible ? .primary : .secondary)
            }
            .buttonStyle(.plain)
            .accessibilityLabel(pass.visible ? L("Ocultar estilo") : L("Mostrar estilo"))
            Button {
                drafts.editPhoto(.selectPass(index: UInt32(index)))
            } label: {
                Text("\(index + 1) · \(L(pass.styleLabel))")
                    .lineLimit(1)
                    .frame(maxWidth: .infinity, alignment: .leading)
            }
            .buttonStyle(.plain)
            .accessibilityAddTraits(selected ? [.isSelected] : [])
            if canRemove {
                Button {
                    drafts.editPhoto(.removePass(index: UInt32(index)))
                } label: {
                    Image(systemName: "xmark")
                        .font(.caption2)
                        .foregroundStyle(.secondary)
                }
                .buttonStyle(.plain)
                .help(L("Quitar estilo"))
            }
        }
        .padding(.vertical, 3)
        .padding(.horizontal, 5)
        .background(selected ? Color.accentColor.opacity(0.14) : Color.clear, in: .rect(cornerRadius: 6))
    }

    private func adjustBinding<Value>(_ path: WritableKeyPath<PhotoAdjust, Value>, _ current: PhotoAdjust) -> Binding<Value> {
        Binding(
            get: { (drafts.photoSnapshot?.adjust ?? current)[keyPath: path] },
            set: { value in
                var updated = drafts.photoSnapshot?.adjust ?? current
                updated[keyPath: path] = value
                drafts.editPhoto(.setAdjust(adjust: updated), debounce: true)
            }
        )
    }

    private func adjustSlider(_ label: String, _ path: WritableKeyPath<PhotoAdjust, Double>,
                              _ current: PhotoAdjust, _ range: ClosedRange<Double>,
                              step: Double = 0.02, suffix: String = "", percent: Bool = false) -> some View {
        let control = adjustBinding(path, current)
        return WorkshopSlider(title: label, value: control.wrappedValue, range: range, step: step,
                              suffix: suffix, percent: percent) { value in
            control.wrappedValue = value
        }
    }
}

struct PhotoInspector: View {
    @Bindable var drafts: WorkshopModel
    @State private var detailExpanded = false

    var body: some View {
        if let snapshot = drafts.photoSnapshot {
            let styleControls = controls(in: "style", from: snapshot)
            let fillControls = controls(in: "fill", from: snapshot)
            let screenControls = controls(in: "screen", from: snapshot)
            let vibeControls = controls(in: "screen_vibe", from: snapshot)
            let toneControls = controls(in: "screen_tone", from: snapshot)
            let lengthControls = controls(in: "screen_length", from: snapshot)
            let jitterControls = controls(in: "screen_jitter", from: snapshot)
            let warpControls = controls(in: "screen_warp", from: snapshot)
            let detailControls = controls(in: "detail", from: snapshot)

            Form {
                if !styleControls.isEmpty || !snapshot.myPens.isEmpty {
                    Section(L(snapshot.styleLabel)) {
                        ForEach(styleControls, id: \.id) { control in
                            photoControlRow(control)
                        }
                        if let note = snapshot.topoFitNote {
                            Text(note)
                                .font(.caption)
                                .foregroundStyle(.secondary)
                        }
                        if !snapshot.myPens.isEmpty {
                            myPensPicker(snapshot.myPens)
                        }
                    }
                }

                if !fillControls.isEmpty {
                    Section(L("Relleno de las formas")) {
                        ForEach(fillControls, id: \.id) { control in
                            photoControlRow(control)
                        }
                    }
                }

                if !screenControls.isEmpty {
                    Section(L("Trama inicial")) {
                        ForEach(screenControls, id: \.id) { control in
                            photoControlRow(control)
                        }
                        Text(L("Después podrás retocar la trama de cada tinta en el panel derecho, sin volver a importar."))
                            .font(.caption)
                            .foregroundStyle(.secondary)
                    }
                }

                if !vibeControls.isEmpty {
                    Section(L("Vibración")) {
                        ForEach(vibeControls, id: \.id) { control in
                            photoControlRow(control)
                        }
                    }
                }

                if !toneControls.isEmpty || !lengthControls.isEmpty || !jitterControls.isEmpty || !warpControls.isEmpty {
                    Section(L("Ajustes de trama")) {
                        if !toneControls.isEmpty {
                            DisclosureGroup(L("Claros y oscuros")) {
                                ForEach(toneControls, id: \.id) { photoControlRow($0) }
                            }
                        }
                        if !lengthControls.isEmpty {
                            DisclosureGroup(L("Largo de línea")) {
                                ForEach(lengthControls, id: \.id) { photoControlRow($0) }
                            }
                        }
                        if !jitterControls.isEmpty {
                            DisclosureGroup(L("Irregularidad")) {
                                ForEach(jitterControls, id: \.id) { photoControlRow($0) }
                            }
                        }
                        if !warpControls.isEmpty {
                            DisclosureGroup(L("Deformación")) {
                                ForEach(warpControls, id: \.id) { photoControlRow($0) }
                            }
                        }
                    }
                }

                if let preview = drafts.photoFrame?.preview, !preview.inks.isEmpty {
                    Section(L("Rotuladores")) {
                        Text(L(preview.inksHelp))
                            .font(.caption)
                            .foregroundStyle(.secondary)
                        LazyVGrid(columns: [GridItem(.adaptive(minimum: 22), spacing: 6)], alignment: .leading, spacing: 6) {
                            ForEach(Array(preview.inks.enumerated()), id: \.offset) { _, ink in
                                Circle()
                                    .fill(workshopInkColor(ink.rgba))
                                    .overlay(Circle().strokeBorder(.primary.opacity(0.22), lineWidth: 0.75))
                                    .frame(width: 18, height: 18)
                                    .help(ink.isNew ? "\(L(ink.name)) (\(L("nuevo")))" : L(ink.name))
                            }
                        }
                        .padding(.vertical, 2)
                    }
                }

                if !detailControls.isEmpty {
                    Section {
                        DisclosureGroup(L("Detalle"), isExpanded: $detailExpanded) {
                            ForEach(detailControls, id: \.id) { control in
                                photoControlRow(control)
                            }
                        }
                    }
                }
            }
            .formStyle(.grouped)
            .disabled(drafts.photoLoading)
        }
    }

    private func controls(in section: String, from snapshot: PhotoSnapshot) -> [PhotoControl] {
        snapshot.controls.filter { $0.section == section }
    }

    private func myPensPicker(_ pens: [PhotoPenToggle]) -> some View {
        VStack(alignment: .leading, spacing: 6) {
            Text(L("Toca un rotulador para quitarlo o ponerlo en la mezcla."))
                .font(.caption)
                .foregroundStyle(.secondary)
            LazyVGrid(columns: [GridItem(.adaptive(minimum: 28), spacing: 6)], alignment: .leading, spacing: 6) {
                ForEach(pens, id: \.index) { pen in
                    Button {
                        drafts.editPhoto(.toggleMyPen(index: pen.index))
                    } label: {
                        ZStack {
                            Circle()
                                .fill(workshopInkColor(pen.rgba))
                                .opacity(pen.selected ? 1.0 : 0.35)
                                .frame(width: 22, height: 22)
                            Circle()
                                .strokeBorder(pen.selected ? Color.accentColor : Color.primary.opacity(0.2),
                                              lineWidth: pen.selected ? 2.2 : 0.75)
                                .frame(width: 26, height: 26)
                        }
                    }
                    .buttonStyle(.plain)
                    .help(pen.selected ? "\(L(pen.name)) · \(L("en la mezcla"))" : "\(L(pen.name)) · \(L("fuera de la mezcla"))")
                    .accessibilityAddTraits(pen.selected ? [.isSelected] : [])
                }
            }
            .padding(.vertical, 2)
        }
    }

    @ViewBuilder private func photoControlRow(_ control: PhotoControl) -> some View {
        Group {
            switch control.kind {
            case .number(let value, let minVal, let maxVal, let step, let unit, let logarithmic, let percent, let zeroLabel):
                WorkshopSlider(
                    title: L(control.label),
                    value: value,
                    range: minVal...maxVal,
                    step: step,
                    suffix: unit,
                    logarithmic: logarithmic,
                    percent: percent,
                    zeroLabel: zeroLabel
                ) { next in
                    drafts.editPhoto(.setNumber(id: control.id, value: next), debounce: true)
                }
            case .toggle(let value):
                Toggle(L(control.label), isOn: Binding(
                    get: { value },
                    set: { next in drafts.editPhoto(.setToggle(id: control.id, value: next)) }
                ))
            case .choice(let value, let options):
                Picker(L(control.label), selection: Binding(
                    get: { value },
                    set: { next in drafts.editPhoto(.setChoice(id: control.id, value: next)) }
                )) {
                    ForEach(options, id: \.id) { option in
                        Text(L(option.label)).tag(option.id)
                    }
                }
            }
        }
        .disabled(!control.enabled)
        .help(control.help.map(L) ?? L(control.label))
    }
}

struct HistogramView: View {
    let values: [Float]

    var body: some View {
        Canvas { context, size in
            guard !values.isEmpty else { return }
            let width = size.width / Double(values.count)
            var bars = Path()
            for (index, value) in values.enumerated() {
                let height = CGFloat(value) * (size.height - 4)
                bars.addRect(CGRect(x: Double(index) * width, y: size.height - height,
                                   width: max(1, width - 0.5), height: height))
            }
            context.fill(bars, with: .color(.secondary))
        }
        .padding(.horizontal, 4)
        .frame(height: 52)
        .background(.primary.opacity(0.05), in: .rect(cornerRadius: 4))
        .accessibilityLabel(L("Histograma de sombras a luces"))
    }
}
