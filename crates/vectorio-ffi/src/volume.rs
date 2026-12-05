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
    volumetric_reading,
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

#[derive(Clone, uniffi::Record)]
pub struct VolumeNumber {
    pub id: String,
    pub label: String,
    pub value: f64,
    pub min: f64,
    pub max: f64,
    pub step: f64,
    pub unit: String,
}

#[derive(Clone, uniffi::Record)]
pub struct VolumeFamily {
    pub index: u32,
    pub name: String,
    pub ink: u32,
}

#[derive(Clone, Copy, uniffi::Enum)]
pub enum VolumeCurveFamily {
    Primary,
    Secondary,
    All,
}

impl From<CurveFamily> for VolumeCurveFamily {
    fn from(family: CurveFamily) -> Self {
        match family {
            CurveFamily::Primary => Self::Primary,
            CurveFamily::Secondary => Self::Secondary,
            CurveFamily::All => Self::All,
        }
    }
}

impl From<VolumeCurveFamily> for CurveFamily {
    fn from(family: VolumeCurveFamily) -> Self {
        match family {
            VolumeCurveFamily::Primary => Self::Primary,
            VolumeCurveFamily::Secondary => Self::Secondary,
            VolumeCurveFamily::All => Self::All,
        }
    }
}

fn curve_family(kind: &mut PassKind) -> Option<&mut CurveFamily> {
    match kind {
        PassKind::Field(sections) | PassKind::Sections(sections) => Some(&mut sections.family),
        PassKind::Waves(waves) => Some(&mut waves.family),
        _ => None,
    }
}

#[derive(Clone, uniffi::Record)]
pub struct VolumePass {
    pub id: u64,
    pub name: String,
    pub kind: String,
    pub enabled: bool,
    pub visibility: String,
    pub can_change_visibility: bool,
    pub curve_family: Option<VolumeCurveFamily>,
    pub families: Vec<VolumeFamily>,
    pub fields: Vec<VolumeNumber>,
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
    Duplicate { id: u64 },
    Remove { id: u64 },
    Move { id: u64, index: u32 },
    Rename { id: u64, name: String },
    Enabled { id: u64, enabled: bool },
    Ink { id: u64, family: u32, ink: u32 },
    Visibility { id: u64, mode: String },
    CurveFamily { id: u64, family: VolumeCurveFamily },
    Number { id: u64, field: String, value: f64 },
}

struct LoadedVolume {
    model: Arc<Mesh>,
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
            passes: self.passes.iter().map(pass_info).collect(),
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
        PassKind::ToneHatch(_) => "Trama tonal",
        PassKind::Reading(p) => volumetric_reading::name_key(&p.effect),
    }
}

// La misma tabla describe y aplica las ediciones numéricas. Un identificador solo
// se acepta si pertenece al tipo actual de la pasada.
fn numbers(pass: &mut Pass, mut field: impl FnMut(&str, &str, &mut f64, [f64; 3], &str)) {
    fn integer(
        field: &mut impl FnMut(&str, &str, &mut f64, [f64; 3], &str),
        id: &str,
        label: &str,
        value: &mut usize,
        range: [f64; 3],
    ) {
        let mut number = *value as f64;
        field(id, label, &mut number, range, "");
        *value = number.round() as usize;
    }
    match &mut pass.kind {
        PassKind::Outline(OutlineParams::Surface { facets }) => {
            integer(&mut field, "facets", "Facetas", facets, [64., 20_000., 1.]);
        }
        PassKind::Edges { angle } => field("edge", "Ángulo de arista", angle, [0., 180., 1.], "°"),
        PassKind::Sections(s) | PassKind::Field(s) => {
            integer(&mut field, "cuts", "Cortes", &mut s.cuts, [2., 160., 1.]);
            field(
                "spacing",
                "Distancia entre cortes",
                &mut s.spacing,
                [0., 10., 0.01],
                "",
            );
            field(
                "shift",
                "Desplazamiento",
                &mut s.shift_mm,
                [-5., 5., 0.05],
                " mm",
            );
        }
        PassKind::Waves(s) => {
            integer(&mut field, "lines", "Líneas", &mut s.lines, [4., 160., 1.]);
            field(
                "deformation",
                "Deformación",
                &mut s.deformation,
                [0., 0.6, 0.01],
                "",
            );
            field(
                "frequency",
                "Frecuencia",
                &mut s.frequency,
                [0.5, 12., 0.1],
                "",
            );
        }
        PassKind::Mesh(s) => {
            integer(
                &mut field,
                "facets",
                "Facetas",
                &mut s.mesh_facets,
                [64., 20_000., 1.],
            );
        }
        PassKind::Outline(OutlineParams::Shadow(s))
        | PassKind::Hatch { settings: s, .. }
        | PassKind::Ground(s) => {
            field(
                "spacing",
                "Separación",
                &mut s.hatch_spacing_mm,
                [0.08, 2., 0.02],
                " mm",
            );
            field(
                "angle",
                "Ángulo de trama",
                &mut s.hatch_angle,
                [-180., 180., 1.],
                "°",
            );
        }
        PassKind::ToneHatch(t) => {
            integer(&mut field, "levels", "Niveles", &mut t.levels, [2., 4., 1.]);
            field(
                "spacing",
                "Separación",
                &mut t.spacing_mm,
                [0.08, 4., 0.02],
                " mm",
            );
        }
        PassKind::Reading(p) => {
            let maximum = if matches!(p.effect, ReadingEffect::Unfold { .. }) {
                512.
            } else {
                8000.
            };
            integer(
                &mut field,
                "facets",
                "Facetas",
                &mut p.facets,
                [64., maximum, 1.],
            );
        }
    }
    if let Some(map) = &mut pass.reading {
        integer(
            &mut field,
            "mapLevels",
            "Niveles",
            &mut map.levels,
            [2., 96., 1.],
        );
        field(
            "mapSpacing",
            "Separación",
            &mut map.spacing_mm,
            [0.1, 8., 0.05],
            " mm",
        );
        field(
            "mapAngle",
            "Ángulo de trama",
            &mut map.angle,
            [-180., 180., 1.],
            "°",
        );
    }
    if pass.visibility == Visibility::Hidden {
        field(
            "dash",
            "Longitud de guion",
            &mut pass.dash.dash_mm,
            [0.1, 50., 0.1],
            " mm",
        );
        field(
            "gap",
            "Hueco",
            &mut pass.dash.gap_mm,
            [0.1, 50., 0.1],
            " mm",
        );
    }
}

