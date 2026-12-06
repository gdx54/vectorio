use std::{
    path::Path,
    sync::{Arc, Mutex},
};

use vectorio_core::{
    generate::{self, Detail, GenContext, InkChoice, Params},
    p,
    volumetric::*,
    BBox, Paper, Pen, Polyline,
};
use vectorio_engine::{
    files,
    session::Tool,
    volumetric_finishing, volumetric_reading,
    volumetric_styles::{self as styles, SavedStyle},
};

use crate::{
    canvas, operation,
    scenes::SceneVolumeSource,
    workshops::{Ticket, Worker, WorkshopOption},
    EngineError, InkInfo, VectorioEngine,
};

#[derive(Clone, Copy, PartialEq, uniffi::Enum)]
pub enum VolumePrimitive {
    Cube,
    Sphere,
    Cylinder,
    Cone,
    Plane,
    Torus,
    Assembly,
}

impl From<VolumePrimitive> for Primitive {
    fn from(value: VolumePrimitive) -> Self {
        match value {
            VolumePrimitive::Cube => Self::Cube,
            VolumePrimitive::Sphere => Self::Sphere,
            VolumePrimitive::Cylinder => Self::Cylinder,
            VolumePrimitive::Cone => Self::Cone,
            VolumePrimitive::Plane => Self::Plane,
            VolumePrimitive::Torus => Self::Torus,
            VolumePrimitive::Assembly => Self::Assembly,
        }
    }
}

#[derive(Clone, Copy, uniffi::Enum)]
pub enum VolumeQuality {
    Interactive,
    Detailed,
    Original,
}

#[derive(Clone, Copy, uniffi::Enum)]
pub enum VolumeSheet {
    Single,
    Orthographic,
    Turntable,
}

#[derive(Clone, uniffi::Record)]
pub struct VolumePaper {
    pub name: String,
    pub width: f64,
    pub height: f64,
    pub margin: f64,
}

impl From<&Paper> for VolumePaper {
    fn from(paper: &Paper) -> Self {
        Self {
            name: paper.name.clone(),
            width: paper.width_mm,
            height: paper.height_mm,
            margin: paper.margin_mm,
        }
    }
}

impl VolumePaper {
    fn validated(self) -> Result<Paper, EngineError> {
        if ![self.width, self.height, self.margin]
            .iter()
            .all(|v| v.is_finite())
            || !(10. ..=10_000.).contains(&self.width)
            || !(10. ..=10_000.).contains(&self.height)
            || self.margin < 0.
            || self.margin * 2. + 2. > self.width.min(self.height)
        {
            return Err(operation("Las medidas del papel están fuera de rango."));
        }
        Ok(Paper {
            name: self.name,
            width_mm: self.width,
            height_mm: self.height,
            margin_mm: self.margin,
        })
    }
}

#[derive(Clone, uniffi::Record)]
pub struct VolumeSettings {
    pub yaw: f64,
    pub elevation: f64,
    pub perspective: bool,
    pub distance: f64,
    pub near: f64,
    pub light_yaw: f64,
    pub light_elevation: f64,
    pub quality: VolumeQuality,
    pub sheet: VolumeSheet,
    pub view_count: u32,
    pub view_gap: f64,
    pub zoom: f64,
    pub position_x: f64,
    pub position_y: f64,
    pub paper_rotation: f64,
    pub model_scale_x: f64,
    pub model_scale_y: f64,
    pub model_scale_z: f64,
    pub model_rot_x: f64,
    pub model_rot_y: f64,
    pub model_rot_z: f64,
    pub simplify_mm: f64,
    pub seed: u64,
    pub paper: VolumePaper,
}

impl VolumeSettings {
    fn read(settings: &Settings, paper: &Paper) -> Self {
        Self {
            yaw: settings.yaw,
            elevation: settings.elevation,
            perspective: settings.projection.perspective,
            distance: settings.projection.distance,
            near: settings.projection.near,
            light_yaw: settings.shadow.azimuth,
            light_elevation: settings.shadow.elevation,
            quality: match settings.mesh_detail {
                MeshDetail::Interactive => VolumeQuality::Interactive,
                MeshDetail::Detailed => VolumeQuality::Detailed,
                MeshDetail::Original => VolumeQuality::Original,
            },
            sheet: match settings.sheet {
                SheetViews::Single => VolumeSheet::Single,
                SheetViews::Orthographic => VolumeSheet::Orthographic,
                SheetViews::Turntable => VolumeSheet::Turntable,
            },
            view_count: settings.view_count as u32,
            view_gap: settings.view_gap_mm,
            zoom: settings.zoom,
            position_x: settings.position_mm[0],
            position_y: settings.position_mm[1],
            paper_rotation: settings.paper_rotation,
            model_scale_x: settings.model_scale[0],
            model_scale_y: settings.model_scale[1],
            model_scale_z: settings.model_scale[2],
            model_rot_x: settings.model_rotation[0],
            model_rot_y: settings.model_rotation[1],
            model_rot_z: settings.model_rotation[2],
            simplify_mm: settings.simplify_mm,
            seed: settings.seed,
            paper: paper.into(),
        }
    }

    fn apply(self, settings: &Settings) -> Result<(Settings, Paper), EngineError> {
        let mut settings = settings.clone();
        settings.yaw = self.yaw;
        settings.elevation = self.elevation;
        settings.projection = ProjectionSettings {
            perspective: self.perspective,
            distance: self.distance,
            near: self.near,
        };
        settings.shadow.azimuth = self.light_yaw;
        settings.shadow.elevation = self.light_elevation;
        settings.mesh_detail = match self.quality {
            VolumeQuality::Interactive => MeshDetail::Interactive,
            VolumeQuality::Detailed => MeshDetail::Detailed,
            VolumeQuality::Original => MeshDetail::Original,
        };
        settings.sheet = match self.sheet {
            VolumeSheet::Single => SheetViews::Single,
            VolumeSheet::Orthographic => SheetViews::Orthographic,
            VolumeSheet::Turntable => SheetViews::Turntable,
        };
        settings.view_count = self.view_count as usize;
        settings.view_gap_mm = self.view_gap;
        settings.zoom = self.zoom;
        settings.position_mm = [self.position_x, self.position_y];
        settings.paper_rotation = self.paper_rotation;
        settings.model_scale = [
            clamp(self.model_scale_x, 0.05, 10.0, 1.0),
            clamp(self.model_scale_y, 0.05, 10.0, 1.0),
            clamp(self.model_scale_z, 0.05, 10.0, 1.0),
        ];
        settings.model_rotation = [
            clamp(self.model_rot_x, -180.0, 180.0, 0.0),
            clamp(self.model_rot_y, -180.0, 180.0, 0.0),
            clamp(self.model_rot_z, -180.0, 180.0, 0.0),
        ];
        settings.simplify_mm = clamp(self.simplify_mm, 0.0, 1.0, 0.0);
        settings.seed = self.seed;
        settings.validate().map_err(operation)?;
        Ok((settings, self.paper.validated()?))
    }
}

#[derive(Clone, uniffi::Record)]
pub struct VolumeMeshReport {
    pub vertices: u64,
    pub faces: u64,
    pub removed: u64,
    pub boundary_edges: u64,
    pub non_manifold_edges: u64,
}

#[derive(Clone, uniffi::Record)]
pub struct VolumeStyle {
    pub id: u32,
    pub name: String,
    pub category: String,
    pub saved: bool,
}

#[derive(Clone, uniffi::Enum)]
pub enum VolumeControlKind {
    Number {
        value: f64,
        min: f64,
        max: f64,
        step: f64,
        unit: String,
        logarithmic: bool,
    },
    Toggle {
        value: bool,
    },
    Choice {
        value: String,
        options: Vec<WorkshopOption>,
    },
}

#[derive(Clone, uniffi::Record)]
pub struct VolumeControl {
    pub id: String,
    pub label: String,
    pub section: String,
    pub help: Option<String>,
    pub kind: VolumeControlKind,
}

#[derive(Clone, uniffi::Record)]
pub struct VolumeFamily {
    pub index: u32,
    pub name: String,
    pub ink: u32,
}

#[derive(Clone, uniffi::Record)]
pub struct VolumePass {
    pub id: u64,
    pub name: String,
    pub kind: String,
    pub enabled: bool,
    pub visibility: String,
    pub can_change_visibility: bool,
    pub can_use_hidden: bool,
    pub has_reading_map: bool,
    pub can_toggle_reading: bool,
    pub can_gradient: bool,
    pub is_voxels: bool,
    pub reading_family_min: u32,
    pub reading_family_max: u32,
    pub ink_set_name: Option<String>,
    pub echo_ink: Option<u32>,
    pub suitability_warning: Option<String>,
    pub finish_active: bool,
    pub families: Vec<VolumeFamily>,
    pub controls: Vec<VolumeControl>,
}

#[derive(uniffi::Record)]
pub struct VolumeControls {
    pub name: String,
    pub primitive: Option<VolumePrimitive>,
    pub report: VolumeMeshReport,
    pub settings: VolumeSettings,
    pub passes: Vec<VolumePass>,
    pub inks: Vec<InkInfo>,
    pub styles: Vec<VolumeStyle>,
    pub style_name: String,
    pub replacing: bool,
}

#[derive(uniffi::Record)]
pub struct VolumeSourceFrame {
    pub controls: VolumeControls,
    pub mesh: Vec<u8>,
}

#[derive(uniffi::Record)]
pub struct VolumeFrame {
    pub canvas: Vec<u8>,
    pub mesh: Option<Vec<u8>>,
    pub can_place: bool,
    pub strokes: u64,
    pub length_mm: f64,
    pub used_inks: u32,
    pub working_faces: u64,
}

#[derive(uniffi::Enum)]
pub enum VolumeInput {
    Primitive { primitive: VolumePrimitive },
    File { path: String },
    Scene { source: SceneVolumeSource },
    Existing { group: u64 },
}

#[derive(uniffi::Enum)]
pub enum VolumeEdit {
    Style { style: u32 },
    SaveStyle { name: String },
    DeleteStyle { style: u32 },
    Add { kind: String },
    AddReadingStyle { style: String },
    Duplicate { id: u64 },
    Remove { id: u64 },
    Move { id: u64, index: u32 },
    Rename { id: u64, name: String },
    Enabled { id: u64, enabled: bool },
    Ink { id: u64, family: u32, ink: u32 },
    SetEchoInk { id: u64, ink: u32 },
    Visibility { id: u64, mode: String },
    ToggleReadingMap { id: u64, enabled: bool },
    ApplyGradient { id: u64, measure: String },
    SetFamilyCount { id: u64, count: u32 },
    ApplyInkSet { id: u64, set: String },
    SetNumber { id: u64, field: String, value: f64 },
    SetToggle { id: u64, field: String, value: bool },
    SetChoice { id: u64, field: String, value: String },
}

fn clamp(value: f64, min: f64, max: f64, fallback: f64) -> f64 {
    if value.is_finite() {
        value.clamp(min, max)
    } else {
        fallback
    }
}

fn opt(id: &str, label: &str) -> WorkshopOption {
    WorkshopOption {
        id: id.into(),
        label: label.into(),
    }
}

#[allow(clippy::too_many_arguments)]
fn num(
    id: &str,
    label: &str,
    section: &str,
    value: f64,
    min: f64,
    max: f64,
    step: f64,
    unit: &str,
    help: Option<&str>,
) -> VolumeControl {
    VolumeControl {
        id: id.into(),
        label: label.into(),
        section: section.into(),
        help: help.map(str::to_owned),
        kind: VolumeControlKind::Number {
            value,
            min,
            max,
            step,
            unit: unit.into(),
            logarithmic: false,
        },
    }
}

