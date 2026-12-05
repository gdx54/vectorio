//! Biblioteca de pasadas y miniaturas de volumen.
use crate::Wake;
use serde::{Deserialize, Serialize};
use std::{io::Read, path::PathBuf, sync::{atomic::{AtomicU64, Ordering}, mpsc, Arc}};
use vectorio_core::{volumetric::*, Paper, Pen};

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct SavedStyle {
    pub name: String,
    pub passes: Vec<Pass>,
    pub inks: Vec<Pen>,
}
const _TONAL_NAMES: [&str; 4] = [
    tm!("Grabado"),
    tm!("Aguafuerte cruzado"),
    tm!("Plano técnico"),
    tm!("Topografía en sombra"),
];
const KINDS: [RecipeKind; 7] = [
    RecipeKind::Atlas,
    RecipeKind::Strata,
    RecipeKind::XRay,
    RecipeKind::FlatShadow,
    RecipeKind::SurfaceWaves,
    RecipeKind::TriMesh,
    RecipeKind::Hybrid,
];
const NAMES: [&str; 7] = [
    tm!("Curvas de nivel"),
    tm!("Estratos"),
    tm!("Rayos X"),
    tm!("Sombra plana"),
    tm!("Ondas"),
    tm!("Malla de color"),
    tm!("Ondas y malla"),
];
pub fn voxel_inks(inks: &mut Vec<Pen>, colors: [(&str, [u8; 3]); 3]) -> Vec<usize> {
    colors.into_iter().map(|(name, rgb)| {
        if let Some(i) = inks.iter().position(|p| p.color == rgb && p.width_mm == 0.4) {
            i
        } else {
            inks.push(Pen::new(name, rgb, 0.4));
            inks.len() - 1
        }
    }).collect()
}
pub const VOXEL_CMY: [(&str, [u8; 3]); 3] = [
    ("Magenta", [210, 45, 140]), ("Cian", [0, 160, 200]), ("Amarillo", [247, 200, 30])
];
pub fn voxel_default_inks(style: ReadingStyle, inks: &mut Vec<Pen>, map: &mut ReadingMap) {
    if matches!(style, ReadingStyle::VoxelGrid | ReadingStyle::VoxelHatch) {
        let mut colors = VOXEL_CMY;
        if style == ReadingStyle::VoxelGrid {
            colors.swap(0, 2);
        }
        map.pens = voxel_inks(inks, colors);
    }
}
pub fn builtins(settings: &Settings, pens: &[Pen]) -> Vec<SavedStyle> {
    let mut styles: Vec<_> = KINDS
        .into_iter()
        .zip(NAMES)
        .map(|(recipe, name)| {
            let s = Settings {
                recipe,
                shadow: settings.shadow.clone(),
                ..Default::default()
            };
            let mut passes = s.passes();
            for (i, pass) in passes.iter_mut().enumerate() {
                pass.pen = [0, 2, 1]
                    .get(i)
                    .copied()
                    .unwrap_or(0)
                    .min(pens.len().saturating_sub(1));
                if let PassKind::Hatch {
                    settings,
                    middle: true,
                } = &pass.kind
                {
                    pass.enabled = settings.middle_tone;
                }
            }
            SavedStyle {
                name: name.into(),
                passes,
                inks: pens.to_vec(),
            }
        })
        .collect();
    styles.extend(TonalStyle::ALL.into_iter().map(|style| {
        let mut passes = style.passes(settings);
        for pass in &mut passes {
            pass.pen = pass.pen.min(pens.len().saturating_sub(1));
        }
        SavedStyle {
            name: style.name().into(),
            passes,
            inks: pens.to_vec(),
        }
    }));
    styles.extend(ReadingStyle::ALL.into_iter().map(|style| {
        let mut passes = style.passes(settings);
        let mut inks = pens.to_vec();
        for pass in &mut passes {
            if let Some(map) = &mut pass.reading {
                for pen in &mut map.pens {
                    *pen = (*pen).min(inks.len().saturating_sub(1));
                }
                voxel_default_inks(style, &mut inks, map);
            }
        }
        if style == ReadingStyle::Anaglyph {
            let mut tint = |name: &str, color: [u8; 3]| {
                if let Some(i) = inks.iter().position(|p| p.color == color) {
                    i
                } else {
                    inks.push(Pen::new(name, color, 0.25));
                    inks.len() - 1
                }
            };
            let red = tint("Rojo anaglifo", [210, 45, 45]);
            let cyan = tint("Cian anaglifo", [0, 170, 190]);
            passes[0].reading.as_mut().unwrap().pens = vec![red, cyan];
        }
        SavedStyle {
            name: style.name().into(),
            passes,
            inks,
        }
    }));
    styles.extend(ArtisticStyle::ALL.into_iter().map(|style| {
        let mut passes = style.passes(settings);
        for pass in &mut passes {
            if let Some(map) = &mut pass.reading {
                for pen in &mut map.pens {
                    *pen = (*pen).min(pens.len().saturating_sub(1));
                }
            }
        }
        SavedStyle {
            name: style.name().into(),
            passes,
            inks: pens.to_vec(),
        }
    }));
    styles
}
pub fn remap_passes(style: &SavedStyle, pens: &mut Vec<Pen>) -> Vec<Pass> {
    let mut passes = style.passes.clone();
    let map: Vec<_> = style
        .inks
        .iter()
        .map(|pen| {
            if let Some(i) = pens.iter().position(|p| p == pen) {
                i
            } else {
                pens.push(pen.clone());
                pens.len() - 1
            }
        })
        .collect();
    for pass in &mut passes {
        pass.pen = map.get(pass.pen).copied().unwrap_or(0);
        if let Some(reading) = &mut pass.reading {
            for pen in &mut reading.pens {
                *pen = map.get(*pen).copied().unwrap_or(0);
            }
        }
    }
    passes
}
pub fn save(styles: &[SavedStyle]) -> Result<(), String> {
    let path = file().ok_or("No se encuentra la carpeta de usuario.")?;
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir).map_err(|error| error.to_string())?;
    }
    let bytes = serde_json::to_vec_pretty(styles).map_err(|error| error.to_string())?;
    crate::files::atomic_write(&path, &bytes).map_err(|error| error.to_string())
}

