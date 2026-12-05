use std::{
    path::Path,
    sync::{Arc, Mutex},
};

use image::DynamicImage;
use vectorio_core::{
    mix::{self, MixPalette},
    p,
    photo::EncodedImage,
    vectorize::{self, VecMode, VecParams, VecResult},
    ColorAdjust, Coverage, Document, FillStyle, Geometry, Item, Paper, Pen, Photo, Shared,
    TraceStyle, Traced,
};
use vectorio_engine::{
    photo_worker::{self, Look, PlotKey},
    session::Tool,
};

use crate::{
    canvas, operation,
    workshops::{printable_area, DraftResult, Ticket, Worker, WorkshopOption},
    EngineError, VectorioEngine,
};

#[derive(Clone, uniffi::Record)]
pub struct PhotoOptions {
    pub styles: Vec<WorkshopOption>,
    pub fills: Vec<WorkshopOption>,
    pub screens: Vec<WorkshopOption>,
    pub palettes: Vec<WorkshopOption>,
}

#[derive(Clone, uniffi::Record)]
pub struct PhotoSettings {
    pub mode: String,
    pub fill: String,
    pub screen: String,
    pub palette: String,
    pub brightness: f64,
    pub contrast: f64,
    pub midtones: f64,
    pub saturation: f64,
    pub hue: f64,
    pub warmth: f64,
    pub auto_levels: bool,
    pub detail: f64,
    pub resolution: u32,
    pub colors: u32,
    pub invert: bool,
    pub spacing: f64,
    pub angle: f64,
    pub outline: bool,
}

#[derive(uniffi::Record)]
pub struct PhotoSourceInfo {
    pub name: String,
    pub settings: Vec<PhotoSettings>,
    pub size_percent: f64,
    pub replacing: bool,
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
}

#[derive(Clone)]
struct Pass {
    params: VecParams,
    look: Look,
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

impl Pass {
    fn info(&self) -> PhotoSettings {
        let p = &self.params;
        let l = &self.look;
        let mix = p.mode == VecMode::Mix;
        PhotoSettings {
            mode: format!("{:?}", p.mode),
            fill: format!("{:?}", l.fill),
            screen: format!("{:?}", l.screen.screen),
            palette: format!("{:?}", p.mix_palette),
            brightness: p.adjust.brightness.into(),
            contrast: p.adjust.contrast.into(),
            midtones: p.adjust.midtones.into(),
            saturation: p.adjust.saturation.into(),
            hue: p.adjust.hue_deg.into(),
            warmth: p.adjust.warmth.into(),
            auto_levels: p.adjust.auto_levels,
            detail: p.detail,
            resolution: p.max_px,
            colors: p.colors as u32,
            invert: p.invert,
            spacing: if mix { l.screen.spacing_mm } else { l.spacing },
            angle: if mix { l.screen.angle_deg } else { l.angle },
            outline: l.outline,
        }
    }

