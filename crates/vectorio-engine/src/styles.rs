//! Estilos de trazo: unos predefinidos y los que guarda el usuario, que se conservan
//! entre sesiones en `~/Library/Application Support/Vectorio/estilos.json`.

use serde::{Deserialize, Serialize};
use std::path::PathBuf;
use vectorio_core::{DotShape, TraceParams, TraceStyle, Vibe};

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct SavedStyle {
    pub name: String,
    pub trace: TraceParams,
}

/// Estilos que trae Vectorio.
pub fn presets_with(translate: impl Fn(&str) -> String) -> Vec<SavedStyle> {
    let base = TraceParams::default();
    let style = |name: &str, trace: TraceParams| SavedStyle { name: translate(name), trace };
    vec![
        style(tm!("Grabado"), TraceParams { spacing_mm: 0.7, dash_mm: 30.0, weight: 0.5, ..base.clone() }),
        style(tm!("Curvas de nivel"), TraceParams { style: TraceStyle::Contour, spacing_mm: 1.0, dash_mm: 25.0, ..base.clone() }),
        style(tm!("Corrientes"), TraceParams { style: TraceStyle::Flow, spacing_mm: 0.9, dash_mm: 12.0, dash_vary: 0.6, ..base.clone() }),
        style(tm!("Nervioso"), TraceParams { style: TraceStyle::Flow, dash_mm: 8.0, vibe: Vibe::Tremor, vibe_mm: 0.6, wave_mm: 3.0, ..base.clone() }),
        style(tm!("Ondas"), TraceParams { spacing_mm: 1.2, dash_mm: 40.0, vibe: Vibe::Wave, vibe_mm: 0.5, wave_mm: 2.0, ..base.clone() }),
        style(tm!("Espiral"), TraceParams { style: TraceStyle::Spiral, spacing_mm: 1.0, dash_mm: 6.0, ..base.clone() }),
        style(tm!("Garabato"), TraceParams { style: TraceStyle::Scribble, spacing_mm: 0.9, ..base.clone() }),
        style(tm!("Puntillismo"), TraceParams { style: TraceStyle::Dots, spacing_mm: 1.2, weight: 0.6, ..base.clone() }),
        style(tm!("Cruzado"), TraceParams { spacing_mm: 1.0, dash_mm: 30.0, passes: 3, ..base.clone() }),
        style(tm!("A mano"), TraceParams { spacing_mm: 0.9, dash_mm: 14.0, dash_vary: 0.7, jitter: 0.6, angle_jitter_deg: 6.0, max_len_mm: 18.0, ..base.clone() }),
        style(tm!("Seda"), TraceParams { style: TraceStyle::Waves, spacing_mm: 1.0, wave_mm: 3.0, warp_mm: 2.5, warp_scale_mm: 25.0, ..base.clone() }),
        style(tm!("Sol"), TraceParams { style: TraceStyle::Radial, spacing_mm: 1.0, dash_mm: 10.0, dash_vary: 0.5, ..base.clone() }),
        style(tm!("Diana"), TraceParams { style: TraceStyle::Circles, spacing_mm: 0.9, dash_mm: 12.0, ..base.clone() }),
        style(tm!("Teselas"), TraceParams { style: TraceStyle::Truchet, spacing_mm: 0.9, ..base.clone() }),
        style(tm!("Laberinto"), TraceParams { style: TraceStyle::Hilbert, spacing_mm: 1.0, dash_mm: 20.0, ..base.clone() }),
        style(tm!("Cruces"), TraceParams { style: TraceStyle::Dots, spacing_mm: 1.4, dot_shape: DotShape::Cross, angle_deg: 45.0, angle_jitter_deg: 10.0, ..base }),
    ]
}

pub fn presets() -> Vec<SavedStyle> { presets_with(str::to_owned) }

fn file() -> Option<PathBuf> {
    Some(crate::paths::support_dir()?.join("estilos.json"))
}

/// Estilos guardados por el usuario (vacío si no hay o el archivo no se entiende).
pub fn load() -> Vec<SavedStyle> {
    file().and_then(|f| std::fs::read_to_string(f).ok()).and_then(|s| serde_json::from_str(&s).ok()).unwrap_or_default()
}

pub fn save(styles: &[SavedStyle]) -> Result<(), String> {
    let path = file().ok_or("No se encuentra la carpeta de usuario")?;
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    }
    let json = serde_json::to_string_pretty(styles).map_err(|e| e.to_string())?;
    std::fs::write(path, json).map_err(|e| e.to_string())
}

/// Añade o sustituye (mismo nombre) un estilo del usuario.
pub fn upsert(styles: &mut Vec<SavedStyle>, name: &str, trace: &TraceParams) {
    let name = name.trim();
    let trace = TraceParams { angle_deg: TraceParams::default().angle_deg, phase: 0.0, ..trace.clone() };
    match styles.iter_mut().find(|s| s.name.eq_ignore_ascii_case(name)) {
        Some(s) => s.trace = trace,
        None => styles.push(SavedStyle { name: name.into(), trace }),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn saving_a_style_twice_with_the_same_name_replaces_it() {
        let mut styles = Vec::new();
        upsert(&mut styles, " Mi rayado ", &TraceParams { spacing_mm: 2.0, angle_deg: 77.0, phase: 0.5, ..Default::default() });
        upsert(&mut styles, "mi rayado", &TraceParams { spacing_mm: 3.0, ..Default::default() });
        assert_eq!(styles.len(), 1);
        assert_eq!((styles[0].name.as_str(), styles[0].trace.spacing_mm, styles[0].trace.phase), ("Mi rayado", 3.0, 0.0));
        let json = serde_json::to_string(&styles).unwrap();
        assert_eq!(serde_json::from_str::<Vec<SavedStyle>>(&json).unwrap(), styles);
        assert!(presets().iter().all(|p| !p.name.is_empty()));
    }
}
