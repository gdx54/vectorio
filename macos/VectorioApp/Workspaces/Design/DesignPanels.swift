import AppKit
import SwiftUI

func inkColor(_ rgba: UInt32) -> Color {
    Color(red: Double(rgba & 255) / 255, green: Double((rgba >> 8) & 255) / 255,
          blue: Double((rgba >> 16) & 255) / 255)
}

func packedInkColor(_ color: Color) -> UInt32 {
    guard let rgb = NSColor(color).usingColorSpace(.sRGB) else { return 0xff000000 }
    func byte(_ value: CGFloat) -> UInt32 { UInt32(max(0, min(255, (value * 255).rounded()))) }
    return byte(rgb.redComponent) | byte(rgb.greenComponent) << 8 | byte(rgb.blueComponent) << 16 | 0xff000000
}

func mm(_ value: Double) -> String {
    value.formatted(.number.locale(AppLocalization.locale).precision(.fractionLength(0...2))) + " mm"
}

func inkName(_ ink: InkInfo) -> String { ink.customName ? ink.name : L(ink.name) }

struct InkSwatch: View {
    let ink: InkInfo
    var body: some View {
        Circle().fill(inkColor(ink.rgba)).strokeBorder(.primary.opacity(0.20))
            .frame(width: 11, height: 11)
            .accessibilityHidden(true)
    }
}

struct CanvasGlass: ViewModifier {
    var roundedRectangle = false
    @Environment(\.accessibilityReduceTransparency) private var reduceTransparency
    @Environment(\.colorSchemeContrast) private var contrast

    private var shape: AnyShape {
        roundedRectangle ? AnyShape(RoundedRectangle(cornerRadius: 16)) : AnyShape(Capsule())
    }

    func body(content: Content) -> some View {
        if reduceTransparency || contrast == .increased {
            content
                .background(Color(nsColor: .windowBackgroundColor), in: shape)
                .overlay {
                    shape.stroke(.primary.opacity(contrast == .increased ? 0.65 : 0.18), lineWidth: 1)
                        .allowsHitTesting(false)
                        .accessibilityHidden(true)
                }
        } else {
            content.glassEffect(.regular, in: shape)
        }
    }
}

struct DesignToolStrip: View {
    @Bindable var model: AppModel

    var body: some View {
        GlassEffectContainer {
            HStack(spacing: 8) {
                Picker(L("Herramientas"), selection: Binding(
                    get: { model.design?.tool ?? .objects },
                    set: { model.edit(.tool(tool: $0)) }
                )) {
                    tool(.objects, "cursorarrow", "Seleccionar objetos", "V")
                    tool(.strokes, "point.topleft.down.to.point.bottomright.curvepath", "Seleccionar trazos", "A")
                    tool(.draw, "pencil.tip", "Mano alzada", "P")
                    tool(.text, "textformat", "Texto manuscrito", "T")
                    tool(.shape, "square.on.circle", "Formas", "S")
                }
                .pickerStyle(.segmented)
                .labelsHidden()
                .accessibilityLabel(L("Herramientas"))
                if model.design?.tool == .shape {
                    Picker(L("Forma"), selection: $model.shapeIndex) {
                        ForEach(Array(model.shapeNames.enumerated()), id: \.offset) { i, name in
                            Text(L(name)).tag(UInt32(i))
                        }
                    }
                    .labelsHidden()
                    .accessibilityLabel(L("Forma"))
                    .fixedSize()
                }
                if let ink = model.activeInk {
                    Divider().frame(height: 17)
                    Menu {
                        ForEach(model.inks.indices, id: \.self) { i in
                            Button(inkName(model.inks[i])) { model.edit(.activeInk(ink: UInt32(i))) }
                        }
                    } label: {
                        HStack(spacing: 5) { InkSwatch(ink: ink); Text(inkName(ink)).lineLimit(1) }
                    }
                    .menuStyle(.borderlessButton)
                    .help(L("Tinta para dibujar"))
                    .accessibilityLabel(L("Tinta para dibujar"))
                    .accessibilityValue(inkName(ink))
                }
            }
            .controlSize(.small)
            .padding(.horizontal, 10)
            .padding(.vertical, 7)
            .modifier(CanvasGlass())
        }
    }

