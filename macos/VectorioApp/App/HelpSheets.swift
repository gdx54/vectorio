import SwiftUI

enum HelpTopic: String, Identifiable {
    case firstDrawing, shortcuts
    var id: Self { self }
}

struct HelpSheet: View {
    let topic: HelpTopic
    let model: AppModel

    var body: some View {
        VStack(alignment: .leading, spacing: 12) {
            Text(topic == .firstDrawing ? L("Mi primer dibujo") : L("Atajos de teclado"))
                .font(.title2.weight(.semibold))
            if topic == .firstDrawing { firstDrawing }
            else { shortcuts }
            HStack {
                if topic == .firstDrawing {
                    Button(L("Ir a Diseño")) {
                        model.workspace = .design
                        model.helpSheet = nil
                    }
                }
                Spacer()
                Button(L("Cerrar")) { model.helpSheet = nil }.keyboardShortcut(.defaultAction)
            }
        }
        .padding(22)
        .frame(width: 470)
    }

    private var firstDrawing: some View {
        VStack(alignment: .leading, spacing: 12) {
            instruction("1", "Dibuja o importa", "En Diseño, usa Mano alzada o importa un SVG. Escenas, Foto y Modelo 3D también pueden añadir trazos al lienzo.")
            instruction("2", "Revisa papel y tintas", "Elige el formato del papel y comprueba el color y el grosor de cada rotulador.")
            instruction("3", "Prepara el recorrido", "Abre Salida. Reproduce el recorrido y comprueba las zonas húmedas antes de exportar o conectar el plóter.")
            instruction("4", "Exporta o traza", "Guarda el plan JSON para conservar las esperas, o exporta la ruta SVG para usar sus trazos.")
        }
    }

    private func instruction(_ number: String, _ title: String, _ detail: String) -> some View {
        HStack(alignment: .top, spacing: 10) {
            Text(number).monospacedDigit().foregroundStyle(.secondary)
            VStack(alignment: .leading, spacing: 3) {
                Text(L(title)).fontWeight(.semibold)
                Text(L(detail)).foregroundStyle(.secondary)
            }
        }
    }

    private var shortcuts: some View {
        ScrollView {
            VStack(alignment: .leading, spacing: 8) {
                shortcut("Diseño · Escenas · Foto · Modelo 3D · Salida", "⌘1 – ⌘5")
                shortcut("Nuevo", "⌘N")
                shortcut("Abrir proyecto…", "⌘O")
                shortcut("Guardar", "⌘S")
                shortcut("Deshacer / Rehacer", "⌘Z / ⇧⌘Z")
                shortcut("Mostrar u ocultar la barra lateral", "⌥⌘S")
                shortcut("Mostrar u ocultar el inspector", "⌥⌘I")
                shortcut("Herramientas de Diseño", "V · A · P · T · S")
                shortcut("Ajustar / Tamaño real", "⌘0 / ⇧⌘0")
                shortcut("Reproducir o pausar el recorrido", L("Espacio"))
                shortcut("Desplazar el lienzo en Salida", L("⇧ Espacio y arrastrar"))
                shortcut("Ajustes", "⌘,")
            }
        }
        .frame(maxHeight: 365)
    }

    private func shortcut(_ label: String, _ keys: String) -> some View {
        LabeledContent(L(label), value: keys).monospacedDigit()
    }
}
