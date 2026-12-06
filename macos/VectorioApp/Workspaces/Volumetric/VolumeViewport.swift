import SwiftUI
import UniformTypeIdentifiers

enum VolumeFile {
    static let extensions = ["obj", "stl"]
    static var types: [UTType] { extensions.compactMap { UTType(filenameExtension: $0) } }

    static func accepts(_ url: URL) -> Bool {
        url.isFileURL && extensions.contains(url.pathExtension.lowercased())
    }
}

struct VolumeModePicker: View {
    @Bindable var volume: VolumeModel

    var body: some View {
        Picker(L("Vista del modelo 3D"), selection: $volume.layout) {
            ForEach(VolumeLayout.allCases) { mode in Text(mode.name).tag(mode) }
        }
        .pickerStyle(.segmented)
        .labelsHidden()
        .accessibilityLabel(L("Vista del modelo 3D"))
        .fixedSize()
        .padding(5)
        .modifier(CanvasGlass())
    }
}

struct VolumeViewport: View {
    let model: AppModel
    private var volume: VolumeModel { model.volume }

    var body: some View {
        HStack(spacing: 0) {
            if volume.layout == .split, let settings = volume.settings, volume.mesh != nil {
                OrbitMetalView(model: volume, camera: model.camera, settings: settings,
                               onDrop: { urls in model.receiveVolume(urls) }, onFailure: { model.showMetalFailure() })
                    .overlay(alignment: .bottomLeading) {
                        if volume.showAxes {
                            OrbitAxes(basis: OrbitOrientation(settings)).padding(.leading, 14).padding(.bottom, 62)
                        }
                    }
                    .frame(maxWidth: .infinity, maxHeight: .infinity)
                Divider()
            }
            MetalCanvasView(buffer: volume.result?.canvas, camera: model.camera, paperColor: model.tint.rgba,
                            interaction: nil, acceptsModels: true, onDrop: { urls in model.receiveVolume(urls) },
                            onFailure: { model.showMetalFailure() })
                .frame(maxWidth: .infinity, maxHeight: .infinity)
        }
        .ignoresSafeArea(edges: .top)
        .overlay {
            if volume.mesh == nil && !volume.loading {
                EmptyCanvasState(
                    symbol: "cube",
                    title: L("Convierte un modelo 3D en trazos"),
                    subtitle: L("Suelta un archivo OBJ o STL, o prueba con una figura geométrica."),
                    tint: model.tint
                ) {
                    Button(L("Importar OBJ / STL…"), systemImage: "square.and.arrow.down") { model.openVolumePanel() }
                    Button(L("Abrir figura de prueba"), systemImage: "cube") { volume.open(.primitive(primitive: .torus)) }
                }
            }
        }
    }
}

private struct OrbitAxes: View {
    let basis: OrbitOrientation

    var body: some View {
        Canvas { context, size in
            let center = CGPoint(x: size.width / 2, y: size.height / 2)
            let colors: [Color] = [.red, .green, .blue]
            for (index, label) in ["X", "Y", "Z"].enumerated() {
                let x = Double(basis.right[index]), y = Double(-basis.up[index])
                let point = CGPoint(x: center.x + x * 25, y: center.y + y * 25)
                var path = Path()
                path.move(to: center)
                path.addLine(to: point)
                context.stroke(path, with: .color(colors[index]), style: StrokeStyle(lineWidth: 1.8, lineCap: .round))
                context.draw(Text(label).font(.caption2.weight(.semibold)).foregroundStyle(.primary),
                             at: CGPoint(x: center.x + x * 34, y: center.y + y * 34))
            }
            context.fill(Path(ellipseIn: CGRect(x: center.x - 2, y: center.y - 2, width: 4, height: 4)), with: .color(.primary))
        }
        .frame(width: 76, height: 76)
        .allowsHitTesting(false)
        .accessibilityLabel(L("Ejes X, Y, Z"))
    }
}
