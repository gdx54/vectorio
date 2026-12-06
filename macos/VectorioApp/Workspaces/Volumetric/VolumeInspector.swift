import SwiftUI

struct VolumeInspector: View {
    let volume: VolumeModel
    @State private var palettePass: UInt64?

    var body: some View {
        if let controls = volume.controls {
            Form {
                Section(L("Pasadas")) {
                    ForEach(Array(controls.passes.enumerated()), id: \.element.id) { index, pass in
                        row(pass, index: index, controls: controls)
                    }
                    Menu(L("Añadir pasada"), systemImage: "plus") {
                        ForEach(volume.passTypes, id: \.id) { type in
                            Button(L(type.label)) { volume.edit(.add(kind: type.id)) }
                        }
                        if !volume.readingStyles.isEmpty {
                            Divider()
                            Menu(L("Añadir mapa de lectura")) {
                                ForEach(volume.readingStyles, id: \.id) { style in
                                    Button(L(style.label)) { volume.edit(.addReadingStyle(style: style.id)) }
                                }
                            }
                        }
                    }
                }
                if let pass = volume.selected,
                   let index = controls.passes.firstIndex(where: { $0.id == pass.id }) {
                    passSections(pass, index: index, controls: controls)
                }
            }
            .formStyle(.grouped)
            .disabled(volume.loading)
        }
    }

    private func row(_ pass: VolumePass, index: Int, controls: VolumeControls) -> some View {
        HStack(spacing: 8) {
            Button {
                volume.edit(.enabled(id: pass.id, enabled: !pass.enabled))
            } label: {
                Image(systemName: pass.enabled ? "eye" : "eye.slash")
                    .foregroundStyle(pass.enabled ? .primary : .secondary)
            }
            .buttonStyle(.plain)
            .accessibilityLabel(pass.enabled ? L("Ocultar pasada") : L("Mostrar pasada"))
            Button {
                volume.selectedPass = pass.id
            } label: {
                Text(L(pass.name)).lineLimit(2).frame(maxWidth: .infinity, alignment: .leading)
            }
            .buttonStyle(.plain)
            .accessibilityAddTraits(volume.selectedPass == pass.id ? [.isSelected] : [])
            .draggable("io.vectorio.pass:\(pass.id)")
            Button {
                palettePass = pass.id
            } label: {
                HStack(spacing: 2) {
                    ForEach(Array(pass.families.prefix(3)), id: \.index) { family in
                        if controls.inks.indices.contains(Int(family.ink)) {
                            swatch(controls.inks[Int(family.ink)].rgba)
                        }
                    }
                }
                .padding(3)
            }
            .buttonStyle(.plain)
            .help(L("Asignar tintas"))
            .accessibilityLabel(L("Asignar tintas"))
            .popover(isPresented: Binding(get: { palettePass == pass.id }, set: { if !$0 { palettePass = nil } }),
                     arrowEdge: .trailing) {
                palette(pass, inks: controls.inks)
            }
        }
        .padding(.vertical, 3)
        .padding(.horizontal, 4)
        .background(volume.selectedPass == pass.id ? Color.accentColor.opacity(0.13) : Color.clear,
                    in: .rect(cornerRadius: 5))
        .dropDestination(for: String.self) { values, _ in
            let prefix = "io.vectorio.pass:"
            guard let value = values.first, value.hasPrefix(prefix),
                  let id = UInt64(value.dropFirst(prefix.count)), id != pass.id,
                  controls.passes.contains(where: { $0.id == id }) else { return false }
            volume.edit(.move(id: id, index: UInt32(index)))
            return true
        }
        .contextMenu {
            passActions(pass, index: index, total: controls.passes.count)
        }
    }

