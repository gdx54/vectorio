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
                    }
                }
                if let pass = volume.selected {
                    details(pass)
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
            Button(L("Subir pasada")) { volume.edit(.move(id: pass.id, index: UInt32(max(index - 1, 0)))) }.disabled(index == 0)
            Button(L("Bajar pasada")) { volume.edit(.move(id: pass.id, index: UInt32(index + 1))) }
                .disabled(index + 1 >= controls.passes.count)
            Button(L("Duplicar pasada")) { volume.edit(.duplicate(id: pass.id)) }
            Divider()
            Button(L("Eliminar pasada"), role: .destructive) { volume.edit(.remove(id: pass.id)) }
        }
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

    private func details(_ pass: VolumePass) -> some View {
        Section(L("Propiedades de la pasada")) {
            VolumePassName(pass: pass) { name in volume.edit(.rename(id: pass.id, name: name)) }.id(pass.id)
            LabeledContent(L("Tipo"), value: L(pass.kind))
            if pass.canChangeVisibility {
                Picker(L("Líneas"), selection: Binding(get: { pass.visibility },
                                                      set: { volume.edit(.visibility(id: pass.id, mode: $0)) })) {
                    Text(L("Visibles")).tag("visible")
                    Text(L("Todas")).tag("all")
                    Text(L("Ocultas")).tag("hidden")
                }
            }
            if let family = pass.curveFamily {
                Picker(L("Familia de curvas"), selection: Binding(get: { family },
                    set: { volume.edit(.curveFamily(id: pass.id, family: $0)) })) {
                    Text(L("Principales")).tag(VolumeCurveFamily.primary)
                    Text(L("Secundarias")).tag(VolumeCurveFamily.secondary)
                    Text(L("Todas")).tag(VolumeCurveFamily.all)
                }
            }
            ForEach(pass.fields, id: \.id) { field in
                WorkshopSlider(title: L(field.label), value: field.value, range: field.min...field.max,
                               step: field.step, suffix: field.unit) { value in
                    volume.edit(.number(id: pass.id, field: field.id, value: value))
                }
            }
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
