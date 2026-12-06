import SwiftUI

struct VectorThumbnailView: View {
    let buffer: CanvasBuffer?
    var loading = true

    var body: some View {
        ZStack {
            Canvas { context, size in
                context.fill(Path(CGRect(origin: .zero, size: size)), with: .color(.white))
                guard let buffer, buffer.paper.x > 0, buffer.paper.y > 0 else { return }
                let inset: CGFloat = 3
                let availW = max(1, size.width - inset * 2)
                let availH = max(1, size.height - inset * 2)
                let scale = min(availW / CGFloat(buffer.paper.x), availH / CGFloat(buffer.paper.y))
                let ox = (size.width - CGFloat(buffer.paper.x) * scale) * 0.5
                let oy = (size.height - CGFloat(buffer.paper.y) * scale) * 0.5
                let stride = max(1, buffer.segmentCount / 3_500)
                let paths = buffer.data.withUnsafeBytes { (bytes: UnsafeRawBufferPointer) in
                    var paths: [UInt32: Path] = [:]
                    func coord(_ offset: Int) -> CGFloat {
                        CGFloat(Float(bitPattern: UInt32(littleEndian: bytes.loadUnaligned(fromByteOffset: offset, as: UInt32.self)))) * scale
                    }
                    for index in Swift.stride(from: 0, to: buffer.segmentCount, by: stride) {
                        let offset = CanvasBuffer.headerSize + index * CanvasBuffer.segmentStride
                        let rgba = UInt32(littleEndian: bytes.loadUnaligned(fromByteOffset: offset + 20, as: UInt32.self))
                        paths[rgba, default: Path()].move(to: CGPoint(x: ox + coord(offset), y: oy + coord(offset + 4)))
                        paths[rgba, default: Path()].addLine(to: CGPoint(x: ox + coord(offset + 8), y: oy + coord(offset + 12)))
                    }
                    return paths
                }
                for (rgba, path) in paths {
                    context.stroke(path, with: .color(workshopInkColor(rgba)), lineWidth: 0.5)
                }
            }
            if buffer == nil && loading {
                ProgressView()
                    .controlSize(.mini)
                    .tint(.secondary)
            }
        }
        .clipShape(.rect(cornerRadius: 5))
        .overlay(RoundedRectangle(cornerRadius: 5).strokeBorder(.primary.opacity(0.14), lineWidth: 0.75))
    }
}

struct StyleSelectorRow<PopoverContent: View>: View {
    let title: String
    let value: String
    @Binding var isPresented: Bool
    @ViewBuilder let popoverContent: () -> PopoverContent

    var body: some View {
        Button { isPresented.toggle() } label: {
            LabeledContent(title) {
                HStack(spacing: 5) {
                    Text(value)
                        .lineLimit(1)
                        .foregroundStyle(.primary)
                    Image(systemName: "chevron.up.chevron.down")
                        .font(.caption2)
                        .foregroundStyle(.secondary)
                        .accessibilityHidden(true)
                }
            }
            .contentShape(.rect)
        }
        .buttonStyle(.borderless)
        .popover(isPresented: $isPresented, arrowEdge: .trailing) {
            popoverContent()
        }
    }
}

struct StyleCatalogEntry: Identifiable, Hashable {
    let id: String
    let title: String
    let category: String
    let subtitle: String?
    let selected: Bool
    let deletable: Bool
}

struct StyleCatalogPopover: View {
    let searchPrompt: String
    let entries: [StyleCatalogEntry]
    let thumbnail: (String) -> CanvasBuffer?
    let onAppearEntry: ((String) async -> Void)?
    let onSelect: (String) -> Void
    let onDelete: ((String) -> Void)?
    @State private var query = ""

    private var filtered: [StyleCatalogEntry] {
        entries.filter {
            query.isEmpty
                || $0.title.localizedStandardContains(query)
                || $0.category.localizedStandardContains(query)
                || ($0.subtitle?.localizedStandardContains(query) == true)
        }
    }