    @ViewBuilder private func passActions(_ pass: VolumePass, index: Int, total: Int) -> some View {
        if pass.canToggleReading {
            Toggle(L("Mapa de lectura"), isOn: Binding(
                get: { pass.hasReadingMap },
                set: { enabled in volume.edit(.toggleReadingMap(id: pass.id, enabled: enabled)) }
            ))
        }
        if pass.canGradient {
            Menu(L("Aplicar gradiente de tintas")) {
                Button(L("Altura")) { volume.edit(.applyGradient(id: pass.id, measure: "Height")) }
                Button(L("Profundidad")) { volume.edit(.applyGradient(id: pass.id, measure: "Depth")) }
                Button(L("Luz")) { volume.edit(.applyGradient(id: pass.id, measure: "Light")) }
            }
        }
        if pass.canToggleReading || pass.canGradient { Divider() }
        Button(L("Subir pasada")) { volume.edit(.move(id: pass.id, index: UInt32(max(index - 1, 0)))) }
            .disabled(index == 0)
        Button(L("Bajar pasada")) { volume.edit(.move(id: pass.id, index: UInt32(index + 1))) }
            .disabled(index + 1 >= total)
        Button(L("Duplicar pasada")) { volume.edit(.duplicate(id: pass.id)) }
        Divider()
        Button(L("Eliminar pasada"), role: .destructive) { volume.edit(.remove(id: pass.id)) }
    }

    private func palette(_ pass: VolumePass, inks: [InkInfo]) -> some View {
        let current = volume.controls?.passes.first(where: { $0.id == pass.id }) ?? pass
        return VolumeInkPopover(pass: current, inks: inks) { index, ink in
            volume.edit(.ink(id: pass.id, family: index, ink: ink))
        }
    }

    private func swatch(_ rgba: UInt32) -> some View {
        Circle().fill(workshopInkColor(rgba)).overlay(Circle().strokeBorder(.primary.opacity(0.2)))
            .frame(width: 12, height: 12)
    }