    private func tool(_ tool: DesignTool, _ symbol: String, _ name: String, _ key: String) -> some View {
        Label(L(name), systemImage: symbol)
            .labelStyle(.iconOnly)
            .tag(tool)
            .accessibilityLabel(L(name))
            .help("\(L(name)) (\(key))")
    }
}

struct DesignEmptyState: View {
    let model: AppModel

    private var paperScheme: ColorScheme {
        model.tint == .gray || model.tint == .black ? .dark : .light
    }

    var body: some View {
        VStack(spacing: 14) {
            Image(systemName: "pencil.and.outline")
                .font(.system(size: 30, weight: .light))
                .foregroundStyle(.secondary)
                .accessibilityHidden(true)
            VStack(spacing: 5) {
                Text(L("Lienzo vacío"))
                    .font(.title3.weight(.semibold))
                Text(L("Arrastra sobre el papel para dibujar o crear una caja de texto."))
                    .font(.callout)
                    .foregroundStyle(.secondary)
                    .multilineTextAlignment(.center)
            }
            HStack(spacing: 8) {
                Button(L("Dibujar"), systemImage: "pencil.tip") { model.edit(.tool(tool: .draw)) }
                Button(L("Escribir"), systemImage: "textformat") { model.edit(.tool(tool: .text)) }
                Button(L("Importar…"), systemImage: "square.and.arrow.down") { model.openPanel(svgOnly: true) }
            }
            .buttonStyle(.bordered)
            .controlSize(.regular)
        }
        .padding(.horizontal, 24)
        .padding(.vertical, 20)
        .frame(maxWidth: 380)
        .environment(\.colorScheme, paperScheme)
    }
}

struct DesignSidebar: View {
    @Bindable var model: AppModel
    @State private var renameID: UInt64?
    @State private var name = ""
    @State private var inkEditor: InkEditorDraft?
    @FocusState private var renaming: Bool

    var body: some View {
        VStack(spacing: 0) {
            Picker(L("Contenido de la barra lateral"), selection: $model.layersSelected) {
                Text(L("Capas")).tag(true)
                Text(L("Tintas")).tag(false)
            }
            .pickerStyle(.segmented)
            .labelsHidden()
            .padding(.horizontal, 14)
            .padding(.vertical, 8)
            if model.layersSelected {
                List {
                    ForEach(model.document?.layers ?? [], id: \.id, content: layerRow)
                        .onMove { from, to in
                            let layers = model.document?.layers ?? []
                            let ids = from.map { layers[$0].id }
                            let next = layers.dropFirst(to).first { !ids.contains($0.id) }?.id
                            model.edit(.reorder(ids: ids, anchor: next))
                        }
                }
                .listStyle(.sidebar)
            } else {
                HStack {
                    Button(L("Paletas…")) { model.showsPalettes = true }
                    Spacer()
                    Button { addInk() } label: { Image(systemName: "plus") }
                        .help(L("Añadir tinta"))
                }
                .buttonStyle(.borderless).padding(.horizontal, 14).padding(.vertical, 6)
                List {
                    ForEach(model.inks.indices, id: \.self) { index in inkRow(index) }
                }
                .listStyle(.sidebar)
            }
            if let ink = model.activeInk {
                Divider()
                Button {
                    model.layersSelected = false
                } label: {
                    HStack { InkSwatch(ink: ink); Text(L("Tinta para dibujar")); Spacer(); Text(inkName(ink)).lineLimit(1) }
                }
                .buttonStyle(.borderless)
                .font(.caption)
                .padding(10)
            }
        }
    }