#[allow(clippy::too_many_arguments)]
fn log_num(
    id: &str,
    label: &str,
    section: &str,
    value: f64,
    min: f64,
    max: f64,
    step: f64,
    unit: &str,
    help: Option<&str>,
) -> VolumeControl {
    let mut c = num(id, label, section, value, min, max, step, unit, help);
    if let VolumeControlKind::Number { logarithmic, .. } = &mut c.kind {
        *logarithmic = true;
    }
    c
}

fn toggle(id: &str, label: &str, section: &str, value: bool, help: Option<&str>) -> VolumeControl {
    VolumeControl {
        id: id.into(),
        label: label.into(),
        section: section.into(),
        help: help.map(str::to_owned),
        kind: VolumeControlKind::Toggle { value },
    }
}

fn choice(
    id: &str,
    label: &str,
    section: &str,
    value: &str,
    options: Vec<WorkshopOption>,
    help: Option<&str>,
) -> VolumeControl {
    VolumeControl {
        id: id.into(),
        label: label.into(),
        section: section.into(),
        help: help.map(str::to_owned),
        kind: VolumeControlKind::Choice {
            value: value.into(),
            options,
        },
    }
}

fn axis_id(dir: [f64; 3]) -> &'static str {
    if (dir[0] - 1.0).abs() < 1e-6 && dir[1].abs() < 1e-6 && dir[2].abs() < 1e-6 {
        "X"
    } else if dir[0].abs() < 1e-6 && (dir[1] - 1.0).abs() < 1e-6 && dir[2].abs() < 1e-6 {
        "Y"
    } else if dir[0].abs() < 1e-6 && dir[1].abs() < 1e-6 && (dir[2] - 1.0).abs() < 1e-6 {
        "Z"
    } else {
        "Custom"
    }
}

fn axis_dir(id: &str) -> Option<[f64; 3]> {
    match id {
        "X" => Some([1.0, 0.0, 0.0]),
        "Y" => Some([0.0, 1.0, 0.0]),
        "Z" => Some([0.0, 0.0, 1.0]),
        _ => None,
    }
}

fn measure_options(include_objects: bool) -> Vec<WorkshopOption> {
    Measure::ALL
        .into_iter()
        .filter(|m| include_objects || *m != Measure::Objects)
        .map(|m| opt(&format!("{m:?}"), m.name()))
        .collect()
}

fn parse_measure(id: &str, fallback: Measure) -> Measure {
    Measure::ALL
        .into_iter()
        .find(|m| format!("{m:?}") == id)
        .unwrap_or(fallback)
}

fn curve_family_options() -> Vec<WorkshopOption> {
    vec![
        opt("Primary", "Principales"),
        opt("Secondary", "Secundarias"),
        opt("All", "Todas"),
    ]
}

fn curve_family_id(f: CurveFamily) -> &'static str {
    match f {
        CurveFamily::Primary => "Primary",
        CurveFamily::Secondary => "Secondary",
        CurveFamily::All => "All",
    }
}

fn parse_curve_family(id: &str, fallback: CurveFamily) -> CurveFamily {
    match id {
        "Primary" => CurveFamily::Primary,
        "Secondary" => CurveFamily::Secondary,
        "All" => CurveFamily::All,
        _ => fallback,
    }
}

fn suitability_warning(kind: &PassKind, planar: f64) -> Option<String> {
    if planar >= 0.6 {
        return None;
    }
    match kind {
        PassKind::Reading(ReadingParams {
            effect: ReadingEffect::Unfold { .. },
            ..
        }) => Some("Este modelo es curvo u orgánico: el desarrollo saldrá en muchas piezas pequeñas. Funciona mejor con piezas de caras planas.".into()),
        PassKind::Reading(ReadingParams {
            effect: ReadingEffect::Section { .. },
            ..
        }) => Some("Este modelo es curvo u orgánico: la sección técnica se lee mejor en piezas de caras planas.".into()),
        _ => None,
    }
}

