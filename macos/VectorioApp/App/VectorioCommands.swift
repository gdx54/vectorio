import SwiftUI

struct ProjectExportItems: View {
    let model: AppModel

    var body: some View {
        Button(L("SVG para plotter…")) { model.export(.svg) }
        Button(L("Un SVG por rotulador…")) { model.export(.perInk) }
        if let text = model.document?.layers.filter({ $0.kind == .text && $0.visible }), !text.isEmpty {
            Menu(L("Páginas de texto")) {
                ForEach(text, id: \.id) { layer in
                    Button(layer.name) { model.export(.textPages, textID: layer.id) }
                }
            }
        }
    }
}

struct VectorioCommands: Commands {
    let model: AppModel

    var body: some Commands {
        let _ = model.language
        let hasSelection = !model.selectedLayers.isEmpty
        CommandGroup(replacing: .newItem) {
            Button(L("Nuevo")) { model.newDocument() }
                .keyboardShortcut("n")
                .disabled(!model.canAct)
            Button(L("Abrir proyecto…")) { model.openPanel() }
                .keyboardShortcut("o")
                .disabled(!model.canAct)
            Menu(L("Abrir recientes")) {
                ForEach(model.recentURLs, id: \.self) { url in
                    Button(url.lastPathComponent) { model.receive([url]) }.help(url.path)
                }
                if !model.recentURLs.isEmpty { Divider() }
                Button(L("Borrar menú")) { model.clearRecent() }.disabled(model.recentURLs.isEmpty)
            }
            .disabled(!model.canAct)
        }
        CommandGroup(replacing: .saveItem) {
            Button(L("Guardar")) { model.save() }
                .keyboardShortcut("s")
                .disabled(!model.canAct)
            Button(L("Guardar como…")) { model.save(asNewFile: true) }
                .keyboardShortcut("s", modifiers: [.command, .shift])
                .disabled(!model.canAct)
            Button(L("Mostrar en Finder")) { model.reveal() }
                .disabled(model.projectURL == nil)
        }
        CommandGroup(replacing: .importExport) {
            Menu(L("Importar")) {
                Button("SVG…") { model.openPanel(svgOnly: true) }.disabled(!model.canAct)
                Button(L("Convertir foto…")) { model.openPhotoPanel() }
                    .keyboardShortcut("i", modifiers: [.command, .shift])
                    .disabled(!model.canAct)
                Button(L("Modelo 3D…")) { model.openVolumePanel() }.disabled(!model.canAct)
            }
            Menu(L("Exportar")) {
                Button(L("SVG para plotter…")) { model.export(.svg) }
                    .keyboardShortcut("e").disabled(!model.canExport)
                Button(L("Un SVG por rotulador…")) { model.export(.perInk) }
                    .keyboardShortcut("e", modifiers: [.command, .shift]).disabled(!model.canExport)
                if model.volume.placement != nil {
                    Divider()
                    Button(L("Exportar SVG del modelo 3D…")) { model.exportVolume() }
                        .disabled(!model.canAct)
                    Button(L("Exportar un SVG por rotulador (modelo 3D)…")) { model.exportVolumePerPen() }
                        .disabled(!model.canAct)
                }
                Divider()
                OutputExportButtons(model: model)
            }
        }
        CommandGroup(replacing: .undoRedo) {
            Button(L("Deshacer")) { model.undo() }.keyboardShortcut("z")
            Button(L("Rehacer")) { model.redo() }.keyboardShortcut("z", modifiers: [.command, .shift])
        }
        CommandGroup(after: .pasteboard) {
            edit("Duplicar", .duplicate, enabled: hasSelection).keyboardShortcut("d")
            edit("Eliminar", .delete, enabled: hasSelection || (model.design?.strokeCount ?? 0) > 0)
            Divider()
            edit("Separar trazos en objeto nuevo", .separate, enabled: model.design?.canSeparate == true)
                .keyboardShortcut("g", modifiers: [.command, .shift])
        }
        CommandGroup(after: .textEditing) {
            edit("Seleccionar siguiente", .cycle(backwards: false), enabled: model.document?.layers.isEmpty == false)
            edit("Seleccionar anterior", .cycle(backwards: true), enabled: model.document?.layers.isEmpty == false)
            edit("Deseleccionar", .clearSelection, enabled: hasSelection || (model.design?.strokeCount ?? 0) > 0)
                .keyboardShortcut("a", modifiers: [.command, .shift])
        }
        CommandMenu(L("Objeto")) {
            Menu(L("Ordenar")) {
                edit("Traer adelante", .order(forward: true, edge: false), enabled: hasSelection).keyboardShortcut("]")
                edit("Enviar atrás", .order(forward: false, edge: false), enabled: hasSelection).keyboardShortcut("[")
                edit("Traer al frente", .order(forward: true, edge: true), enabled: hasSelection).keyboardShortcut("]", modifiers: [.command, .shift])
                edit("Enviar al fondo", .order(forward: false, edge: true), enabled: hasSelection).keyboardShortcut("[", modifiers: [.command, .shift])
            }
            .disabled(model.workspace != .design || !hasSelection)
            Divider()
            edit("Bloquear / Desbloquear", .lock(id: nil), enabled: hasSelection).keyboardShortcut("l")
            edit("Otra variación de la letra", .alternateText, enabled: model.design?.properties?.text.isEmpty == false).keyboardShortcut("r")
            Divider()
            edit("Aplicar tinta activa al contorno", .applyInk(ids: model.selectedLayers, ink: model.design?.activeInk, fill: false), enabled: hasSelection)
            edit("Aplicar tinta activa al relleno", .applyInk(ids: model.selectedLayers, ink: model.design?.activeInk, fill: true), enabled: hasSelection)
        }
        CommandMenu(L("Herramientas")) {
            toolToggle("Seleccionar objetos", .objects)
            toolToggle("Seleccionar trazos", .strokes)
            toolToggle("Mano alzada", .draw)
            toolToggle("Texto manuscrito", .text)
            toolToggle("Formas", .shape)
            Divider()
            Button(L("Paletas de tintas…")) { model.showsPalettes = true }
                .disabled(model.workspace != .design)
                .keyboardShortcut("p", modifiers: [.command, .shift])
        }
        CommandGroup(before: .toolbar) {
            ForEach(Workspace.allCases) { space in
                Toggle(space.name, isOn: Binding(
                    get: { model.workspace == space },
                    set: { active in if active { model.workspace = space } }
                ))
                .keyboardShortcut(KeyEquivalent(Character(String(space.rawValue))))
            }
            Divider()
            Button(model.sidebarVisible ? L("Ocultar barra lateral") : L("Mostrar barra lateral")) {
                model.sidebarVisible.toggle()
            }
            .keyboardShortcut("s", modifiers: [.command, .option])
            Button(model.inspectorVisible ? L("Ocultar inspector") : L("Mostrar inspector")) {
                model.inspectorVisible.toggle()
            }
            .keyboardShortcut("i", modifiers: [.command, .option])
            Divider()
            Button(L("Acercar")) { model.camera.zoom(1.2) }.keyboardShortcut("=")
            Button(L("Alejar")) { model.camera.zoom(1 / 1.2) }.keyboardShortcut("-")
            Button(L("Ajustar a la ventana")) { model.camera.fit() }.keyboardShortcut("0")
            Button(L("Tamaño real")) { model.camera.actual() }
                .keyboardShortcut("0", modifiers: [.command, .shift])
            Divider()
            Menu(L("Color del papel")) {
                ForEach(PaperTint.allCases, id: \.self) { tint in
                    Toggle(tint.name, isOn: Binding(
                        get: { model.tint == tint },
                        set: { active in if active { model.setTint(tint) } }
                    ))
                    .disabled(!model.canAct)
                }
            }
            Menu(L("Apariencia")) {
                ForEach([NativeAppearance.system, .light, .dark], id: \.self) { appearance in
                    Toggle(appearance.name, isOn: Binding(
                        get: { model.appearance == appearance },
                        set: { active in if active { model.setAppearance(appearance) } }
                    ))
                }
            }
        }
        CommandGroup(replacing: .help) {
            Button(L("Mi primer dibujo")) { model.helpSheet = .firstDrawing }
            Button(L("Atajos de teclado")) { model.helpSheet = .shortcuts }.keyboardShortcut("/")
        }
    }

    private func edit(_ key: String, _ action: DesignEdit, enabled: Bool = true) -> some View {
        Button(L(key)) { model.edit(action) }
            .disabled(model.workspace != .design || !enabled)
    }

    private func toolToggle(_ key: String, _ tool: DesignTool) -> some View {
        Toggle(L(key), isOn: Binding(
            get: { model.workspace == .design && model.design?.tool == tool },
            set: { active in if active { model.edit(.tool(tool: tool)) } }
        ))
        .disabled(model.workspace != .design)
    }
}
