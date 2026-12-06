import SwiftUI

struct OutputViewport: View {
    let model: AppModel
    private var output: OutputModel { model.output }

    var body: some View {
        canvas.ignoresSafeArea(edges: .top).overlay { status }
    }

    private var canvas: MetalCanvasView {
        let plan = output.display
        let routing = output.mode == .route
        let buffer: CanvasBuffer? = routing ? plan?.route : (model.canvas ?? plan?.route)
        let spaceAction: (() -> Void)? = routing ? { output.togglePlayback() } : nil
        return MetalCanvasView(buffer: buffer, camera: model.camera,
                               paperColor: routing ? model.tint.rgba : 0xffffffff,
                               interaction: nil, output: material, onSpace: spaceAction,
                               onDrop: { model.receive($0) }, onFailure: { model.showMetalFailure() })
    }

    @ViewBuilder private var status: some View {
        if let message = output.message {
            VStack(spacing: 8) {
                Text(message)
                Button(L("Recalcular")) { output.refresh(force: true) }
            }
            .padding(12)
            .background(.regularMaterial, in: .rect(cornerRadius: 10))
        } else if output.computing && output.display == nil {
            ProgressView(L("Preparando la salida…"))
                .padding(12)
                .background(.regularMaterial, in: .rect(cornerRadius: 10))
        } else if !output.computing && model.document?.canExport != true {
            EmptyCanvasState(
                symbol: "paperplane",
                title: L("Nada que trazar todavía"),
                subtitle: L("Añade trazos al lienzo para preparar la salida."),
                tint: output.mode == .route ? model.tint : .white
            ) {
                Button(L("Ir a Diseño"), systemImage: "pencil.and.outline") { model.workspace = .design }
            }
        }
    }

    private var material: OutputCanvasOptions {
        if output.mode == .route {
            return OutputCanvasOptions(segments: output.display?.textures.segments, times: output.display?.textures.times,
                                       time: Float(output.displayTime), travels: output.showTravel)
        }
        let grid = output.heat
        let size = grid.map { SIMD2(Float($0.width) * Float($0.cellMm), Float($0.height) * Float($0.cellMm)) } ?? .zero
        return OutputCanvasOptions(heat: output.display?.textures.maps[output.mode.rawValue], heatSize: size,
                                   showInk: output.showDrawing)
    }
}

struct OutputModePicker: View {
    @Bindable var output: OutputModel

    var body: some View {
        HStack(spacing: 8) {
            Picker(L("Vista de salida"), selection: $output.mode) {
                ForEach(OutputMode.allCases) { mode in Text(mode.name).tag(mode) }
            }
            .pickerStyle(.segmented)
            .labelsHidden()
            .accessibilityLabel(L("Vista de salida"))
            if output.mode != .route {
                Toggle(L("Ver dibujo"), systemImage: "pencil.line", isOn: $output.showDrawing)
                    .toggleStyle(.button)
                    .labelStyle(.iconOnly)
                    .help(L("Ver dibujo"))
            }
        }
        .padding(5)
        .modifier(CanvasGlass())
        .padding(.horizontal, 12)
    }
}

struct OutputPlaybackPanel: View {
    @Bindable var output: OutputModel

    var body: some View {
        VStack(spacing: 8) {
            Button {
                output.panelExpanded.toggle()
            } label: {
                Label(output.panelExpanded ? L("Plegar panel de salida") : L("Desplegar panel de salida"),
                      systemImage: output.panelExpanded ? "chevron.down" : "chevron.up")
                    .labelStyle(.iconOnly)
                    .frame(maxWidth: .infinity)
            }
            .buttonStyle(.borderless)
            .accessibilityIdentifier("output-panel-toggle")
            if output.panelExpanded {
                if output.mode == .route, let display = output.display {
                    playback(display)
                } else if let heat = output.heat {
                    legend(heat)
                }
            }
        }
        .padding(.horizontal, 12)
        .padding(.vertical, 8)
        .frame(maxWidth: 520)
        .modifier(CanvasGlass(roundedRectangle: true))
        .padding(.horizontal, 12)
    }