fn build_pass_controls(pass: &Pass) -> Vec<VolumeControl> {
    let mut out = Vec::new();
    let fixed = volumetric_reading::fixed(&pass.kind);

    // ── QUÉ DIBUJA ("what") ──
    if let PassKind::Reading(ReadingParams {
        effect: ReadingEffect::Section { show_dimensions, .. },
        ..
    }) = &pass.kind
    {
        out.push(toggle(
            "sect_dimensions",
            "Mostrar cotas XYZ",
            "what",
            *show_dimensions,
            None,
        ));
    }
    if let Some(map) = &pass.reading {
        if !fixed {
            out.push(choice(
                "map_measure",
                "Medida",
                "what",
                &format!("{:?}", map.measure),
                measure_options(true),
                None,
            ));
        }
    }
    if !volumetric_reading::transformed(&pass.kind) {
        let mask_id = match pass.mask {
            TonalMask::All => "All",
            TonalMask::Light => "Light",
            TonalMask::Shadow => "Shadow",
            TonalMask::Band { .. } => "Band",
        };
        out.push(choice(
            "mask_kind",
            "Máscara tonal",
            "what",
            mask_id,
            vec![
                opt("All", "Toda la superficie"),
                opt("Light", "Solo en luz"),
                opt("Shadow", "Solo en sombra"),
                opt("Band", "Banda de luz"),
            ],
            None,
        ));
        if let TonalMask::Band { min, max } = pass.mask {
            out.push(num("mask_min", "Luz mínima", "what", min, 0.0, (max - 0.01).max(0.0), 0.01, "", None));
            out.push(num("mask_max", "Luz máxima", "what", max, (min + 0.01).min(1.0), 1.0, 0.01, "", None));
        }
    }

    match &pass.kind {
        PassKind::Outline(OutlineParams::Surface { facets }) => {
            out.push(log_num("facets", "Triángulos", "what", *facets as f64, 64.0, 20_000.0, 1.0, "", None));
        }
        PassKind::Edges { angle } => {
            out.push(num("edge_angle", "Ángulo de arista", "what", *angle, 0.0, 180.0, 1.0, "°", None));
        }
        PassKind::Sections(s) | PassKind::Field(s) => {
            let is_sections = matches!(pass.kind, PassKind::Sections(_));
            out.push(choice(
                "sec_field",
                "Campo",
                "what",
                match s.field {
                    Field::Height => "Height",
                    Field::CameraDepth => "CameraDepth",
                    Field::Distance => "Distance",
                },
                vec![
                    opt("Height", "Altura del volumen"),
                    opt("CameraDepth", "Profundidad de cámara"),
                    opt("Distance", "Distancia al centro"),
                ],
                None,
            ));
            out.push(num("sec_cuts", "Cortes", "what", s.cuts as f64, 1.0, 160.0, 1.0, "", None));
            out.push(choice(
                "sec_axis",
                "Eje de corte",
                "what",
                axis_id(s.direction),
                vec![opt("X", "X"), opt("Y", "Y"), opt("Z", "Z"), opt("Custom", "Personalizado")],
                None,
            ));
            if is_sections {
                out.push(num("sec_shift", "Desplazar estratos", "what", s.shift_mm, -5.0, 5.0, 0.05, " mm", None));
            }
            out.push(choice(
                "curve_family",
                "Familia de curvas",
                "what",
                curve_family_id(s.family),
                curve_family_options(),
                None,
            ));

            // Avanzado de Secciones / Campo
            out.push(num("sec_spacing", "Separación 3D", "advanced", s.spacing, 0.0, 1.0, 0.01, "", None));
            out.push(num("sec_offset", "Desfase de cortes", "advanced", s.offset, -1.0, 1.0, 0.01, "", None));
            out.push(num("sec_range_min", "Inicio del rango", "advanced", s.range[0], 0.0, (s.range[1] - 0.01).max(0.0), 0.01, "", None));
            out.push(num("sec_range_max", "Final del rango", "advanced", s.range[1], (s.range[0] + 0.01).min(1.0), 1.0, 0.01, "", None));
            out.push(num("sec_major", "Curva principal cada", "advanced", s.major_every as f64, 1.0, 160.0, 1.0, "", None));
            out.push(num("sec_dir_x", "Dirección X", "advanced", s.direction[0], -1.0, 1.0, 0.02, "", None));
            out.push(num("sec_dir_y", "Dirección Y", "advanced", s.direction[1], -1.0, 1.0, 0.02, "", None));
            out.push(num("sec_dir_z", "Dirección Z", "advanced", s.direction[2], -1.0, 1.0, 0.02, "", None));
        }
        PassKind::Waves(w) => {
            out.push(num("wave_lines", "Curvas", "what", w.lines as f64, 4.0, 160.0, 1.0, "", None));
            out.push(choice(
                "wave_pattern",
                "Patrón",
                "what",
                match w.pattern {
                    WavePattern::Waves => "Waves",
                    WavePattern::Interference => "Interference",
                },
                vec![
                    opt("Waves", "Ondas geodésicas"),
                    opt("Interference", "Interferencias"),
                ],
                None,
            ));
            out.push(choice(
                "curve_family",
                "Familia de curvas",
                "what",
                curve_family_id(w.family),
                curve_family_options(),
                None,
            ));
            out.push(num("wave_deformation", "Deformación", "what", w.deformation, 0.0, 0.6, 0.01, "", None));

            // Avanzado de Ondas
            out.push(log_num("wave_facets", "Triángulos", "advanced", w.facets as f64, 64.0, 20_000.0, 1.0, "", None));
            out.push(num("wave_az", "Azimut de origen", "advanced", w.origin_azimuth, -180.0, 180.0, 1.0, "°", None));
            out.push(num("wave_el", "Elevación de origen", "advanced", w.origin_elevation, -90.0, 90.0, 1.0, "°", None));
            out.push(num("wave_freq", "Frecuencia", "advanced", w.frequency, 0.5, 12.0, 0.1, "", None));
            out.push(num("wave_major", "Curva principal cada", "advanced", w.major_every as f64, 1.0, 160.0, 1.0, "", None));
            out.push(toggle("wave_outline", "Añadir contorno", "advanced", w.outline, None));
        }
        PassKind::Mesh(m) => {
            out.push(choice(
                "mesh_coloring",
                "Repartir las tintas por",
                "what",
                match m.coloring {
                    MeshColor::Orientation => "Orientation",
                    MeshColor::Height => "Height",
                    MeshColor::Depth => "Depth",
                    MeshColor::Objects => "Objects",
                },
                vec![
                    opt("Orientation", "Orientación de caras"),
                    opt("Height", "Altura del volumen"),
                    opt("Depth", "Profundidad de cámara"),
                    opt("Objects", "Objetos del modelo"),
                ],
                None,
            ));
            out.push(num("mesh_inks", "Familias de tinta", "what", m.inks as f64, 1.0, 256.0, 1.0, "", None));
            out.push(num(
                "mesh_group",
                "Familia de esta pasada",
                "what",
                (m.group.min(m.inks.saturating_sub(1)) + 1) as f64,
                1.0,
                m.inks.max(1) as f64,
                1.0,
                "",
                None,
            ));
            out.push(log_num(
                "mesh_facets",
                "Triángulos de la red",
                "what",
                m.mesh_facets as f64,
                64.0,
                20_000.0,
                1.0,
                "",
                Some("Cuántos triángulos se dibujan. La forma y las partes ocultas siguen usando todas las facetas."),
            ));
            out.push(log_num("mesh_surface_facets", "Facetas", "advanced", m.facets as f64, 64.0, 20_000.0, 1.0, "", None));
        }
        PassKind::Outline(OutlineParams::Shadow(s))
        | PassKind::Ground(s)
        | PassKind::Hatch { settings: s, .. } => {
            if let PassKind::Hatch { middle: true, .. } = pass.kind {
                out.push(toggle("shadow_middle_tone", "Añadir tono intermedio", "what", s.middle_tone, None));
            }
            out.push(num("shadow_spacing", "Separación de trazos", "what", s.hatch_spacing_mm, 0.08, 2.0, 0.02, " mm", None));
            out.push(num("shadow_angle", "Ángulo de trazos", "what", s.hatch_angle, -180.0, 180.0, 1.0, "°", None));
            out.push(num("shadow_threshold", "Cantidad de sombra", "what", s.threshold, 0.0, 0.9, 0.02, "", None));
            out.push(toggle("shadow_ground", "Sombra en el suelo", "what", s.ground, None));
            out.push(log_num("shadow_facets", "Facetas", "advanced", s.facets as f64, 64.0, 8000.0, 1.0, "", None));
            out.push(num("shadow_ground_gap", "Separar del suelo", "advanced", s.ground_gap, 0.0, 2.0, 0.02, "", None));
        }
        PassKind::ToneHatch(t) => {
            out.push(choice(
                "tone_mode",
                "Tipo de trama",
                "what",
                if t.mode == HatchMode::Parallel { "Parallel" } else { "Form" },
                vec![
                    opt("Parallel", "Trama cruzada"),
                    opt("Form", "Sigue la forma"),
                ],
                None,
            ));
            out.push(num("tone_levels", "Niveles de luz", "what", t.levels as f64, 2.0, 4.0, 1.0, "", None));
            if t.mode == HatchMode::Parallel {
                out.push(num("tone_spacing", "Separación de trazos", "what", t.spacing_mm, 0.08, 4.0, 0.02, " mm", None));
                for (i, angle) in t.angles.iter().take(t.levels).enumerate() {
                    out.push(num(
                        &format!("tone_angle_{i}"),
                        &format!("Ángulo del nivel {}", i + 1),
                        "advanced",
                        *angle,
                        -180.0,
                        180.0,
                        1.0,
                        "°",
                        None,
                    ));
                }
            } else {
                out.push(num("tone_cuts", "Cortes", "what", t.cuts as f64, 4.0, 160.0, 1.0, "", None));
                out.push(choice(
                    "tone_axis",
                    "Dirección",
                    "what",
                    axis_id(t.direction),
                    vec![opt("X", "X"), opt("Y", "Y"), opt("Z", "Z")],
                    None,
                ));
            }
        }
        PassKind::Reading(p) => {
            match &p.effect {
                ReadingEffect::Voxels { divisions, hatch, spacing_mm } => {
                    out.push(num("vox_divisions", "Celdas en el eje mayor", "what", *divisions as f64, 4.0, 36.0, 1.0, "", None));
                    out.push(toggle("vox_hatch", "Tramar las caras", "what", *hatch, None));
                    if *hatch {
                        out.push(num("vox_spacing", "Separación de trama", "what", *spacing_mm, 0.15, 3.0, 0.05, " mm", None));
                    }
                }
                ReadingEffect::Surface => {}
                ReadingEffect::Relief { length_mm } => {
                    out.push(num("rel_length", "Longitud de hachura", "what", *length_mm, 0.2, 12.0, 0.1, " mm", None));
                }
                ReadingEffect::Needles { size_mm } => {
                    out.push(num("nee_size", "Longitud de aguja", "what", *size_mm, 0.2, 12.0, 0.1, " mm", None));
                }
                ReadingEffect::Horizons { height_mm, rows } => {
                    out.push(num("hor_height", "Relieve del perfil", "what", *height_mm, -80.0, 80.0, 0.5, " mm", None));
                    out.push(num("hor_rows", "Perfiles", "what", *rows as f64, 4.0, 240.0, 1.0, "", None));
                }
                ReadingEffect::Ridges { threshold } => {
                    out.push(log_num("rid_threshold", "Umbral de crestas", "what", *threshold, 0.01, 1.0, 0.01, "", None));
                }
                ReadingEffect::Suggestive { threshold, min_angle_deg, smoothing } => {
                    out.push(num("sug_threshold", "Umbral de contornos", "what", *threshold, 0.0, 20.0, 0.1, "", None));
                    out.push(num("sug_min_angle", "Ángulo mínimo", "what", *min_angle_deg, 0.0, 80.0, 1.0, "°", None));
                    out.push(num("sug_smoothing", "Suavizado de normales", "what", *smoothing as f64, 0.0, 5.0, 1.0, "", None));
                }
                ReadingEffect::ApparentRidges { threshold, smoothing } => {
                    out.push(num("app_threshold", "Umbral de aristas", "what", *threshold, 0.0, 100.0, 0.5, "", None));
                    out.push(num("app_smoothing", "Suavizado de normales", "what", *smoothing as f64, 0.0, 5.0, 1.0, "", None));
                }
                ReadingEffect::PrincipalFlow { minimum, spacing_mm, length_mm, smoothing } => {
                    out.push(choice(
                        "flow_dir",
                        "Dirección de curvatura",
                        "what",
                        if *minimum { "Min" } else { "Max" },
                        vec![opt("Max", "Máxima"), opt("Min", "Mínima")],
                        None,
                    ));
                    out.push(num("flow_spacing", "Separación de trazos", "what", *spacing_mm, 0.6, 8.0, 0.1, " mm", None));
                    out.push(num("flow_length", "Longitud de trazos", "what", *length_mm, 2.0, 80.0, 0.5, " mm", None));
                    out.push(num("flow_smoothing", "Suavizado de normales", "what", *smoothing as f64, 0.0, 5.0, 1.0, "", None));
                }
                ReadingEffect::Anaglyph { angle_deg, side_by_side } => {
                    out.push(num("ana_angle", "Separación de cámaras", "what", *angle_deg, 0.5, 8.0, 0.1, "°", None));
                    out.push(toggle("ana_side_by_side", "Par estereoscópico", "what", *side_by_side, None));
                }
                ReadingEffect::Unfold { tabs_mm } => {
                    out.push(num("unf_tabs", "Pestañas de pegado", "what", *tabs_mm, 0.5, 8.0, 0.1, " mm", None));
                }
                ReadingEffect::Spin { angle_deg, copies } => {
                    out.push(num("spin_angle", "Giro entre vistas", "what", *angle_deg, -180.0, 180.0, 1.0, "°", None));
                    out.push(num("spin_copies", "Vistas", "what", *copies as f64, 2.0, 12.0, 1.0, "", None));
                }
                ReadingEffect::Section { direction, offset, .. } => {
                    out.push(choice(
                        "sect_axis",
                        "Plano de corte",
                        "what",
                        axis_id(*direction),
                        vec![opt("X", "X"), opt("Y", "Y"), opt("Z", "Z")],
                        None,
                    ));
                    out.push(num("sect_offset", "Posición del corte", "what", *offset, -0.95, 0.95, 0.01, "", None));
                }
            }
        }
    }

    // ── CÓMO SE VE ("look") ──
    if let Some(map) = &pass.reading {
        let is_voxels = matches!(
            pass.kind,
            PassKind::Reading(ReadingParams {
                effect: ReadingEffect::Voxels { .. },
                ..
            })
        );
        if !is_voxels {
            if !fixed && map.measure != Measure::Objects {
                let mut enc_opts = vec![
                    opt("Bands", "Bandas"),
                    opt("Dither", "Degradado"),
                    opt("Density", "Densidad de trazos"),
                ];
                if matches!(
                    pass.kind,
                    PassKind::Reading(ReadingParams {
                        effect: ReadingEffect::Surface,
                        ..
                    })
                ) {
                    enc_opts.push(opt("Optical", "Mezcla óptica"));
                    enc_opts.push(opt("Isolines", "Isolíneas"));
                }
                out.push(choice(
                    "map_encoding",
                    "Codificación",
                    "look",
                    match map.encoding {
                        Encoding::Bands => "Bands",
                        Encoding::Dither => "Dither",
                        Encoding::Density => "Density",
                        Encoding::Optical => "Optical",
                        Encoding::Isolines => "Isolines",
                    },
                    enc_opts,
                    None,
                ));
                if map.encoding != Encoding::Density {
                    let ramp_label = if map.encoding == Encoding::Optical {
                        "Distribución del campo"
                    } else {
                        "Rampa"
                    };
                    let seq_label = if map.encoding == Encoding::Optical {
                        "Secuencial"
                    } else {
                        "Por luminosidad"
                    };
                    out.push(choice(
                        "map_ramp",
                        ramp_label,
                        "look",
                        match map.ramp {
                            Ramp::Diverging => "Diverging",
                            _ => "Sequential",
                        },
                        vec![
                            opt("Sequential", seq_label),
                            opt("Diverging", "Divergente · papel en cero"),
                        ],
                        None,
                    ));
                }
            }
            if map.encoding == Encoding::Optical {
                out.push(choice(
                    "map_optical_colors",
                    "Mapa de color",
                    "look",
                    match map.optical.colors {
                        ColorMap::Thermal => "Thermal",
                        ColorMap::Gray => "Gray",
                        ColorMap::CoolWarm => "CoolWarm",
                    },
                    vec![
                        opt("Thermal", "Térmica"),
                        opt("Gray", "Grises"),
                        opt("CoolWarm", "Frío y cálido"),
                    ],
                    None,
                ));
            }
            if map.encoding == Encoding::Isolines {
                out.push(num("map_levels", "Niveles del campo", "look", map.levels as f64, 2.0, 96.0, 1.0, "", None));
                out.push(toggle("map_label_values", "Rotular valores", "look", map.label_values, None));
            }
            if !fixed
                && map.encoding != Encoding::Isolines
                && matches!(
                    pass.kind,
                    PassKind::Reading(ReadingParams {
                        effect: ReadingEffect::Surface
                            | ReadingEffect::Relief { .. }
                            | ReadingEffect::Needles { .. },
                        ..
                    })
                )
            {
                let label = if map.encoding == Encoding::Optical {
                    "Escala de trama"
                } else {
                    "Separación de trazos"
                };
                out.push(num("map_spacing", label, "look", map.spacing_mm, 0.1, 8.0, 0.05, " mm", None));
            }
        }
    }

    if pass.visibility == Visibility::Hidden {
        out.push(num("dash", "Guion", "look", pass.dash.dash_mm, 0.1, 10.0, 0.1, " mm", None));
        out.push(num("gap", "Hueco", "look", pass.dash.gap_mm, 0.1, 10.0, 0.1, " mm", None));
    }

    // ── ACABADO ARTÍSTICO ("finish") ──
    if pass.supports_halo() {
        out.push(num("fin_halo", "Halo al ocultarse", "finish", pass.finish.halo_mm, 0.0, 5.0, 0.05, " mm", None));
    }
    if pass.supports_echo() {
        out.push(num("fin_echo_count", "Ecos del contorno", "finish", pass.finish.echo_count as f64, 0.0, 12.0, 1.0, "", None));
        if pass.finish.echo_count > 0 {
            out.push(num("fin_echo_mm", "Desplazamiento del eco", "finish", pass.finish.echo_mm, -4.0, 4.0, 0.05, " mm", None));
        }
    }
    out.push(num("fin_jitter", "Temblor de mano", "finish", pass.finish.jitter_mm, 0.0, 1.0, 0.02, " mm", None));
    if pass.finish.jitter_mm > 0.0 {
        out.push(num("fin_wavelength", "Suavidad del temblor", "finish", pass.finish.wavelength_mm, 0.5, 20.0, 0.2, " mm", None));
    }
    out.push(num("fin_irregularity", "Longitud irregular", "finish", pass.finish.irregularity, 0.0, 1.0, 0.02, "", None));
    out.push(num("fin_gap_prob", "Pequeños huecos", "finish", pass.finish.gap_probability, 0.0, 0.5, 0.01, "", None));
    if pass.finish.gap_probability > 0.0 {
        out.push(num("fin_gap_mm", "Tamaño del hueco", "finish", pass.finish.gap_mm, 0.1, 3.0, 0.05, " mm", None));
    }
    if pass.finish.variation() {
        out.push(num("fin_seed", "Semilla del acabado", "finish", pass.finish.seed as f64, 0.0, 9999.0, 1.0, "", None));
    }

    // ── AVANZADO DE MAPA DE LECTURA ("advanced") ──
    if let Some(map) = &pass.reading {
        if !fixed && map.measure != Measure::Objects {
            out.push(toggle("map_invert", "Invertir medida", "advanced", map.invert, None));
        }
        out.push(toggle("map_legend", "Cartela en el papel", "advanced", map.legend, None));
        if !fixed && map.measure != Measure::Objects {
            out.push(toggle("map_equalize", "Ecualizar por histograma", "advanced", map.equalize, None));
            out.push(toggle("map_combine", "Combinar otra medida", "advanced", map.secondary.is_some(), None));
            if let Some(second) = map.secondary {
                out.push(choice(
                    "map_secondary",
                    "Segunda medida",
                    "advanced",
                    &format!("{second:?}"),
                    measure_options(false),
                    None,
                ));
                out.push(num("map_weight_0", "Peso de medida 1", "advanced", map.weights[0], -10.0, 10.0, 0.1, "", None));
                out.push(num("map_weight_1", "Peso de medida 2", "advanced", map.weights[1], -10.0, 10.0, 0.1, "", None));
            }
            out.push(toggle("map_manual_range", "Rango manual", "advanced", map.range.is_some(), None));
            if let Some(range) = map.range {
                if map.ramp == Ramp::Diverging {
                    let extent = range[0].abs().max(range[1].abs()).max(0.01);
                    out.push(num("map_range_extent", "Límite absoluto", "advanced", extent, 0.01, 100.0, 0.05, "", None));
                } else {
                    out.push(num("map_range_min", "Mínimo", "advanced", range[0], -100.0, 100.0, 0.05, "", None));
                    out.push(num("map_range_max", "Máximo", "advanced", range[1], -100.0, 100.0, 0.05, "", None));
                }
            }
            out.push(toggle("map_has_threshold", "Umbral de medida", "advanced", map.threshold.is_some(), None));
            if let Some(threshold) = map.threshold {
                out.push(num("map_threshold", "Valor de umbral", "advanced", threshold, -10.0, 10.0, 0.02, "", None));
            }
            if matches!(
                pass.kind,
                PassKind::Reading(ReadingParams {
                    effect: ReadingEffect::Surface,
                    ..
                })
            ) {
                out.push(num("map_angle", "Ángulo de trazos", "advanced", map.angle, -180.0, 180.0, 1.0, "°", None));
            }
            if map.measure == Measure::AmbientOcclusion
                || map.secondary == Some(Measure::AmbientOcclusion)
            {
                out.push(num("map_samples", "Muestras de oclusión ambiental", "advanced", map.samples as f64, 8.0, 128.0, 1.0, "", None));
            }
        }
        if let PassKind::Reading(params) = &pass.kind {
            let max_facets = if matches!(params.effect, ReadingEffect::Unfold { .. }) {
                512.0
            } else {
                8000.0
            };
            out.push(log_num("reading_facets", "Facetas", "advanced", params.facets as f64, 64.0, max_facets, 1.0, "", None));
        }
    }

    out
}

