import SwiftUI

struct VectorioSettingsView: View {
    let model: AppModel

    var body: some View {
        let language = model.language
        TabView {
            Group {
                if let prefs = model.preferences { general(prefs).id(language) }
                else { ProgressView() }
            }
            .tabItem { Label(L("General"), systemImage: "gearshape") }
            Group {
                if let prefs = model.preferences { newDocument(prefs) }
                else { ProgressView() }
            }
            .tabItem { Label(L("Documento nuevo"), systemImage: "doc.badge.plus") }
            Group {
                if let prefs = model.preferences {
                    Form {
                        MachineSettingsForm(settings: prefs.machine, enabled: model.output.machinePhase == .offline) {
                            model.editPreferences(.machine(machine: $0))
                        }
                        Section {
                            DisclosureGroup(L("Salida de documentos nuevos")) {
                                DefaultOutputFields(model: model, initial: prefs.output)
                            }
                        }
                    }
                    .formStyle(.grouped)
                } else { ProgressView() }
            }
            .tabItem { Label(L("Salida y máquina"), systemImage: "cable.connector") }
        }
        .environment(\.locale, model.locale)
        .frame(width: 520, height: 500)
        .safeAreaInset(edge: .bottom) {
            if let error = model.preferenceError {
                Label(error, systemImage: "exclamationmark.triangle")
                    .font(.callout).padding(10).frame(maxWidth: .infinity)
                    .background(.regularMaterial)
            }
        }
        .task { model.start() }
    }

    private func general(_ prefs: NativePreferences) -> some View {
        Form {
            Section(L("Apariencia")) {
                Picker(L("Idioma"), selection: Binding(get: { model.language }, set: {
                    model.editPreferences(.language(language: $0))
                })) {
                    Text(L("Sistema")).tag(NativeLanguage.system)
                    Text(L("Español")).tag(NativeLanguage.spanish)
                    Text(L("Inglés")).tag(NativeLanguage.english)
                }
                Picker(L("Apariencia"), selection: Binding(get: { model.appearance }, set: { appearance in model.setAppearance(appearance) })) {
                    ForEach([NativeAppearance.system, .light, .dark], id: \.self) { Text($0.name).tag($0) }
                }
                Picker(L("Color del papel"), selection: Binding(get: { model.tint }, set: { tint in model.setTint(tint) })) {
                    ForEach(PaperTint.allCases, id: \.self) { Text($0.name).tag($0) }
                }
            }
            Section(L("Uso del plóter")) {
                TextFieldRow(title: L("Nombre del plóter"), value: prefs.plotterName) { name in
                    model.editPreferences(.general(plotterName: name, showTips: model.preferences?.showTips ?? prefs.showTips))
                }
                Toggle(L("Mostrar consejos"), isOn: Binding(get: { model.preferences?.showTips ?? prefs.showTips }, set: { tips in
                    model.editPreferences(.general(plotterName: model.preferences?.plotterName ?? prefs.plotterName, showTips: tips))
                }))
            }
        }
        .formStyle(.grouped)
    }

    private func newDocument(_ prefs: NativePreferences) -> some View {
        Form {
            Section(L("Papel inicial")) {
                Menu(L(prefs.paper.name)) {
                    ForEach(paperPresets, id: \.name) { paper in
                        Button(L(paper.name)) { model.editPreferences(.paper(paper: paper)) }
                    }
                }
                DesignNumberRow(label: "Ancho (mm)", value: prefs.paper.width) { value in
                    editPaper(\.width, value, prefs)
                }
                DesignNumberRow(label: "Alto (mm)", value: prefs.paper.height) { value in
                    editPaper(\.height, value, prefs)
                }
                DesignNumberRow(label: "Margen (mm)", value: prefs.paper.margin) { value in
                    editPaper(\.margin, value, prefs)
                }
                Button(L("Usar ajustes del documento actual")) { model.editPreferences(.useDocument) }
                    .disabled(model.document == nil)
            }
        }
        .formStyle(.grouped)
    }

    private var paperPresets: [VolumePaper] {
        [("A3 apaisado", 420.0, 297.0), ("A3 vertical", 297.0, 420.0), ("A4 apaisado", 297.0, 210.0),
         ("A4 vertical", 210.0, 297.0), ("A5 apaisado", 210.0, 148.0), ("Postal", 148.0, 105.0)]
            .map { VolumePaper(name: $0.0, width: $0.1, height: $0.2, margin: 15) }
    }

