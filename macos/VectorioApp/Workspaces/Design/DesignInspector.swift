import AppKit
import SwiftUI

struct DesignInspector: View {
    let model: AppModel

    var body: some View {
        Form {
            if let group = model.design?.liveVolume {
                Section(L("Modelo 3D")) {
                    Button(L("Editar modelo 3D"), systemImage: "cube") { model.reopenVolume(group) }
                        .disabled(!model.canAct)
                }
            }
            if let design = model.design, let group = design.livePhoto {
                Section(L("Foto viva")) {
                    Button(L("Editar foto"), systemImage: "photo") { model.reopenPhoto(group) }
                        .disabled(!model.canAct)
                    if design.tool == .strokes {
                        Button(L("Convertir foto en trazos fijos")) { model.edit(.freezePhoto) }
                    }
                }
            }
            if let design = model.design, design.tool == .strokes {
                Section(L("Trazos seleccionados")) {
                    Text(design.strokeCount.formatted(.number.locale(AppLocalization.locale))).monospacedDigit()
                    Button(L("Separar en objeto nuevo")) { model.edit(.separate) }.disabled(!design.canSeparate)
                    Button(L("Eliminar trazos"), role: .destructive) { model.edit(.delete) }.disabled(design.strokeCount == 0)
                    Button(L("Deshacer")) { model.undo() }.disabled(model.document?.canUndo != true)
                }
            } else if let design = model.design, let properties = design.properties {
                DesignObjectForm(model: model, properties: properties).id(properties.id)
            } else if let document = model.document {
                DesignPaperForm(model: model, document: document)
            }
        }
        .formStyle(.grouped)
    }
}

private struct DesignPaperForm: View {
    let model: AppModel
    let document: DocumentInfo
    private let presets = [("A3 apaisado", 420.0, 297.0), ("A3 vertical", 297.0, 420.0),
                           ("A4 apaisado", 297.0, 210.0), ("A4 vertical", 210.0, 297.0),
                           ("A5 apaisado", 210.0, 148.0), ("Postal", 148.0, 105.0)]

    var body: some View {
        Section(L("Papel")) {
            LabeledContent(L("Formato")) {
                Menu(L(document.paperName)) {
                    ForEach(presets, id: \.0) { name, width, height in
                        Button(L(name)) { apply(name, width, height, 15) }
                    }
                }
            }
            DesignNumberRow(label: "Ancho (mm)", value: document.paperWidthMm) {
                apply(L("Personalizado"), $0, document.paperHeightMm, document.paperMarginMm)
            }
            DesignNumberRow(label: "Alto (mm)", value: document.paperHeightMm) {
                apply(L("Personalizado"), document.paperWidthMm, $0, document.paperMarginMm)
            }
            DesignNumberRow(label: "Margen (mm)", value: document.paperMarginMm) {
                apply(document.paperName, document.paperWidthMm, document.paperHeightMm, $0)
            }
            Picker(L("Color del papel"), selection: Binding(get: { model.tint }, set: { tint in model.setTint(tint) })) {
                ForEach(PaperTint.allCases, id: \.self) { Text($0.name).tag($0) }
            }
        }
        if document.strokes > 0 {
            Section(L("Dibujo")) {
                LabeledContent(L("Longitud"), value: mm(document.drawingMm))
                LabeledContent(L("Trazos"), value: document.strokes.formatted(.number.locale(AppLocalization.locale)))
                LabeledContent(L("Tintas utilizadas"), value: document.inksUsed.formatted(.number.locale(AppLocalization.locale)))
            }
            .monospacedDigit()
        }
    }

    private func apply(_ name: String, _ w: Double, _ h: Double, _ margin: Double) {
        model.edit(.paper(name: name, width: w, height: h, margin: margin))
    }
}

private struct DesignObjectForm: View {
    let model: AppModel
    let properties: DesignProperties
    @State private var strokeEditor: InkEditorDraft?
    @State private var fillEditor: InkEditorDraft?