    fn update(&self, settings: PhotoSettings, pens: &[Pen]) -> Self {
        let PhotoSettings {
            mode,
            fill,
            screen,
            palette,
            brightness,
            contrast,
            midtones,
            saturation,
            hue,
            warmth,
            auto_levels,
            detail,
            resolution,
            colors,
            invert,
            spacing,
            angle,
            outline,
        } = settings;
        let mut pass = self.clone();
        let p = &mut pass.params;
        let l = &mut pass.look;
        p.mode = select(&VecMode::ALL, &mode, p.mode);
        p.mix_palette = select(&MixPalette::ALL, &palette, p.mix_palette);
        if p.mode == VecMode::Mix
            && p.mix_palette == MixPalette::Mine
            && (p.mix_pens.is_empty() || self.params.mix_palette != MixPalette::Mine)
        {
            p.mix_pens = pens.iter().take(7).map(|p| p.color).collect();
        }
        p.adjust = ColorAdjust {
            brightness: clamp(brightness, -1.0, 1.0, 0.0) as f32,
            contrast: clamp(contrast, -1.0, 1.0, 0.0) as f32,
            midtones: clamp(midtones, -1.0, 1.0, 0.0) as f32,
            saturation: clamp(saturation, 0.0, 2.0, 1.0) as f32,
            hue_deg: clamp(hue, -180.0, 180.0, 0.0) as f32,
            warmth: clamp(warmth, -1.0, 1.0, 0.0) as f32,
            auto_levels,
        };
        p.detail = clamp(detail, 0.0, 8.0, 0.8);
        p.max_px = resolution.clamp(120, 1600);
        p.colors = colors.clamp(2, 16) as usize;
        p.invert = invert;
        l.fill = select(&FillStyle::ALL, &fill, l.fill);
        l.outline = outline;
        l.screen.screen = select(&TraceStyle::ALL, &screen, l.screen.screen);
        l.spacing = clamp(spacing, 0.15, 15.0, 1.2);
        l.angle = clamp(angle, 0.0, 360.0, 45.0);
        l.screen.spacing_mm = l.spacing;
        l.screen.angle_deg = l.angle;
        pass
    }
}

type CachedSeparation = Option<(VecParams, Arc<VecResult>)>;

struct Source {
    name: String,
    image: DynamicImage,
    encoded: Shared<EncodedImage>,
    passes: Vec<Pass>,
    cache: Mutex<Vec<CachedSeparation>>,
    size: f64,
    replacing: Option<u64>,
}

impl Source {
    fn new(
        name: String,
        image: DynamicImage,
        encoded: Shared<EncodedImage>,
        passes: Vec<Pass>,
        size: f64,
        replacing: Option<u64>,
    ) -> Self {
        Self {
            name,
            image,
            encoded,
            cache: Mutex::new(vec![None; passes.len()]),
            passes,
            size,
            replacing,
        }
    }

