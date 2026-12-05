import SwiftUI

struct DesignPalettesSheet: View {
    let model: AppModel
    @Environment(\.dismiss) private var dismiss
    @State private var row = 0
    @State private var name = ""
    @State private var editing: UInt32?
    @State private var draft: [InkInfo]?
    @State private var deletesPalette = false

    private var selection: PaletteInfo? {
        model.palettes.indices.contains(row) ? model.palettes[row] : nil
    }

    var body: some View {
        VStack(alignment: .leading, spacing: 14) {
            Text(L("Paletas de tintas")).font(.headline)
            HStack(alignment: .top, spacing: 14) {
                List(selection: $row) {
                    ForEach(model.palettes.indices, id: \.self) { index in
                        let palette = model.palettes[index]
                        Label(L(palette.name), systemImage: palette.savedIndex == nil ? "paintpalette" : "folder")
                            .tag(index)
                    }
                }
                .frame(width: 200)
                if let draft {
                    Form {
                        TextField(L("Nombre de la paleta"), text: $name)
                        ForEach(draft.indices, id: \.self) { i in
                            let ink = draft[i]
                            HStack {
                                ColorPicker(L("Color"), selection: Binding(get: { inkColor(ink.rgba) }, set: { color in
                                    self.draft?[i].rgba = packedInkColor(color)
                                }), supportsOpacity: false).labelsHidden()
                                TextField(L("Nombre"), text: Binding(get: { ink.name }, set: {
                                    self.draft?[i].name = $0
                                    self.draft?[i].customName = true
                                }))
                                TextField(L("Grosor (mm)"), value: Binding(get: { ink.widthMm }, set: { self.draft?[i].widthMm = $0 }), format: .number.locale(AppLocalization.locale))
                                    .frame(width: 55)
                                Button(role: .destructive) { self.draft?.remove(at: i) } label: { Image(systemName: "minus.circle") }
                                    .disabled(draft.count <= 1)
                            }
                        }
                        Button(L("Añadir tinta")) {
                            self.draft?.append(InkInfo(name: L("Tinta nueva"), customName: true, rgba: 0xff202020, widthMm: 0.4))
                        }
                        .disabled(draft.count >= 64)
                    }
                } else if let selection {
                    List {
                        ForEach(Array(selection.inks.enumerated()), id: \.offset) { _, ink in
                            HStack { InkSwatch(ink: ink); Text(inkName(ink)); Spacer(); Text(mm(ink.widthMm)).monospacedDigit() }
                        }
                    }
                }
            }
            HStack {
                if let draft {
                    Button(L("Cancelar")) { self.draft = nil }
                    Spacer()
                    Button(L("Guardar paleta")) {
                        model.edit(.savePalette(index: editing, name: name, inks: draft))
                        self.draft = nil
                        dismiss()
                    }
                    .disabled(name.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty)
                } else {
                    Button(L("Guardar tintas del documento…")) { start(model.inks, name: "", index: nil) }
                    if let selection, let index = selection.savedIndex {
                        Button(L("Editar…")) { start(selection.inks, name: selection.name, index: index) }
                        Button(L("Eliminar"), role: .destructive) { deletesPalette = true }
                    }
                    Spacer()
                    Button(L("Cerrar")) { dismiss() }.keyboardShortcut(.cancelAction)
                    Button(L("Añadir al documento")) {
                        if let selection {
                            model.edit(.applyPalette(index: selection.savedIndex ?? UInt32(row), saved: selection.savedIndex != nil))
                        }
                        dismiss()
                    }
                    .disabled(selection == nil)
                }
            }
            .controlSize(.small)
        }
        .padding(18)
        .frame(width: 650, height: 410)
        .confirmationDialog(L("¿Eliminar esta paleta?"), isPresented: $deletesPalette) {
            Button(L("Eliminar"), role: .destructive) {
                if let i = selection?.savedIndex { model.edit(.deletePalette(index: i)); row = 0 }
            }
        }
    }

    private func start(_ inks: [InkInfo], name: String, index: UInt32?) {
        self.name = name
        editing = index
        draft = inks
    }
}