    private var layer: LayerInfo? { model.document?.layers.first { $0.id == properties.id } }

    var body: some View {
        if model.selectedLayers.count > 1 {
            Section(L("Selección")) {
                LabeledContent(L("Objetos seleccionados"), value: model.selectedLayers.count.formatted(.number.locale(AppLocalization.locale)))
                Button(L("Duplicar")) { model.edit(.duplicate) }
                Button(L("Bloquear / Desbloquear")) { model.edit(.lock(id: nil)) }
                Button(L("Eliminar"), role: .destructive) { model.edit(.delete) }
            }
        }
        Group {
            transformation
            if properties.canStroke { inkSection(fill: false, value: layer?.strokeInk) }
            if properties.canFill { inkSection(fill: true, value: layer?.fillInk) }
            if !properties.text.isEmpty {
                Section(L("Texto manuscrito")) {
                    if case .text(let value)? = properties.text.first(where: { $0.key == "text" })?.value {
                        ObjectTextEditor(model: model, id: properties.id, source: value)
                            .frame(minHeight: 88)
                            .accessibilityLabel(L("Contenido del texto"))
                    }
                    DisclosureGroup(L("Tipografía y caja")) {
                        propertyRows(properties.text.filter { $0.key != "text" }, group: .text)
                    }
                }
            }
            if !properties.shape.isEmpty {
                Section(L("Forma")) { propertyRows(properties.shape, group: .shape) }
            }
            if !properties.fill.isEmpty {
                Section(L("Relleno")) { propertyRows(properties.fill, group: .fill) }
            }
            if !properties.trace.isEmpty {
                Section(L("Trama")) {
                    DisclosureGroup(L("Ajustes avanzados")) { propertyRows(properties.trace, group: .trace) }
                }
            }
        }
        .disabled(layer?.locked == true)
    }

    private var transformation: some View {
            Section {
                DesignNumberRow(label: "Posición X (mm)", value: properties.position.x) {
                    place(x: $0)
                }
                DesignNumberRow(label: "Posición Y (mm)", value: properties.position.y) {
                    place(y: $0)
                }
                DesignNumberRow(label: "Escala (%)", value: properties.scale * 100) {
                    place(scale: $0 / 100)
                }
                DesignNumberRow(label: "Rotación (°)", value: properties.rotation) {
                    place(angle: $0)
                }
            } header: {
                Text(L("Transformación"))
            }
    }

    private func place(x: Double? = nil, y: Double? = nil, scale: Double? = nil, angle: Double? = nil) {
        model.edit(.placement(id: properties.id,
                              position: DesignPoint(x: x ?? properties.position.x, y: y ?? properties.position.y),
                              scale: scale ?? properties.scale, angle: angle ?? properties.rotation))
    }

    private func inkSection(fill: Bool, value: UInt32?) -> some View {
        Section(L(fill ? "Tinta del relleno" : "Tinta del contorno")) {
            Picker(L("Tinta"), selection: Binding(get: { value }, set: {
                model.edit(.applyInk(ids: model.selectedLayers, ink: $0, fill: fill))
            })) {
                Text(L("Sin tinta")).tag(UInt32?.none)
                ForEach(model.inks.indices, id: \.self) { index in
                    Label {
                        Text(inkName(model.inks[index]))
                    } icon: { InkSwatch(ink: model.inks[index]) }
                    .tag(Optional(UInt32(index)))
                }
            }
            if let value, model.inks.indices.contains(Int(value)) {
                let ink = model.inks[Int(value)]
                Button {
                    editInk(fill: fill, index: value, ink: ink)
                } label: {
                    HStack {
                        InkSwatch(ink: ink)
                        Text(mm(ink.widthMm)).monospacedDigit()
                        Spacer()
                        Text(L("Editar…"))
                    }
                }
                .inkEditingPopover(fill ? $fillEditor : $strokeEditor, model: model)
                let count = model.document?.layers.filter { $0.strokeInk == value || $0.fillInk == value }.count ?? 0
                if count > 1 {
                    Text(String(format: L("Compartida por %lld objetos"), Int64(count)))
                        .font(.caption).foregroundStyle(.secondary)
                    Button(L("Crear tinta independiente")) { model.edit(.independentInk(id: properties.id, fill: fill)) }
                }
            }
        }
    }

