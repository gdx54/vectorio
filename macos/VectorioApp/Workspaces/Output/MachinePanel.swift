import SwiftUI

struct MachinePanel: View {
    let model: AppModel
    private var output: OutputModel { model.output }

    var body: some View {
        Section(L("Conexión")) {
            if let prefs = model.preferences {
                transport(prefs.machine)
                if !prefs.plotterName.isEmpty { Text(prefs.plotterName).font(.subheadline) }
            }
            Label(statusName, systemImage: output.machinePhase == .ready ? "checkmark.circle.fill" : "cable.connector")
            if let snapshot = output.status, !snapshot.version.isEmpty {
                Text(snapshot.version).font(.caption).foregroundStyle(.secondary)
            }
            if output.machinePhase == .offline {
                Button(L("Conectar")) { output.act(.connect) }
                    .disabled(!output.canCommand || model.preferences == nil)
            } else if output.machinePhase == .connecting {
                Button(L("Cancelar conexión")) { output.act(.disconnect) }.disabled(!output.canCommand)
            } else if output.machinePhase == .ready {
                Button(L("Desconectar")) { output.act(.disconnect) }.disabled(!output.canCommand)
            }
            if let message = output.machineError ?? output.status?.message { Text(L(message)) }
        }
        if output.isPlotting {
            Section(L("Trazado")) {
                if let snapshot = output.status {
                    ProgressView(value: Double(snapshot.progress), total: max(1, Double(snapshot.total)))
                    if let ink = snapshot.waitingPen {
                        LabeledContent(L("Cambiar tinta"), value: L(ink))
                    }
                    if let wait = snapshot.dryingSeconds {
                        LabeledContent(L("Esperando secado"), value: outputDuration(wait))
                    }
                }
                if output.status?.paused == true {
                    Button(L("Continuar"), systemImage: "play.fill") { output.resumePlot() }
                } else {
                    Button(L("Pausar"), systemImage: "pause.fill") { output.pausePlot() }
                }
                Button(L("Detener"), systemImage: "stop.fill", role: .destructive) { output.stopPlot() }
                    .disabled(output.status?.stopping == true)
            }
        } else {
            Section(L("Pruebas mecánicas")) {
                Button(L("Subir pluma"), systemImage: "arrow.up") { output.act(.penUp) }
                Button(L("Bajar pluma"), systemImage: "arrow.down") { output.act(.penDown) }
                Button(L("Soltar motores"), systemImage: "lock.open") { output.act(.release) }
                Button(L("Volver al origen"), systemImage: "location") { output.act(.home) }
            }
            .disabled(output.machinePhase != .ready || !output.canCommand)
            if output.status?.awayFromOrigin == true && output.status?.engaged == false {
                Text(L("Coloca el carro en el origen antes de volver a trazar."))
                    .foregroundStyle(.secondary)
            }
        }
    }

    private func transport(_ settings: NativeMachineSettings) -> some View {
        VStack(alignment: .leading, spacing: 8) {
            Picker(L("Transporte"), selection: Binding(get: { settings.wifi }, set: { wifi in
                var edited = settings
                edited.wifi = wifi
                model.editPreferences(.machine(machine: edited))
            })) {
                Text("USB").tag(false)
                Text("Wi-Fi").tag(true)
            }
            .pickerStyle(.segmented)
            .labelsHidden()
            .accessibilityLabel(L("Transporte"))
            if settings.wifi {
                TextFieldRow(title: L("Host"), value: settings.host) { host in
                    var edited = settings; edited.host = host
                    model.editPreferences(.machine(machine: edited))
                }
                DesignNumberRow(label: "Puerto", value: Double(settings.port), integer: true) { port in
                    guard (1...65535).contains(port) else { return }
                    var edited = settings; edited.port = UInt16(port.rounded())
                    model.editPreferences(.machine(machine: edited))
                }
            }
            if let error = model.preferenceError { Text(error).font(.caption).foregroundStyle(.orange) }
        }
        .disabled(output.machinePhase != .offline)
    }

    private var statusName: String {
        switch output.machinePhase {
        case .offline: L("Desconectada")
        case .connecting: L("Conectando…")
        case .ready: L("Lista")
        case .busy: L("Máquina ocupada")
        case .plotting:
            if output.status?.stopping == true { L("Deteniendo…") }
            else if output.status?.paused == true { L("En pausa") }
            else { L("Trazando…") }
        }
    }
}

enum MachineDialog: String, Identifiable {
    case ink, drying
    var id: Self { self }
}

struct MachineActionSheet: View {
    let kind: MachineDialog
    let model: AppModel

    var body: some View {
        VStack(alignment: .leading, spacing: 16) {
            Label(kind == .ink ? L("Cambiar tinta") : L("Esperando secado"),
                  systemImage: kind == .ink ? "drop" : "hourglass")
                .font(.headline)
            if kind == .ink, let ink = model.output.status?.waitingPen {
                Text(L(ink)).font(.title3)
            } else if let seconds = model.output.status?.dryingSeconds {
                Text(outputDuration(seconds)).monospacedDigit()
            }
            HStack {
                Button(L("Detener"), role: .destructive) {
                    model.output.stopPlot()
                    model.machineDialog = nil
                }
                Spacer()
                if kind == .ink {
                    Button(L("Continuar")) {
                        model.output.resumePlot()
                        model.machineDialog = nil
                    }
                    .keyboardShortcut(.defaultAction)
                } else {
                    Button(L("Ver recorrido")) { model.machineDialog = nil }
                        .keyboardShortcut(.defaultAction)
                }
            }
        }
        .padding(22)
        .frame(width: 360)
    }
}