fn file() -> Option<PathBuf> {
    Some(crate::paths::support_dir()?.join("estilos-volumen.json"))
}
pub fn load() -> Vec<SavedStyle> {
    file()
        .and_then(|p| std::fs::File::open(p).ok())
        .and_then(|f| {
            let mut text = String::new();
            f.take(8 * 1024 * 1024).read_to_string(&mut text).ok()?;
            let styles: Vec<SavedStyle> = serde_json::from_str(&text).ok()?;
            Some(
                styles
                    .into_iter()
                    .filter(|s| {
                        !s.name.trim().is_empty()
                            && s.passes.iter().all(|p| {
                                p.validate().is_ok()
                                    && p.pen < s.inks.len()
                                    && p.reading
                                        .as_ref()
                                        .is_none_or(|m| m.pens.iter().all(|i| *i < s.inks.len()))
                            })
                    })
                    .collect(),
            )
        })
        .unwrap_or_default()
}
pub fn upsert(styles: &mut Vec<SavedStyle>, style: SavedStyle) {
    if let Some(old) = styles
        .iter_mut()
        .find(|s| s.name.eq_ignore_ascii_case(&style.name))
    {
        *old = style;
    } else {
        styles.push(style);
    }
}
/// Grupos de la galería por intención artística, no por el tipo interno del estilo.
pub const GROUPS: [&str; 6] = [
    tm!("Línea y contorno"),
    tm!("Sombra y grabado"),
    tm!("Ondas y malla"),
    tm!("Mapas de color"),
    tm!("Técnico"),
    tm!("Mis estilos"),
];
fn group(name: &str) -> usize {
    match name {
        "Sombra plana" | "Grabado" | "Aguafuerte cruzado" | "Topografía en sombra"
        | "Hachuras de relieve" | "Luz ambiente" | "Mapa de luz" | "Isolíneas de luz" => 1,
        "Vóxeles · retícula" | "Vóxeles · caras tramadas" | "Ondas" | "Malla de color" | "Ondas y malla" | "Ondas con halo" | "Ondas con gradiente" => 2,
        "Mapa de curvatura" | "Mapa gaussiano" | "Mapa de pendientes" | "Mapa térmico"
        | "Mapa de agujas" | "Isolíneas de curvatura" | "Mezcla óptica térmica" => 3,
        "Plano técnico" | "Desarrollo" | "Sección técnica" => 4,
        _ => 0,
    }
}
/// Estilos de serie ordenados por grupo, seguidos de los guardados por el usuario.
pub fn catalog(settings: &Settings, pens: &[Pen], saved_styles: &[SavedStyle]) -> Vec<(usize, SavedStyle)> {
    let mut choices: Vec<_> = builtins(settings, pens)
        .into_iter()
        .map(|s| (group(&s.name), s))
        .collect();
    choices.sort_by_key(|(g, _)| *g);
    choices.extend(saved_styles.iter().cloned().map(|s| (GROUPS.len() - 1, s)));
    choices
}
#[derive(Clone, PartialEq)]
struct ThumbRequest {
    mesh: Arc<Mesh>,
    settings: Settings,
    paper: Paper,
    styles: Vec<SavedStyle>,
}
pub struct Thumbnail {
    pub parts: Vec<([u8; 3], Vec<vectorio_core::Polyline>)>,
    pub paper: Paper,
}
type ThumbnailWorker = (
    mpsc::Sender<(u64, ThumbRequest)>,
    mpsc::Receiver<(u64, Vec<Thumbnail>)>,
    Arc<AtomicU64>,
);