fn apply_pass_number(pass: &mut Pass, field: &str, v: f64) {
    if !v.is_finite() {
        return;
    }
    match field {
        "mask_min" => {
            if let TonalMask::Band { min, max } = &mut pass.mask {
                *min = v.clamp(0.0, (*max - 0.01).max(0.0));
            }
        }
        "mask_max" => {
            if let TonalMask::Band { min, max } = &mut pass.mask {
                *max = v.clamp((*min + 0.01).min(1.0), 1.0);
            }
        }
        "dash" => pass.dash.dash_mm = v.clamp(0.1, 10.0),
        "gap" => pass.dash.gap_mm = v.clamp(0.1, 10.0),
        "fin_halo" if pass.supports_halo() => pass.finish.halo_mm = v.clamp(0.0, 5.0),
        "fin_echo_count" if pass.supports_echo() => {
            pass.finish.echo_count = v.clamp(0.0, 12.0).round() as usize;
            volumetric_finishing::normalize_echo(pass);
        }
        "fin_echo_mm" if pass.supports_echo() => {
            pass.finish.echo_mm = v.clamp(-4.0, 4.0);
            volumetric_finishing::normalize_echo(pass);
        }
        "fin_jitter" => pass.finish.jitter_mm = v.clamp(0.0, 1.0),
        "fin_wavelength" => pass.finish.wavelength_mm = v.clamp(0.5, 20.0),
        "fin_irregularity" => pass.finish.irregularity = v.clamp(0.0, 1.0),
        "fin_gap_prob" => pass.finish.gap_probability = v.clamp(0.0, 0.5),
        "fin_gap_mm" => pass.finish.gap_mm = v.clamp(0.1, 3.0),
        "fin_seed" => pass.finish.seed = v.clamp(0.0, 9999.0).round() as u64,
        _ => {}
    }

    match &mut pass.kind {
        PassKind::Outline(OutlineParams::Surface { facets }) => {
            if field == "facets" {
                *facets = v.clamp(64.0, 20_000.0).round() as usize;
            }
        }
        PassKind::Edges { angle } => {
            if field == "edge_angle" {
                *angle = v.clamp(0.0, 180.0);
            }
        }
        PassKind::Sections(s) | PassKind::Field(s) => match field {
            "sec_cuts" => s.cuts = v.clamp(1.0, 160.0).round() as usize,
            "sec_shift" => s.shift_mm = v.clamp(-5.0, 5.0),
            "sec_spacing" => s.spacing = v.clamp(0.0, 1.0),
            "sec_offset" => s.offset = v.clamp(-1.0, 1.0),
            "sec_range_min" => s.range[0] = v.clamp(0.0, (s.range[1] - 0.005).max(0.0)),
            "sec_range_max" => s.range[1] = v.clamp((s.range[0] + 0.005).min(1.0), 1.0),
            "sec_major" => s.major_every = v.clamp(1.0, 160.0).round() as usize,
            "sec_dir_x" => s.direction[0] = v.clamp(-1.0, 1.0),
            "sec_dir_y" => s.direction[1] = v.clamp(-1.0, 1.0),
            "sec_dir_z" => s.direction[2] = v.clamp(-1.0, 1.0),
            _ => {}
        },
        PassKind::Waves(w) => match field {
            "wave_lines" => w.lines = v.clamp(4.0, 160.0).round() as usize,
            "wave_deformation" => w.deformation = v.clamp(0.0, 0.6),
            "wave_facets" => w.facets = v.clamp(64.0, 20_000.0).round() as usize,
            "wave_az" => w.origin_azimuth = v.clamp(-180.0, 180.0),
            "wave_el" => w.origin_elevation = v.clamp(-90.0, 90.0),
            "wave_freq" => w.frequency = v.clamp(0.5, 12.0),
            "wave_major" => w.major_every = v.clamp(1.0, 160.0).round() as usize,
            _ => {}
        },
        PassKind::Mesh(m) => match field {
            "mesh_inks" => {
                m.inks = v.clamp(1.0, 256.0).round() as usize;
                m.group = m.group.min(m.inks - 1);
            }
            "mesh_group" => m.group = (v.clamp(1.0, m.inks.max(1) as f64).round() as usize) - 1,
            "mesh_facets" => m.mesh_facets = v.clamp(64.0, 20_000.0).round() as usize,
            "mesh_surface_facets" => m.facets = v.clamp(64.0, 20_000.0).round() as usize,
            _ => {}
        },
        PassKind::Outline(OutlineParams::Shadow(s))
        | PassKind::Ground(s)
        | PassKind::Hatch { settings: s, .. } => match field {
            "shadow_spacing" => s.hatch_spacing_mm = v.clamp(0.08, 2.0),
            "shadow_angle" => s.hatch_angle = v.clamp(-180.0, 180.0),
            "shadow_threshold" => s.threshold = v.clamp(0.0, 0.9),
            "shadow_facets" => s.facets = v.clamp(64.0, 8000.0).round() as usize,
            "shadow_ground_gap" => s.ground_gap = v.clamp(0.0, 2.0),
            _ => {}
        },
        PassKind::ToneHatch(t) => match field {
            "tone_levels" => t.levels = v.clamp(2.0, 4.0).round() as usize,
            "tone_spacing" => t.spacing_mm = v.clamp(0.08, 4.0),
            "tone_cuts" => t.cuts = v.clamp(4.0, 160.0).round() as usize,
            "tone_angle_0" => t.angles[0] = v.clamp(-180.0, 180.0),
            "tone_angle_1" => t.angles[1] = v.clamp(-180.0, 180.0),
            "tone_angle_2" => t.angles[2] = v.clamp(-180.0, 180.0),
            "tone_angle_3" => t.angles[3] = v.clamp(-180.0, 180.0),
            _ => {}
        },
        PassKind::Reading(p) => {
            if field == "reading_facets" {
                let max_f = if matches!(p.effect, ReadingEffect::Unfold { .. }) {
                    512.0
                } else {
                    8000.0
                };
                p.facets = v.clamp(64.0, max_f).round() as usize;
            }
            match &mut p.effect {
                ReadingEffect::Voxels { divisions, spacing_mm, .. } => match field {
                    "vox_divisions" => *divisions = v.clamp(4.0, 36.0).round() as usize,
                    "vox_spacing" => *spacing_mm = v.clamp(0.15, 3.0),
                    _ => {}
                },
                ReadingEffect::Relief { length_mm } if field == "rel_length" => *length_mm = v.clamp(0.2, 12.0),
                ReadingEffect::Needles { size_mm } if field == "nee_size" => *size_mm = v.clamp(0.2, 12.0),
                ReadingEffect::Horizons { height_mm, rows } => match field {
                    "hor_height" => *height_mm = v.clamp(-80.0, 80.0),
                    "hor_rows" => *rows = v.clamp(4.0, 240.0).round() as usize,
                    _ => {}
                },
                ReadingEffect::Ridges { threshold } if field == "rid_threshold" => *threshold = v.clamp(0.01, 1.0),
                ReadingEffect::Suggestive { threshold, min_angle_deg, smoothing } => match field {
                    "sug_threshold" => *threshold = v.clamp(0.0, 20.0),
                    "sug_min_angle" => *min_angle_deg = v.clamp(0.0, 80.0),
                    "sug_smoothing" => *smoothing = v.clamp(0.0, 5.0).round() as usize,
                    _ => {}
                },
                ReadingEffect::ApparentRidges { threshold, smoothing } => match field {
                    "app_threshold" => *threshold = v.clamp(0.0, 100.0),
                    "app_smoothing" => *smoothing = v.clamp(0.0, 5.0).round() as usize,
                    _ => {}
                },
                ReadingEffect::PrincipalFlow { spacing_mm, length_mm, smoothing, .. } => match field {
                    "flow_spacing" => *spacing_mm = v.clamp(0.6, 8.0),
                    "flow_length" => *length_mm = v.clamp(2.0, 80.0),
                    "flow_smoothing" => *smoothing = v.clamp(0.0, 5.0).round() as usize,
                    _ => {}
                },
                ReadingEffect::Anaglyph { angle_deg, .. } if field == "ana_angle" => *angle_deg = v.clamp(0.5, 8.0),
                ReadingEffect::Unfold { tabs_mm } if field == "unf_tabs" => *tabs_mm = v.clamp(0.5, 8.0),
                ReadingEffect::Spin { angle_deg, copies } => match field {
                    "spin_angle" => *angle_deg = v.clamp(-180.0, 180.0),
                    "spin_copies" => *copies = v.clamp(2.0, 12.0).round() as usize,
                    _ => {}
                },
                ReadingEffect::Section { offset, .. } if field == "sect_offset" => *offset = v.clamp(-0.95, 0.95),
                _ => {}
            }
        }
    }

    if let Some(map) = &mut pass.reading {
        match field {
            "map_levels" => map.levels = v.clamp(2.0, 96.0).round() as usize,
            "map_spacing" => map.spacing_mm = v.clamp(0.1, 8.0),
            "map_angle" => map.angle = v.clamp(-180.0, 180.0),
            "map_samples" => map.samples = v.clamp(8.0, 128.0).round() as usize,
            "map_weight_0" => map.weights[0] = v.clamp(-10.0, 10.0),
            "map_weight_1" => map.weights[1] = v.clamp(-10.0, 10.0),
            "map_range_extent" => {
                let e = v.clamp(0.01, 100.0);
                map.range = Some([-e, e]);
            }
            "map_range_min" => {
                if let Some(range) = &mut map.range {
                    range[0] = v.clamp(-100.0, 100.0);
                    if range[1] <= range[0] {
                        range[1] = range[0] + 0.01;
                    }
                }
            }
            "map_range_max" => {
                if let Some(range) = &mut map.range {
                    range[1] = v.clamp(-100.0, 100.0);
                    if range[1] <= range[0] {
                        range[1] = range[0] + 0.01;
                    }
                }
            }
            "map_threshold" => map.threshold = Some(v.clamp(-10.0, 10.0)),
            _ => {}
        }
    }
}

