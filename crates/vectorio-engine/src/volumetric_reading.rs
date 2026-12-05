//! Etiquetas de lectura, requisitos de tinta y fecha de las leyendas.
use vectorio_core::volumetric::*;

pub fn name_key(effect: &ReadingEffect) -> &'static str {
    match effect {
        ReadingEffect::Voxels { hatch: false, .. } => tm!("Vóxeles · retícula"),
        ReadingEffect::Voxels { hatch: true, .. } => tm!("Vóxeles · caras tramadas"),
        ReadingEffect::Surface => tm!("Mapa de lectura"),
        ReadingEffect::Relief { .. } => tm!("Hachuras de relieve"),
        ReadingEffect::Needles { .. } => tm!("Mapa de agujas"),
        ReadingEffect::Horizons { .. } => tm!("Líneas de horizonte"),
        ReadingEffect::Ridges { .. } => tm!("Crestas y valles"),
        ReadingEffect::Suggestive { .. } => tm!("Contornos sugeridos"),
        ReadingEffect::ApparentRidges { .. } => tm!("Aristas aparentes"),
        ReadingEffect::PrincipalFlow { .. } => tm!("Trazos de curvatura"),
        ReadingEffect::Anaglyph { .. } => tm!("Anaglifo"),
        ReadingEffect::Unfold { .. } => tm!("Desarrollo"),
        ReadingEffect::Spin { .. } => tm!("Estela de giro"),
        ReadingEffect::Section { .. } => tm!("Sección técnica"),
    }
}
pub fn fixed(kind: &PassKind) -> bool {
    matches!(
        kind,
        PassKind::Reading(ReadingParams {
            effect: ReadingEffect::Voxels { .. }
                | ReadingEffect::Anaglyph { .. }
                | ReadingEffect::Unfold { .. }
                | ReadingEffect::Spin { .. }
                | ReadingEffect::Section { .. }
                | ReadingEffect::Ridges { .. }
                | ReadingEffect::Suggestive { .. }
                | ReadingEffect::ApparentRidges { .. }
                | ReadingEffect::PrincipalFlow { .. },
            ..
        })
    )
}
pub fn transformed(kind: &PassKind) -> bool {
    matches!(
        kind,
        PassKind::Reading(ReadingParams {
            effect: ReadingEffect::Voxels { .. }
                | ReadingEffect::Unfold { .. }
                | ReadingEffect::Anaglyph { .. }
                | ReadingEffect::Spin { .. }
                | ReadingEffect::Section { .. }
                | ReadingEffect::Horizons { .. },
            ..
        })
    )
}

pub fn palette_requirements(kind: &PassKind, map: &ReadingMap) -> (usize, bool) {
    let minimum = match kind {
        PassKind::Reading(ReadingParams {
            effect: ReadingEffect::Anaglyph { .. } | ReadingEffect::Ridges { .. },
            ..
        }) => 2,
        PassKind::Reading(ReadingParams {
            effect:
                ReadingEffect::Voxels { .. }
                | ReadingEffect::Unfold { .. }
                | ReadingEffect::Section { .. },
            ..
        }) => 3,
        _ => 1,
    };
    (
        minimum.max(if map.ramp == Ramp::Diverging { 2 } else { 1 }),
        (map.encoding == Encoding::Density && !fixed(kind)) || feature_lines(kind),
    )
}
pub fn feature_lines(kind: &PassKind) -> bool {
    matches!(
        kind,
        PassKind::Reading(ReadingParams {
            effect: ReadingEffect::Suggestive { .. }
                | ReadingEffect::ApparentRidges { .. }
                | ReadingEffect::PrincipalFlow { .. },
            ..
        })
    )
}
pub fn today() -> String {
    let days = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_secs() / 86400) as i64;
    date_from_days(days)
}
pub fn date_from_days(days: i64) -> String {
    let z = days + 719468;
    let era = if z >= 0 { z } else { z - 146096 } / 146097;
    let doe = z - era * 146097;
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = mp + if mp < 10 { 3 } else { -9 };
    let year = y + i64::from(month <= 2);
    format!("{year:04}-{month:02}-{day:02}")
}
