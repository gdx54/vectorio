use std::{
    collections::HashMap,
    path::Path,
    sync::{Arc, Mutex},
};

use image::DynamicImage;
use vectorio_core::{
    mix::{self, MixPalette, Screen},
    p,
    paint::PaintPalette,
    photo::EncodedImage,
    sketch::SketchInks,
    stipple::DotShape as StippleDotShape,
    trace::{DotShape as TraceDotShape, Vibe},
    vectorize::{self, VecMode, VecParams, VecResult},
    ColorAdjust, Coverage, Document, FillStyle, Geometry, Item, Paper, Pen, Photo, Shared,
    TraceStyle, Traced,
};
use vectorio_engine::{
    photo_worker::{self, Look, PlotKey, Thumb, ThumbKey, ThumbWorker},
    session::Tool,
    Wake,
};

use crate::{
    canvas, operation,
    workshops::{printable_area, DraftResult, Ticket, Worker, WorkshopOption},
    EngineError, VectorioEngine,
};

const THUMB_PX: u32 = 320;

#[derive(Clone, uniffi::Record)]
pub struct PhotoStyleChoice {
    pub id: String,
    pub name: String,
    pub category: String,
    pub help: String,
}

#[derive(Clone, uniffi::Enum)]
pub enum PhotoControlKind {
    Number {
        value: f64,
        min: f64,
        max: f64,
        step: f64,
        unit: String,
        logarithmic: bool,
        percent: bool,
        zero_label: Option<String>,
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
pub struct PhotoControl {
    pub id: String,
    pub label: String,
    pub section: String,
    pub help: Option<String>,
    pub enabled: bool,
    pub kind: PhotoControlKind,
}

#[derive(Clone, uniffi::Record)]
pub struct PhotoAdjust {
    pub auto_levels: bool,
    pub brightness: f64,
    pub contrast: f64,
    pub midtones: f64,
    pub saturation: f64,
    pub hue: f64,
    pub warmth: f64,
    pub is_identity: bool,
}

#[derive(Clone, uniffi::Record)]
pub struct PhotoPassSummary {
    pub style_id: String,
    pub style_label: String,
    pub visible: bool,
}

#[derive(Clone, uniffi::Record)]
pub struct PhotoPenToggle {
    pub index: u32,
    pub name: String,
    pub rgba: u32,
    pub selected: bool,
}

#[derive(Clone, uniffi::Record)]
pub struct PhotoSnapshot {
    pub name: String,
    pub replacing: bool,
    pub size_percent: f64,
    pub selected_pass: u32,
    pub passes: Vec<PhotoPassSummary>,
    pub style_id: String,
    pub style_label: String,
    pub style_help: String,
    pub mix_help: Option<String>,
    pub adjust: PhotoAdjust,
    pub controls: Vec<PhotoControl>,
    pub my_pens: Vec<PhotoPenToggle>,
    pub topo_fit_note: Option<String>,
}

#[derive(Clone, uniffi::Enum)]
pub enum PhotoEdit {
    SelectStyle { style_id: String },
    SelectPass { index: u32 },
    AddPass,
    RemovePass { index: u32 },
    TogglePass { index: u32 },
    SetSize { percent: f64 },
    SetAdjust { adjust: PhotoAdjust },
    ApplyColorPreset { preset: String },
    SetNumber { id: String, value: f64 },
    SetToggle { id: String, value: bool },
    SetChoice { id: String, value: String },
    ToggleMyPen { index: u32 },
}

#[derive(Clone, uniffi::Record)]
pub struct PhotoInkPreview {
    pub name: String,
    pub rgba: u32,
    pub is_new: bool,
}

#[derive(uniffi::Record)]
pub struct PhotoPreview {
    pub drawing: DraftResult,
    pub histogram: Vec<f32>,
    pub rgba: Vec<u8>,
    pub width: u32,
    pub height: u32,
    pub x_mm: f64,
    pub y_mm: f64,
    pub width_mm: f64,
    pub height_mm: f64,
    pub inks: Vec<PhotoInkPreview>,
    pub inks_help: String,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum PhotoStyle {
    Mode(VecMode),
    Mix(Screen),
}

const STYLES: [(PhotoStyle, &str); 25] = [
    (PhotoStyle::Mode(VecMode::Colors), "Tramas de color"),
    (PhotoStyle::Mix(Screen::Hatch), "Tramas de color"),
    (PhotoStyle::Mix(Screen::Waves), "Tramas de color"),
    (PhotoStyle::Mix(Screen::Flow), "Tramas de color"),
    (PhotoStyle::Mix(Screen::Contour), "Tramas de color"),
    (PhotoStyle::Mix(Screen::Dots), "Tramas de color"),
    (PhotoStyle::Mix(Screen::Scribble), "Tramas de color"),
    (PhotoStyle::Mix(Screen::Spiral), "Patrones de color"),
    (PhotoStyle::Mix(Screen::Circles), "Patrones de color"),
    (PhotoStyle::Mix(Screen::Radial), "Patrones de color"),
    (PhotoStyle::Mix(Screen::Truchet), "Patrones de color"),
    (PhotoStyle::Mix(Screen::Hilbert), "Patrones de color"),
    (PhotoStyle::Mode(VecMode::Sketch), "Trazo"),
    (PhotoStyle::Mode(VecMode::Paint), "Trazo"),
    (PhotoStyle::Mode(VecMode::Portrait), "Trazo"),
    (PhotoStyle::Mode(VecMode::Stipple), "Trazo"),
    (PhotoStyle::Mode(VecMode::CrossHatch), "Trazo"),
    (PhotoStyle::Mode(VecMode::Burin), "Trazo"),
    (PhotoStyle::Mode(VecMode::Topography), "Trazo"),
    (PhotoStyle::Mode(VecMode::Engrave), "Trazo"),
    (PhotoStyle::Mode(VecMode::Ink), "Dibujo a tinta"),
    (PhotoStyle::Mode(VecMode::Lines), "Dibujo a tinta"),
    (PhotoStyle::Mode(VecMode::Silhouette), "Dibujo a tinta"),
    (PhotoStyle::Mode(VecMode::Continuous), "Un solo trazo"),
    (PhotoStyle::Mode(VecMode::Loops), "Un solo trazo"),
];

impl PhotoStyle {
    fn of(params: &VecParams, look: &Look) -> Self {
        match params.mode {
            VecMode::Mix => Self::Mix(look.screen.screen),
            mode => Self::Mode(mode),
        }
    }

    fn id(self) -> String {
        match self {
            Self::Mode(mode) => format!("Mode:{mode:?}"),
            Self::Mix(screen) => format!("Mix:{screen:?}"),
        }
    }

    fn parse(id: &str) -> Option<Self> {
        STYLES.iter().map(|(style, _)| *style).find(|style| style.id() == id)
    }

    fn label(self) -> &'static str {
        match self {
            Self::Mode(mode) => mode.label(),
            Self::Mix(screen) => screen.label(),
        }
    }

    fn help(self) -> &'static str {
        match self {
            Self::Mode(mode) => mode.help(),
            Self::Mix(screen) => screen.help(),
        }
    }

    fn apply(self, params: &mut VecParams, look: &mut Look) {
        match self {
            Self::Mode(mode) => params.mode = mode,
            Self::Mix(screen) => {
                params.mode = VecMode::Mix;
                look.screen.screen = screen;
                look.screen.trace.style = screen;
            }
        }
    }
}

#[derive(Clone)]
struct Pass {
    params: VecParams,
    look: Look,
    visible: bool,
}

impl Default for Pass {
    fn default() -> Self {
        Self {
            params: VecParams::default(),
            look: Look::default(),
            visible: true,
        }
    }
}

fn options<T: Copy + std::fmt::Debug>(
    values: &[T],
    label: impl Fn(T) -> &'static str,
) -> Vec<WorkshopOption> {
    values
        .iter()
        .map(|&value| WorkshopOption {
            id: format!("{value:?}"),
            label: label(value).into(),
        })
        .collect()
}

fn select<T: Copy + std::fmt::Debug>(values: &[T], id: &str, fallback: T) -> T {
    values
        .iter()
        .copied()
        .find(|value| format!("{value:?}") == id)
        .unwrap_or(fallback)
}

fn clamp(value: f64, min: f64, max: f64, fallback: f64) -> f64 {
    if value.is_finite() {
        value.clamp(min, max)
    } else {
        fallback
    }
}

fn rgba_u32(c: [u8; 3]) -> u32 {
    u32::from_le_bytes([c[0], c[1], c[2], 255])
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
) -> PhotoControl {
    PhotoControl {
        id: id.into(),
        label: label.into(),
        section: section.into(),
        help: help.map(str::to_owned),
        enabled: true,
        kind: PhotoControlKind::Number {
            value,
            min,
            max,
            step,
            unit: unit.into(),
            logarithmic: false,
            percent: false,
            zero_label: None,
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
) -> PhotoControl {
    let mut c = num(id, label, section, value, min, max, step, unit, help);
    if let PhotoControlKind::Number { logarithmic, .. } = &mut c.kind {
        *logarithmic = true;
    }
    c
}

#[allow(clippy::too_many_arguments)]
fn pct_num(
    id: &str,
    label: &str,
    section: &str,
    value: f64,
    min: f64,
    max: f64,
    step: f64,
    help: Option<&str>,
) -> PhotoControl {
    let mut c = num(id, label, section, value, min, max, step, " %", help);
    if let PhotoControlKind::Number { percent, .. } = &mut c.kind {
        *percent = true;
    }
    c
}

fn toggle(id: &str, label: &str, section: &str, value: bool, help: Option<&str>) -> PhotoControl {
    PhotoControl {
        id: id.into(),
        label: label.into(),
        section: section.into(),
        help: help.map(str::to_owned),
        enabled: true,
        kind: PhotoControlKind::Toggle { value },
    }
}

fn choice(
    id: &str,
    label: &str,
    section: &str,
    value: String,
    options: Vec<WorkshopOption>,
    help: Option<&str>,
) -> PhotoControl {
    PhotoControl {
        id: id.into(),
        label: label.into(),
        section: section.into(),
        help: help.map(str::to_owned),
        enabled: true,
        kind: PhotoControlKind::Choice { value, options },
    }
}

fn ensure_my_pens(params: &mut VecParams, pens: &[Pen]) {
    if !params.mix_pens.is_empty() {
        return;
    }
    let light = |c: [u8; 3]| {
        0.2126 * f32::from(c[0]) + 0.7152 * f32::from(c[1]) + 0.0722 * f32::from(c[2]) > 235.0
    };
    params.mix_pens = pens
        .iter()
        .map(|p| p.color)
        .filter(|c| !light(*c))
        .collect();
    if params.mix_pens.is_empty() {
        params.mix_pens = pens.iter().map(|p| p.color).collect();
    }
}

fn uses_my_pens(params: &VecParams) -> bool {
    (params.mode == VecMode::Mix && params.mix_palette == MixPalette::Mine)
        || (params.mode == VecMode::Portrait
            && params.portrait.color
            && params.portrait.palette == MixPalette::Mine)
        || (params.mode == VecMode::Paint && params.paint.palette == PaintPalette::Mine)
}

fn adjust_snapshot(a: &ColorAdjust) -> PhotoAdjust {
    PhotoAdjust {
        auto_levels: a.auto_levels,
        brightness: a.brightness.into(),
        contrast: a.contrast.into(),
        midtones: a.midtones.into(),
        saturation: a.saturation.into(),
        hue: a.hue_deg.into(),
        warmth: a.warmth.into(),
        is_identity: a.is_identity(),
    }
}

fn build_controls(pass: &Pass) -> Vec<PhotoControl> {
    let p = &pass.params;
    let l = &pass.look;
    let mut out = Vec::new();
    match p.mode {
        VecMode::Colors => {
            out.push(num("colors", "Colores", "style", p.colors as f64, 2.0, 12.0, 1.0, "", None));
            out.push(log_num("min_size", "Manchas mín.", "style", p.min_size, 0.0, 200.0, 1.0, "", None));
            out.push(toggle("skip_paper", "Omitir el color del papel", "style", p.skip_paper, None));
        }
        VecMode::Mix => {
            out.push(choice(
                "mix_palette",
                "Rotuladores",
                "style",
                format!("{:?}", p.mix_palette),
                options(&MixPalette::ALL, MixPalette::label),
                None,
            ));
            if p.mix_palette == MixPalette::Photo {
                out.push(num("colors", "Colores", "style", p.colors as f64, 2.0, 8.0, 1.0, "", None));
            }
        }
        VecMode::Lines | VecMode::Silhouette => {
            let auto = p.threshold < 0;
            out.push(toggle("threshold_auto", "Umbral automático", "style", auto, None));
            if !auto {
                out.push(num("threshold", "Umbral", "style", f64::from(p.threshold), 0.0, 255.0, 1.0, "", None));
            }
            out.push(log_num("min_size", "Manchas mín.", "style", p.min_size, 0.0, 200.0, 1.0, "", None));
            out.push(toggle("invert", "Invertir (trazo claro sobre oscuro)", "style", p.invert, None));
        }
        VecMode::Engrave => {
            out.push(num("engrave_rows", "Líneas", "style", f64::from(p.engrave_rows), 20.0, 300.0, 1.0, "", None));
            out.push(num("engrave_amp", "Intensidad", "style", p.engrave_amp, 0.1, 2.0, 0.05, "", None));
            out.push(toggle("invert", "Invertir", "style", p.invert, None));
        }
        VecMode::Portrait => {
            let pr = &p.portrait;
            out.push(toggle("portrait_color", "Varias tintas", "style", pr.color, None));
            if pr.color {
                out.push(choice(
                    "portrait_palette",
                    "Rotuladores",
                    "style",
                    format!("{:?}", pr.palette),
                    options(&MixPalette::ALL, MixPalette::label),
                    None,
                ));
                if pr.palette == MixPalette::Photo {
                    out.push(num("colors", "Colores", "style", p.colors as f64, 2.0, 8.0, 1.0, "", None));
                }
            }
            out.push(num("portrait_density", "Densidad", "style", f64::from(pr.density), 40.0, 500.0, 1.0, "", None));
            out.push(num(
                "portrait_field_smooth",
                "Fluidez",
                "style",
                pr.field_smooth,
                0.5,
                16.0,
                0.1,
                "",
                Some("Suaviza el campo de direcciones: valores altos crean curvas más amplias."),
            ));
            out.push(num("portrait_follow", "Seguir formas", "style", pr.follow, 0.0, 1.0, 0.02, "", None));
            out.push(num(
                "portrait_angle_deg",
                "Ángulo base",
                "style",
                pr.angle_deg,
                0.0,
                180.0,
                1.0,
                "°",
                Some("Dirección del rayado donde la imagen no tiene una estructura clara."),
            ));
            out.push(num("portrait_passes", "Pasadas", "style", pr.passes as f64, 1.0, 4.0, 1.0, "", None));
            out.push(toggle("portrait_cross", "Cruzar las sombras", "style", pr.cross, None));
            out.push(num(
                "portrait_length_pct",
                "Largo máx.",
                "style",
                pr.length_pct,
                2.0,
                100.0,
                1.0,
                " %",
                Some("Longitud máxima de cada trazo respecto al lado mayor de la foto."),
            ));
            out.push(num(
                "portrait_tone",
                "Luces",
                "style",
                pr.tone,
                0.4,
                2.5,
                0.05,
                "",
                Some("Valores altos reservan más papel blanco en las zonas claras."),
            ));
            out.push(num(
                "portrait_pen_width_mm",
                "Grosor punta",
                "style",
                pr.pen_width_mm,
                0.1,
                1.2,
                0.05,
                " mm",
                Some("Grosor de los rotuladores nuevos"),
            ));
        }
        VecMode::Ink => {
            let ink = &p.ink;
            out.push(log_num(
                "ink_scale",
                "Escala",
                "style",
                ink.scale,
                0.5,
                5.0,
                0.05,
                "",
                Some("Valores altos ignoran el detalle fino y dejan solo las formas grandes."),
            ));
            out.push(num(
                "ink_sensitivity",
                "Sensibilidad",
                "style",
                ink.sensitivity,
                0.0,
                1.0,
                0.02,
                "",
                Some("Valores altos encuentran también los bordes suaves."),
            ));
            out.push(num(
                "ink_continuity",
                "Continuidad",
                "style",
                ink.continuity,
                0.0,
                12.0,
                0.2,
                "",
                Some("Sigue cada borde a lo largo de la forma: une los trazos y alisa su recorrido."),
            ));
            out.push(num(
                "ink_min_length",
                "Largo mín.",
                "style",
                ink.min_length,
                0.0,
                60.0,
                1.0,
                "",
                Some("Descarta los trazos más cortos."),
            ));
            out.push(num(
                "ink_shadow_levels",
                "Sombras",
                "style",
                ink.shadow_levels as f64,
                0.0,
                4.0,
                1.0,
                "",
                Some("Añade el contorno de las zonas de sombra, en tantos niveles de luz como indiques."),
            ));
        }
        VecMode::Stipple => {
            let st = &p.stipple;
            out.push(log_num("stipple_dots", "Puntos", "style", f64::from(st.dots), 500.0, 40_000.0, 100.0, "", None));
            out.push(num(
                "stipple_gamma",
                "Luces",
                "style",
                st.gamma,
                0.5,
                3.0,
                0.05,
                "",
                Some("Valores altos reservan más papel blanco en las zonas claras."),
            ));
            out.push(num(
                "stipple_edges",
                "Bordes",
                "style",
                st.edges,
                0.0,
                1.0,
                0.02,
                "",
                Some("Junta más puntos en los bordes y el detalle de la foto."),
            ));
            out.push(num(
                "stipple_relax",
                "Reparto",
                "style",
                st.relax as f64,
                0.0,
                30.0,
                1.0,
                "",
                Some("Pasadas para repartir los puntos: más pasadas, reparto más regular."),
            ));
            out.push(choice(
                "stipple_shape",
                "Forma",
                "style",
                format!("{:?}", st.shape),
                vec![
                    WorkshopOption { id: "Point".into(), label: "Punto".into() },
                    WorkshopOption { id: "Circle".into(), label: "Círculo".into() },
                ],
                None,
            ));
        }
        VecMode::CrossHatch => {
            let h = &p.hatch;
            out.push(log_num("hatch_spacing", "Separación", "style", h.spacing, 2.0, 20.0, 0.2, "", None));
            out.push(num(
                "hatch_layers",
                "Capas",
                "style",
                h.layers as f64,
                1.0,
                4.0,
                1.0,
                "",
                Some("Cuántas direcciones de rayas se cruzan en las zonas más oscuras."),
            ));
            out.push(num("hatch_angle", "Ángulo", "style", h.angle, 0.0, 180.0, 1.0, "°", None));
            out.push(num(
                "hatch_gamma",
                "Luces",
                "style",
                h.gamma,
                0.5,
                3.0,
                0.05,
                "",
                Some("Valores altos reservan más papel blanco en las zonas claras."),
            ));
            out.push(num(
                "hatch_tremble",
                "Temblor",
                "style",
                h.tremble,
                0.0,
                1.0,
                0.02,
                "",
                Some("Ondula un poco las rayas, como trazadas a mano."),
            ));
        }
        VecMode::Burin => {
            let b = &p.burin;
            out.push(log_num("burin_spacing", "Separación", "style", b.spacing, 2.0, 20.0, 0.2, "", None));
            out.push(num("burin_angle", "Ángulo", "style", b.angle, 0.0, 180.0, 1.0, "°", None));
            out.push(num(
                "burin_relief",
                "Relieve",
                "style",
                b.relief,
                0.0,
                3.0,
                0.05,
                "",
                Some("Cuánto se curvan las rayas siguiendo la luz de la foto."),
            ));
            out.push(num(
                "burin_swell",
                "Ensanche",
                "style",
                b.swell,
                0.0,
                1.0,
                0.02,
                "",
                Some("Ancho máximo del surco en las sombras."),
            ));
            out.push(num(
                "burin_strands",
                "Pasadas",
                "style",
                b.strands as f64,
                2.0,
                8.0,
                1.0,
                "",
                Some("Idas y vueltas de la punta donde el surco es más ancho."),
            ));
            out.push(num(
                "burin_gamma",
                "Luces",
                "style",
                b.gamma,
                0.5,
                3.0,
                0.05,
                "",
                Some("Valores altos reservan más papel blanco en las zonas claras."),
            ));
        }
        VecMode::Continuous => {
            let c = &p.continuous;
            out.push(log_num(
                "cont_points",
                "Paradas",
                "style",
                f64::from(c.points),
                500.0,
                30_000.0,
                100.0,
                "",
                Some("Puntos por los que pasa la línea: más paradas, más detalle y más tinta."),
            ));
            out.push(num(
                "cont_gamma",
                "Luces",
                "style",
                c.gamma,
                0.5,
                4.0,
                0.05,
                "",
                Some("Valores altos reservan más papel blanco en las zonas claras."),
            ));
            out.push(num(
                "cont_edges",
                "Bordes",
                "style",
                c.edges,
                0.0,
                1.0,
                0.02,
                "",
                Some("Junta más puntos en los bordes y el detalle de la foto."),
            ));
            out.push(num(
                "cont_curves",
                "Curvas",
                "style",
                c.curves as f64,
                0.0,
                3.0,
                1.0,
                "",
                Some("Redondea las esquinas de la línea."),
            ));
        }
        VecMode::Loops => {
            let lp = &p.loops;
            out.push(log_num(
                "loops_points",
                "Paradas",
                "style",
                f64::from(lp.points),
                300.0,
                20_000.0,
                100.0,
                "",
                Some("Puntos por los que pasa la línea: más paradas, más detalle y más tinta."),
            ));
            out.push(num(
                "loops_size",
                "Tamaño",
                "style",
                lp.size,
                0.2,
                1.5,
                0.02,
                "",
                Some("Tamaño de los bucles respecto a la distancia entre paradas."),
            ));
            out.push(num(
                "loops_gamma",
                "Luces",
                "style",
                lp.gamma,
                0.5,
                4.0,
                0.05,
                "",
                Some("Valores altos reservan más papel blanco en las zonas claras."),
            ));
            out.push(num(
                "loops_wander",
                "Variación",
                "style",
                lp.wander,
                0.0,
                1.0,
                0.02,
                "",
                Some("Cuánto cambia el tamaño de los bucles por el camino."),
            ));
        }
        VecMode::Sketch => {
            let sk = &p.sketch;
            out.push(choice(
                "sketch_inks",
                "Tintas",
                "style",
                format!("{:?}", sk.inks),
                vec![
                    WorkshopOption { id: "One".into(), label: "Una".into() },
                    WorkshopOption { id: "Two".into(), label: "Sanguina y carbón".into() },
                ],
                None,
            ));
            out.push(log_num(
                "sketch_density",
                "Finura",
                "style",
                f64::from(sk.density),
                120.0,
                900.0,
                10.0,
                "",
                Some("Anchos de punta que caben en el lado mayor: más finura, trazos más finos y apretados."),
            ));
            out.push(num(
                "sketch_tone",
                "Luces",
                "style",
                sk.tone,
                0.5,
                3.0,
                0.05,
                "",
                Some("Valores altos reservan más papel blanco en las zonas claras."),
            ));
            out.push(num(
                "sketch_paper",
                "Papel",
                "style",
                sk.paper,
                0.0,
                0.6,
                0.02,
                "",
                Some("Parte de los tonos claros que se queda sin dibujar."),
            ));
            out.push(num(
                "sketch_focus",
                "Foco",
                "style",
                sk.focus,
                0.0,
                1.0,
                0.02,
                "",
                Some("El centro de interés se lleva el tono y los bordes se disuelven en el papel."),
            ));
            out.push(num(
                "sketch_hand",
                "Soltura",
                "style",
                sk.hand,
                0.0,
                1.0,
                0.02,
                "",
                Some("Trazos en arco y contornos repasados, como una mano suelta."),
            ));
            out.push(num(
                "sketch_bundle",
                "Haces",
                "style",
                sk.bundle,
                0.0,
                1.0,
                0.02,
                "",
                Some("Agrupa las rayas en haces paralelos, como al sombrear a mano."),
            ));
            out.push(num(
                "sketch_contours",
                "Contornos",
                "style",
                sk.contours,
                0.0,
                1.0,
                0.02,
                "",
                Some("Líneas de encaje en los bordes; se pierden y reaparecen."),
            ));
            out.push(num("sketch_follow", "Seguir formas", "style", sk.follow, 0.0, 1.0, 0.02, "", None));
            out.push(num(
                "sketch_angle_deg",
                "Ángulo base",
                "style",
                sk.angle_deg,
                0.0,
                180.0,
                1.0,
                "°",
                Some("Dirección del rayado donde la imagen no tiene una estructura clara."),
            ));
            out.push(num(
                "sketch_cross",
                "Cruce",
                "style",
                sk.cross,
                0.0,
                1.0,
                0.02,
                "",
                Some("Cuánto se cruzan las rayas en las sombras profundas, como en un aguafuerte."),
            ));
            out.push(num(
                "sketch_length_pct",
                "Largo máx.",
                "style",
                sk.length_pct,
                2.0,
                30.0,
                0.5,
                " %",
                Some("Longitud máxima de cada trazo respecto al lado mayor de la foto."),
            ));
            out.push(log_num(
                "sketch_max_strokes",
                "Trazos máx.",
                "style",
                f64::from(sk.max_strokes),
                1000.0,
                60_000.0,
                500.0,
                "",
                None,
            ));
        }
        VecMode::Paint => {
            let pt = &p.paint;
            out.push(choice(
                "paint_palette",
                "Rotuladores",
                "style",
                format!("{:?}", pt.palette),
                options(&PaintPalette::ALL, PaintPalette::label),
                None,
            ));
            if pt.palette == PaintPalette::Photo {
                out.push(num("colors", "Colores", "style", p.colors as f64, 2.0, 12.0, 1.0, "", None));
            }
            out.push(log_num(
                "paint_density",
                "Finura",
                "style",
                f64::from(pt.density),
                120.0,
                900.0,
                10.0,
                "",
                Some("Anchos de punta que caben en el lado mayor: más finura, trazos más finos y apretados."),
            ));
            out.push(num(
                "paint_brush",
                "Toque",
                "style",
                pt.brush,
                1.0,
                6.0,
                0.1,
                "",
                Some("Ancho de cada toque, en anchos de punta."),
            ));
            out.push(num(
                "paint_dab",
                "Largo del toque",
                "style",
                pt.dab,
                2.0,
                24.0,
                0.5,
                "",
                Some("Valores bajos pintan casi puntos; altos, rayas cortas."),
            ));
            out.push(num(
                "paint_vibrance",
                "Viveza",
                "style",
                pt.vibrance,
                0.0,
                1.0,
                0.02,
                "",
                Some("Aviva los colores apagados de la foto."),
            ));
            out.push(num(
                "paint_broken",
                "Color roto",
                "style",
                pt.broken,
                0.0,
                1.0,
                0.02,
                "",
                Some("Alterna colores vecinos en una misma zona para que se mezclen en el ojo."),
            ));
            out.push(num(
                "paint_tone",
                "Luces",
                "style",
                pt.tone,
                0.5,
                3.0,
                0.05,
                "",
                Some("Valores altos reservan más papel blanco en las zonas claras."),
            ));
            out.push(num(
                "paint_paper",
                "Papel",
                "style",
                pt.paper,
                0.0,
                0.6,
                0.02,
                "",
                Some("Parte de los tonos claros que se queda sin dibujar."),
            ));
            out.push(num(
                "paint_focus",
                "Foco",
                "style",
                pt.focus,
                0.0,
                1.0,
                0.02,
                "",
                Some("El centro de interés se lleva el tono y los bordes se disuelven en el papel."),
            ));
            out.push(num("paint_follow", "Seguir formas", "style", pt.follow, 0.0, 1.0, 0.02, "", None));
            out.push(num(
                "paint_angle_deg",
                "Ángulo base",
                "style",
                pt.angle_deg,
                0.0,
                180.0,
                1.0,
                "°",
                Some("Dirección de los toques donde la imagen no tiene una estructura clara."),
            ));
            out.push(num(
                "paint_hand",
                "Soltura",
                "style",
                pt.hand,
                0.0,
                1.0,
                0.02,
                "",
                Some("Toques en arco, como una mano suelta."),
            ));
            out.push(num(
                "paint_accents",
                "Acentos",
                "style",
                pt.accents,
                0.0,
                1.0,
                0.02,
                "",
                Some("Toques oscuros que marcan los bordes más fuertes."),
            ));
            out.push(log_num(
                "paint_max_strokes",
                "Trazos máx.",
                "style",
                f64::from(pt.max_strokes),
                1000.0,
                60_000.0,
                500.0,
                "",
                None,
            ));
        }
        VecMode::Topography => {
            let tp = &p.topo;
            out.push(toggle(
                "topo_fit",
                "Ajustar a la punta y al tamaño",
                "style",
                tp.fit,
                Some("Calcula cuántas curvas caben para que en el negro se junten sin empastarse."),
            ));
            let mut fineness = log_num(
                "topo_fineness",
                "Finura",
                "style",
                f64::from(tp.fineness),
                60.0,
                2400.0,
                10.0,
                "",
                Some("Anchos de punta que caben en el lado mayor: más finura, trazos más finos y apretados."),
            );
            fineness.enabled = !tp.fit;
            out.push(fineness);
            out.push(pct_num(
                "topo_black",
                "Tinta máx.",
                "style",
                tp.black,
                0.3,
                0.95,
                0.01,
                Some("Parte del papel que cubren las curvas en las sombras: por debajo del 100 % no se empastan."),
            ));
            out.push(num(
                "topo_gap",
                "Separación",
                "style",
                tp.gap,
                2.0,
                30.0,
                0.5,
                "",
                Some("Distancia máxima entre curvas en el blanco, en anchos de punta."),
            ));
            out.push(num(
                "topo_tone",
                "Luces",
                "style",
                tp.tone,
                0.3,
                3.0,
                0.05,
                "",
                Some("Valores altos reservan más papel blanco en las zonas claras."),
            ));
            out.push(num("topo_seed_x", "Origen X", "style", tp.seed[0], 0.0, 1.0, 0.01, "", None));
            out.push(num("topo_seed_y", "Origen Y", "style", tp.seed[1], 0.0, 1.0, 0.01, "", None));
            out.push(toggle(
                "topo_shard",
                "Esquirla",
                "style",
                tp.shard,
                Some("Un fragmento donde las curvas se multiplican y se trazan con una punta más fina."),
            ));
            if tp.shard {
                out.push(num("topo_shard_x", "Centro esquirla X", "style", tp.shard_center[0], 0.0, 1.0, 0.01, "", None));
                out.push(num("topo_shard_y", "Centro esquirla Y", "style", tp.shard_center[1], 0.0, 1.0, 0.01, "", None));
                out.push(num("topo_shard_size", "Tamaño", "style", tp.shard_size, 0.1, 1.2, 0.02, "", None));
                out.push(num("topo_shard_angle", "Giro", "style", tp.shard_angle_deg, -90.0, 90.0, 1.0, "°", None));
                out.push(num(
                    "topo_shard_fine",
                    "Más fina",
                    "style",
                    f64::from(tp.shard_fine),
                    2.0,
                    5.0,
                    1.0,
                    "×",
                    Some("Cuántas veces más curvas, y más fina la punta, dentro de la esquirla."),
                ));
            }
            out.push(toggle("topo_skip_transparent", "Omitir zonas transparentes", "style", tp.skip_transparent, None));
            out.push(num(
                "topo_pen_width_mm",
                "Grosor punta",
                "style",
                tp.pen_width_mm,
                0.05,
                1.5,
                0.05,
                " mm",
                Some("Grosor de los rotuladores nuevos"),
            ));
        }
    }

    match p.mode {
        VecMode::Colors | VecMode::Silhouette => {
            let fills: Vec<WorkshopOption> = FillStyle::ALL
                .into_iter()
                .filter(|s| *s != FillStyle::Trace)
                .map(|s| WorkshopOption {
                    id: format!("{s:?}"),
                    label: s.label().into(),
                })
                .collect();
            out.push(choice("fill", "Relleno", "fill", format!("{:?}", l.fill), fills, None));
            if !matches!(l.fill, FillStyle::None | FillStyle::Solid) {
                out.push(log_num("fill_spacing", "Separación", "fill", l.spacing, 0.4, 6.0, 0.05, " mm", None));
            }
            if matches!(
                l.fill,
                FillStyle::Hatch | FillStyle::Cross | FillStyle::Zigzag | FillStyle::Solid | FillStyle::Wave
            ) {
                out.push(num("fill_angle", "Ángulo", "fill", l.angle, 0.0, 180.0, 1.0, "°", None));
                out.push(toggle(
                    "fill_vary_angle",
                    "Un ángulo distinto para cada color",
                    "fill",
                    l.vary_angle,
                    None,
                ));
            }
            if l.fill != FillStyle::None {
                out.push(toggle("fill_outline", "Dibujar también el contorno", "fill", l.outline, None));
            }
        }
        VecMode::Mix => {
            let sc = &l.screen;
            let t = &sc.trace;
            let st = sc.screen;
            out.push(log_num("screen_spacing", "Separación", "screen", sc.spacing_mm, 0.3, 6.0, 0.05, " mm", None));
            if st.uses_angle() {
                let help = if st == TraceStyle::Flow {
                    "Dirección de las líneas en las zonas lisas, lejos de los bordes del color."
                } else {
                    "Dirección de las líneas."
                };
                out.push(num("screen_angle", "Ángulo", "screen", sc.angle_deg, 0.0, 180.0, 1.0, "°", Some(help)));
            }
            if st.uses_passes() {
                out.push(num(
                    "screen_passes",
                    "Pasadas",
                    "screen",
                    f64::from(t.passes),
                    1.0,
                    4.0,
                    1.0,
                    "",
                    Some("En los oscuros se añaden capas cruzadas, cada una girada 180° entre las pasadas. Con 1, una sola capa."),
                ));
            }
            if st == TraceStyle::Waves {
                out.push(log_num(
                    "screen_wave_mm",
                    "Onda",
                    "screen",
                    t.wave_mm,
                    0.3,
                    20.0,
                    0.1,
                    " mm",
                    Some("Distancia entre dos crestas en los claros; en los oscuros las ondas se aprietan."),
                ));
            }
            if st.uses_center() {
                out.push(pct_num(
                    "screen_center_x",
                    "Centro X",
                    "screen",
                    t.center[0],
                    -0.5,
                    1.5,
                    0.02,
                    Some("Posición horizontal del centro (0 % borde izquierdo, 100 % borde derecho)."),
                ));
                out.push(pct_num(
                    "screen_center_y",
                    "Centro Y",
                    "screen",
                    t.center[1],
                    -0.5,
                    1.5,
                    0.02,
                    Some("Posición vertical del centro (0 % arriba, 100 % abajo)."),
                ));
            }
            if st == TraceStyle::Dots {
                out.push(choice(
                    "screen_dot_shape",
                    "Forma",
                    "screen",
                    format!("{:?}", t.dot_shape),
                    options(&TraceDotShape::ALL, TraceDotShape::label),
                    None,
                ));
                let mut dot = num(
                    "screen_dot_mm",
                    "Tamaño",
                    "screen",
                    t.dot_mm,
                    0.0,
                    4.0,
                    0.1,
                    " mm",
                    Some("Tamaño de cada marca. En Auto, los círculos son del grueso del rotulador y las cruces y rayas, de casi una separación."),
                );
                if let PhotoControlKind::Number { zero_label, .. } = &mut dot.kind {
                    *zero_label = Some("Auto".into());
                }
                out.push(dot);
                if t.dot_shape != TraceDotShape::Circle {
                    out.push(num(
                        "screen_angle",
                        "Ángulo",
                        "screen",
                        sc.angle_deg,
                        0.0,
                        180.0,
                        1.0,
                        "°",
                        Some("Dirección de las rayas y las cruces."),
                    ));
                }
            }
            if st.uses_dashes() {
                out.push(log_num(
                    "screen_dash_mm",
                    "Largo",
                    "screen",
                    t.dash_mm,
                    0.5,
                    60.0,
                    0.2,
                    " mm",
                    Some("Largo de cada trazo en los tonos claros. En los oscuros los trazos se juntan en líneas."),
                ));
                out.push(pct_num(
                    "screen_dash_vary",
                    "Variación",
                    "screen",
                    t.dash_vary,
                    0.0,
                    1.0,
                    0.02,
                    Some("Que no todos los trazos midan lo mismo."),
                ));
            }
            let weight_help = if st != TraceStyle::Dots {
                "Repasa los trazos donde hay más color para que se vean más gruesos."
            } else {
                "Agranda los puntos donde hay más color."
            };
            out.push(pct_num("screen_weight", "Grosor", "screen", t.weight, 0.0, 1.0, 0.02, Some(weight_help)));
            out.push(num(
                "screen_pen_width_mm",
                "Grosor punta",
                "screen",
                sc.pen_width_mm,
                0.2,
                1.5,
                0.05,
                " mm",
                Some("Grosor de los rotuladores nuevos"),
            ));

            if st.uses_vibe() {
                out.push(choice(
                    "screen_vibe",
                    "Vibración",
                    "screen_vibe",
                    format!("{:?}", t.vibe),
                    options(&Vibe::ALL, Vibe::label),
                    None,
                ));
                if t.vibe != Vibe::None {
                    out.push(log_num(
                        "screen_vibe_mm",
                        "Amplitud",
                        "screen_vibe",
                        t.vibe_mm,
                        0.05,
                        4.0,
                        0.05,
                        " mm",
                        Some("Cuánto se aparta la línea a cada lado. Nunca se sale de su color."),
                    ));
                    out.push(log_num(
                        "screen_wave_mm",
                        "Onda",
                        "screen_vibe",
                        t.wave_mm,
                        0.3,
                        20.0,
                        0.1,
                        " mm",
                        Some("Distancia entre dos crestas de la vibración."),
                    ));
                    out.push(toggle(
                        "screen_vibe_by_tone",
                        "Más fuerte donde hay más color",
                        "screen_vibe",
                        t.vibe_by_tone,
                        Some("La vibración crece en los oscuros y se calma en los claros."),
                    ));
                }
            }

            out.push(pct_num(
                "screen_tone_floor",
                "Umbral",
                "screen_tone",
                t.tone_floor,
                0.0,
                0.9,
                0.02,
                Some("Por debajo de este tono no se dibuja nada: limpia los claros y deja solo lo importante."),
            ));
            out.push(num(
                "screen_tone_curve",
                "Curva",
                "screen_tone",
                t.tone_curve,
                -1.0,
                1.0,
                0.02,
                "",
                Some("Hacia la derecha, los medios tonos llevan más tinta; hacia la izquierda, menos (más contraste)."),
            ));

            if st != TraceStyle::Dots {
                let mut max_len = num(
                    "screen_max_len_mm",
                    "Máximo",
                    "screen_length",
                    t.max_len_mm,
                    0.0,
                    80.0,
                    0.5,
                    " mm",
                    Some("Ninguna línea mide más que esto: se parte en trozos y el rotulador se levanta entre ellos."),
                );
                if let PhotoControlKind::Number { zero_label, .. } = &mut max_len.kind {
                    *zero_label = Some("Sin límite".into());
                }
                out.push(max_len);
                if t.max_len_mm > 0.0 {
                    out.push(num(
                        "screen_gap_mm",
                        "Hueco",
                        "screen_length",
                        t.gap_mm,
                        0.0,
                        6.0,
                        0.1,
                        " mm",
                        Some("Espacio sin pintar entre los trozos de una línea."),
                    ));
                    if !st.uses_dashes() {
                        out.push(pct_num(
                            "screen_dash_vary",
                            "Variación",
                            "screen_length",
                            t.dash_vary,
                            0.0,
                            1.0,
                            0.02,
                            Some("Que no todos los trozos midan lo mismo."),
                        ));
                    }
                }
            }

            let angled = st.uses_angle_jitter()
                && !(st == TraceStyle::Dots && t.dot_shape == TraceDotShape::Circle);
            if st.uses_jitter() || angled {
                if st.uses_jitter() {
                    out.push(pct_num(
                        "screen_jitter",
                        "Desorden",
                        "screen_jitter",
                        t.jitter,
                        0.0,
                        1.0,
                        0.02,
                        Some("Rompe la regularidad del dibujo."),
                    ));
                }
                if angled {
                    out.push(num(
                        "screen_angle_jitter",
                        "Giro",
                        "screen_jitter",
                        t.angle_jitter_deg,
                        0.0,
                        45.0,
                        0.5,
                        "°",
                        Some("Cuánto se tuerce cada línea o marca de su ángulo, al azar."),
                    ));
                }
            }

            out.push(num(
                "screen_warp_mm",
                "Fuerza",
                "screen_warp",
                t.warp_mm,
                0.0,
                8.0,
                0.1,
                " mm",
                Some("Ondula todo el trazo como una tela movida. Es igual para todas las tintas."),
            ));
            if t.warp_mm > 0.0 {
                out.push(log_num(
                    "screen_warp_scale_mm",
                    "Escala",
                    "screen_warp",
                    t.warp_scale_mm,
                    2.0,
                    80.0,
                    0.5,
                    " mm",
                    Some("Tamaño de las ondas de la deformación: pequeñas o amplias."),
                ));
            }
        }
        _ => {}
    }

    let blur_max = if p.mode == VecMode::Topography { 20.0 } else { 4.0 };
    out.push(num("blur", "Suavizar foto", "detail", f64::from(p.blur), 0.0, blur_max, 0.1, "", None));
    if p.mode == VecMode::Topography {
        out.push(num("topo_detail", "Simplificar", "detail", p.topo.detail, 0.02, 1.0, 0.02, "", None));
    } else if matches!(
        p.mode,
        VecMode::Ink
            | VecMode::Stipple
            | VecMode::CrossHatch
            | VecMode::Burin
            | VecMode::Continuous
            | VecMode::Loops
            | VecMode::Sketch
            | VecMode::Paint
    ) {
        out.push(num(
            "analysis_smooth",
            "Suavizar sin borrar bordes",
            "detail",
            f64::from(p.analysis.smooth),
            0.0,
            1.0,
            0.02,
            "",
            Some("Alisa la piel, el cielo y las texturas finas sin difuminar los contornos."),
        ));
        out.push(num(
            "analysis_local_contrast",
            "Contraste local",
            "detail",
            f64::from(p.analysis.local_contrast),
            0.0,
            1.0,
            0.02,
            "",
            Some("Separa los tonos parecidos dentro de cada zona de la foto."),
        ));
    } else if !matches!(p.mode, VecMode::Mix | VecMode::Portrait) {
        out.push(num("detail", "Simplificar", "detail", p.detail, 0.2, 3.0, 0.1, "", None));
        out.push(num("smooth", "Curvas", "detail", p.smooth as f64, 0.0, 4.0, 1.0, "", None));
    }
    out.push(choice(
        "resolution",
        "Resolución",
        "detail",
        p.max_px.to_string(),
        [500, 700, 900, 1200, 1600, 2000]
            .into_iter()
            .map(|px| WorkshopOption {
                id: px.to_string(),
                label: format!("{px} px"),
            })
            .collect(),
        None,
    ));

    out
}

fn apply_number(pass: &mut Pass, id: &str, v: f64) {
    let p = &mut pass.params;
    let l = &mut pass.look;
    match id {
        "colors" => p.colors = clamp(v, 2.0, 16.0, p.colors as f64).round() as usize,
        "min_size" => p.min_size = clamp(v, 0.0, 200.0, p.min_size),
        "threshold" => p.threshold = clamp(v, 0.0, 255.0, 128.0).round() as i32,
        "engrave_rows" => p.engrave_rows = clamp(v, 20.0, 300.0, f64::from(p.engrave_rows)).round() as u32,
        "engrave_amp" => p.engrave_amp = clamp(v, 0.1, 2.0, p.engrave_amp),
        "portrait_density" => p.portrait.density = clamp(v, 40.0, 500.0, f64::from(p.portrait.density)).round() as u32,
        "portrait_field_smooth" => p.portrait.field_smooth = clamp(v, 0.5, 16.0, p.portrait.field_smooth),
        "portrait_follow" => p.portrait.follow = clamp(v, 0.0, 1.0, p.portrait.follow),
        "portrait_angle_deg" => p.portrait.angle_deg = clamp(v, 0.0, 180.0, p.portrait.angle_deg),
        "portrait_passes" => p.portrait.passes = clamp(v, 1.0, 4.0, p.portrait.passes as f64).round() as usize,
        "portrait_length_pct" => p.portrait.length_pct = clamp(v, 2.0, 100.0, p.portrait.length_pct),
        "portrait_tone" => p.portrait.tone = clamp(v, 0.4, 2.5, p.portrait.tone),
        "portrait_pen_width_mm" => p.portrait.pen_width_mm = clamp(v, 0.1, 1.2, p.portrait.pen_width_mm),
        "ink_scale" => p.ink.scale = clamp(v, 0.5, 5.0, p.ink.scale),
        "ink_sensitivity" => p.ink.sensitivity = clamp(v, 0.0, 1.0, p.ink.sensitivity),
        "ink_continuity" => p.ink.continuity = clamp(v, 0.0, 12.0, p.ink.continuity),
        "ink_min_length" => p.ink.min_length = clamp(v, 0.0, 60.0, p.ink.min_length),
        "ink_shadow_levels" => p.ink.shadow_levels = clamp(v, 0.0, 4.0, p.ink.shadow_levels as f64).round() as usize,
        "stipple_dots" => p.stipple.dots = clamp(v, 500.0, 40_000.0, f64::from(p.stipple.dots)).round() as u32,
        "stipple_gamma" => p.stipple.gamma = clamp(v, 0.5, 3.0, p.stipple.gamma),
        "stipple_edges" => p.stipple.edges = clamp(v, 0.0, 1.0, p.stipple.edges),
        "stipple_relax" => p.stipple.relax = clamp(v, 0.0, 30.0, p.stipple.relax as f64).round() as usize,
        "hatch_spacing" => p.hatch.spacing = clamp(v, 2.0, 20.0, p.hatch.spacing),
        "hatch_layers" => p.hatch.layers = clamp(v, 1.0, 4.0, p.hatch.layers as f64).round() as usize,
        "hatch_angle" => p.hatch.angle = clamp(v, 0.0, 180.0, p.hatch.angle),
        "hatch_gamma" => p.hatch.gamma = clamp(v, 0.5, 3.0, p.hatch.gamma),
        "hatch_tremble" => p.hatch.tremble = clamp(v, 0.0, 1.0, p.hatch.tremble),
        "burin_spacing" => p.burin.spacing = clamp(v, 2.0, 20.0, p.burin.spacing),
        "burin_angle" => p.burin.angle = clamp(v, 0.0, 180.0, p.burin.angle),
        "burin_relief" => p.burin.relief = clamp(v, 0.0, 3.0, p.burin.relief),
        "burin_swell" => p.burin.swell = clamp(v, 0.0, 1.0, p.burin.swell),
        "burin_strands" => p.burin.strands = clamp(v, 2.0, 8.0, p.burin.strands as f64).round() as usize,
        "burin_gamma" => p.burin.gamma = clamp(v, 0.5, 3.0, p.burin.gamma),
        "cont_points" => p.continuous.points = clamp(v, 500.0, 30_000.0, f64::from(p.continuous.points)).round() as u32,
        "cont_gamma" => p.continuous.gamma = clamp(v, 0.5, 4.0, p.continuous.gamma),
        "cont_edges" => p.continuous.edges = clamp(v, 0.0, 1.0, p.continuous.edges),
        "cont_curves" => p.continuous.curves = clamp(v, 0.0, 3.0, p.continuous.curves as f64).round() as usize,
        "loops_points" => p.loops.points = clamp(v, 300.0, 20_000.0, f64::from(p.loops.points)).round() as u32,
        "loops_size" => p.loops.size = clamp(v, 0.2, 1.5, p.loops.size),
        "loops_gamma" => p.loops.gamma = clamp(v, 0.5, 4.0, p.loops.gamma),
        "loops_wander" => p.loops.wander = clamp(v, 0.0, 1.0, p.loops.wander),
        "sketch_density" => p.sketch.density = clamp(v, 120.0, 900.0, f64::from(p.sketch.density)).round() as u32,
        "sketch_tone" => p.sketch.tone = clamp(v, 0.5, 3.0, p.sketch.tone),
        "sketch_paper" => p.sketch.paper = clamp(v, 0.0, 0.6, p.sketch.paper),
        "sketch_focus" => p.sketch.focus = clamp(v, 0.0, 1.0, p.sketch.focus),
        "sketch_hand" => p.sketch.hand = clamp(v, 0.0, 1.0, p.sketch.hand),
        "sketch_bundle" => p.sketch.bundle = clamp(v, 0.0, 1.0, p.sketch.bundle),
        "sketch_contours" => p.sketch.contours = clamp(v, 0.0, 1.0, p.sketch.contours),
        "sketch_follow" => p.sketch.follow = clamp(v, 0.0, 1.0, p.sketch.follow),
        "sketch_angle_deg" => p.sketch.angle_deg = clamp(v, 0.0, 180.0, p.sketch.angle_deg),
        "sketch_cross" => p.sketch.cross = clamp(v, 0.0, 1.0, p.sketch.cross),
        "sketch_length_pct" => p.sketch.length_pct = clamp(v, 2.0, 30.0, p.sketch.length_pct),
        "sketch_max_strokes" => p.sketch.max_strokes = clamp(v, 1000.0, 60_000.0, f64::from(p.sketch.max_strokes)).round() as u32,
        "paint_density" => p.paint.density = clamp(v, 120.0, 900.0, f64::from(p.paint.density)).round() as u32,
        "paint_brush" => p.paint.brush = clamp(v, 1.0, 6.0, p.paint.brush),
        "paint_dab" => p.paint.dab = clamp(v, 2.0, 24.0, p.paint.dab),
        "paint_vibrance" => p.paint.vibrance = clamp(v, 0.0, 1.0, p.paint.vibrance),
        "paint_broken" => p.paint.broken = clamp(v, 0.0, 1.0, p.paint.broken),
        "paint_tone" => p.paint.tone = clamp(v, 0.5, 3.0, p.paint.tone),
        "paint_paper" => p.paint.paper = clamp(v, 0.0, 0.6, p.paint.paper),
        "paint_focus" => p.paint.focus = clamp(v, 0.0, 1.0, p.paint.focus),
        "paint_follow" => p.paint.follow = clamp(v, 0.0, 1.0, p.paint.follow),
        "paint_angle_deg" => p.paint.angle_deg = clamp(v, 0.0, 180.0, p.paint.angle_deg),
        "paint_hand" => p.paint.hand = clamp(v, 0.0, 1.0, p.paint.hand),
        "paint_accents" => p.paint.accents = clamp(v, 0.0, 1.0, p.paint.accents),
        "paint_max_strokes" => p.paint.max_strokes = clamp(v, 1000.0, 60_000.0, f64::from(p.paint.max_strokes)).round() as u32,
        "topo_fineness" => p.topo.fineness = clamp(v, 60.0, 2400.0, f64::from(p.topo.fineness)).round() as u32,
        "topo_black" => p.topo.black = clamp(v, 0.3, 0.95, p.topo.black),
        "topo_gap" => p.topo.gap = clamp(v, 2.0, 30.0, p.topo.gap),
        "topo_tone" => p.topo.tone = clamp(v, 0.3, 3.0, p.topo.tone),
        "topo_seed_x" => p.topo.seed[0] = clamp(v, 0.0, 1.0, p.topo.seed[0]),
        "topo_seed_y" => p.topo.seed[1] = clamp(v, 0.0, 1.0, p.topo.seed[1]),
        "topo_shard_x" => p.topo.shard_center[0] = clamp(v, 0.0, 1.0, p.topo.shard_center[0]),
        "topo_shard_y" => p.topo.shard_center[1] = clamp(v, 0.0, 1.0, p.topo.shard_center[1]),
        "topo_shard_size" => p.topo.shard_size = clamp(v, 0.1, 1.2, p.topo.shard_size),
        "topo_shard_angle" => p.topo.shard_angle_deg = clamp(v, -90.0, 90.0, p.topo.shard_angle_deg),
        "topo_shard_fine" => p.topo.shard_fine = clamp(v, 2.0, 5.0, f64::from(p.topo.shard_fine)).round() as u32,
        "topo_pen_width_mm" => p.topo.pen_width_mm = clamp(v, 0.05, 1.5, p.topo.pen_width_mm),
        "fill_spacing" => l.spacing = clamp(v, 0.4, 6.0, l.spacing),
        "fill_angle" => l.angle = clamp(v, 0.0, 180.0, l.angle),
        "screen_spacing" => {
            let s = clamp(v, 0.3, 6.0, l.screen.spacing_mm);
            l.screen.spacing_mm = s;
            l.screen.trace.spacing_mm = s;
        }
        "screen_angle" => {
            let a = clamp(v, 0.0, 180.0, l.screen.angle_deg);
            l.screen.angle_deg = a;
            l.screen.trace.angle_deg = a;
        }
        "screen_passes" => l.screen.trace.passes = clamp(v, 1.0, 4.0, f64::from(l.screen.trace.passes)).round() as u8,
        "screen_wave_mm" => l.screen.trace.wave_mm = clamp(v, 0.3, 20.0, l.screen.trace.wave_mm),
        "screen_center_x" => l.screen.trace.center[0] = clamp(v, -0.5, 1.5, l.screen.trace.center[0]),
        "screen_center_y" => l.screen.trace.center[1] = clamp(v, -0.5, 1.5, l.screen.trace.center[1]),
        "screen_dot_mm" => l.screen.trace.dot_mm = clamp(v, 0.0, 4.0, l.screen.trace.dot_mm),
        "screen_dash_mm" => l.screen.trace.dash_mm = clamp(v, 0.5, 60.0, l.screen.trace.dash_mm),
        "screen_dash_vary" => l.screen.trace.dash_vary = clamp(v, 0.0, 1.0, l.screen.trace.dash_vary),
        "screen_weight" => l.screen.trace.weight = clamp(v, 0.0, 1.0, l.screen.trace.weight),
        "screen_pen_width_mm" => l.screen.pen_width_mm = clamp(v, 0.2, 1.5, l.screen.pen_width_mm),
        "screen_vibe_mm" => l.screen.trace.vibe_mm = clamp(v, 0.05, 4.0, l.screen.trace.vibe_mm),
        "screen_tone_floor" => l.screen.trace.tone_floor = clamp(v, 0.0, 0.9, l.screen.trace.tone_floor),
        "screen_tone_curve" => l.screen.trace.tone_curve = clamp(v, -1.0, 1.0, l.screen.trace.tone_curve),
        "screen_max_len_mm" => l.screen.trace.max_len_mm = clamp(v, 0.0, 80.0, l.screen.trace.max_len_mm),
        "screen_gap_mm" => l.screen.trace.gap_mm = clamp(v, 0.0, 6.0, l.screen.trace.gap_mm),
        "screen_jitter" => l.screen.trace.jitter = clamp(v, 0.0, 1.0, l.screen.trace.jitter),
        "screen_angle_jitter" => l.screen.trace.angle_jitter_deg = clamp(v, 0.0, 45.0, l.screen.trace.angle_jitter_deg),
        "screen_warp_mm" => l.screen.trace.warp_mm = clamp(v, 0.0, 8.0, l.screen.trace.warp_mm),
        "screen_warp_scale_mm" => l.screen.trace.warp_scale_mm = clamp(v, 2.0, 80.0, l.screen.trace.warp_scale_mm),
        "blur" => {
            let max = if p.mode == VecMode::Topography { 20.0 } else { 4.0 };
            p.blur = clamp(v, 0.0, max, f64::from(p.blur)) as f32;
        }
        "topo_detail" => p.topo.detail = clamp(v, 0.02, 1.0, p.topo.detail),
        "analysis_smooth" => p.analysis.smooth = clamp(v, 0.0, 1.0, f64::from(p.analysis.smooth)) as f32,
        "analysis_local_contrast" => p.analysis.local_contrast = clamp(v, 0.0, 1.0, f64::from(p.analysis.local_contrast)) as f32,
        "detail" => p.detail = clamp(v, 0.2, 3.0, p.detail),
        "smooth" => p.smooth = clamp(v, 0.0, 4.0, p.smooth as f64).round() as usize,
        _ => {}
    }
}

fn apply_toggle(pass: &mut Pass, id: &str, v: bool) {
    let p = &mut pass.params;
    let l = &mut pass.look;
    match id {
        "skip_paper" => p.skip_paper = v,
        "threshold_auto" => p.threshold = if v { -1 } else if p.threshold < 0 { 128 } else { p.threshold },
        "invert" => p.invert = v,
        "portrait_color" => p.portrait.color = v,
        "portrait_cross" => p.portrait.cross = v,
        "topo_fit" => p.topo.fit = v,
        "topo_shard" => p.topo.shard = v,
        "topo_skip_transparent" => p.topo.skip_transparent = v,
        "fill_vary_angle" => l.vary_angle = v,
        "fill_outline" => l.outline = v,
        "screen_vibe_by_tone" => l.screen.trace.vibe_by_tone = v,
        _ => {}
    }
}

fn apply_choice(pass: &mut Pass, id: &str, v: &str, pens: &[Pen]) {
    let p = &mut pass.params;
    let l = &mut pass.look;
    match id {
        "mix_palette" => {
            p.mix_palette = select(&MixPalette::ALL, v, p.mix_palette);
            if p.mix_palette == MixPalette::Mine {
                ensure_my_pens(p, pens);
            }
        }
        "portrait_palette" => {
            p.portrait.palette = select(&MixPalette::ALL, v, p.portrait.palette);
            if p.portrait.palette == MixPalette::Mine {
                ensure_my_pens(p, pens);
            }
        }
        "paint_palette" => {
            p.paint.palette = select(&PaintPalette::ALL, v, p.paint.palette);
            if p.paint.palette == PaintPalette::Mine {
                ensure_my_pens(p, pens);
            }
        }
        "stipple_shape" => {
            p.stipple.shape = match v {
                "Circle" => StippleDotShape::Circle,
                _ => StippleDotShape::Point,
            };
        }
        "sketch_inks" => {
            p.sketch.inks = match v {
                "Two" => SketchInks::Two,
                _ => SketchInks::One,
            };
        }
        "fill" => {
            let chosen = select(&FillStyle::ALL, v, l.fill);
            if chosen != FillStyle::Trace {
                l.fill = chosen;
            }
        }
        "screen_dot_shape" => {
            l.screen.trace.dot_shape = select(&TraceDotShape::ALL, v, l.screen.trace.dot_shape);
        }
        "screen_vibe" => {
            l.screen.trace.vibe = select(&Vibe::ALL, v, l.screen.trace.vibe);
        }
        "resolution" => {
            if let Ok(px) = v.parse::<u32>() {
                p.max_px = px.clamp(200, 2400);
            }
        }
        _ => {}
    }
}

fn sync_topo_fit(pass: &mut Pass, source: &Source, paper: &Paper, size_percent: f64) -> Option<String> {
    if pass.params.mode != VecMode::Topography || !pass.params.topo.fit {
        return None;
    }
    let area = printable_area(paper);
    let w = f64::from(source.image.width().max(1));
    let h = f64::from(source.image.height().max(1));
    let scale = (area.width() / w).min(area.height() / h) * size_percent / 100.0;
    let long_mm = w.max(h) * scale;
    let pen = pass.params.topo.pen_width_mm.max(0.05);
    pass.params.topo.fineness = ((long_mm / pen).round() as u32).clamp(60, 2400);
    Some(format!(
        "Punta de {pen:.2} mm en {long_mm:.0} mm de lado mayor."
    ))
}

type CachedSeparation = Option<(VecParams, Arc<VecResult>)>;

struct LoadedSource {
    source: Source,
    passes: Vec<Pass>,
    size: f64,
}

struct Source {
    name: String,
    image: DynamicImage,
    thumb_image: Arc<DynamicImage>,
    encoded: Shared<EncodedImage>,
    replacing: Option<u64>,
}

impl Source {
    fn new(
        name: String,
        image: DynamicImage,
        encoded: Shared<EncodedImage>,
        replacing: Option<u64>,
    ) -> Self {
        let thumb_image = Arc::new(DynamicImage::ImageRgba8(vectorize::working_rgba(
            &image, THUMB_PX,
        )));
        Self {
            name,
            image,
            thumb_image,
            encoded,
            replacing,
        }
    }
}

#[derive(Default)]
struct PhotoThumbCache {
    worker: Option<ThumbWorker>,
    pending: Vec<ThumbKey>,
    done: HashMap<String, (ThumbKey, Vec<u8>)>,
}

impl PhotoThumbCache {
    fn clear(&mut self) {
        self.pending.clear();
        self.done.clear();
    }

    fn poll(&mut self) {
        let Some((_, rx)) = &self.worker else { return };
        for (key, thumb) in rx.try_iter() {
            let style_id = PhotoStyle::of(&key.params, &key.look).id();
            self.pending.retain(|k| k != &key);
            self.done.insert(style_id, (key, encode_thumb(&thumb)));
        }
    }

    fn get_or_request(
        &mut self,
        wake: Wake,
        image: &Arc<DynamicImage>,
        style_id: &str,
        key: ThumbKey,
    ) -> Option<Vec<u8>> {
        self.poll();
        if let Some((cached, bytes)) = self.done.get(style_id) {
            if *cached == key {
                return Some(bytes.clone());
            }
        }
        if !self.pending.contains(&key) {
            let (tx, _) = self.worker.get_or_insert_with(|| {
                photo_worker::thumbnails(wake, |k| PhotoStyle::of(&k.params, &k.look))
            });
            self.pending
                .retain(|k| PhotoStyle::of(&k.params, &k.look) != PhotoStyle::of(&key.params, &key.look));
            self.pending.push(key.clone());
            let _ = tx.send((image.clone(), key));
        }
        None
    }
}

fn encode_thumb(thumb: &Thumb) -> Vec<u8> {
    let w = f64::from(thumb.size[0]).max(1.0);
    let h = f64::from(thumb.size[1]).max(1.0);
    let paper = Paper {
        width_mm: w,
        height_mm: h,
        margin_mm: 0.0,
        ..Paper::default()
    };
    let pens: Vec<Pen> = thumb
        .layers
        .iter()
        .enumerate()
        .map(|(i, (color, _))| Pen::new(&format!("T{i}"), *color, 0.35))
        .collect();
    let parts: Vec<(usize, Vec<vectorio_core::Polyline>)> = thumb
        .layers
        .iter()
        .enumerate()
        .map(|(i, (_, lines))| (i, lines.clone()))
        .collect();
    canvas::encode_plots(&paper, 0, &pens, [(1, parts.as_slice())])
}

struct PhotoRender {
    paper: Paper,
    base_pens: Vec<Pen>,
    first_id: u64,
    selected_pass: usize,
}

struct PhotoDraft {
    source: Arc<Source>,
    paper: Paper,
    base_pens: Vec<Pen>,
    pens: Vec<Pen>,
    items: Vec<Item>,
    photo: Photo,
    preview: Option<PhotoPreview>,
}

pub(crate) struct PhotoWorkshop {
    loading: Worker<LoadedSource>,
    drawing: Worker<PhotoDraft>,
    source: Option<Arc<Source>>,
    passes: Vec<Pass>,
    selected_pass: usize,
    size: f64,
    cache: Arc<Mutex<Vec<CachedSeparation>>>,
    thumbs: PhotoThumbCache,
    ready: Option<(u64, PhotoDraft)>,
}

impl Default for PhotoWorkshop {
    fn default() -> Self {
        Self {
            loading: Worker::new(),
            drawing: Worker::new(),
            source: None,
            passes: Vec::new(),
            selected_pass: 0,
            size: 90.0,
            cache: Arc::new(Mutex::new(Vec::new())),
            thumbs: PhotoThumbCache::default(),
            ready: None,
        }
    }
}

impl PhotoWorkshop {
    fn cancel_drawing(&mut self) {
        self.drawing.cancel();
        self.ready = None;
    }

    pub fn reset(&mut self) {
        self.loading.cancel();
        self.cancel_drawing();
        self.source = None;
        self.passes.clear();
        self.selected_pass = 0;
        self.size = 90.0;
        self.cache.lock().unwrap().clear();
        self.thumbs.clear();
    }

    fn snapshot(&mut self, paper: &Paper, pens: &[Pen]) -> Option<PhotoSnapshot> {
        let source = self.source.as_ref()?.clone();
        if self.passes.is_empty() {
            return None;
        }
        let idx = self.selected_pass.min(self.passes.len() - 1);
        self.selected_pass = idx;
        if uses_my_pens(&self.passes[idx].params) {
            ensure_my_pens(&mut self.passes[idx].params, pens);
        }
        let topo_fit_note = sync_topo_fit(&mut self.passes[idx], &source, paper, self.size);
        let active = &self.passes[idx];
        let style = PhotoStyle::of(&active.params, &active.look);
        let my_pens = if uses_my_pens(&active.params) {
            pens.iter()
                .enumerate()
                .map(|(i, pen)| PhotoPenToggle {
                    index: i as u32,
                    name: pen.name.clone(),
                    rgba: rgba_u32(pen.color),
                    selected: active.params.mix_pens.contains(&pen.color),
                })
                .collect()
        } else {
            Vec::new()
        };
        let passes = self
            .passes
            .iter()
            .map(|pass| {
                let s = PhotoStyle::of(&pass.params, &pass.look);
                PhotoPassSummary {
                    style_id: s.id(),
                    style_label: s.label().into(),
                    visible: pass.visible,
                }
            })
            .collect();
        Some(PhotoSnapshot {
            name: source.name.clone(),
            replacing: source.replacing.is_some(),
            size_percent: self.size,
            selected_pass: idx as u32,
            passes,
            style_id: style.id(),
            style_label: style.label().into(),
            style_help: style.help().into(),
            mix_help: matches!(style, PhotoStyle::Mix(_)).then(|| VecMode::Mix.help().into()),
            adjust: adjust_snapshot(&active.params.adjust),
            controls: build_controls(active),
            my_pens,
            topo_fit_note,
        })
    }
}

fn existing_look(doc: &Document, photo: &Photo, params: &VecParams, stacked: bool) -> Look {
    let mut look = Look::default();
    let prefix = format!("{} · ", photo.name);
    let matching = |item: &&Item| {
        item.group == Some(photo.id)
            && (!stacked
                || item.name.strip_prefix(&prefix).is_some_and(|tail| {
                    tail.starts_with(params.mode.label())
                        || (params.mode == VecMode::Mix
                            && TraceStyle::ALL
                                .iter()
                                .any(|screen| tail.starts_with(screen.label())))
                }))
    };
    let mut items = doc.items.iter().filter(matching);
    if params.mode == VecMode::Mix {
        if let Some((item, traced)) = items.find_map(|item| match &item.geometry {
            Geometry::Traced(traced) => Some((item, traced)),
            _ => None,
        }) {
            look.screen.screen = traced.trace.style;
            look.screen.spacing_mm = traced.trace.spacing_mm;
            look.screen.angle_deg = traced.trace.angle_deg;
            look.screen.trace = traced.trace.clone();
            if let Some(pen) = doc.pens.get(item.fill.pen) {
                look.screen.pen_width_mm = pen.width_mm;
            }
        }
    } else if let Some(item) = items.find(|item| item.is_fillable()) {
        look.fill = item.fill.style;
        look.spacing = item.fill.spacing_mm;
        look.angle = item.fill.angle_deg;
        look.outline = item.stroke.is_some();
    }
    look
}

fn pen_for(
    pens: &mut Vec<Pen>,
    base_len: usize,
    params: &VecParams,
    look: &Look,
    layer: &vectorize::VecLayer,
) -> (usize, bool) {
    let uses_color = matches!(
        params.mode,
        VecMode::Colors | VecMode::Mix | VecMode::Portrait | VecMode::Topography | VecMode::Paint
    ) || (params.mode == VecMode::Sketch && params.sketch.inks == SketchInks::Two);
    let distance = |p: &Pen| {
        p.color
            .iter()
            .zip(layer.color)
            .map(|(a, b)| (i32::from(*a) - i32::from(b)).pow(2))
            .sum::<i32>()
    };
    if uses_color {
        if let Some(i) = pens.iter().position(|pen| distance(pen) <= 36) {
            return (i, i >= base_len);
        }
    } else if let Some((i, _)) = pens.iter().enumerate().min_by_key(|(_, pen)| distance(pen)) {
        return (i, i >= base_len);
    }
    let width = match params.mode {
        VecMode::Mix => look.screen.pen_width_mm,
        VecMode::Portrait => params.portrait.pen_width_mm,
        VecMode::Topography if layer.name == Some(vectorio_core::topo::FINE_LAYER) => {
            params.topo.pen_width_mm / params.topo.shard_fine.clamp(2, 5) as f64
        }
        VecMode::Topography => params.topo.pen_width_mm,
        _ => 0.8,
    };
    let mut pen = Pen::automatic(layer.color, width);
    if let Some(name) = layer.name {
        pen = Pen::new(name, layer.color, width);
    }
    pens.push(pen);
    (pens.len() - 1, true)
}

fn vectorize_cached(
    source: &Source,
    cache: &Mutex<Vec<CachedSeparation>>,
    index: usize,
    params: &VecParams,
    ticket: &Ticket,
) -> Result<Arc<VecResult>, String> {
    ticket.check()?;
    {
        let guard = cache.lock().unwrap();
        if let Some(Some((_, result))) = guard
            .get(index)
            .filter(|slot| slot.as_ref().is_some_and(|(cached, _)| cached == params))
        {
            return Ok(result.clone());
        }
    }
    let result = Arc::new(vectorize::vectorize(&source.image, params));
    ticket.check()?;
    let mut guard = cache.lock().unwrap();
    if index >= guard.len() {
        guard.resize(index + 1, None);
    }
    guard[index] = Some((params.clone(), result.clone()));
    Ok(result)
}

impl PhotoDraft {
    fn make(
        source: Arc<Source>,
        cache: Arc<Mutex<Vec<CachedSeparation>>>,
        passes: Vec<Pass>,
        size: f64,
        render: PhotoRender,
        ticket: &Ticket,
    ) -> Result<Self, String> {
        let PhotoRender {
            paper,
            base_pens,
            first_id,
            selected_pass,
        } = render;
        let visible_passes: Vec<(usize, &Pass)> = passes
            .iter()
            .enumerate()
            .filter(|(_, pass)| pass.visible)
            .collect();
        let (_, first) = visible_passes
            .first()
            .copied()
            .or_else(|| passes.first().map(|p| (0, p)))
            .ok_or("La foto no tiene ajustes.")?;
        let active = passes.get(selected_pass).unwrap_or(first);
        let size = clamp(size, 5.0, 100.0, 90.0);
        let area = printable_area(&paper);
        let center = p(paper.width_mm / 2.0, paper.height_mm / 2.0);
        let original = active
            .params
            .adjust
            .apply(&vectorize::working_image(&source.image, 720));
        let original_scale = (area.width() / f64::from(original.width()))
            .min(area.height() / f64::from(original.height()))
            * size
            / 100.0;
        let width_mm = f64::from(original.width()) * original_scale;
        let height_mm = f64::from(original.height()) * original_scale;
        let mut bins = [0u32; 64];
        let mut rgba = Vec::with_capacity((original.width() * original.height() * 4) as usize);
        for px in original.pixels() {
            let y =
                0.2126 * f32::from(px[0]) + 0.7152 * f32::from(px[1]) + 0.0722 * f32::from(px[2]);
            bins[((y as usize) / 4).min(63)] += 1;
            rgba.extend_from_slice(&[px[0], px[1], px[2], 255]);
        }
        let peak = (*bins.iter().max().unwrap_or(&1)).max(1) as f32;
        let histogram = bins.iter().map(|n| (*n as f32 / peak).sqrt()).collect();
        let base_len = base_pens.len();
        let mut pens = base_pens.clone();
        let mut items = vec![];
        let mut active_inks = Vec::new();
        let stacked = visible_passes.len() > 1;
        for &(index, pass) in &visible_passes {
            let res = vectorize_cached(&source, &cache, index, &pass.params, ticket)?;
            let scale = (area.width() / res.width).min(area.height() / res.height) * size / 100.0;
            let half = p(res.width * scale / 2.0, res.height * scale / 2.0);
            let ink_assignments: Vec<(usize, bool)> = res
                .layers
                .iter()
                .map(|layer| pen_for(&mut pens, base_len, &pass.params, &pass.look, layer))
                .collect();
            if index == selected_pass {
                for &(pen_idx, is_new) in &ink_assignments {
                    let pen = &pens[pen_idx];
                    active_inks.push(PhotoInkPreview {
                        name: pen.name.clone(),
                        rgba: rgba_u32(pen.color),
                        is_new,
                    });
                }
            }
            let plot = if res.layers.iter().any(|layer| layer.coverage.is_some()) {
                let key = PlotKey {
                    result: 0,
                    look: pass.look.clone(),
                    scale,
                    widths: ink_assignments
                        .iter()
                        .map(|(i, _)| pens[*i].width_mm)
                        .collect(),
                };
                ticket.check()?;
                Some(photo_worker::plot_lines(&res, &key))
            } else {
                None
            };
            for (i, (layer, (pen, _))) in res.layers.iter().zip(ink_assignments).enumerate() {
                ticket.check()?;
                let style = PhotoStyle::of(&pass.params, &pass.look).label();
                let layer_name = layer
                    .name
                    .map_or_else(|| (i + 1).to_string(), str::to_owned);
                let name = if stacked {
                    format!("{} · {style} · {layer_name}", source.name)
                } else {
                    format!("{} · {layer_name}", source.name)
                };
                let geometry = if let Some(map) = &layer.coverage {
                    let trace = mix::trace_params(&pass.look.screen, i, res.layers.len());
                    let mut traced = Traced::new(
                        Coverage {
                            map: (**map).clone(),
                            mm_per_px: scale,
                        },
                        trace,
                        i,
                    );
                    let lines = plot.as_ref().unwrap().layers[i]
                        .iter()
                        .map(|line| line.iter().map(|q| *q - half).collect())
                        .collect();
                    traced.set_lines(traced.key(pens[pen].width_mm), lines);
                    Geometry::Traced(Box::new(traced))
                } else {
                    let lines = layer
                        .lines
                        .iter()
                        .map(|line| line.iter().map(|q| *q * scale - half).collect())
                        .collect();
                    Geometry::Path {
                        lines,
                        closed: layer.closed,
                    }
                };
                let mut item = Item::new(name, geometry, center);
                item.id = first_id + items.len() as u64;
                item.group = Some(0);
                item.fill.pen = pen;
                item.stroke = if item.is_screened() {
                    None
                } else if layer.closed && pass.look.fill != FillStyle::None {
                    item.fill = vectorio_core::Fill {
                        pen,
                        ..pass.look.fill_for(i)
                    };
                    pass.look.outline.then_some(pen)
                } else {
                    Some(pen)
                };
                items.push(item);
            }
        }
        let mut plots = Vec::with_capacity(items.len());
        for item in &items {
            ticket.check()?;
            plots.push((item.id, item.plot(&pens)));
        }
        let can_place = plots.iter().any(|(_, parts)| {
            parts
                .iter()
                .any(|(_, lines)| lines.iter().any(|line| line.len() > 1))
        });
        let canvas = canvas::encode_plots(
            &paper,
            0,
            &pens,
            plots.iter().map(|(id, p)| (*id, p.as_slice())),
        );
        let visible_params: Vec<VecParams> = visible_passes
            .iter()
            .map(|(_, pass)| pass.params.clone())
            .collect();
        let (first_params, rest_params) = visible_params
            .split_first()
            .map(|(f, r)| (f.clone(), r.to_vec()))
            .unwrap_or_else(|| (first.params.clone(), vec![]));
        let photo = Photo {
            id: 0,
            name: source.name.clone(),
            image: source.encoded.clone(),
            params: first_params,
            layers: rest_params,
            size_pct: size,
        };
        let new_count = {
            let mut seen: Vec<u32> = active_inks
                .iter()
                .filter(|ink| ink.is_new)
                .map(|ink| ink.rgba)
                .collect();
            seen.sort_unstable();
            seen.dedup();
            seen.len()
        };
        let makes_pens = matches!(
            active.params.mode,
            VecMode::Colors | VecMode::Mix | VecMode::Portrait | VecMode::Topography | VecMode::Paint
        ) || (active.params.mode == VecMode::Sketch && active.params.sketch.inks == SketchInks::Two);
        let inks_help = match (makes_pens, new_count) {
            (true, 0) => "Usa rotuladores que ya tienes.".into(),
            (true, 1) => "Se añadirá 1 tinta nueva al panel de tintas.".into(),
            (true, n) => format!("Se añadirán {n} tintas nuevas al panel de tintas."),
            _ => "Se usará tu rotulador más parecido.".into(),
        };
        let preview = PhotoPreview {
            drawing: DraftResult {
                canvas,
                can_place,
                message: (!can_place).then(|| "No se encontraron trazos con estos ajustes.".into()),
            },
            histogram,
            rgba,
            width: original.width(),
            height: original.height(),
            x_mm: center.x - width_mm / 2.0,
            y_mm: center.y - height_mm / 2.0,
            width_mm,
            height_mm,
            inks: active_inks,
            inks_help,
        };
        Ok(Self {
            source,
            paper,
            base_pens,
            pens,
            items,
            photo,
            preview: Some(preview),
        })
    }
}

#[uniffi::export]
impl VectorioEngine {
    pub fn photo_styles(&self) -> Vec<PhotoStyleChoice> {
        STYLES
            .iter()
            .map(|(style, category)| PhotoStyleChoice {
                id: style.id(),
                name: style.label().into(),
                category: (*category).into(),
                help: style.help().into(),
            })
            .collect()
    }

    pub fn load_photo(&self, path: String) -> u64 {
        let mut state = self.state.lock().unwrap();
        let workshop = &mut state.workshops.photo;
        workshop.cancel_drawing();
        workshop.loading.submit(move |ticket| {
            let file = Path::new(&path);
            let reader = image::ImageReader::open(file).map_err(|e| e.to_string())?;
            let mut reader = reader.with_guessed_format().map_err(|e| e.to_string())?;
            let mut limits = image::Limits::default();
            limits.max_image_width = Some(24_000);
            limits.max_image_height = Some(24_000);
            reader.limits(limits);
            let image = reader
                .decode()
                .map_err(|e| format!("No se pudo leer la imagen. {e}"))?;
            ticket.check()?;
            let encoded = Shared::new(EncodedImage::from_image(&image)?);
            let image = DynamicImage::ImageRgba8(vectorize::working_rgba(
                &image,
                vectorio_core::photo::STORED_PX,
            ));
            let name = file
                .file_stem()
                .and_then(|s| s.to_str())
                .unwrap_or("Foto")
                .to_owned();
            Ok(LoadedSource {
                source: Source::new(name, image, encoded, None),
                passes: vec![Pass::default()],
                size: 90.0,
            })
        })
    }

    pub fn reopen_photo(&self, id: u64) -> Result<u64, EngineError> {
        let mut state = self.state.lock().unwrap();
        let doc = &state.session.doc;
        let photo = doc
            .photo(id)
            .cloned()
            .ok_or_else(|| operation("La foto ya no está en el lienzo."))?;
        let stacked = !photo.layers.is_empty();
        let passes = std::iter::once(&photo.params)
            .chain(&photo.layers)
            .map(|params| Pass {
                params: params.clone(),
                look: existing_look(doc, &photo, params, stacked),
                visible: true,
            })
            .collect();
        let workshop = &mut state.workshops.photo;
        workshop.cancel_drawing();
        Ok(workshop.loading.submit(move |ticket| {
            let image = photo.image.decode()?;
            ticket.check()?;
            Ok(LoadedSource {
                source: Source::new(photo.name, image, photo.image, Some(photo.id)),
                passes,
                size: photo.size_pct,
            })
        }))
    }

    pub fn poll_photo_source(&self, request: u64) -> Result<Option<PhotoSnapshot>, EngineError> {
        let mut state = self.state.lock().unwrap();
        let paper = state.session.doc.paper.clone();
        let pens = state.session.doc.pens.clone();
        let workshop = &mut state.workshops.photo;
        let Some(result) = workshop.loading.take(request) else {
            return Ok(None);
        };
        let loaded = result.map_err(operation)?;
        workshop.source = Some(Arc::new(loaded.source));
        workshop.passes = loaded.passes;
        workshop.selected_pass = 0;
        workshop.size = loaded.size;
        *workshop.cache.lock().unwrap() = vec![None; workshop.passes.len()];
        workshop.thumbs.clear();
        workshop.ready = None;
        Ok(workshop.snapshot(&paper, &pens))
    }

    pub fn photo_snapshot(&self) -> Option<PhotoSnapshot> {
        let mut state = self.state.lock().unwrap();
        let paper = state.session.doc.paper.clone();
        let pens = state.session.doc.pens.clone();
        state.workshops.photo.snapshot(&paper, &pens)
    }

    pub fn edit_photo(&self, edit: PhotoEdit) -> Result<PhotoSnapshot, EngineError> {
        let mut state = self.state.lock().unwrap();
        let paper = state.session.doc.paper.clone();
        let pens = state.session.doc.pens.clone();
        let workshop = &mut state.workshops.photo;
        if workshop.source.is_none() || workshop.passes.is_empty() {
            return Err(operation("Abre una imagen para empezar."));
        }
        let idx = workshop.selected_pass.min(workshop.passes.len() - 1);
        workshop.selected_pass = idx;
        match edit {
            PhotoEdit::SelectStyle { style_id } => {
                if let Some(style) = PhotoStyle::parse(&style_id) {
                    let pass = &mut workshop.passes[idx];
                    style.apply(&mut pass.params, &mut pass.look);
                    if uses_my_pens(&pass.params) {
                        ensure_my_pens(&mut pass.params, &pens);
                    }
                }
            }
            PhotoEdit::SelectPass { index } => {
                let i = index as usize;
                if i < workshop.passes.len() {
                    workshop.selected_pass = i;
                }
            }
            PhotoEdit::AddPass => {
                let mut next = Pass {
                    params: VecParams {
                        mode: VecMode::Ink,
                        adjust: workshop.passes[idx].params.adjust.clone(),
                        ..VecParams::default()
                    },
                    look: Look::default(),
                    visible: true,
                };
                if workshop.passes[idx].params.mode == VecMode::Ink {
                    next.params.mode = VecMode::Colors;
                }
                workshop.passes.push(next);
                workshop.cache.lock().unwrap().push(None);
                workshop.selected_pass = workshop.passes.len() - 1;
            }
            PhotoEdit::RemovePass { index } => {
                let i = index as usize;
                if workshop.passes.len() > 1 && i < workshop.passes.len() {
                    workshop.passes.remove(i);
                    let mut cache = workshop.cache.lock().unwrap();
                    if i < cache.len() {
                        cache.remove(i);
                    }
                    if workshop.selected_pass >= workshop.passes.len() {
                        workshop.selected_pass = workshop.passes.len() - 1;
                    }
                    if workshop.passes.iter().all(|p| !p.visible) {
                        workshop.passes[workshop.selected_pass].visible = true;
                    }
                }
            }
            PhotoEdit::TogglePass { index } => {
                let i = index as usize;
                if i < workshop.passes.len() {
                    let visible_count = workshop.passes.iter().filter(|p| p.visible).count();
                    if !workshop.passes[i].visible || visible_count > 1 {
                        workshop.passes[i].visible = !workshop.passes[i].visible;
                    }
                }
            }
            PhotoEdit::SetSize { percent } => {
                workshop.size = clamp(percent, 10.0, 100.0, workshop.size);
            }
            PhotoEdit::SetAdjust { adjust } => {
                workshop.passes[idx].params.adjust = ColorAdjust {
                    brightness: clamp(adjust.brightness, -1.0, 1.0, 0.0) as f32,
                    contrast: clamp(adjust.contrast, -1.0, 1.0, 0.0) as f32,
                    midtones: clamp(adjust.midtones, -1.0, 1.0, 0.0) as f32,
                    saturation: clamp(adjust.saturation, 0.0, 2.0, 1.0) as f32,
                    hue_deg: clamp(adjust.hue, -180.0, 180.0, 0.0) as f32,
                    warmth: clamp(adjust.warmth, -1.0, 1.0, 0.0) as f32,
                    auto_levels: adjust.auto_levels,
                };
            }
            PhotoEdit::ApplyColorPreset { preset } => {
                workshop.passes[idx].params.adjust = match preset.as_str() {
                    "bw" => ColorAdjust {
                        saturation: 0.0,
                        contrast: 0.2,
                        ..Default::default()
                    },
                    "vivid" => ColorAdjust {
                        saturation: 1.5,
                        contrast: 0.25,
                        auto_levels: true,
                        ..Default::default()
                    },
                    "soft" => ColorAdjust {
                        contrast: -0.3,
                        midtones: 0.3,
                        saturation: 0.8,
                        ..Default::default()
                    },
                    _ => ColorAdjust::default(),
                };
            }
            PhotoEdit::SetNumber { id, value } => {
                apply_number(&mut workshop.passes[idx], &id, value);
            }
            PhotoEdit::SetToggle { id, value } => {
                apply_toggle(&mut workshop.passes[idx], &id, value);
            }
            PhotoEdit::SetChoice { id, value } => {
                apply_choice(&mut workshop.passes[idx], &id, &value, &pens);
            }
            PhotoEdit::ToggleMyPen { index } => {
                if let Some(pen) = pens.get(index as usize) {
                    let list = &mut workshop.passes[idx].params.mix_pens;
                    if let Some(pos) = list.iter().position(|c| *c == pen.color) {
                        if list.len() > 1 {
                            list.remove(pos);
                        }
                    } else {
                        list.push(pen.color);
                    }
                }
            }
        }
        workshop.ready = None;
        workshop
            .snapshot(&paper, &pens)
            .ok_or_else(|| operation("Abre una imagen para empezar."))
    }

    pub fn photo_thumbnail(&self, style_id: String) -> Result<Option<Vec<u8>>, EngineError> {
        let style = PhotoStyle::parse(&style_id)
            .ok_or_else(|| operation("No se encuentra el estilo de foto."))?;
        let mut state = self.state.lock().unwrap();
        let wake = state.workshops.wake.clone();
        let workshop = &mut state.workshops.photo;
        let Some(source) = workshop.source.clone() else {
            return Ok(None);
        };
        let active = workshop
            .passes
            .get(workshop.selected_pass)
            .or_else(|| workshop.passes.first())
            .cloned()
            .unwrap_or_default();
        let mut wanted = ThumbKey {
            params: VecParams {
                max_px: THUMB_PX,
                ..active.params
            },
            look: active.look,
        };
        style.apply(&mut wanted.params, &mut wanted.look);
        Ok(workshop
            .thumbs
            .get_or_request(wake, &source.thumb_image, &style_id, wanted))
    }

    pub fn request_photo(&self) -> Result<u64, EngineError> {
        let mut state = self.state.lock().unwrap();
        let paper = state.session.doc.paper.clone();
        let pens = state.session.doc.pens.clone();
        let first = state.session.doc.next_id + 1;
        let workshop = &mut state.workshops.photo;
        let source = workshop
            .source
            .clone()
            .ok_or_else(|| operation("Abre una imagen para empezar."))?;
        if workshop.passes.is_empty() {
            return Err(operation("La foto no tiene ajustes."));
        }
        let idx = workshop.selected_pass.min(workshop.passes.len() - 1);
        sync_topo_fit(&mut workshop.passes[idx], &source, &paper, workshop.size);
        let passes = workshop.passes.clone();
        let cache = workshop.cache.clone();
        let size = workshop.size;
        workshop.ready = None;
        let render = PhotoRender {
            paper,
            base_pens: pens,
            first_id: first,
            selected_pass: idx,
        };
        Ok(workshop
            .drawing
            .submit(move |ticket| PhotoDraft::make(source, cache, passes, size, render, ticket)))
    }

    pub fn poll_photo(&self, request: u64) -> Result<Option<PhotoPreview>, EngineError> {
        let mut state = self.state.lock().unwrap();
        let workshop = &mut state.workshops.photo;
        let Some(result) = workshop.drawing.take(request) else {
            return Ok(None);
        };
        let mut draft = result.map_err(operation)?;
        let preview = draft.preview.take();
        if preview
            .as_ref()
            .is_some_and(|preview| preview.drawing.can_place)
        {
            workshop.ready = Some((request, draft));
        }
        Ok(preview)
    }

    pub fn cancel_photo(&self, request: u64, loading: bool) {
        let mut state = self.state.lock().unwrap();
        let workshop = &mut state.workshops.photo;
        if loading && workshop.loading.is_current(request) {
            workshop.loading.cancel();
        } else if !loading && workshop.drawing.is_current(request) {
            workshop.cancel_drawing();
        }
    }

    pub fn place_photo(&self, request: u64) -> Result<(), EngineError> {
        let mut state = self.state.lock().unwrap();
        let (_, draft) = state
            .workshops
            .photo
            .ready
            .take()
            .filter(|(id, _)| *id == request)
            .ok_or_else(|| operation("La foto todavía no está lista."))?;
        let session = &mut state.session;
        if session.doc.paper != draft.paper || session.doc.pens != draft.base_pens {
            return Err(operation(
                "El papel o las tintas cambiaron. Vuelve a calcular la foto.",
            ));
        }
        if draft.source.replacing.is_some_and(|id| {
            session.doc.photo(id).is_none()
                || session
                    .doc
                    .items
                    .iter()
                    .any(|item| item.group == Some(id) && item.locked)
        }) {
            return Err(operation(
                "La foto ya no está disponible o tiene capas bloqueadas.",
            ));
        }
        session.doc.pens = draft.pens;
        let ids =
            session
                .doc
                .add_photo_items(draft.items, Some(draft.photo), draft.source.replacing);
        session.choose_tool(Tool::Select);
        session.set_selection(ids);
        state.workshops.photo.reset();
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    struct DummyObserver;
    impl crate::EngineObserver for DummyObserver {
        fn engine_did_change(&self) {}
    }

    fn test_image_path() -> std::path::PathBuf {
        let path = std::env::temp_dir().join(format!(
            "vectorio-photo-test-{}.png",
            std::process::id()
        ));
        let img = image::RgbImage::from_fn(48, 36, |x, y| {
            image::Rgb([(x * 5) as u8, (y * 6) as u8, ((x + y) * 3) as u8])
        });
        img.save(&path).unwrap();
        path
    }

    #[test]
    fn exposes_all_25_styles_mode_controls_stacking_and_thumbnails() {
        let engine = VectorioEngine::new(Arc::new(DummyObserver));
        let styles = engine.photo_styles();
        assert_eq!(styles.len(), 25);
        assert!(styles.iter().any(|s| s.id == "Mix:Hatch" && s.category == "Tramas de color"));
        assert!(styles.iter().any(|s| s.id == "Mode:Sketch" && s.category == "Trazo"));
        assert!(styles.iter().any(|s| s.id == "Mode:Topography"));

        let path = test_image_path();
        let req = engine.load_photo(path.to_string_lossy().into_owned());
        let mut snap = None;
        for _ in 0..200 {
            if let Some(s) = engine.poll_photo_source(req).unwrap() {
                snap = Some(s);
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        let _ = std::fs::remove_file(&path);
        let snap = snap.expect("photo loaded");
        assert_eq!(snap.style_id, "Mode:Colors");
        assert!(snap.controls.iter().any(|c| c.id == "skip_paper"));
        assert!(snap.controls.iter().any(|c| c.id == "fill_vary_angle"));

        let snap = engine
            .edit_photo(PhotoEdit::SelectStyle {
                style_id: "Mode:Sketch".into(),
            })
            .unwrap();
        assert!(snap.controls.iter().any(|c| c.id == "sketch_bundle"));
        assert!(snap.controls.iter().any(|c| c.id == "analysis_smooth"));

        let snap = engine
            .edit_photo(PhotoEdit::SelectStyle {
                style_id: "Mix:Waves".into(),
            })
            .unwrap();
        assert!(snap.controls.iter().any(|c| c.id == "screen_wave_mm"));
        assert!(snap.controls.iter().any(|c| c.id == "screen_warp_mm"));

        let snap = engine.edit_photo(PhotoEdit::AddPass).unwrap();
        assert_eq!(snap.passes.len(), 2);

        let mut thumb = None;
        for _ in 0..200 {
            if let Some(bytes) = engine.photo_thumbnail("Mode:Lines".into()).unwrap() {
                thumb = Some(bytes);
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(15));
        }
        assert!(thumb.expect("thumbnail generated").starts_with(b"VCNV"));
    }
}