fn apply_pass_toggle(pass: &mut Pass, field: &str, v: bool) {
    match &mut pass.kind {
        PassKind::Waves(w) if field == "wave_outline" => w.outline = v,
        PassKind::Outline(OutlineParams::Shadow(s))
        | PassKind::Ground(s)
        | PassKind::Hatch { settings: s, .. } => match field {
            "shadow_ground" => s.ground = v,
            "shadow_middle_tone" => s.middle_tone = v,
            _ => {}
        },
        PassKind::Reading(p) => match &mut p.effect {
            ReadingEffect::Voxels { hatch, .. } if field == "vox_hatch" => *hatch = v,
            ReadingEffect::Anaglyph { side_by_side, .. } if field == "ana_side_by_side" => *side_by_side = v,
            ReadingEffect::Section { show_dimensions, .. } if field == "sect_dimensions" => *show_dimensions = v,
            _ => {}
        },
        _ => {}
    }

    if let Some(map) = &mut pass.reading {
        match field {
            "map_label_values" => map.label_values = v,
            "map_invert" => map.invert = v,
            "map_legend" => {
                if v && !map.legend && map.date.is_empty() {
                    map.date = volumetric_reading::today();
                }
                map.legend = v;
            }
            "map_equalize" => map.equalize = v,
            "map_combine" => map.secondary = v.then_some(Measure::Slope),
            "map_manual_range" => map.range = v.then_some([-1.0, 1.0]),
            "map_has_threshold" => map.threshold = v.then_some(0.0),
            _ => {}
        }
    }
}

fn apply_pass_choice(pass: &mut Pass, field: &str, v: &str) {
    if field == "mask_kind" {
        pass.mask = match v {
            "Light" => TonalMask::Light,
            "Shadow" => TonalMask::Shadow,
            "Band" => match pass.mask {
                TonalMask::Band { min, max } => TonalMask::Band { min, max },
                _ => TonalMask::Band { min: 0.2, max: 0.6 },
            },
            _ => TonalMask::All,
        };
        return;
    }

    match &mut pass.kind {
        PassKind::Sections(s) | PassKind::Field(s) => match field {
            "sec_field" => {
                s.field = match v {
                    "CameraDepth" => Field::CameraDepth,
                    "Distance" => Field::Distance,
                    _ => Field::Height,
                };
            }
            "sec_axis" => {
                if let Some(dir) = axis_dir(v) {
                    s.direction = dir;
                }
            }
            "curve_family" => s.family = parse_curve_family(v, s.family),
            _ => {}
        },
        PassKind::Waves(w) => match field {
            "wave_pattern" => {
                w.pattern = match v {
                    "Interference" => WavePattern::Interference,
                    _ => WavePattern::Waves,
                };
            }
            "curve_family" => w.family = parse_curve_family(v, w.family),
            _ => {}
        },
        PassKind::Mesh(m) if field == "mesh_coloring" => {
            m.coloring = match v {
                "Height" => MeshColor::Height,
                "Depth" => MeshColor::Depth,
                "Objects" => MeshColor::Objects,
                _ => MeshColor::Orientation,
            };
        }
        PassKind::ToneHatch(t) => match field {
            "tone_mode" => {
                t.mode = if v == "Form" {
                    HatchMode::Form
                } else {
                    HatchMode::Parallel
                };
            }
            "tone_axis" => {
                if let Some(dir) = axis_dir(v) {
                    t.direction = dir;
                }
            }
            _ => {}
        },
        PassKind::Reading(p) => match &mut p.effect {
            ReadingEffect::PrincipalFlow { minimum, .. } if field == "flow_dir" => {
                *minimum = v == "Min";
            }
            ReadingEffect::Section { direction, .. } if field == "sect_axis" => {
                if let Some(dir) = axis_dir(v) {
                    *direction = dir;
                }
            }
            _ => {}
        },
        _ => {}
    }

    if let Some(map) = &mut pass.reading {
        match field {
            "map_measure" => {
                let next = parse_measure(v, map.measure);
                if next != map.measure {
                    map.measure = next;
                    map.secondary = None;
                    map.range = None;
                    map.threshold = None;
                    map.equalize = false;
                    map.invert = false;
                    map.ramp = if map.measure == Measure::Objects {
                        map.encoding = Encoding::Bands;
                        Ramp::Categorical
                    } else if matches!(
                        map.measure,
                        Measure::MeanCurvature | Measure::GaussianCurvature
                    ) {
                        Ramp::Diverging
                    } else {
                        Ramp::Sequential
                    };
                    if map.ramp == Ramp::Diverging && map.pens.len() < 2 {
                        map.pens.push(pass.pen);
                    }
                }
            }
            "map_secondary" => {
                let next = parse_measure(v, Measure::Slope);
                map.secondary = Some(if next == Measure::Objects {
                    Measure::Slope
                } else {
                    next
                });
            }
            "map_encoding" => {
                let before = map.encoding;
                map.encoding = match v {
                    "Dither" => Encoding::Dither,
                    "Density" => Encoding::Density,
                    "Optical" => Encoding::Optical,
                    "Isolines" => Encoding::Isolines,
                    _ => Encoding::Bands,
                };
                if map.encoding == Encoding::Density {
                    map.ramp = Ramp::Sequential;
                    map.pens.truncate(1);
                } else if before == Encoding::Density && map.pens.len() < 2 {
                    map.pens.push(pass.pen);
                }
            }
            "map_ramp" => {
                map.ramp = if v == "Diverging" {
                    Ramp::Diverging
                } else {
                    Ramp::Sequential
                };
                if map.ramp == Ramp::Diverging && map.pens.len() < 2 {
                    map.pens.push(pass.pen);
                }
            }
            "map_optical_colors" => {
                map.optical.colors = match v {
                    "Gray" => ColorMap::Gray,
                    "CoolWarm" => ColorMap::CoolWarm,
                    _ => ColorMap::Thermal,
                };
            }
            _ => {}
        }
    }
}

struct LoadedVolume {
    model: Arc<Mesh>,
    planar_share: f64,
    report: MeshReport,
    bytes: Vec<u8>,
    primitive: Option<VolumePrimitive>,
    recipe: Option<LoadedRecipe>,
    replacing: Option<u64>,
}

#[derive(Clone)]
struct Entry {
    id: u64,
    pass: Pass,
}

struct VolumeDraft {
    paper: Paper,
    settings: Settings,
    passes: Vec<Pass>,
    pens: Vec<Pen>,
    drawing: Drawing,
    frame: Option<VolumeFrame>,
}

pub(crate) struct VolumeWorkshop {
    loading: Worker<LoadedVolume>,
    drawing: Worker<VolumeDraft>,
    engine: Arc<Mutex<Engine>>,
    ready: Option<(u64, VolumeDraft)>,
    model: Option<Arc<Mesh>>,
    planar_share: f64,
    primitive: Option<VolumePrimitive>,
    report: MeshReport,
    settings: Settings,
    paper: Paper,
    passes: Vec<Entry>,
    pens: Vec<Pen>,
    next_id: u64,
    replacing: Option<u64>,
    style_name: String,
    saved: Option<Vec<SavedStyle>>,
    thumbnails: styles::Thumbnails,
    thumb_mesh: Option<Arc<Mesh>>,
}

impl VolumeWorkshop {
    pub fn new() -> Self {
        Self {
            loading: Worker::new(),
            drawing: Worker::new(),
            engine: Default::default(),
            ready: None,
            model: None,
            planar_share: 1.0,
            primitive: None,
            report: Default::default(),
            settings: Default::default(),
            paper: Paper::default(),
            passes: vec![],
            pens: vec![],
            next_id: 1,
            replacing: None,
            style_name: String::new(),
            saved: None,
            thumbnails: Default::default(),
            thumb_mesh: None,
        }
    }

    pub fn reset(&mut self) {
        self.loading.cancel();
        self.drawing.cancel();
        self.model = None;
        self.planar_share = 1.0;
        self.passes.clear();
        self.style_name.clear();
        self.thumbnails = Default::default();
        self.ready = None;
        self.replacing = None;
        self.engine = Default::default();
    }

    fn invalidate(&mut self) {
        self.ready = None;
        self.drawing.cancel();
    }

    fn push(&mut self, pass: Pass) {
        self.passes.push(Entry {
            id: self.next_id,
            pass,
        });
        self.next_id += 1;
    }

    fn set_passes(&mut self, passes: Vec<Pass>) {
        self.passes.clear();
        for pass in passes {
            self.push(pass);
        }
    }

    fn catalog(&self) -> Vec<(usize, SavedStyle)> {
        styles::catalog(
            &self.settings,
            &self.pens,
            self.saved.as_deref().unwrap_or(&[]),
        )
    }

    fn controls(&self) -> Result<VolumeControls, EngineError> {
        let mesh = self
            .model
            .as_ref()
            .ok_or_else(|| operation("Abre un modelo para empezar."))?;
        let styles = self
            .catalog()
            .into_iter()
            .enumerate()
            .map(|(i, (group, style))| VolumeStyle {
                id: i as u32,
                name: style.name,
                category: styles::GROUPS[group].into(),
                saved: group == styles::GROUPS.len() - 1,
            })
            .collect();
        Ok(VolumeControls {
            name: mesh.name.clone(),
            primitive: self.primitive,
            report: VolumeMeshReport {
                vertices: mesh.vertices.len() as u64,
                faces: mesh.triangles.len() as u64,
                removed: self.report.removed as u64,
                boundary_edges: self.report.boundary_edges as u64,
                non_manifold_edges: self.report.non_manifold_edges as u64,
            },
            settings: VolumeSettings::read(&self.settings, &self.paper),
            passes: self
                .passes
                .iter()
                .map(|entry| pass_info(entry, &self.pens, self.planar_share))
                .collect(),
            inks: self
                .pens
                .iter()
                .map(|pen| InkInfo {
                    name: pen.name.clone(),
                    custom_name: pen.custom_name,
                    width_mm: pen.width_mm,
                    rgba: u32::from_le_bytes([pen.color[0], pen.color[1], pen.color[2], 255]),
                })
                .collect(),
            styles,
            style_name: self.style_name.clone(),
            replacing: self.replacing.is_some(),
        })
    }