    fn vectorize(
        &self,
        index: usize,
        params: &VecParams,
        ticket: &Ticket,
    ) -> Result<Arc<VecResult>, String> {
        ticket.check()?;
        if let Some((_, result)) = self.cache.lock().unwrap()[index]
            .as_ref()
            .filter(|(cached, _)| cached == params)
        {
            return Ok(result.clone());
        }
        let result = Arc::new(vectorize::vectorize(&self.image, params));
        ticket.check()?;
        self.cache.lock().unwrap()[index] = Some((params.clone(), result.clone()));
        Ok(result)
    }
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
    loading: Worker<Source>,
    drawing: Worker<PhotoDraft>,
    source: Option<Arc<Source>>,
    ready: Option<(u64, PhotoDraft)>,
}

impl Default for PhotoWorkshop {
    fn default() -> Self {
        Self {
            loading: Worker::new(),
            drawing: Worker::new(),
            source: None,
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
    params: &VecParams,
    look: &Look,
    layer: &vectorize::VecLayer,
) -> usize {
    let uses_color = matches!(
        params.mode,
        VecMode::Colors | VecMode::Mix | VecMode::Portrait | VecMode::Topography | VecMode::Paint
    ) || (params.mode == VecMode::Sketch
        && params.sketch.inks == vectorio_core::sketch::SketchInks::Two);
    let distance = |p: &Pen| {
        p.color
            .iter()
            .zip(layer.color)
            .map(|(a, b)| (i32::from(*a) - i32::from(b)).pow(2))
            .sum::<i32>()
    };
    if uses_color {
        if let Some(i) = pens.iter().position(|pen| distance(pen) <= 36) {
            return i;
        }
    } else if let Some((i, _)) = pens.iter().enumerate().min_by_key(|(_, pen)| distance(pen)) {
        return i;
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
    pens.len() - 1
}

impl PhotoDraft {
    fn make(
        source: Arc<Source>,
        settings: Vec<PhotoSettings>,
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
        let passes: Vec<_> = source
            .passes
            .iter()
            .zip(settings)
            .map(|(pass, settings)| pass.update(settings, &base_pens))
            .collect();
        let (first, rest) = passes.split_first().ok_or("La foto no tiene ajustes.")?;
        let size = clamp(size, 5.0, 100.0, 90.0);
        let area = printable_area(&paper);
        let center = p(paper.width_mm / 2.0, paper.height_mm / 2.0);
        let visible = passes.get(selected_pass).unwrap_or(first);
        let original = visible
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
        let mut pens = base_pens.clone();
        let mut items = vec![];
        for (index, pass) in passes.iter().enumerate() {
            let res = source.vectorize(index, &pass.params, ticket)?;
            let scale = (area.width() / res.width).min(area.height() / res.height) * size / 100.0;
            let half = p(res.width * scale / 2.0, res.height * scale / 2.0);
            let ink_indices: Vec<_> = res
                .layers
                .iter()
                .map(|layer| pen_for(&mut pens, &pass.params, &pass.look, layer))
                .collect();
            let plot = if res.layers.iter().any(|layer| layer.coverage.is_some()) {
                let key = PlotKey {
                    result: 0,
                    look: pass.look.clone(),
                    scale,
                    widths: ink_indices.iter().map(|i| pens[*i].width_mm).collect(),
                };
                ticket.check()?;
                Some(photo_worker::plot_lines(&res, &key))
            } else {
                None
            };
            for (i, (layer, pen)) in res.layers.iter().zip(ink_indices).enumerate() {
                ticket.check()?;
                let style = if pass.params.mode == VecMode::Mix {
                    pass.look.screen.screen.label()
                } else {
                    pass.params.mode.label()
                };
                let layer_name = layer
                    .name
                    .map_or_else(|| (i + 1).to_string(), str::to_owned);
                let name = if rest.is_empty() {
                    format!("{} · {layer_name}", source.name)
                } else {
                    format!("{} · {style} · {layer_name}", source.name)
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
        let photo = Photo {
            id: 0,
            name: source.name.clone(),
            image: source.encoded.clone(),
            params: first.params.clone(),
            layers: rest.iter().map(|pass| pass.params.clone()).collect(),
            size_pct: size,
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
    pub fn photo_options(&self) -> PhotoOptions {
        PhotoOptions {
            styles: options(&VecMode::ALL, VecMode::label),
            fills: options(&FillStyle::ALL, FillStyle::label),
            screens: options(&TraceStyle::ALL, TraceStyle::label),
            palettes: options(&MixPalette::ALL, MixPalette::label),
        }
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
            Ok(Source::new(
                name,
                image,
                encoded,
                vec![Pass {
                    params: VecParams::default(),
                    look: Look::default(),
                }],
                90.0,
                None,
            ))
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
            })
            .collect();
        let workshop = &mut state.workshops.photo;
        workshop.cancel_drawing();
        Ok(workshop.loading.submit(move |ticket| {
            let image = photo.image.decode()?;
            ticket.check()?;
            Ok(Source::new(
                photo.name,
                image,
                photo.image,
                passes,
                photo.size_pct,
                Some(photo.id),
            ))
        }))
    }

    pub fn poll_photo_source(&self, request: u64) -> Result<Option<PhotoSourceInfo>, EngineError> {
        let mut state = self.state.lock().unwrap();
        let workshop = &mut state.workshops.photo;
        let Some(result) = workshop.loading.take(request) else {
            return Ok(None);
        };
        let source = Arc::new(result.map_err(operation)?);
        let info = PhotoSourceInfo {
            name: source.name.clone(),
            settings: source.passes.iter().map(Pass::info).collect(),
            size_percent: source.size,
            replacing: source.replacing.is_some(),
        };
        workshop.source = Some(source);
        Ok(Some(info))
    }

    pub fn request_photo(
        &self,
        settings: Vec<PhotoSettings>,
        size_percent: f64,
        selected_pass: u32,
    ) -> Result<u64, EngineError> {
        let mut state = self.state.lock().unwrap();
        let paper = state.session.doc.paper.clone();
        let pens = state.session.doc.pens.clone();
        let first = state.session.doc.next_id + 1;
        let workshop = &mut state.workshops.photo;
        let source = workshop
            .source
            .clone()
            .ok_or_else(|| operation("Abre una imagen para empezar."))?;
        if settings.len() != source.passes.len() {
            return Err(operation("Los ajustes no corresponden a esta foto."));
        }
        workshop.ready = None;
        let render = PhotoRender {
            paper,
            base_pens: pens,
            first_id: first,
            selected_pass: selected_pass as usize,
        };
        Ok(workshop
            .drawing
            .submit(move |ticket| PhotoDraft::make(source, settings, size_percent, render, ticket)))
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