    private func addInk() {
        var ink = InkInfo(name: L("Tinta nueva"), customName: true, rgba: 0xff202020, widthMm: 0.4)
        ink.rgba = model.activeInk?.rgba ?? ink.rgba
        model.edit(.writeInk(index: nil, ink: ink))
    }

    private func select(_ id: UInt64) {
        let modifiers = NSEvent.modifierFlags
        let mode: SelectionMode = modifiers.contains(.command) ? .toggle : modifiers.contains(.shift) ? .add : .replace
        model.edit(.selectLayer(id: id, mode: mode))
    }

    private func completeRename() {
        guard let id = renameID else { return }
        renameID = nil
        model.edit(.rename(id: id, name: name))
    }

    private func layerRow(_ layer: LayerInfo) -> some View {
        HStack(spacing: 6) {
            Image(systemName: icon(layer.kind)).foregroundStyle(.secondary)
            if renameID == layer.id {
                TextField(L("Nombre"), text: $name)
                    .focused($renaming)
                    .onSubmit(completeRename)
                    .onExitCommand { renameID = nil }
                    .onChange(of: renaming) { _, value in if !value { completeRename() } }
            } else {
                Text(layer.name).lineLimit(1)
                    .onTapGesture(count: 2) {
                        name = layer.name
                        renameID = layer.id
                        renaming = true
                    }
            }
            Spacer(minLength: 2)
            if let i = layer.strokeInk, model.inks.indices.contains(Int(i)) { InkSwatch(ink: model.inks[Int(i)]) }
            if let i = layer.fillInk, model.inks.indices.contains(Int(i)) { InkSwatch(ink: model.inks[Int(i)]) }
            Button { model.edit(.visibility(id: layer.id)) } label: {
                Image(systemName: layer.visible ? "eye" : "eye.slash")
            }
            .accessibilityLabel(L(layer.visible ? "Ocultar capa" : "Mostrar capa"))
            .help(L(layer.visible ? "Ocultar capa" : "Mostrar capa"))
            Button { model.edit(.lock(id: layer.id)) } label: {
                Image(systemName: layer.locked ? "lock" : "lock.open")
            }
            .accessibilityLabel(L(layer.locked ? "Desbloquear capa" : "Bloquear capa"))
            .help(L(layer.locked ? "Desbloquear capa" : "Bloquear capa"))
        }
        .buttonStyle(.borderless)
        .foregroundStyle(layer.visible ? .primary : .secondary)
        .contentShape(.rect)
        .background(model.selectedLayers.contains(layer.id) ? Color.accentColor.opacity(0.16) : .clear, in: .rect(cornerRadius: 6))
        .onTapGesture { select(layer.id) }
        .contextMenu {
            Button(L("Duplicar")) { select(layer.id); model.edit(.duplicate) }
            Button(L("Separar trazos en objeto nuevo")) { model.edit(.separate) }
                .disabled(model.design?.canSeparate != true)
            Menu(L("Ordenar")) {
                Button(L("Traer al frente")) { select(layer.id); model.edit(.order(forward: true, edge: true)) }
                Button(L("Enviar al fondo")) { select(layer.id); model.edit(.order(forward: false, edge: true)) }
            }
            Button(L("Bloquear / Desbloquear")) { model.edit(.lock(id: layer.id)) }
            Button(L("Eliminar"), role: .destructive) { select(layer.id); model.edit(.delete) }
        }
        .onDrop(of: [AppModel.inkPasteboard.rawValue], isTargeted: nil) { providers in
            dropInk(providers, on: layer.id)
        }
    }

    private func dropInk(_ providers: [NSItemProvider], on id: UInt64) -> Bool {
        guard let provider = providers.first else { return false }
        let fill = NSEvent.modifierFlags.contains(.option)
        _ = provider.loadDataRepresentation(forTypeIdentifier: AppModel.inkPasteboard.rawValue) { data, _ in
            guard let data, let text = String(data: data, encoding: .utf8), let index = UInt32(text) else { return }
            Task { @MainActor in model.edit(.applyInk(ids: [id], ink: index, fill: fill)) }
        }
        return true
    }