    fn entry(&mut self, id: u64) -> Result<&mut Pass, EngineError> {
        self.passes
            .iter_mut()
            .find(|entry| entry.id == id)
            .map(|entry| &mut entry.pass)
            .ok_or_else(|| operation("La pasada ya no está disponible."))
    }
}

fn pass_kind(kind: &PassKind) -> &'static str {
    match kind {
        PassKind::Outline(_) => "Contorno",
        PassKind::Edges { .. } => "Aristas",
        PassKind::Sections(_) => "Secciones",
        PassKind::Field(_) => "Curvas de campo",
        PassKind::Waves(_) => "Ondas",
        PassKind::Mesh(_) => "Malla",
        PassKind::Hatch { .. } => "Trama",
        PassKind::Ground(_) => "Sombra arrojada",
        PassKind::ToneHatch(p) => match p.mode {
            HatchMode::Parallel => "Trama por niveles",
            HatchMode::Form => "Trama de forma",
        },
        PassKind::Reading(p) => volumetric_reading::name_key(&p.effect),
    }
}

fn pass_info(entry: &Entry, pens: &[Pen], planar_share: f64) -> VolumePass {
    let pass = &entry.pass;
    let is_voxels = matches!(
        pass.kind,
        PassKind::Reading(ReadingParams {
            effect: ReadingEffect::Voxels { .. },
            ..
        })
    );
    let families = match &pass.reading {
        Some(map) => map
            .pens
            .iter()
            .enumerate()
            .map(|(i, ink)| {
                let name = if is_voxels {
                    ["X", "Y", "Z"].get(i).unwrap_or(&"").to_string()
                } else {
                    String::new()
                };
                VolumeFamily {
                    index: i as u32,
                    name,
                    ink: *ink as u32,
                }
            })
            .collect(),
        None => vec![VolumeFamily {
            index: 0,
            name: "Tinta".into(),
            ink: pass.pen as u32,
        }],
    };
    let (reading_family_min, reading_family_max, ink_set_name) = match &pass.reading {
        Some(map) if !is_voxels => {
            let (min, single) = volumetric_reading::palette_requirements(&pass.kind, map);
            let set_name = InkSet::ALL
                .into_iter()
                .find(|s| s.matches(map, pens))
                .map(|s| s.name().to_string())
                .unwrap_or_else(|| "Personalizado".into());
            (min as u32, if single { 0 } else { 8 }, Some(set_name))
        }
        _ => (0, 0, None),
    };
    let echo_ink = (pass.reading.is_some()
        && pass.supports_echo()
        && pass.finish.echo_count > 0)
        .then_some(pass.pen as u32);
    VolumePass {
        id: entry.id,
        name: pass.name.clone(),
        kind: pass_kind(&pass.kind).into(),
        enabled: pass.enabled,
        visibility: match pass.visibility {
            Visibility::Visible => "visible",
            Visibility::All => "all",
            Visibility::Hidden => "hidden",
        }
        .into(),
        can_change_visibility: !matches!(pass.kind, PassKind::ToneHatch(_) | PassKind::Reading(_)),
        can_use_hidden: !matches!(
            pass.kind,
            PassKind::Hatch { .. } | PassKind::Ground(_) | PassKind::ToneHatch(_) | PassKind::Reading(_)
        ),
        has_reading_map: pass.reading.is_some(),
        can_toggle_reading: !matches!(pass.kind, PassKind::Reading(_)),
        can_gradient: !volumetric_reading::fixed(&pass.kind),
        is_voxels,
        reading_family_min,
        reading_family_max,
        ink_set_name,
        echo_ink,
        suitability_warning: suitability_warning(&pass.kind, planar_share),
        finish_active: pass.finish.post() || pass.finish.halo_mm > 0.0,
        families,
        controls: build_pass_controls(pass),
    }
}

const PASS_TYPES: [(&str, &str, RecipeKind, usize); 7] = [
    ("outline", "Contorno", RecipeKind::Atlas, 2),
    ("edges", "Aristas", RecipeKind::XRay, 2),
    ("sections", "Secciones", RecipeKind::Strata, 0),
    ("field", "Curvas de campo", RecipeKind::Atlas, 0),
    ("waves", "Ondas", RecipeKind::Hybrid, 0),
    ("mesh", "Malla", RecipeKind::TriMesh, 0),
    ("hatch", "Trama", RecipeKind::FlatShadow, 0),
];

fn new_pass(kind: &str, settings: &Settings) -> Result<Pass, EngineError> {
    let mut pass = match kind {
        "outline" => Pass::new(
            "Contorno",
            PassKind::Outline(OutlineParams::Surface {
                facets: settings.art.facets,
            }),
            0,
        ),
        "ground" => Pass::new(
            "Sombra arrojada",
            PassKind::Ground(settings.shadow.clone()),
            0,
        ),
        "tone" | "tone_parallel" => Pass::new(
            "Trama por niveles",
            PassKind::ToneHatch(ToneHatchParams {
                mode: HatchMode::Parallel,
                ..Default::default()
            }),
            0,
        ),
        "tone_form" => Pass::new(
            "Trama de forma",
            PassKind::ToneHatch(ToneHatchParams {
                mode: HatchMode::Form,
                ..Default::default()
            }),
            0,
        ),
        "reading" => {
            let mut pass = Pass::new(
                "Mapa de superficie",
                PassKind::Reading(ReadingParams::default()),
                0,
            );
            pass.reading = Some(ReadingMap {
                pens: vec![0, 0],
                ..Default::default()
            });
            pass
        }
        _ => {
            let (_, _, recipe, slot) = PASS_TYPES
                .iter()
                .find(|(id, ..)| *id == kind)
                .ok_or_else(|| operation("Tipo de pasada desconocido."))?;
            Settings {
                recipe: *recipe,
                ..settings.clone()
            }
            .passes()
            .into_iter()
            .nth(*slot)
            .ok_or_else(|| operation("Tipo de pasada desconocido."))?
        }
    };
    pass.name = pass_kind(&pass.kind).into();
    pass.pen = 0;
    pass.enabled = true;
    Ok(pass)
}

fn apply_light(pass: &mut Pass, settings: &Settings) {
    match &mut pass.kind {
        PassKind::Hatch {
            settings: light, ..
        }
        | PassKind::Ground(light)
        | PassKind::Outline(OutlineParams::Shadow(light)) => {
            light.azimuth = settings.shadow.azimuth;
            light.elevation = settings.shadow.elevation;
        }
        _ => {}
    }
}

fn apply_pen_list(palette: &mut Vec<Pen>, wanted: Vec<Pen>) -> Vec<usize> {
    wanted
        .into_iter()
        .map(|pen| {
            if let Some(i) = palette
                .iter()
                .position(|p| p.color == pen.color && p.width_mm == pen.width_mm)
            {
                i
            } else {
                let i = palette.len();
                palette.push(pen);
                i
            }
        })
        .collect()
}

/// VMES v1 reserva la cabecera de 20 bytes (incluye el radio de órbita). Tras ella, posiciones float3
/// normalizadas, índices uint3 y un rol uint por triángulo, todos little endian.
/// Metal obtiene la normal plana de las derivadas de la posición interpolada.
fn mesh_bytes(mesh: &Mesh, settings: &Settings, ticket: &Ticket) -> Result<Vec<u8>, String> {
    let display = mesh.transformed(settings.model_scale, settings.model_rotation);
    ticket.check()?;
    let mut bytes =
        Vec::with_capacity(20 + display.vertices.len() * 12 + display.triangles.len() * 16);
    bytes.extend(b"VMES");
    bytes.extend(1u32.to_le_bytes());
    bytes.extend((display.vertices.len() as u32).to_le_bytes());
    bytes.extend((display.triangles.len() as u32).to_le_bytes());
    bytes.extend(0f32.to_le_bytes());
    let mut radius_sq = 0f64;
    for (i, position) in display.vertices.iter().enumerate() {
        if i % 4096 == 0 {
            ticket.check()?;
        }
        radius_sq = radius_sq.max(position.iter().map(|axis| axis * axis).sum());
        for axis in position {
            bytes.extend((*axis as f32).to_le_bytes());
        }
    }
    bytes[16..20].copy_from_slice(&(radius_sq.sqrt().max(0.01) as f32).to_le_bytes());
    for (i, triangle) in display.triangles.iter().enumerate() {
        if i % 4096 == 0 {
            ticket.check()?;
        }
        for index in triangle {
            bytes.extend((*index as u32).to_le_bytes());
        }
    }
    for (i, _) in display.triangles.iter().enumerate() {
        if i % 4096 == 0 {
            ticket.check()?;
        }
        bytes.extend((display.face_objects.get(i).copied().unwrap_or(0) as u32).to_le_bytes());
    }
    Ok(bytes)
}

type LoadedRecipe = (Settings, Paper, Vec<Pass>, Vec<Pen>);

fn load_source(
    input: VolumeInput,
    existing: Option<Recipe>,
    paper: Paper,
    mut pens: Vec<Pen>,
    ticket: &Ticket,
) -> Result<LoadedVolume, String> {
    let mut recipe: Option<LoadedRecipe> = None;
    let mut primitive = None;
    let mut replacing = None;
    let (mesh, report) = match input {
        VolumeInput::Primitive { primitive: item } => {
            primitive = Some(item);
            Primitive::from(item).mesh().validated()?
        }
        VolumeInput::File { path } => {
            load_mesh_cancellable(Path::new(&path), &|| ticket.cancelled())?
        }
        VolumeInput::Existing { group } => {
            replacing = Some(group);
            let existing = existing.ok_or("El objeto 3D ya no está en el documento.")?;
            recipe = Some((
                existing.settings,
                existing.paper,
                existing.passes,
                existing.inks,
            ));
            existing.mesh.validated()?
        }
        VolumeInput::Scene { source } => {
            let params: Params =
                serde_json::from_str(&source.parameters_json).map_err(|error| error.to_string())?;
            let generator =
                generate::find(&source.generator).ok_or("No se encuentra el generador")?;
            let (mesh, camera) = generator.volume(
                &params,
                &GenContext {
                    area: BBox {
                        min: p(source.min_x, source.min_y),
                        max: p(source.max_x, source.max_y),
                    },
                    seed: source.seed,
                    pen_mm: source.pen_mm,
                    detail: Detail::Final,
                },
            )?;
            ticket.check()?;
            let mut passes = vec![
                Pass::new(
                    "Contorno",
                    PassKind::Outline(OutlineParams::Surface { facets: 320 }),
                    0,
                ),
                Pass::new("Aristas", PassKind::Edges { angle: 25. }, 0),
            ];
            if !source.palette.is_empty() {
                let plan = generator.inks();
                let inks = plan.active(&InkChoice {
                    palette: source.palette,
                    count: source.ink_count as usize,
                });
                for (i, pass) in passes.iter_mut().enumerate() {
                    let ink = inks[i % inks.len()];
                    pass.pen = pens
                        .iter()
                        .position(|p| p.color == ink.color)
                        .unwrap_or_else(|| {
                            pens.push(Pen::new(ink.name, ink.color, ink.width_mm));
                            pens.len() - 1
                        });
                }
            }
            recipe = Some((
                Settings {
                    yaw: camera.yaw_deg,
                    elevation: camera.elev_deg.clamp(0.01, 89.99),
                    seed: source.seed,
                    ..Settings::default()
                },
                paper,
                passes,
                pens,
            ));
            mesh.validated()?
        }
    };
    let fallback = Settings::default();
    let settings = recipe.as_ref().map_or(&fallback, |(settings, ..)| settings);
    let planar_share = mesh.planar_share();
    let bytes = mesh_bytes(&mesh, settings, ticket)?;
    Ok(LoadedVolume {
        model: Arc::new(mesh),
        planar_share,
        report,
        bytes,
        primitive,
        recipe,
        replacing,
    })
}