    private func playback(_ display: PreparedOutput) -> some View {
        VStack(alignment: .leading, spacing: 5) {
            HStack(spacing: 9) {
                Button(output.playing ? L("Pausar simulación") : L("Reproducir simulación"),
                       systemImage: output.playing ? "pause.fill" : "play.fill") {
                    output.togglePlayback()
                }
                .labelStyle(.iconOnly)
                .buttonStyle(.borderless)
                .help(L("Reproducir o pausar con Espacio"))
                .disabled(output.isPlotting)
                Text(outputClock(output.displayTime) + " / " + outputClock(output.duration))
                    .font(.caption.monospacedDigit())
                    .accessibilityLabel(L("Tiempo actual y total"))
                Spacer(minLength: 0)
                Picker(L("Velocidad de simulación"), selection: $output.speed) {
                    ForEach([1.0, 5, 20, 60], id: \.self) { value in Text("×" + Int(value).formatted(.number.locale(AppLocalization.locale))).tag(value) }
                }
                .labelsHidden()
                .accessibilityLabel(L("Velocidad de simulación"))
                .fixedSize()
                .disabled(output.isPlotting)
                Toggle(L("Viajes"), isOn: $output.showTravel)
            }
            OutputTimeline(data: display.frame.timeline)
                .frame(height: 10)
                .accessibilityLabel(L("Acciones y tintas del recorrido"))
            Slider(value: Binding(get: { min(output.displayTime, output.duration) }, set: { time in output.seek(time) }),
                   in: 0...max(0.001, output.duration)) { Text(L("Posición en el recorrido")) }
                .labelsHidden()
                .accessibilityLabel(L("Posición en el recorrido"))
                .disabled(output.isPlotting)
        }
        .controlSize(.small)
    }

    private func legend(_ heat: OutputHeat) -> some View {
        VStack(spacing: 5) {
            HStack(spacing: 8) {
                ForEach(Array(HeatLegend.colors.enumerated()), id: \.offset) { index, color in
                    HStack(spacing: 4) {
                        RoundedRectangle(cornerRadius: 2).fill(color).frame(width: 11, height: 8)
                        Text(HeatLegend.labels[index]).monospacedDigit()
                    }
                }
            }
            Text(output.mode == .ink ? L("Pasadas de tinta por celda") : L("Pasadas húmedas por celda"))
                .foregroundStyle(.secondary)
                .accessibilityValue(L("Máximo") + " " + heat.max.formatted(.number.locale(AppLocalization.locale)))
        }
        .font(.caption)
    }
}

private enum HeatLegend {
    static let labels = ["1", "2", "3", "4–5", "6–9", "10+"]
    static let colors: [Color] = [
        Color(white: 150/255).opacity(90/255), Color(red: 250/255, green: 204/255, blue: 21/255),
        Color(red: 249/255, green: 140/255, blue: 22/255), Color(red: 234/255, green: 72/255, blue: 30/255),
        Color(red: 190/255, green: 18/255, blue: 60/255), Color(red: 88/255, green: 28/255, blue: 135/255)
    ]
}

private struct OutputTimeline: View {
    let data: Data

    var body: some View {
        Canvas { context, size in
            let count = data.count / 5
            guard count > 0 else { return }
            let width = size.width / Double(count)
            data.withUnsafeBytes { (bytes: UnsafeRawBufferPointer) in
                for i in 0..<count {
                    let offset = i * 5
                    let action: Color = switch bytes[offset] {
                    case 1: .accentColor
                    case 2: .gray
                    case 3: .orange
                    case 4: .purple
                    default: .clear
                    }
                    let ink = Color(red: Double(bytes[offset + 1]) / 255, green: Double(bytes[offset + 2]) / 255,
                                    blue: Double(bytes[offset + 3]) / 255)
                    let x = Double(i) * width
                    context.fill(Path(CGRect(x: x, y: 0, width: width + 0.5, height: 4)), with: .color(action))
                    context.fill(Path(CGRect(x: x, y: 5, width: width + 0.5, height: 5)), with: .color(ink))
                }
            }
        }
        .clipShape(.rect(cornerRadius: 2))
    }
}

func outputClock(_ seconds: Double) -> String {
    let seconds = Int(max(0, seconds.rounded(.down)))
    let minutes = seconds / 60
    let tail = String(format: "%02d", seconds % 60)
    if minutes < 60 { return "\(minutes):\(tail)" }
    return "\(minutes / 60):" + String(format: "%02d", minutes % 60) + ":" + tail
}

func outputDuration(_ seconds: Double) -> String {
    let total = Int(max(0, seconds.rounded(.up)))
    return total < 60 ? total.formatted(.number.locale(AppLocalization.locale)) + " s" : outputClock(Double(total))
}