    var body: some View {
        VStack(spacing: 8) {
            TextField(searchPrompt, text: $query)
                .textFieldStyle(.roundedBorder)
            if filtered.isEmpty {
                ContentUnavailableView.search(text: query)
            } else {
                ScrollView {
                    LazyVStack(alignment: .leading, spacing: 4) {
                        ForEach(Array(filtered.enumerated()), id: \.element.id) { index, entry in
                            if index == 0 || filtered[index - 1].category != entry.category {
                                Text(entry.category)
                                    .font(.subheadline.weight(.semibold))
                                    .foregroundStyle(.secondary)
                                    .padding(.top, index == 0 ? 2 : 10)
                                    .padding(.leading, 4)
                            }
                            Button { onSelect(entry.id) } label: {
                                HStack(spacing: 10) {
                                    VectorThumbnailView(buffer: thumbnail(entry.id))
                                        .frame(width: 72, height: 50)
                                        .accessibilityHidden(true)
                                    VStack(alignment: .leading, spacing: 2) {
                                        Text(entry.title)
                                            .font(.callout.weight(entry.selected ? .semibold : .regular))
                                            .foregroundStyle(.primary)
                                            .lineLimit(1)
                                        if let subtitle = entry.subtitle, !subtitle.isEmpty {
                                            Text(subtitle)
                                                .font(.caption)
                                                .foregroundStyle(.secondary)
                                                .lineLimit(2)
                                        }
                                    }
                                    Spacer(minLength: 4)
                                    if entry.selected {
                                        Image(systemName: "checkmark")
                                            .font(.caption.weight(.semibold))
                                            .foregroundStyle(Color.accentColor)
                                    }
                                }
                                .padding(.horizontal, 6)
                                .padding(.vertical, 5)
                                .background(entry.selected ? Color.accentColor.opacity(0.14) : Color.clear,
                                            in: .rect(cornerRadius: 7))
                                .contentShape(.rect)
                            }
                            .buttonStyle(.plain)
                            .accessibilityAddTraits(entry.selected ? [.isSelected] : [])
                            .task(id: entry.id) {
                                if let onAppearEntry { await onAppearEntry(entry.id) }
                            }
                            .contextMenu {
                                if entry.deletable, let onDelete {
                                    Button(L("Eliminar estilo"), role: .destructive) { onDelete(entry.id) }
                                }
                            }
                        }
                    }
                    .padding(.bottom, 4)
                }
            }
        }
        .padding(12)
        .frame(width: 348, height: 470)
    }
}

struct PaperPresetPicker: View {
    let currentName: String
    let presets: [VolumePaper]
    let select: (VolumePaper) -> Void

    static let standardPresets: [VolumePaper] = [
        VolumePaper(name: "A3 apaisado", width: 420, height: 297, margin: 15),
        VolumePaper(name: "A3 vertical", width: 297, height: 420, margin: 15),
        VolumePaper(name: "A4 apaisado", width: 297, height: 210, margin: 15),
        VolumePaper(name: "A4 vertical", width: 210, height: 297, margin: 15),
        VolumePaper(name: "A5 apaisado", width: 210, height: 148, margin: 15),
        VolumePaper(name: "Postal", width: 148, height: 105, margin: 15),
    ]

    var body: some View {
        LabeledContent(L("Formato")) {
            Menu {
                ForEach(presets, id: \.name) { preset in
                    Button {
                        select(preset)
                    } label: {
                        if currentName == preset.name {
                            Label(L(preset.name), systemImage: "checkmark")
                        } else {
                            Text(L(preset.name))
                        }
                    }
                }
            } label: {
                Text(L(currentName))
            }
        }
    }
}

struct EmptyCanvasState<Actions: View>: View {
    let symbol: String
    let title: String
    let subtitle: String
    let tint: PaperTint
    @ViewBuilder let actions: () -> Actions

    private var paperScheme: ColorScheme {
        tint == .gray || tint == .black ? .dark : .light
    }