fn finish_drawing(
    paper: &Paper,
    pens: &[Pen],
    drawing: &Drawing,
    mesh: Option<Vec<u8>>,
    ticket: &Ticket,
) -> Result<VolumeFrame, String> {
    let mut used = std::collections::BTreeSet::new();
    let mut strokes = 0usize;
    let mut length_mm = 0.;
    let mut plots: Vec<Vec<(usize, Vec<Polyline>)>> = Vec::new();
    for part in &drawing.parts {
        let mut plot = Vec::new();
        for (ink, paths) in part.inks() {
            ticket.check()?;
            if !paths.is_empty() {
                strokes += paths.len();
                length_mm += paths
                    .iter()
                    .map(|line| vectorio_core::geom::length(line))
                    .sum::<f64>();
                used.insert(ink);
                plot.push((ink, paths.to_vec()));
            }
        }
        plots.push(plot);
    }
    let canvas = canvas::encode_plots(
        paper,
        0,
        pens,
        plots
            .iter()
            .enumerate()
            .map(|(i, paths)| (i as u64 + 1, paths.as_slice())),
    );
    Ok(VolumeFrame {
        canvas,
        mesh,
        can_place: strokes > 0,
        strokes: strokes as u64,
        length_mm,
        used_inks: used.len() as u32,
        working_faces: drawing.mesh.triangles.len() as u64,
    })
}

#[uniffi::export]
impl VectorioEngine {
    pub fn volume_paper_presets(&self) -> Vec<VolumePaper> {
        Paper::presets().iter().map(VolumePaper::from).collect()
    }

    pub fn volume_pass_types(&self) -> Vec<WorkshopOption> {
        PASS_TYPES
            .iter()
            .map(|(id, label, ..)| (*id, *label))
            .chain([
                ("ground", "Sombra arrojada"),
                ("tone_parallel", "Trama por niveles"),
                ("tone_form", "Trama de forma"),
            ])
            .map(|(id, label)| opt(id, label))
            .collect()
    }

    pub fn volume_reading_styles(&self) -> Vec<WorkshopOption> {
        ReadingStyle::ALL
            .into_iter()
            .map(|style| opt(&format!("{style:?}"), style.name()))
            .collect()
    }

    pub fn volume_ink_sets(&self) -> Vec<WorkshopOption> {
        InkSet::ALL
            .into_iter()
            .map(|set| opt(&format!("{set:?}"), set.name()))
            .collect()
    }

    pub fn load_volume(&self, input: VolumeInput) -> Result<u64, EngineError> {
        let mut state = self.state.lock().unwrap();
        let doc = &state.session.doc;
        let existing = match &input {
            VolumeInput::Existing { group } => Some(
                doc.volume_recipe(*group)
                    .ok_or_else(|| operation("El objeto 3D ya no está en el documento."))?,
            ),
            _ => None,
        };
        let paper = doc.paper.clone();
        let pens = doc.pens.clone();
        let volume = &mut state.workshops.volume;
        volume.invalidate();
        Ok(volume
            .loading
            .submit(move |ticket| load_source(input, existing, paper, pens, ticket)))
    }

    pub fn poll_volume_source(
        &self,
        request: u64,
    ) -> Result<Option<VolumeSourceFrame>, EngineError> {
        let mut state = self.state.lock().unwrap();
        let paper = state.session.doc.paper.clone();
        let pens = state.session.doc.pens.clone();
        let volume = &mut state.workshops.volume;
        if !volume.loading.is_current(request) {
            return Err(operation("Cálculo cancelado."));
        }
        let Some(loaded) = volume.loading.take(request) else {
            return Ok(None);
        };
        let loaded = loaded.map_err(operation)?;
        let initial = volume.model.is_none();
        volume.model = Some(loaded.model);
        volume.planar_share = loaded.planar_share;
        volume.primitive = loaded.primitive;
        volume.report = loaded.report;
        volume.replacing = loaded.replacing;
        if let Some((settings, paper, passes, pens)) = loaded.recipe {
            volume.settings = settings;
            volume.paper = paper;
            volume.pens = pens;
            volume.set_passes(passes);
            volume.style_name.clear();
        } else if initial {
            volume.settings = Settings::default();
            volume.paper = paper;
            volume.pens = pens;
            let mut passes = volume.settings.passes();
            for (i, pass) in passes.iter_mut().enumerate() {
                pass.pen = [0, 2, 1]
                    .get(i)
                    .copied()
                    .unwrap_or(0)
                    .min(volume.pens.len().saturating_sub(1));
            }
            volume.set_passes(passes);
            volume.style_name = "Curvas de nivel".into();
        }
        volume.saved.get_or_insert_with(styles::load);
        Ok(Some(VolumeSourceFrame {
            controls: volume.controls()?,
            mesh: loaded.bytes,
        }))
    }

    pub fn edit_volume(&self, edit: VolumeEdit) -> Result<VolumeControls, EngineError> {
        let mut state = self.state.lock().unwrap();
        let volume = &mut state.workshops.volume;
        match edit {
            VolumeEdit::Style { style } => {
                let (_, style) = volume
                    .catalog()
                    .into_iter()
                    .nth(style as usize)
                    .ok_or_else(|| operation("No se encuentra el estilo."))?;
                let passes = styles::remap_passes(&style, &mut volume.pens);
                volume.set_passes(passes);
                volume.style_name = style.name;
            }
            VolumeEdit::SaveStyle { name } => {
                let name = name.trim();
                if name.is_empty() || name.len() > 200 {
                    return Err(operation("Escribe un nombre de estilo válido."));
                }
                let mut saved = styles::load();
                styles::upsert(
                    &mut saved,
                    SavedStyle {
                        name: name.into(),
                        passes: volume
                            .passes
                            .iter()
                            .map(|entry| entry.pass.clone())
                            .collect(),
                        inks: volume.pens.clone(),
                    },
                );
                styles::save(&saved).map_err(operation)?;
                volume.saved = Some(saved);
                volume.thumbnails = Default::default();
                volume.style_name = name.into();
            }
            VolumeEdit::DeleteStyle { style } => {
                let (group, style) = volume
                    .catalog()
                    .into_iter()
                    .nth(style as usize)
                    .ok_or_else(|| operation("No se encuentra el estilo."))?;
                if group == styles::GROUPS.len() - 1 {
                    let mut saved = styles::load();
                    saved.retain(|candidate| candidate.name != style.name);
                    if volume.style_name == style.name {
                        volume.style_name.clear();
                    }
                    styles::save(&saved).map_err(operation)?;
                    volume.saved = Some(saved);
                    volume.thumbnails = Default::default();
                }
            }
            VolumeEdit::Add { kind } => volume.push(new_pass(&kind, &volume.settings)?),
            VolumeEdit::AddReadingStyle { style } => {
                let reading = ReadingStyle::ALL
                    .into_iter()
                    .find(|s| format!("{s:?}") == style)
                    .ok_or_else(|| operation("Tipo de mapa de lectura desconocido."))?;
                let mut pass = reading.passes(&volume.settings).remove(0);
                if let Some(map) = &mut pass.reading {
                    let last = volume.pens.len().saturating_sub(1);
                    for pen in &mut map.pens {
                        *pen = (*pen).min(last);
                    }
                    styles::voxel_default_inks(reading, &mut volume.pens, map);
                }
                volume.push(pass);
            }
            VolumeEdit::Duplicate { id } => {
                let pass = volume.entry(id)?.clone();
                volume.push(pass);
            }
            VolumeEdit::Remove { id } => volume.passes.retain(|entry| entry.id != id),
            VolumeEdit::Move { id, index } => {
                if let Some(from) = volume.passes.iter().position(|entry| entry.id == id) {
                    let entry = volume.passes.remove(from);
                    volume
                        .passes
                        .insert((index as usize).min(volume.passes.len()), entry);
                }
            }
            VolumeEdit::Rename { id, name } => {
                let name = name.trim();
                if !name.is_empty() && name.len() <= 4096 {
                    volume.entry(id)?.name = name.into();
                }
            }
            VolumeEdit::Enabled { id, enabled } => volume.entry(id)?.enabled = enabled,
            VolumeEdit::Ink { id, family, ink } => {
                if (ink as usize) >= volume.pens.len() {
                    return Err(operation("La tinta no está disponible."));
                }
                let pass = volume.entry(id)?;
                if let Some(map) = &mut pass.reading {
                    let selected = map
                        .pens
                        .get_mut(family as usize)
                        .ok_or_else(|| operation("La familia no está disponible."))?;
                    *selected = ink as usize;
                } else {
                    pass.pen = ink as usize;
                }
            }
            VolumeEdit::SetEchoInk { id, ink } => {
                if (ink as usize) >= volume.pens.len() {
                    return Err(operation("La tinta no está disponible."));
                }
                volume.entry(id)?.pen = ink as usize;
            }
            VolumeEdit::Visibility { id, mode } => {
                let pass = volume.entry(id)?;
                let mut candidate = pass.clone();
                candidate.visibility = match mode.as_str() {
                    "hidden" => Visibility::Hidden,
                    "all" => Visibility::All,
                    _ => Visibility::Visible,
                };
                candidate.validate().map_err(operation)?;
                *pass = candidate;
            }
            VolumeEdit::ToggleReadingMap { id, enabled } => {
                let pass = volume.entry(id)?;
                if !matches!(pass.kind, PassKind::Reading(_)) {
                    pass.reading = enabled.then(|| ReadingMap {
                        pens: vec![pass.pen, pass.pen],
                        ..Default::default()
                    });
                }
            }
            VolumeEdit::ApplyGradient { id, measure } => {
                let pen_count = volume.pens.len().max(1);
                let pass = volume.entry(id)?;
                if !volumetric_reading::fixed(&pass.kind) {
                    let m = parse_measure(&measure, Measure::Height);
                    let other = (pass.pen + 1) % pen_count;
                    pass.reading = Some(ReadingMap {
                        measure: m,
                        encoding: Encoding::Dither,
                        ramp: Ramp::Sequential,
                        pens: vec![pass.pen, other],
                        ..Default::default()
                    });
                }
            }
            VolumeEdit::SetFamilyCount { id, count } => {
                let pass = volume.entry(id)?;
                if let Some(map) = &mut pass.reading {
                    let (min, single) = volumetric_reading::palette_requirements(&pass.kind, map);
                    if !single {
                        let target = (count as usize).clamp(min, 8);
                        map.pens.resize_with(target, || pass.pen);
                    }
                }
            }
            VolumeEdit::ApplyInkSet { id, set } => {
                let idx = volume
                    .passes
                    .iter()
                    .position(|entry| entry.id == id)
                    .ok_or_else(|| operation("La pasada ya no está disponible."))?;
                let is_voxels = matches!(
                    volume.passes[idx].pass.kind,
                    PassKind::Reading(ReadingParams {
                        effect: ReadingEffect::Voxels { .. },
                        ..
                    })
                );
                if is_voxels {
                    let colors = match set.as_str() {
                        "voxel:coral" => [
                            ("Coral", [231, 142, 127]),
                            ("Magenta", [210, 45, 140]),
                            ("Cian", [0, 160, 200]),
                        ],
                        "voxel:solar" => [
                            ("Amarillo", [247, 200, 30]),
                            ("Rojo", [214, 48, 49]),
                            ("Naranja", [245, 124, 32]),
                        ],
                        _ => styles::VOXEL_CMY,
                    };
                    let mapped = styles::voxel_inks(&mut volume.pens, colors);
                    if let Some(map) = &mut volume.passes[idx].pass.reading {
                        map.pens = mapped;
                    }
                } else if let Some(ink_set) = InkSet::ALL.into_iter().find(|s| format!("{s:?}") == set) {
                    let single = volume.passes[idx]
                        .pass
                        .reading
                        .as_ref()
                        .is_some_and(|map| volumetric_reading::palette_requirements(&volume.passes[idx].pass.kind, map).1);
                    let wanted = if single {
                        ink_set.pens().into_iter().take(1).collect()
                    } else {
                        ink_set.pens()
                    };
                    let mapped = apply_pen_list(&mut volume.pens, wanted);
                    if let Some(map) = &mut volume.passes[idx].pass.reading {
                        map.pens = mapped;
                        map.bind_palette(&volume.pens);
                    }
                }
            }
            VolumeEdit::SetNumber { id, field, value } => {
                let pass = volume.entry(id)?;
                let mut candidate = pass.clone();
                apply_pass_number(&mut candidate, &field, value);
                candidate.validate().map_err(operation)?;
                *pass = candidate;
            }
            VolumeEdit::SetToggle { id, field, value } => {
                let pass = volume.entry(id)?;
                let mut candidate = pass.clone();
                apply_pass_toggle(&mut candidate, &field, value);
                candidate.validate().map_err(operation)?;
                *pass = candidate;
            }
            VolumeEdit::SetChoice { id, field, value } => {
                let pass = volume.entry(id)?;
                let mut candidate = pass.clone();
                apply_pass_choice(&mut candidate, &field, &value);
                candidate.validate().map_err(operation)?;
                *pass = candidate;
            }
        }
        volume.invalidate();
        volume.controls()
    }