fn pass_info(entry: &Entry) -> VolumePass {
    let pass = &entry.pass;
    let families = match &pass.reading {
        Some(map) => map
            .pens
            .iter()
            .enumerate()
            .map(|(i, ink)| {
                let name = match &pass.kind {
                    PassKind::Reading(ReadingParams {
                        effect: ReadingEffect::Voxels { .. },
                        ..
                    }) => ["X", "Y", "Z"].get(i).unwrap_or(&"").to_string(),
                    _ => String::new(),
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
    let mut fields = vec![];
    numbers(
        &mut pass.clone(),
        |id, label, value, [min, max, step], unit| {
            fields.push(VolumeNumber {
                id: id.into(),
                label: label.into(),
                value: *value,
                min,
                max,
                step,
                unit: unit.into(),
            })
        },
    );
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
        can_change_visibility: !matches!(pass.kind, PassKind::Reading(_)),
        curve_family: curve_family(&mut pass.kind.clone()).map(|family| (*family).into()),
        families,
        fields,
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
        "reading" => {
            let pens = vec![0, 0];
            let mut pass = Pass::new(
                "Mapa de superficie",
                PassKind::Reading(ReadingParams::default()),
                0,
            );
            pass.reading = Some(ReadingMap {
                pens,
                ..Default::default()
            });
            pass
        }
        "tone" => Pass::new(
            "Trama tonal",
            PassKind::ToneHatch(ToneHatchParams::default()),
            0,
        ),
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
            // Los proyectos ya validan la receta. El informe se obtiene al importar o reabrir.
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
    let bytes = mesh_bytes(&mesh, settings, ticket)?;
    Ok(LoadedVolume {
        model: Arc::new(mesh),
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
                ("tone", "Trama tonal"),
                ("reading", "Mapa de superficie"),
            ])
            .map(|(id, label)| WorkshopOption {
                id: id.into(),
                label: label.into(),
            })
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
            VolumeEdit::CurveFamily { id, family } => {
                if let Some(value) = curve_family(&mut volume.entry(id)?.kind) {
                    *value = family.into();
                }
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
            VolumeEdit::Number { id, field, value } => {
                let pass = volume.entry(id)?;
                let mut candidate = pass.clone();
                numbers(&mut candidate, |key, _, current, [min, max, _], _| {
                    if key == field && value.is_finite() {
                        *current = value.clamp(min, max);
                    }
                });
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
            let mut draw = engine
                .lock()
                .unwrap_or_else(|error| error.into_inner())
                .draw_passes(model, &settings, &passes, &paper, &|| ticket.cancelled())?;
            ticket.check()?;
            // put_volume empareja exclusivamente pasadas activas con las partes.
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
            let frame = finish_drawing(&paper, &pens, &draw, ticket)?;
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
}