    @ViewBuilder private func passSections(_ pass: VolumePass, index: Int, controls: VolumeControls) -> some View {
        let whatControls = pass.controls.filter { $0.section == "what" }
        let lookControls = pass.controls.filter { $0.section == "look" }
        let finishControls = pass.controls.filter { $0.section == "finish" }
        let advancedControls = pass.controls.filter { $0.section == "advanced" }

        Section {
            VolumePassName(pass: pass) { name in volume.edit(.rename(id: pass.id, name: name)) }.id(pass.id)
            LabeledContent(L("Tipo")) {
                HStack(spacing: 8) {
                    Text(L(pass.kind)).foregroundStyle(.secondary)
                    Menu {
                        passActions(pass, index: index, total: controls.passes.count)
                    } label: {
                        Image(systemName: "ellipsis.circle")
                    }
                    .menuStyle(.borderlessButton)
                    .fixedSize()
                    .accessibilityLabel(L("Acciones de la pasada"))
                }
            }
        } header: {
            Text(L("Propiedades de la pasada"))
        }

        if !whatControls.isEmpty || pass.suitabilityWarning != nil {
            Section(L("Qué dibuja")) {
                ForEach(whatControls, id: \.id) { control in
                    controlRow(control, passID: pass.id)
                }
                if let warning = pass.suitabilityWarning {
                    Label(L(warning), systemImage: "exclamationmark.triangle")
                        .font(.caption)
                        .foregroundStyle(.secondary)
                }
            }
        }

        Section(L("Cómo se ve")) {
            if !pass.hasReadingMap, let family = pass.families.first {
                inkPicker(label: L("Tinta"), selection: family.ink, inks: controls.inks) { ink in
                    volume.edit(.ink(id: pass.id, family: 0, ink: ink))
                }
            }
            if pass.isVoxels {
                VStack(alignment: .leading, spacing: 6) {
                    Text(L("Paleta de caras")).font(.caption).foregroundStyle(.secondary)
                    HStack(spacing: 6) {
                        Button(L("Tricromía")) { volume.edit(.applyInkSet(id: pass.id, set: "voxel:cmy")) }
                        Button(L("Coral y fucsia")) { volume.edit(.applyInkSet(id: pass.id, set: "voxel:coral")) }
                        Button(L("Solar")) { volume.edit(.applyInkSet(id: pass.id, set: "voxel:solar")) }
                    }
                    .buttonStyle(.bordered)
                    .controlSize(.small)
                }
                ForEach(pass.families, id: \.index) { family in
                    inkPicker(label: family.name.isEmpty ? L("Tinta") : L(family.name),
                              selection: family.ink, inks: controls.inks) { ink in
                        volume.edit(.ink(id: pass.id, family: family.index, ink: ink))
                    }
                }
            } else if pass.hasReadingMap {
                if let setName = pass.inkSetName, !volume.inkSets.isEmpty {
                    LabeledContent(L("Juego de tintas")) {
                        Menu(L(setName)) {
                            ForEach(volume.inkSets, id: \.id) { set in
                                Button(L(set.label)) { volume.edit(.applyInkSet(id: pass.id, set: set.id)) }
                            }
                        }
                    }
                }
                if pass.readingFamilyMax > 0 {
                    let minF = max(1, Int(pass.readingFamilyMin))
                    let maxF = max(minF, Int(pass.readingFamilyMax))
                    Stepper(value: Binding(
                        get: { max(minF, pass.families.count) },
                        set: { count in volume.edit(.setFamilyCount(id: pass.id, count: UInt32(count))) }
                    ), in: minF...maxF) {
                        LabeledContent(L("Familias de tinta"),
                                       value: pass.families.count.formatted(.number.locale(AppLocalization.locale)))
                    }
                }
                ForEach(pass.families, id: \.index) { family in
                    let label = L("Familia") + " " + (Int(family.index) + 1).formatted(.number.locale(AppLocalization.locale))
                    inkPicker(label: label, selection: family.ink, inks: controls.inks) { ink in
                        volume.edit(.ink(id: pass.id, family: family.index, ink: ink))
                    }
                }
            }
            ForEach(lookControls, id: \.id) { control in
                controlRow(control, passID: pass.id)
            }
            if pass.canChangeVisibility {
                Picker(L("Visibilidad"), selection: Binding(
                    get: { pass.visibility },
                    set: { mode in volume.edit(.visibility(id: pass.id, mode: mode)) }
                )) {
                    Text(L("Líneas visibles")).tag("visible")
                    Text(L("Todas las líneas")).tag("all")
                    if pass.canUseHidden {
                        Text(L("Ocultas discontinuas")).tag("hidden")
                    }
                }
            }
        }

        if !finishControls.isEmpty {
            Section {
                VolumeCollapsibleSection(title: L("Acabado artístico"), initiallyOpen: pass.finishActive) {
                    ForEach(finishControls, id: \.id) { control in
                        controlRow(control, passID: pass.id)
                    }
                    if let echoInk = pass.echoInk {
                        inkPicker(label: L("Tinta del eco"), selection: echoInk, inks: controls.inks) { ink in
                            volume.edit(.setEchoInk(id: pass.id, ink: ink))
                        }
                    }
                }
                .id("finish-\(pass.id)")
            }
        }

        if !advancedControls.isEmpty {
            Section {
                VolumeCollapsibleSection(title: L("Avanzado"), initiallyOpen: false) {
                    ForEach(advancedControls, id: \.id) { control in
                        controlRow(control, passID: pass.id)
                    }
                }
                .id("advanced-\(pass.id)")
            }
        }
    }

    private func inkPicker(label: String, selection: UInt32, inks: [InkInfo],
                           onSelect: @escaping (UInt32) -> Void) -> some View {
        Picker(label, selection: Binding(get: { selection }, set: { next in onSelect(next) })) {
            ForEach(Array(inks.enumerated()), id: \.offset) { index, ink in
                Label {
                    Text(ink.customName ? ink.name : L(ink.name))
                } icon: {
                    swatch(ink.rgba)
                }
                .tag(UInt32(index))
            }
        }
    }