    pub fn volume_thumbnails(&self) -> Result<Option<Vec<Vec<u8>>>, EngineError> {
        let mut state = self.state.lock().unwrap();
        let wake = state.workshops.wake.clone();
        let volume = &mut state.workshops.volume;
        let catalog: Vec<_> = volume
            .catalog()
            .into_iter()
            .map(|(_, style)| style)
            .collect();
        let paper = Paper {
            name: String::new(),
            width_mm: 100.,
            height_mm: 70.,
            margin_mm: 5.,
        };
        let mesh = volume
            .thumb_mesh
            .get_or_insert_with(|| Arc::new(Primitive::Torus.mesh()))
            .clone();
        volume
            .thumbnails
            .request(wake, mesh, &Settings::default(), &paper, &catalog);
        volume.thumbnails.poll();
        if volume.thumbnails.images.len() != catalog.len() {
            return Ok(None);
        }
        let thumbs = volume
            .thumbnails
            .images
            .iter()
            .map(|thumb| {
                let pens: Vec<_> = thumb
                    .parts
                    .iter()
                    .map(|(color, _)| Pen::automatic(*color, 0.35))
                    .collect();
                let paths: Vec<_> = thumb
                    .parts
                    .iter()
                    .enumerate()
                    .map(|(i, (_, paths))| (i, paths.clone()))
                    .collect();
                canvas::encode_plots(&thumb.paper, 0, &pens, [(1, paths.as_slice())])
            })
            .collect();
        Ok(Some(thumbs))
    }

    pub fn request_volume(&self, settings: VolumeSettings) -> Result<u64, EngineError> {
        let mut state = self.state.lock().unwrap();
        let volume = &mut state.workshops.volume;
        let model = volume
            .model
            .clone()
            .ok_or_else(|| operation("Abre un modelo para empezar."))?;
        let (settings, paper) = settings.apply(&volume.settings)?;
        let mesh_changed = volume.settings.model_scale != settings.model_scale
            || volume.settings.model_rotation != settings.model_rotation;
        if volume.settings.shadow.azimuth != settings.shadow.azimuth
            || volume.settings.shadow.elevation != settings.shadow.elevation
        {
            for entry in &mut volume.passes {
                apply_light(&mut entry.pass, &settings);
            }
        }
        volume.settings = settings.clone();
        volume.paper = paper.clone();
        let mut passes: Vec<_> = volume
            .passes
            .iter()
            .map(|entry| entry.pass.clone())
            .collect();
        let pens = volume.pens.clone();
        for pass in &mut passes {
            if let Some(map) = &mut pass.reading {
                map.bind_palette(&pens);
            }
        }
        let engine = volume.engine.clone();
        volume.ready = None;
        Ok(volume.drawing.submit(move |ticket| {
            let refreshed_mesh = if mesh_changed {
                Some(mesh_bytes(&model, &settings, ticket)?)
            } else {
                None
            };
            let mut draw = engine
                .lock()
                .unwrap_or_else(|error| error.into_inner())
                .draw_passes(model, &settings, &passes, &paper, &|| ticket.cancelled())?;
            ticket.check()?;
            let mut index = 0;
            draw.parts.retain(|_| {
                let keep = passes.get(index).is_some_and(|pass| pass.enabled);
                index += 1;
                keep
            });
            draw.parts
                .iter_mut()
                .zip(passes.iter().filter(|pass| pass.enabled))
                .for_each(|(part, pass)| part.recolor(pass, &pens));
            let frame = finish_drawing(&paper, &pens, &draw, refreshed_mesh, ticket)?;
            Ok(VolumeDraft {
                paper,
                settings,
                passes,
                pens,
                drawing: draw,
                frame: Some(frame),
            })
        }))
    }

    pub fn poll_volume(&self, request: u64) -> Result<Option<VolumeFrame>, EngineError> {
        let mut state = self.state.lock().unwrap();
        let volume = &mut state.workshops.volume;
        if !volume.drawing.is_current(request) {
            return Err(operation("Cálculo cancelado."));
        }
        let Some(result) = volume.drawing.take(request) else {
            return Ok(None);
        };
        let mut draft = result.map_err(operation)?;
        let frame = draft.frame.take();
        if frame.as_ref().is_some_and(|frame| frame.can_place) {
            volume.ready = Some((request, draft));
        }
        Ok(frame)
    }

    pub fn cancel_volume(&self, request: u64, loading: bool) {
        let mut state = self.state.lock().unwrap();
        let volume = &mut state.workshops.volume;
        if loading && volume.loading.is_current(request) {
            volume.loading.cancel();
        } else if !loading && volume.drawing.is_current(request) {
            volume.invalidate();
        }
    }

    pub fn place_volume(&self, request: u64) -> Result<(), EngineError> {
        let mut state = self.state.lock().unwrap();
        let volume = &state.workshops.volume;
        let (_, draft) = volume
            .ready
            .as_ref()
            .filter(|(id, _)| *id == request)
            .ok_or_else(|| operation("Espera al dibujo actualizado antes de colocarlo."))?;
        let mesh = volume.model.as_ref().unwrap();
        let mut doc = state.session.doc.clone();
        let mut recipe = Recipe::new((**mesh).clone(), draft.settings.clone());
        recipe.paper = draft.paper.clone();
        recipe.passes = draft.passes.clone();
        let style = SavedStyle {
            name: String::new(),
            passes: recipe.passes,
            inks: draft.pens.clone(),
        };
        recipe.passes = styles::remap_passes(&style, &mut doc.pens);
        recipe.inks = doc.pens.clone();
        doc.paper = draft.paper.clone();
        let mut drawing = draft.drawing.clone();
        drawing.recolor(
            &recipe
                .passes
                .iter()
                .filter(|p| p.enabled)
                .cloned()
                .collect::<Vec<_>>(),
            &doc.pens,
        );
        let object = VolumeObject {
            id: 0,
            name: mesh.name.clone(),
            recipe,
            bindings: vec![],
            placement: Default::default(),
        };
        let ids = doc
            .put_volume(object, &drawing, volume.replacing)
            .map_err(operation)?;
        state.session.doc = doc;
        state.session.choose_tool(Tool::Select);
        state.session.set_selection(ids);
        state.workshops.volume.reset();
        Ok(())
    }

    pub fn export_volume_svg(&self, request: u64, path: String) -> Result<(), EngineError> {
        let state = self.state.lock().unwrap();
        let (_, draft) = state
            .workshops
            .volume
            .ready
            .as_ref()
            .filter(|(id, _)| *id == request)
            .ok_or_else(|| operation("Espera al dibujo actualizado antes de exportar."))?;
        let doc = draft
            .drawing
            .document(draft.paper.clone(), draft.pens.clone(), []);
        drop(state);
        files::atomic_write(
            Path::new(&path),
            vectorio_core::svg_out::export(&doc, &doc.layers()).as_bytes(),
        )
        .map_err(operation)
    }

    pub fn export_volume_per_pen(&self, request: u64, dir: String) -> Result<String, EngineError> {
        let state = self.state.lock().unwrap();
        let (_, draft) = state
            .workshops
            .volume
            .ready
            .as_ref()
            .filter(|(id, _)| *id == request)
            .ok_or_else(|| operation("Espera al dibujo actualizado antes de exportar."))?;
        let doc = draft
            .drawing
            .document(draft.paper.clone(), draft.pens.clone(), []);
        drop(state);
        let layers = doc.layers();
        let files_out = vectorio_core::svg_out::export_per_pen(&doc, &layers);
        if files_out.is_empty() {
            return Err(EngineError::ExportUnavailable);
        }
        let target = Path::new(&dir);
        for (name, svg) in files_out {
            files::atomic_write(&target.join(name), svg.as_bytes()).map_err(operation)?;
        }
        Ok(dir)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    struct DummyObserver;
    impl crate::EngineObserver for DummyObserver {
        fn engine_did_change(&self) {}
    }

    #[test]
    fn exposes_full_volumetric_controls_and_reading_styles() {
        let engine = VectorioEngine::new(Arc::new(DummyObserver));
        assert_eq!(engine.volume_pass_types().len(), 10);
        assert_eq!(engine.volume_reading_styles().len(), ReadingStyle::ALL.len());
        assert_eq!(engine.volume_ink_sets().len(), InkSet::ALL.len());

        let req = engine
            .load_volume(VolumeInput::Primitive {
                primitive: VolumePrimitive::Torus,
            })
            .unwrap();
        let mut frame = None;
        for _ in 0..200 {
            if let Some(f) = engine.poll_volume_source(req).unwrap() {
                frame = Some(f);
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        let controls = frame.expect("loaded torus").controls;
        let first_id = controls.passes[0].id;
        assert!(controls.passes[0].controls.iter().any(|c| c.id == "mask_kind"));
        assert!(controls.passes[0].controls.iter().any(|c| c.id == "fin_jitter"));

        let controls = engine
            .edit_volume(VolumeEdit::SetChoice {
                id: first_id,
                field: "mask_kind".into(),
                value: "Band".into(),
            })
            .unwrap();
        assert!(controls.passes[0].controls.iter().any(|c| c.id == "mask_min"));

        let controls = engine
            .edit_volume(VolumeEdit::Add {
                kind: "reading".into(),
            })
            .unwrap();
        let reading = controls.passes.last().unwrap();
        assert!(reading.has_reading_map);
        assert!(reading.controls.iter().any(|c| c.id == "map_measure"));
        assert!(reading.controls.iter().any(|c| c.id == "map_encoding"));
        assert!(reading.controls.iter().any(|c| c.id == "map_equalize"));

        let first_reading = engine.volume_reading_styles()[0].id.clone();
        let controls = engine
            .edit_volume(VolumeEdit::AddReadingStyle {
                style: first_reading,
            })
            .unwrap();
        assert!(controls.passes.last().unwrap().has_reading_map);
    }
}