    private func inkRow(_ index: Int) -> some View {
        let ink = model.inks[index]
        let id = UInt32(index)
        let usage = model.document?.layers.filter { $0.strokeInk == id || $0.fillInk == id }.count ?? 0
        return HStack {
            InkSwatch(ink: ink)
            VStack(alignment: .leading) {
                Text(inkName(ink)).lineLimit(1)
                Text("\(mm(ink.widthMm)) · \(usage.formatted(.number.locale(AppLocalization.locale)))").font(.caption).foregroundStyle(.secondary)
            }
            Spacer()
            Menu {
                Button(L("Usar para dibujar")) { model.edit(.activeInk(ink: id)) }
                Button(L("Aplicar al contorno")) { model.edit(.applyInk(ids: model.selectedLayers, ink: id, fill: false)) }
                Button(L("Aplicar al relleno")) { model.edit(.applyInk(ids: model.selectedLayers, ink: id, fill: true)) }
                Button(L("Editar…")) { inkEditor = InkEditorDraft(index: id, ink: ink) }
                Button(L("Eliminar tinta"), role: .destructive) { model.edit(.deleteInk(index: id)) }.disabled(model.inks.count <= 1)
            } label: { Image(systemName: "ellipsis.circle") }
            .menuStyle(.borderlessButton).accessibilityLabel(L("Acciones de tinta"))
        }
        .inkEditingPopover(Binding(
            get: { inkEditor?.index == id ? inkEditor : nil },
            set: { if $0 != nil || inkEditor?.index == id { inkEditor = $0 } }
        ), model: model)
        .onDrag {
            let provider = NSItemProvider()
            provider.registerDataRepresentation(forTypeIdentifier: AppModel.inkPasteboard.rawValue, visibility: .ownProcess) { completion in
                completion(Data(String(id).utf8), nil)
                return nil
            }
            return provider
        }
    }

    private func icon(_ kind: LayerKind) -> String {
        switch kind {
        case .path: "point.topleft.down.to.point.bottomright.curvepath"
        case .shape: "square.on.circle"
        case .text: "textformat"
        case .photo: "photo"
        }
    }
}

@Observable @MainActor
final class InkEditorDraft: Identifiable {
    let index: UInt32
    var ink: InkInfo

    init(index: UInt32, ink: InkInfo) {
        self.index = index
        self.ink = ink
    }
}

extension View {
    func inkEditingPopover(_ draft: Binding<InkEditorDraft?>, model: AppModel) -> some View {
        popover(item: draft) { value in
            VStack(alignment: .leading, spacing: 10) {
                Text(L("Editar tinta")).font(.headline)
                InkEditor(draft: value)
                HStack {
                    Spacer()
                    Button(L("Cancelar")) { draft.wrappedValue = nil }
                    Button(L("Guardar")) {
                        model.edit(.writeInk(index: value.index, ink: value.ink))
                        draft.wrappedValue = nil
                    }
                    .keyboardShortcut(.defaultAction)
                }
            }
            .padding(16)
            .frame(width: 290)
        }
    }
}

struct InkEditor: View {
    @Bindable var draft: InkEditorDraft
    var body: some View {
        Form {
            TextField(L("Nombre"), text: Binding(get: { draft.ink.name }, set: {
                draft.ink.name = $0
                draft.ink.customName = true
            }))
            ColorPicker(L("Color"), selection: Binding(get: { inkColor(draft.ink.rgba) }, set: { draft.ink.rgba = packedInkColor($0) }), supportsOpacity: false)
            TextField(L("Grosor (mm)"), value: $draft.ink.widthMm, format: .number.locale(AppLocalization.locale))
        }
    }
}