    private func editInk(fill: Bool, index: UInt32, ink: InkInfo) {
        let draft = InkEditorDraft(index: index, ink: ink)
        if fill { fillEditor = draft } else { strokeEditor = draft }
    }

    @ViewBuilder private func propertyRows(_ fields: [DesignField], group: PropertyGroup) -> some View {
        ForEach(fields, id: \.key) { field in
            let name = fieldLabel(field.key, group: group)
            switch field.value {
            case .number(let value):
                DesignNumberRow(label: name, value: value) { set(field.key, group, .number(value: $0)) }
            case .integer(let value):
                DesignNumberRow(label: name, value: Double(value), integer: true) {
                    set(field.key, group, .integer(value: UInt64(max(0, min(100_000, $0)).rounded())))
                }
            case .flag(let value):
                Toggle(L(name), isOn: Binding(get: { value }, set: { set(field.key, group, .flag(value: $0)) }))
            case .text(let value):
                if !field.choices.isEmpty {
                    Picker(L(name), selection: Binding(get: { value }, set: { set(field.key, group, .text(value: $0)) })) {
                        ForEach(field.choices, id: \.value) { choice in
                            Text(L(choice.label)).tag(choice.value)
                        }
                    }
                }
            }
        }
    }

    private func set(_ key: String, _ group: PropertyGroup, _ value: FieldValue) {
        model.edit(.property(id: properties.id, group: group, key: key, value: value))
    }

    private func fieldLabel(_ key: String, group: PropertyGroup) -> String {
        FieldLabels.names[key] ?? "Parámetro"
    }

}

private struct ObjectTextEditor: NSViewRepresentable {
    let model: AppModel
    let id: UInt64
    let source: String

    final class Editor: NSTextView {
        var requestFocus: (() -> Void)?

        override func viewDidMoveToWindow() {
            super.viewDidMoveToWindow()
            requestFocus?()
        }
    }

    @MainActor
    final class Coordinator: NSObject, NSTextViewDelegate {
        weak var model: AppModel?
        let id: UInt64
        var lastSource: String

        init(model: AppModel, id: UInt64, source: String) {
            self.model = model
            self.id = id
            lastSource = source
        }

        func textDidChange(_ notification: Notification) {
            guard let editor = notification.object as? NSTextView, editor.string != lastSource else { return }
            if model?.focusText == id { model?.focusText = nil }
            model?.edit(.property(id: id, group: .text, key: "text", value: .text(value: editor.string)))
        }
    }

    func makeCoordinator() -> Coordinator { Coordinator(model: model, id: id, source: source) }

    func makeNSView(context: Context) -> NSScrollView {
        let scroll = NSScrollView()
        scroll.hasVerticalScroller = true
        scroll.autohidesScrollers = true
        scroll.borderType = .bezelBorder
        let editor = Editor(frame: NSRect(x: 0, y: 0, width: 220, height: 88))
        editor.isRichText = false
        editor.allowsUndo = true
        editor.font = .systemFont(ofSize: NSFont.systemFontSize)
        editor.textContainerInset = NSSize(width: 4, height: 4)
        editor.autoresizingMask = [.width]
        editor.isVerticallyResizable = true
        editor.isHorizontallyResizable = false
        editor.textContainer?.widthTracksTextView = true
        editor.string = source
        editor.delegate = context.coordinator
        scroll.documentView = editor
        editor.requestFocus = { [weak editor, weak model] in
            Task { @MainActor in
                guard let editor, let model, model.focusText == id, let window = editor.window else { return }
                if window.canBecomeKey, NSApp.isActive, NSApp.keyWindow !== window {
                    window.makeKey()
                }
                if window.firstResponder !== editor { window.makeFirstResponder(editor) }
            }
        }
        return scroll
    }