    var body: some View {
        VStack(spacing: 14) {
            Image(systemName: symbol)
                .font(.system(size: 30, weight: .light))
                .foregroundStyle(.secondary)
                .accessibilityHidden(true)
            VStack(spacing: 5) {
                Text(title)
                    .font(.title3.weight(.semibold))
                Text(subtitle)
                    .font(.callout)
                    .foregroundStyle(.secondary)
                    .multilineTextAlignment(.center)
            }
            HStack(spacing: 8) {
                actions()
            }
            .buttonStyle(.bordered)
            .controlSize(.regular)
        }
        .padding(.horizontal, 24)
        .padding(.vertical, 20)
        .frame(maxWidth: 400)
        .environment(\.colorScheme, paperScheme)
    }
}

struct WorkshopSlider: View {
    let title: String
    let value: Double
    let range: ClosedRange<Double>
    let step: Double
    var suffix = ""
    var logarithmic = false
    var percent = false
    var zeroLabel: String? = nil
    let change: (Double) -> Void

    var body: some View {
        VStack(spacing: 2) {
            LabeledContent {
                Text(formattedValue)
                    .monospacedDigit()
                    .foregroundStyle(.secondary)
            } label: { Text(title) }
            slider
                .labelsHidden()
                .accessibilityLabel(title)
        }
    }

    private var formattedValue: String {
        if let zeroLabel, value <= range.lowerBound + 1e-6 && range.lowerBound == 0 {
            return L(zeroLabel)
        }
        if percent {
            return (value * 100).formatted(.number.locale(AppLocalization.locale).precision(.fractionLength(0))) + " %"
        }
        return value.formatted(.number.locale(AppLocalization.locale).precision(.fractionLength(0...2))) + suffix
    }

    private var increment: Double { max(step, 0.001) }

    private var clamped: Double { min(max(value, range.lowerBound), range.upperBound) }

    @ViewBuilder private var slider: some View {
        if logarithmic && range.upperBound > range.lowerBound {
            Slider(value: Binding(
                get: { toLogPosition(clamped) },
                set: { snap(fromLogPosition($0)) }
            ), in: 0...1) {
                Text(title)
            }
            .accessibilityAdjustableAction { direction in
                switch direction {
                case .increment: snap(clamped + increment)
                case .decrement: snap(clamped - increment)
                @unknown default: break
                }
            }
        } else if (range.upperBound - range.lowerBound) / increment <= 24 {
            Slider(value: Binding(get: { clamped }, set: { change($0) }), in: range, step: increment) {
                Text(title)
            }
        } else {
            // SwiftUI crea una marca por paso. En controles amplios esto bloquearía
            // el layout de AppKit con miles de marcas invisibles.
            Slider(value: Binding(get: { clamped }, set: { snap($0) }), in: range) {
                Text(title)
            }
            .accessibilityAdjustableAction { direction in
                switch direction {
                case .increment: snap(clamped + increment)
                case .decrement: snap(clamped - increment)
                @unknown default: break
                }
            }
        }
    }

    private func toLogPosition(_ v: Double) -> Double {
        let lo = range.lowerBound
        let hi = range.upperBound
        if lo > 0 {
            return (log(max(v, lo)) - log(lo)) / max(log(hi) - log(lo), 1e-9)
        }
        let span = max(hi - lo, 1e-9)
        return log1p(max(0, v - lo)) / log1p(span)
    }

    private func fromLogPosition(_ t: Double) -> Double {
        let clampedT = min(max(t, 0), 1)
        let lo = range.lowerBound
        let hi = range.upperBound
        if lo > 0 {
            return exp(log(lo) + clampedT * (log(hi) - log(lo)))
        }
        return lo + expm1(clampedT * log1p(hi - lo))
    }

    private func snap(_ newValue: Double) {
        let lower = range.lowerBound
        let stepped = lower + ((newValue - lower) / increment).rounded() * increment
        change(min(max(stepped, lower), range.upperBound))
    }
}
