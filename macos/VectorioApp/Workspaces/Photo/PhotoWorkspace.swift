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
        VStack(spacing: 10) {
            Image(systemName: "photo.badge.plus")
                .font(.system(size: 28, weight: .light))
                .foregroundStyle(.secondary)
                .accessibilityHidden(true)
            Text(L("Convierte una foto en trazos")).font(.headline)
            Text(L("Suelta una imagen sobre el lienzo."))
                .foregroundStyle(.secondary)
            Button(L("Abrir imagen…")) { model.openPhotoPanel() }
                .buttonStyle(.bordered)
                .padding(.top, 2)
        }
        .multilineTextAlignment(.center)
        .padding(.vertical, 20)
        .padding(.horizontal, 24)
        .background(.regularMaterial, in: .rect(cornerRadius: 14))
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
    private var drafts: WorkshopModel { model.workshops }

    var body: some View {
        if let photo = drafts.photoSource {
            Form {
                Section {
                    Label(photo.name, systemImage: "photo").lineLimit(2)
                    Button(L("Abrir otra imagen…")) { model.openPhotoPanel() }
                }
                Section(L("Histograma")) {
                    HistogramView(values: drafts.photoFrame?.preview.histogram ?? [])
                }
                Section(L("Luz")) {
                    Toggle(L("Niveles automáticos"), isOn: binding(\.autoLevels))
                    slider(L("Brillo"), \.brightness, -1...1)
                    slider(L("Contraste"), \.contrast, -1...1)
                    slider(L("Tonos medios"), \.midtones, -1...1)
                }
                Section(L("Color")) {
                    slider(L("Saturación"), \.saturation, 0...2)
                    slider(L("Tono"), \.hue, -180...180, step: 1, suffix: "°")
                    slider(L("Temperatura"), \.warmth, -1...1)
                }
            }
            .formStyle(.grouped)
            .disabled(drafts.photoLoading)
        }
    }

    private func slider(_ label: String, _ path: WritableKeyPath<PhotoSettings, Double>,
                        _ range: ClosedRange<Double>, step: Double = 0.01, suffix: String = "") -> some View {
        let control = binding(path)
        return WorkshopSlider(title: label, value: control.wrappedValue, range: range, step: step, suffix: suffix) {
            control.wrappedValue = $0
        }
    }

    private func binding<Value>(_ path: WritableKeyPath<PhotoSettings, Value>) -> Binding<Value> {
        let fallback = drafts.photoSettings[drafts.photoPass][keyPath: path]
        return Binding(get: {
            drafts.photoSettings.indices.contains(drafts.photoPass)
                ? drafts.photoSettings[drafts.photoPass][keyPath: path] : fallback
        }, set: { value in drafts.changePhoto { $0[keyPath: path] = value } })
    }
}

struct PhotoInspector: View {
    @Bindable var drafts: WorkshopModel

    var body: some View {
        if let options = drafts.photoOptions, drafts.photoSettings.indices.contains(drafts.photoPass) {
            let mode = drafts.photoSettings[drafts.photoPass].mode
            Form {
                Section(L("Estilo")) {
                    if drafts.photoSettings.count > 1 {
                        Picker(L("Estilo de separación"), selection: $drafts.photoPass) {
                            ForEach(drafts.photoSettings.indices, id: \.self) { i in
                                let style = drafts.photoSettings[i].mode
                                Text("\(i + 1) · " + L(options.styles.first { $0.id == style }?.label ?? style)).tag(i)
                            }
                        }
                    }
                    choices(L("Vectorización"), \.mode, options.styles)
                    if mode == "Mix" {
                        choices(L("Juego de tintas"), \.palette, options.palettes)
                    } else if mode == "Colors" {
                        Stepper(value: Binding(get: { Int(binding(\.colors).wrappedValue) },
                                               set: { binding(\.colors).wrappedValue = UInt32($0) }), in: 2...16) {
                            LabeledContent(L("Colores"), value: binding(\.colors).wrappedValue.formatted(.number.locale(AppLocalization.locale)))
                        }
                    }
                }
                if ["Mix", "Colors", "Silhouette"].contains(mode) {
                    Section(mode == "Mix" ? L("Trama") : L("Relleno")) {
                        if mode == "Mix" { choices(L("Trama"), \.screen, options.screens) }
                        else { choices(L("Relleno"), \.fill, options.fills) }
                        if mode == "Mix" || binding(\.fill).wrappedValue != "None" {
                            slider(L("Separación"), \.spacing, 0.15...8, step: 0.05, suffix: " mm")
                            slider(L("Ángulo"), \.angle, 0...360, step: 1, suffix: "°")
                            if mode != "Mix" { Toggle(L("Dibujar contorno"), isOn: binding(\.outline)) }
                        }
                    }
                }
                Section(L("Detalle")) {
                    slider(L("Simplificación"), \.detail, 0...8, step: 0.1)
                    WorkshopSlider(title: L("Resolución"), value: Double(binding(\.resolution).wrappedValue),
                                   range: 120...1600, step: 10, suffix: " px") { binding(\.resolution).wrappedValue = UInt32($0) }
                    Toggle(L("Invertir"), isOn: binding(\.invert))
                }
                Section(L("Papel")) {
                    WorkshopSlider(title: L("Área útil"), value: drafts.photoSize, range: 5...100, step: 1,
                                   suffix: " %", change: { size in drafts.resizePhoto(size) })
                }
            }
            .formStyle(.grouped)
            .disabled(drafts.photoLoading)
        }
    }

    private func choices(_ title: String, _ path: WritableKeyPath<PhotoSettings, String>,
                         _ options: [WorkshopOption]) -> some View {
        Picker(title, selection: binding(path)) {
            ForEach(options, id: \.id) { Text(L($0.label)).tag($0.id) }
        }
    }

    private func slider(_ label: String, _ path: WritableKeyPath<PhotoSettings, Double>,
                        _ range: ClosedRange<Double>, step: Double, suffix: String = "") -> some View {
        let control = binding(path)
        return WorkshopSlider(title: label, value: control.wrappedValue, range: range, step: step, suffix: suffix) {
            control.wrappedValue = $0
        }
    }

    private func binding<Value>(_ path: WritableKeyPath<PhotoSettings, Value>) -> Binding<Value> {
        let fallback = drafts.photoSettings[drafts.photoPass][keyPath: path]
        return Binding(get: {
            drafts.photoSettings.indices.contains(drafts.photoPass)
                ? drafts.photoSettings[drafts.photoPass][keyPath: path] : fallback
        }, set: { value in drafts.changePhoto { $0[keyPath: path] = value } })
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