    func updateNSView(_ scroll: NSScrollView, context: Context) {
        guard let editor = scroll.documentView as? Editor else { return }
        let previous = context.coordinator.lastSource
        if editor.string != source && (editor.string == previous || editor.window?.firstResponder !== editor) {
            editor.string = source
        }
        context.coordinator.lastSource = source
        if model.focusText == id { editor.requestFocus?() }
    }
}

struct DesignNumberRow: View {
    let label: String
    let value: Double
    var integer = false
    let submit: (Double) -> Void
    @State private var draft = ""
    @FocusState private var focused: Bool

    var body: some View {
        LabeledContent(L(label)) {
            TextField(L(label), text: $draft)
                .labelsHidden()
                .multilineTextAlignment(.trailing)
                .monospacedDigit()
                .frame(width: 69)
                .focused($focused)
                .onSubmit(commit)
                .onChange(of: focused) { _, active in if !active { commit() } }
        }
        .onAppear { reset() }
        .onChange(of: value) { _, _ in if !focused { reset() } }
    }

    private func reset() { draft = value.formatted(.number.locale(AppLocalization.locale).precision(.fractionLength(integer ? 0...0 : 0...2))) }

    private func commit() {
        if let n = try? Double(draft, format: .number.locale(AppLocalization.locale)), n.isFinite, abs(n - value) > 0.000001,
           draft != value.formatted(.number.locale(AppLocalization.locale).precision(.fractionLength(0...2))) { submit(n) }
        reset()
    }
}

private enum FieldLabels {
    static let names = [
        "style": "Estilo", "w": "Ancho (mm)", "h": "Alto (mm)", "radius": "Radio de esquina", "r": "Radio (mm)",
        "rx": "Radio horizontal", "ry": "Radio vertical", "sides": "Lados", "points": "Puntas",
        "outer": "Radio exterior", "inner": "Radio interior", "size": "Tamaño (mm)", "turns": "Vueltas",
        "big_r": "Radio mayor", "small_r": "Radio menor", "offset": "Desfase", "phase_deg": "Fase (°)",
        "a": "Frecuencia horizontal", "b": "Frecuencia vertical", "n": "Numerador", "d": "Denominador",
        "size_mm": "Tamaño (mm)", "slant_deg": "Inclinación (°)", "jitter": "Pulso irregular",
        "letter_spacing": "Espaciado entre letras", "line_height": "Interlineado", "align": "Alineación",
        "wrap_mm": "Ancho de caja (mm)", "connect": "Unir letras", "frame_height_mm": "Alto de caja (mm)",
        "padding_mm": "Margen interior (mm)", "first_indent_mm": "Sangría (mm)", "paragraph_spacing_mm": "Espacio entre párrafos (mm)",
        "hyphenate": "Dividir palabras", "page": "Página", "spacing_mm": "Separación (mm)", "angle_deg": "Ángulo (°)",
        "inset_mm": "Margen interior (mm)", "tone": "Intensidad", "dot_shape": "Forma del punto", "vibe": "Variación del trazo",
        "dash_mm": "Longitud de guion (mm)", "dash_vary": "Variación de guion", "passes": "Pasadas",
        "angle_jitter_deg": "Variación de ángulo (°)", "weight": "Peso", "vibe_mm": "Amplitud (mm)",
        "wave_mm": "Periodo (mm)", "vibe_by_tone": "Variación según el tono", "phase": "Fase",
        "tone_floor": "Umbral de tono", "tone_curve": "Curva de tonos", "max_len_mm": "Longitud máxima del trazo (mm)",
        "gap_mm": "Hueco (mm)", "warp_mm": "Deformación (mm)", "warp_scale_mm": "Escala de deformación (mm)",
        "dot_mm": "Tamaño de punto (mm)", "relay": "Relevo de tintas", "center_x": "Centro X", "center_y": "Centro Y"
    ]
}