#[derive(Default)]
pub struct Thumbnails {
    worker: Option<ThumbnailWorker>,
    requested: Option<ThumbRequest>,
    version: u64,
    pub images: Vec<Thumbnail>,
}
impl Thumbnails {
    pub fn poll(&mut self) {
        if let Some((_, rx, _)) = &self.worker {
            for (v, images) in rx.try_iter() {
                if v == self.version {
                    self.images = images;
                }
            }
        }
    }
    pub fn request(
        &mut self,
        wake: Wake,
        mesh: Arc<Mesh>,
        scene: &Settings,
        paper: &Paper,
        styles: &[SavedStyle],
    ) {
        let mut settings = scene.clone();
        settings.recipe = RecipeKind::Atlas;
        settings.mesh_detail = MeshDetail::Interactive;
        let request = ThumbRequest {
            mesh,
            settings,
            paper: paper.clone(),
            styles: styles.to_vec(),
        };
        if self.requested.as_ref() == Some(&request) {
            return;
        }
        if self.worker.is_none() {
            let (tx, rx) = mpsc::channel::<(u64, ThumbRequest)>();
            let (out, input) = mpsc::channel();
            let latest = Arc::new(AtomicU64::new(0));
            let active = latest.clone();

            std::thread::spawn(move || {
                let mut engine = Engine::default();
                while let Ok(mut job) = rx.recv() {
                    for next in rx.try_iter() {
                        job = next;
                    }
                    let (version, request) = job;
                    let cancel = || active.load(Ordering::Relaxed) != version;
                    let mut thumbnails = vec![];
                    for style in &request.styles {
                        if cancel() {
                            break;
                        }
                        let mut passes = style.passes.clone();
                        for p in &mut passes {
                            let mut p_reading = p.reading.take();
                            match &mut p.kind {
                                PassKind::Reading(p) => {
                                    p.facets = p.facets.min(128);
                                    if let ReadingEffect::Voxels { divisions, spacing_mm, .. } = &mut p.effect {
                                        *divisions = (*divisions).min(12);
                                        *spacing_mm = spacing_mm.max(0.8);
                                        p.facets = 1200;
                                    }
                                    if let Some(map) = &mut p_reading {
                                        map.samples = 8;
                                        map.spacing_mm = map.spacing_mm.max(2.);
                                        map.legend = false;
                                    }
                                }
                                PassKind::ToneHatch(p) => {
                                    p.cuts = p.cuts.min(32);
                                    p.spacing_mm = p.spacing_mm.max(1.2);
                                }
                                PassKind::Field(p) | PassKind::Sections(p) => {
                                    p.cuts = p.cuts.min(16)
                                }
                                PassKind::Waves(p) => {
                                    p.facets = p.facets.min(240);
                                    p.lines = p.lines.min(18);
                                }
                                PassKind::Mesh(p) => {
                                    p.facets = p.facets.min(240);
                                    p.mesh_facets = p.mesh_facets.min(240);
                                }
                                PassKind::Outline(OutlineParams::Surface { facets }) => {
                                    *facets = (*facets).min(240)
                                }
                                PassKind::Hatch { settings, .. }
                                | PassKind::Ground(settings)
                                | PassKind::Outline(OutlineParams::Shadow(settings)) => {
                                    settings.facets = settings.facets.min(200);
                                    settings.hatch_spacing_mm = settings.hatch_spacing_mm.max(0.8);
                                }
                                _ => {}
                            }
                            if let Some(map) = &mut p_reading {
                                map.bind_palette(&style.inks);
                            }
                            p.reading = p_reading;
                        }
                        let drawing = engine.draw_passes(
                            request.mesh.clone(),
                            &request.settings,
                            &passes,
                            &request.paper,
                            &cancel,
                        );
                        let parts = drawing
                            .map(|mut d| {
                                d.recolor(&passes, &style.inks);
                                d.parts
                                    .iter()
                                    .flat_map(|part| {
                                        part.inks().map(|(pen, lines)| {
                                            (
                                                style.inks.get(pen).map_or([0, 0, 0], |p| p.color),
                                                lines.to_vec(),
                                            )
                                        })
                                    })
                                    .collect()
                            })
                            .unwrap_or_default();
                        thumbnails.push(Thumbnail {
                            parts,
                            paper: request.paper.clone(),
                        });
                    }
                    if !cancel() {
                        let _ = out.send((version, thumbnails));
                        wake();
                    }
                }
            });
            self.worker = Some((tx, input, latest));
        }
        self.version = self.version.wrapping_add(1);
        self.images.clear();
        let (tx, _, latest) = self.worker.as_ref().unwrap();
        latest.store(self.version, Ordering::Relaxed);
        if tx.send((self.version, request.clone())).is_ok() {
            self.requested = Some(request);
        }
    }
}
impl Drop for Thumbnails {
    fn drop(&mut self) {
        if let Some((_, _, latest)) = &self.worker {
            latest.fetch_add(1, Ordering::Relaxed);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn saved_stack_roundtrips_and_same_name_replaces_it_without_losing_palette() {
        let mut saved = vec![];
        let style = SavedStyle {
            name: "Relieve".into(),
            passes: Settings::default().passes(),
            inks: vectorio_core::doc::default_pens(),
        };
        upsert(&mut saved, style.clone());
        let mut replacement = style.clone();
        replacement.name = "relieve".into();
        replacement.passes.reverse();
        replacement.passes[0].pen = 2;
        upsert(&mut saved, replacement.clone());
        assert_eq!(saved, vec![replacement]);
        let decoded: Vec<SavedStyle> =
            serde_json::from_str(&serde_json::to_string(&saved).unwrap()).unwrap();
        assert_eq!(decoded, saved);
        let mut pens = vectorio_core::doc::default_pens();
        assert_eq!(remap_passes(&decoded[0], &mut pens), decoded[0].passes);
        assert_eq!(pens, decoded[0].inks);
    }
}
