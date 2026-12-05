import SwiftUI

struct ZoomCapsule: View {
    let model: AppModel

    var body: some View {
        GlassEffectContainer {
            controls.modifier(CanvasGlass())
        }
        .padding(.bottom, 18)
        .padding(.horizontal, 12)
    }

    private var controls: some View {
        HStack(spacing: 10) {
            if model.workspace == .design, let document = model.document {
                if document.computing {
                    ProgressView().controlSize(.small).accessibilityLabel(L("Calculando el dibujo"))
                } else if document.strokes > 0 {
                    ViewThatFits(in: .horizontal) {
                        HStack(spacing: 8) {
                            metric(length(document.drawingMm), "point.topleft.down.to.point.bottomright.curvepath", L("Longitud"))
                            metric(document.strokes.formatted(.number.locale(AppLocalization.locale)), "pencil.line", L("Trazos"))
                            metric(document.inksUsed.formatted(.number.locale(AppLocalization.locale)), "drop", L("Tintas utilizadas"))
                            metric(duration(document.seconds), "clock", L("Tiempo estimado"))
                        }
                        metric(length(document.drawingMm), "point.topleft.down.to.point.bottomright.curvepath", L("Longitud"))
                    }
                    Divider().frame(height: 17)
                }
            }
            if model.workspace == .model3D, let preview = model.volume.result?.preview {
                ViewThatFits(in: .horizontal) {
                    HStack(spacing: 8) {
                        metric(length(preview.lengthMm), "point.topleft.down.to.point.bottomright.curvepath", L("Longitud"))
                        metric(preview.strokes.formatted(.number.locale(AppLocalization.locale)), "pencil.line", L("Trazos"))
                        metric(preview.usedInks.formatted(.number.locale(AppLocalization.locale)), "drop", L("Tintas utilizadas"))
                    }
                    metric(preview.strokes.formatted(.number.locale(AppLocalization.locale)), "pencil.line", L("Trazos"))
                }
                Divider().frame(height: 17)
            }
            if model.workspace == .output, let summary = model.output.display?.frame.summary {
                ViewThatFits(in: .horizontal) {
                    HStack(spacing: 8) {
                        metric(length(summary.drawMm), "point.topleft.down.to.point.bottomright.curvepath", L("Longitud"))
                        metric(summary.strokes.formatted(.number.locale(AppLocalization.locale)), "pencil.line", L("Trazos"))
                        metric(duration(summary.seconds), "clock", L("Tiempo estimado"))
                    }
                    metric(duration(summary.seconds), "clock", L("Tiempo estimado"))
                }
                Divider().frame(height: 17)
            }
            Button { model.camera.zoom(1 / 1.2) } label: { Image(systemName: "minus") }
                .help(L("Alejar"))
                .accessibilityLabel(L("Alejar"))
            Button { model.camera.actual() } label: {
                Text(model.camera.percent.formatted(.number.locale(AppLocalization.locale)) + " %")
                    .monospacedDigit()
            }
            .help(L("Tamaño real"))
            .accessibilityHint(L("Vuelve al tamaño real."))
            Button { model.camera.zoom(1.2) } label: { Image(systemName: "plus") }
                .help(L("Acercar"))
                .accessibilityLabel(L("Acercar"))
            Button(L("Ajustar")) { model.camera.fit() }
                .help(L("Ajustar a la ventana"))
        }
        .font(.callout)
        .buttonStyle(.borderless)
        .controlSize(.small)
        .padding(.horizontal, 14)
        .frame(height: 36)
    }

    private func metric(_ value: String, _ symbol: String, _ label: String) -> some View {
        Label(value, systemImage: symbol)
            .monospacedDigit()
            .foregroundStyle(.primary)
            .fixedSize()
            .help(label)
            .accessibilityLabel(label)
            .accessibilityValue(value)
    }

    private func length(_ millimeters: Double) -> String {
        if millimeters >= 1_000 {
            return (millimeters / 1_000).formatted(.number.locale(AppLocalization.locale).precision(.fractionLength(1))) + " m"
        }
        return millimeters.formatted(.number.locale(AppLocalization.locale).precision(.fractionLength(0))) + " mm"
    }

    private func duration(_ seconds: Double) -> String {
        let total = max(0, Int(seconds.rounded(.up)))
        if total < 60 { return "\(total) s" }
        if total < 3_600 { return "\(total / 60) min \(total % 60) s" }
        return "\(total / 3_600) h \(total / 60 % 60) min"
    }
}