    private func editPaper(_ path: WritableKeyPath<VolumePaper, Double>, _ value: Double, _ prefs: NativePreferences) {
        var paper = model.preferences?.paper ?? prefs.paper
        paper.name = "Personalizado"
        paper[keyPath: path] = value
        model.editPreferences(.paper(paper: paper))
    }
}

private struct DefaultOutputFields: View {
    let model: AppModel
    let initial: OutputOptions
    @State private var draft: OutputOptions?
    @State private var save: Task<Void, Never>?

    var body: some View {
        OutputSettingsFields(options: Binding(get: { draft ?? initial }, set: { value in
            draft = value
            save?.cancel()
            save = Task {
                do { try await Task.sleep(for: .milliseconds(150)) } catch { return }
                model.editPreferences(.output(output: value))
                draft = nil
            }
        }))
    }
}

struct MachineSettingsForm: View {
    let settings: NativeMachineSettings
    let enabled: Bool
    let save: (NativeMachineSettings) -> Void

    var body: some View {
        Group {
            Section(L("Conexión")) {
                Picker(L("Transporte"), selection: toggle(\.wifi)) {
                    Text("USB").tag(false)
                    Text("Wi-Fi").tag(true)
                }
                if settings.wifi {
                    TextFieldRow(title: L("Host"), value: settings.host) { commit(\.host, $0) }
                    DesignNumberRow(label: "Puerto", value: Double(settings.port), integer: true) {
                        guard (1...65535).contains($0) else { return }
                        commit(\.port, UInt16($0.rounded()))
                    }
                }
            }
            Section(L("Pluma y recorrido")) {
                number("Pluma arriba (%)", \.penUp)
                number("Pluma abajo (%)", \.penDown)
                number("Recorrido X (mm)", \.travelX)
                number("Recorrido Y (mm)", \.travelY)
                number("Origen X (mm)", \.originX)
                number("Origen Y (mm)", \.originY)
                DisclosureGroup(L("Calibración y movimiento")) {
                    number("Pasos por mm", \.stepsPerMm)
                    number("Aceleración de dibujo (mm/s²)", \.acceleration)
                    number("Aceleración de viaje (mm/s²)", \.travelAcceleration)
                    number("Desviación en esquinas (mm)", \.junction)
                    number("Velocidad máxima (mm/s)", \.maximumSpeed)
                }
            }
            Section(L("Pausas y fin del trazado")) {
                Stepper(value: Binding(get: { settings.breakMinutes }, set: { commit(\.breakMinutes, $0) }),
                        in: 0...120, step: 5) {
                    LabeledContent(L("Pausa programada"), value: settings.breakMinutes == 0 ? L("Nunca") : settings.breakMinutes.formatted(.number.locale(AppLocalization.locale)) + " min")
                }
                Toggle(L("Volver al origen al terminar"), isOn: toggle(\.returnHome))
                Toggle(L("Soltar motores al terminar"), isOn: toggle(\.release))
                Toggle(L("Desconectar al terminar"), isOn: toggle(\.disconnect))
            }
        }
        .disabled(!enabled)
    }

    private func number(_ label: String, _ path: WritableKeyPath<NativeMachineSettings, Double>) -> some View {
        DesignNumberRow(label: label, value: settings[keyPath: path]) { commit(path, $0) }
    }

    private func toggle(_ path: WritableKeyPath<NativeMachineSettings, Bool>) -> Binding<Bool> {
        Binding(get: { settings[keyPath: path] }, set: { commit(path, $0) })
    }

    private func commit<Value>(_ path: WritableKeyPath<NativeMachineSettings, Value>, _ value: Value) {
        var updated = settings
        updated[keyPath: path] = value
        save(updated)
    }
}

struct TextFieldRow: View {
    let title: String
    let value: String
    let submit: (String) -> Void
    @State private var text = ""
    @FocusState private var editing: Bool

    var body: some View {
        TextField(title, text: $text)
            .focused($editing)
            .multilineTextAlignment(.trailing)
            .onAppear { text = value }
            .onChange(of: value) { _, value in text = value }
            .onChange(of: editing) { _, editing in if !editing { commit() } }
            .onSubmit(commit)
    }

    private func commit() {
        let cleaned = text.trimmingCharacters(in: .whitespacesAndNewlines)
        if cleaned != value { submit(cleaned) }
    }
}
