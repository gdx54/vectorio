import SwiftUI

struct OutputSidebar: View {
    let model: AppModel

    var body: some View {
        let used = Set(model.document?.layers.filter(\.visible).flatMap { [$0.strokeInk, $0.fillInk].compactMap { $0 } } ?? [])
        List {
            Section(L("Tintas utilizadas")) {
                ForEach(Array(model.inks.enumerated()).filter { used.contains(UInt32($0.offset)) }, id: \.offset) { _, ink in
                    HStack(spacing: 8) {
                        Circle().fill(workshopInkColor(ink.rgba)).overlay(Circle().strokeBorder(.primary.opacity(0.25)))
                            .frame(width: 11, height: 11)
                        Text(ink.customName ? ink.name : L(ink.name))
                        Spacer()
                        Text(ink.widthMm.formatted(.number.locale(AppLocalization.locale).precision(.fractionLength(0...2))) + " mm")
                            .monospacedDigit().foregroundStyle(.secondary)
                    }
                }
            }
            if model.preferences?.showTips == true {
                Button(L("Mi primer dibujo"), systemImage: "questionmark.circle") { model.helpSheet = .firstDrawing }
                    .buttonStyle(.borderless)
            }
        }
        .listStyle(.sidebar)
    }
}

private enum OutputInspectorTab: String, CaseIterable, Identifiable {
    case prepare = "Preparar", export = "Exportar", machine = "Máquina"
    var id: Self { self }
}

struct OutputInspector: View {
    let model: AppModel
    @State private var tab = OutputInspectorTab.prepare

    var body: some View {
        VStack(spacing: 0) {
            Picker(L("Inspector de salida"), selection: $tab) {
                ForEach(OutputInspectorTab.allCases) { tab in Text(L(tab.rawValue)).tag(tab) }
            }
            .pickerStyle(.segmented)
            .labelsHidden()
            .accessibilityLabel(L("Inspector de salida"))
            .padding(10)
            Form {
                switch tab {
                case .prepare:
                    if let summary = model.output.result?.frame.summary { summaryFields(summary) }
                    if let options = model.output.options {
                        OutputSettingsFields(options: Binding(get: { model.output.options ?? options }, set: { updated in model.changeOutput(updated) }))
                            .disabled(model.output.isPlotting)
                    }
                case .export:
                    Section {
                        OutputExportButtons(model: model)
                    } footer: {
                        Text(L("El JSON conserva las esperas y los cambios de tinta. El SVG contiene el recorrido."))
                    }
                case .machine:
                    MachinePanel(model: model)
                }
            }
            .formStyle(.grouped)
        }
        .onChange(of: model.output.machinePhase) { _, phase in
            if phase == .plotting { tab = .machine }
        }
    }

    private func summaryFields(_ info: OutputSummary) -> some View {
        Section(L("Resumen del plan")) {
            LabeledContent(L("Tiempo estimado"), value: outputDuration(info.seconds))
            LabeledContent(L("Dibujo"), value: distance(info.drawMm))
            LabeledContent(L("Viajes"), value: distance(info.travelMm))
            LabeledContent(L("Secado"), value: outputDuration(info.waitSeconds))
            LabeledContent(L("Cambios de tinta"), value: info.changes.formatted(.number.locale(AppLocalization.locale)))
            if info.outside > 0 {
                LabeledContent(L("Puntos fuera del papel"), value: info.outside.formatted(.number.locale(AppLocalization.locale)))
                    .foregroundStyle(.orange)
            }
        }
        .monospacedDigit()
    }

    private func distance(_ mm: Double) -> String {
        mm >= 1000 ? (mm / 1000).formatted(.number.locale(AppLocalization.locale).precision(.fractionLength(0...2))) + " m"
            : mm.formatted(.number.locale(AppLocalization.locale).precision(.fractionLength(0...1))) + " mm"
    }
}

struct OutputSettingsFields: View {
    @Binding var options: OutputOptions

    var body: some View {
        Section(L("Orden y movimiento")) {
            Toggle(L("Seguir el orden del lienzo"), isOn: $options.canvasOrder)
            Toggle(L("Optimizar recorrido"), isOn: $options.optimize)
            slider(L("Velocidad de dibujo"), $options.drawSpeed, 1...200, 1, " mm/s")
            slider(L("Velocidad de viaje"), $options.travelSpeed, 1...400, 1, " mm/s")
            DisclosureGroup(L("Tiempos y precisión")) {
                slider(L("Subida y bajada de pluma"), $options.liftTime, 0...3, 0.01, " s")
                slider(L("Tolerancia de unión"), $options.joinTolerance, 0...3, 0.01, " mm")
                slider(L("Pausa al cambiar tinta"), $options.penChangeSeconds, 0...300, 1, " s")
            }
        }
        Section(L("Secado y huella")) {
            Toggle(L("Proteger las zonas húmedas"), isOn: $options.drying)
            if options.drying {
                slider(L("Tiempo de secado"), $options.drySeconds, 1...180, 1, " s")
                Stepper(value: $options.maxWetPasses, in: 1...16) {
                    LabeledContent(L("Pasadas aún húmedas"), value: options.maxWetPasses.formatted(.number.locale(AppLocalization.locale)))
                }
                Toggle(L("Alternar zonas mientras seca"), isOn: $options.reorder)
                slider(L("Tramo máximo al proteger"), $options.chunkMm, 1...100, 1, " mm")
            }
            slider(L("Empape alrededor del trazo"), $options.soakMm, 0...2, 0.01, " mm")
            slider(L("Celda del mapa"), $options.cellMm, 0.1...2, 0.05, " mm")
        }
    }

    private func slider(_ label: String, _ value: Binding<Double>, _ range: ClosedRange<Double>, _ step: Double,
                        _ unit: String) -> some View {
        WorkshopSlider(title: label, value: value.wrappedValue, range: range, step: step, suffix: unit) {
            value.wrappedValue = $0
        }
    }
}

struct OutputExportButtons: View {
    let model: AppModel

    var body: some View {
        Button(L("Guardar plan con esperas (JSON)…")) { model.exportOutput(.plan) }
            .disabled(!model.canAct || !model.output.canExport)
        Button(L("Exportar ruta SVG…")) { model.exportOutput(.routeSvg) }
            .disabled(!model.canAct || !model.output.canExport)
    }
}