    @ViewBuilder private func controlRow(_ control: VolumeControl, passID: UInt64) -> some View {
        Group {
            switch control.kind {
            case .number(let value, let minVal, let maxVal, let step, let unit, let logarithmic):
                WorkshopSlider(
                    title: L(control.label),
                    value: value,
                    range: minVal...maxVal,
                    step: step,
                    suffix: unit,
                    logarithmic: logarithmic
                ) { next in
                    volume.edit(.setNumber(id: passID, field: control.id, value: next))
                }
            case .toggle(let value):
                Toggle(L(control.label), isOn: Binding(
                    get: { value },
                    set: { next in volume.edit(.setToggle(id: passID, field: control.id, value: next)) }
                ))
            case .choice(let value, let options):
                Picker(L(control.label), selection: Binding(
                    get: { value },
                    set: { next in volume.edit(.setChoice(id: passID, field: control.id, value: next)) }
                )) {
                    ForEach(options, id: \.id) { option in
                        Text(L(option.label)).tag(option.id)
                    }
                }
            }
        }
        .help(control.help.map(L) ?? L(control.label))
    }
}

private struct VolumeCollapsibleSection<Content: View>: View {
    let title: String
    @State private var isExpanded: Bool
    @ViewBuilder let content: () -> Content

    init(title: String, initiallyOpen: Bool, @ViewBuilder content: @escaping () -> Content) {
        self.title = title
        self._isExpanded = State(initialValue: initiallyOpen)
        self.content = content
    }

    var body: some View {
        DisclosureGroup(title, isExpanded: $isExpanded) {
            content()
        }
    }
}

private struct VolumePassName: View {
    let pass: VolumePass
    let update: (String) -> Void
    @State private var name = ""
    @FocusState private var editing: Bool

    var body: some View {
        TextField(L("Nombre"), text: $name)
            .focused($editing)
            .onAppear { name = L(pass.name) }
            .onChange(of: pass.name) { _, value in name = L(value) }
            .onSubmit(commit)
            .onChange(of: editing) { _, editing in if !editing { commit() } }
    }

    private func commit() {
        let value = name.trimmingCharacters(in: .whitespacesAndNewlines)
        if value.isEmpty { name = L(pass.name) }
        else if value != L(pass.name) { update(value) }
    }
}

private struct VolumeInkPopover: View {
    let pass: VolumePass
    let inks: [InkInfo]
    let select: (UInt32, UInt32) -> Void
    @State private var familyIndex: UInt32 = 0

    var body: some View {
        VStack(alignment: .leading, spacing: 8) {
            if pass.families.count > 1 {
                Picker(L("Familia"), selection: $familyIndex) {
                    ForEach(pass.families, id: \.index) { family in
                        Text(familyTitle(family)).tag(family.index)
                    }
                }
            }
            if let family = pass.families.first(where: { $0.index == familyIndex }) {
                ScrollView {
                    VStack(spacing: 4) {
                        ForEach(Array(inks.enumerated()), id: \.offset) { index, ink in
                            inkRow(ink, index: UInt32(index), family: family)
                        }
                    }
                }
                .frame(maxHeight: min(300, CGFloat(max(1, inks.count) * 24)))
            }
        }
        .padding(12)
        .frame(width: 250)
    }

    private func familyTitle(_ family: VolumeFamily) -> String {
        if !family.name.isEmpty { return L(family.name) }
        return L("Familia") + " " + (Int(family.index) + 1).formatted(.number.locale(AppLocalization.locale))
    }

    private func inkRow(_ ink: InkInfo, index: UInt32, family: VolumeFamily) -> some View {
        Button {
            select(family.index, index)
        } label: {
            HStack(spacing: 8) {
                Circle().fill(workshopInkColor(ink.rgba)).overlay(Circle().strokeBorder(.primary.opacity(0.2)))
                    .frame(width: 12, height: 12)
                Text(ink.customName ? ink.name : L(ink.name))
                Spacer()
                Text(ink.widthMm.formatted(.number.locale(AppLocalization.locale).precision(.fractionLength(0...2))) + " mm")
                    .foregroundStyle(.secondary).monospacedDigit()
                if family.ink == index { Image(systemName: "checkmark") }
            }
            .padding(.vertical, 3)
            .contentShape(.rect)
        }
        .buttonStyle(.plain)
        .accessibilityAddTraits(family.ink == index ? [.isSelected] : [])
    }
}
