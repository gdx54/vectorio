use crate::{operation, EngineError, InkInfo, State, VectorioEngine};
use serde::{de::DeserializeOwned, Serialize};
use serde_json::Value;
use std::collections::BTreeMap;
use vectorio_core::{
    geom::{chaikin, length, simplify},
    p, Align, BBox, Document, FillStyle, FontStyle, Geometry, Item, Pen, Shape, TextSpec,
    TraceStyle, P,
};
use vectorio_engine::{
    palettes::{self, Palette},
    strokes::{self, Combine},
    Session,
};

#[derive(Clone, Copy, uniffi::Enum)]
pub enum DesignTool {
    Objects,
    Strokes,
    Draw,
    Text,
    Shape,
}

#[derive(Clone, Copy, uniffi::Record)]
pub struct DesignPoint {
    pub x: f64,
    pub y: f64,
}
impl From<P> for DesignPoint {
    fn from(v: P) -> Self {
        Self { x: v.x, y: v.y }
    }
}
impl From<DesignPoint> for P {
    fn from(v: DesignPoint) -> Self {
        p(v.x, v.y)
    }
}

#[derive(uniffi::Record)]
pub struct DesignRect {
    pub min: DesignPoint,
    pub max: DesignPoint,
}
impl From<BBox> for DesignRect {
    fn from(b: BBox) -> Self {
        Self {
            min: b.min.into(),
            max: b.max.into(),
        }
    }
}

#[derive(uniffi::Enum)]
pub enum SelectionMode {
    Replace,
    Add,
    Toggle,
    Subtract,
}

#[derive(Clone, uniffi::Enum)]
pub enum FieldValue {
    Number { value: f64 },
    Integer { value: u64 },
    Flag { value: bool },
    Text { value: String },
}

#[derive(uniffi::Record)]
pub struct FieldChoice {
    pub value: String,
    pub label: String,
}

#[derive(uniffi::Record)]
pub struct DesignField {
    pub key: String,
    pub value: FieldValue,
    pub choices: Vec<FieldChoice>,
}

#[derive(uniffi::Record)]
pub struct DesignProperties {
    pub id: u64,
    pub can_stroke: bool,
    pub can_fill: bool,
    pub position: DesignPoint,
    pub scale: f64,
    pub rotation: f64,
    pub text_frame: bool,
    pub shape: Vec<DesignField>,
    pub text: Vec<DesignField>,
    pub fill: Vec<DesignField>,
    pub trace: Vec<DesignField>,
}

#[derive(uniffi::Record)]
pub struct StrokePreview {
    pub points: Vec<DesignPoint>,
}

#[derive(uniffi::Record)]
pub struct DesignInfo {
    pub tool: DesignTool,
    pub active_ink: u32,
    pub selected: Vec<u64>,
    pub bounds: Option<DesignRect>,
    pub properties: Option<DesignProperties>,
    pub has_unlocked: bool,
    pub stroke_count: u64,
    pub selected_strokes: Vec<StrokePreview>,
    pub can_separate: bool,
    pub live_photo: Option<u64>,
    pub live_volume: Option<u64>,
}

#[derive(uniffi::Record)]
pub struct PaletteInfo {
    pub name: String,
    pub inks: Vec<InkInfo>,
    pub saved_index: Option<u32>,
}

#[derive(Clone, uniffi::Enum)]
pub enum PropertyGroup {
    Shape,
    Text,
    Fill,
    Trace,
}

#[derive(uniffi::Enum)]
pub enum DesignEdit {
    Tool {
        tool: DesignTool,
    },
    Pick {
        point: DesignPoint,
        tolerance: f64,
        mode: SelectionMode,
    },
    Marquee {
        start: DesignPoint,
        end: DesignPoint,
        mode: SelectionMode,
    },
    SelectLayer {
        id: u64,
        mode: SelectionMode,
    },
    SelectAll,
    ClearSelection,
    Cycle {
        backwards: bool,
    },
    Draw {
        points: Vec<DesignPoint>,
    },
    TextBox {
        start: DesignPoint,
        end: Option<DesignPoint>,
    },
    CreateShape {
        index: u32,
        start: DesignPoint,
        end: DesignPoint,
    },
    Translate {
        delta: DesignPoint,
    },
    Transform {
        anchor: DesignPoint,
        factor: f64,
        angle: f64,
    },
    ResizeText {
        id: u64,
        anchor: DesignPoint,
        delta: DesignPoint,
        centered: bool,
    },
    Placement {
        id: u64,
        position: DesignPoint,
        scale: f64,
        angle: f64,
    },
    Property {
        id: u64,
        group: PropertyGroup,
        key: String,
        value: FieldValue,
    },
    Rename {
        id: u64,
        name: String,
    },
    Visibility {
        id: u64,
    },
    Lock {
        id: Option<u64>,
    },
    Duplicate,
    Delete,
    Order {
        forward: bool,
        edge: bool,
    },
    Reorder {
        ids: Vec<u64>,
        anchor: Option<u64>,
    },
    Separate,
    FreezePhoto,
    AlternateText,
    ActiveInk {
        ink: u32,
    },
    ApplyInk {
        ids: Vec<u64>,
        ink: Option<u32>,
        fill: bool,
    },
    IndependentInk {
        id: u64,
        fill: bool,
    },
    WriteInk {
        index: Option<u32>,
        ink: InkInfo,
    },
    DeleteInk {
        index: u32,
    },
    Paste {
        data: String,
    },
    Paper {
        name: String,
        width: f64,
        height: f64,
        margin: f64,
    },
    ApplyPalette {
        index: u32,
        saved: bool,
    },
    SavePalette {
        index: Option<u32>,
        name: String,
        inks: Vec<InkInfo>,
    },
    DeletePalette {
        index: u32,
    },
}

impl From<vectorio_engine::session::Tool> for DesignTool {
    fn from(value: vectorio_engine::session::Tool) -> Self {
        use vectorio_engine::session::Tool::*;
        match value {
            Select => Self::Objects,
            Strokes => Self::Strokes,
            Draw => Self::Draw,
            Text => Self::Text,
            Shape => Self::Shape,
        }
    }
}

impl From<DesignTool> for vectorio_engine::session::Tool {
    fn from(value: DesignTool) -> Self {
        match value {
            DesignTool::Objects => Self::Select,
            DesignTool::Strokes => Self::Strokes,
            DesignTool::Draw => Self::Draw,
            DesignTool::Text => Self::Text,
            DesignTool::Shape => Self::Shape,
        }
    }
}

impl From<&Pen> for InkInfo {
    fn from(pen: &Pen) -> Self {
        Self {
            name: pen.name.clone(),
            custom_name: pen.custom_name,
            rgba: u32::from_le_bytes([pen.color[0], pen.color[1], pen.color[2], 255]),
            width_mm: pen.width_mm,
        }
    }
}

fn pen(info: InkInfo) -> Pen {
    let [r, g, b, _] = info.rgba.to_le_bytes();
    Pen {
        name: info.name.trim().to_owned(),
        color: [r, g, b],
        width_mm: bounded(info.width_mm, 0.05, 12.0),
        custom_name: info.custom_name,
    }
}

#[derive(Clone)]
pub(crate) struct Transaction {
    doc: Document,
    selected: Vec<u64>,
    active_ink: usize,
    strokes: std::collections::BTreeSet<strokes::StrokeId>,
}

impl Transaction {
    fn capture(session: &Session) -> Self {
        Self {
            doc: session.doc.clone(),
            selected: session.selection(),
            active_ink: session.active_pen,
            strokes: session.stroke_selection.ids.clone(),
        }
    }

    fn restore(self, session: &mut Session) {
        session.doc = self.doc;
        session.set_selection(self.selected);
        session.active_pen = self.active_ink;
        session.stroke_selection.ids = self.strokes;
        session.stroke_selection.index.invalidate();
    }
}

#[uniffi::export]
impl VectorioEngine {
    pub fn shape_names(&self) -> Vec<String> {
        Shape::presets()
            .iter()
            .map(|shape| shape.label().to_owned())
            .collect()
    }
    pub fn design_info(&self) -> DesignInfo {
        info(&self.state.lock().unwrap().session)
    }
    pub fn design_edit(&self, edit: DesignEdit) -> Result<(), EngineError> {
        let mut state = self.state.lock().unwrap();
        state.edit(edit)?;
        let in_transaction = state.transaction.is_some();
        state.session.track_changes(in_transaction);
        Ok(())
    }

    pub fn begin_design_edit(&self) {
        let mut state = self.state.lock().unwrap();
        if state.transaction.is_none() {
            state.transaction = Some(Transaction::capture(&state.session));
        }
    }

    pub fn commit_design_edit(&self) {
        let mut state = self.state.lock().unwrap();
        state.transaction.take();
        state.session.track_changes(false);
    }

    pub fn cancel_design_edit(&self) {
        let mut state = self.state.lock().unwrap();
        if let Some(transaction) = state.transaction.take() {
            transaction.restore(&mut state.session);
            state.session.track_changes(false);
        }
    }

    pub fn design_clipboard(&self) -> Option<String> {
        let state = self.state.lock().unwrap();
        let ids = state.session.selection();
        if ids.is_empty() {
            return None;
        }
        let mut doc = state.session.doc.clone();
        doc.items.retain(|item| ids.contains(&item.id));
        clean_bindings(&mut doc);
        Some(doc.to_json())
    }

    pub fn design_palettes(&self) -> Vec<PaletteInfo> {
        let state = self.state.lock().unwrap();
        palettes::presets()
            .iter()
            .map(|palette| palette_info(palette, None))
            .chain(
                state
                    .palettes
                    .saved
                    .iter()
                    .enumerate()
                    .map(|(i, palette)| palette_info(palette, Some(i as u32))),
            )
            .collect()
    }
}

fn palette_info(palette: &Palette, saved_index: Option<u32>) -> PaletteInfo {
    PaletteInfo {
        name: palette.name.clone(),
        inks: palette.pens.iter().map(InkInfo::from).collect(),
        saved_index,
    }
}

impl State {
    fn edit(&mut self, edit: DesignEdit) -> Result<(), EngineError> {
        let s = &mut self.session;
        let ids = s.selection();
        match edit {
            DesignEdit::Tool { tool } => s.choose_tool(tool.into()),
            DesignEdit::Pick {
                point,
                tolerance,
                mode,
            } => pick(s, point.into(), bounded(tolerance, 0.01, 20.0), mode),
            DesignEdit::Marquee { start, end, mode } => marquee(s, start.into(), end.into(), mode),
            DesignEdit::SelectLayer { id, mode } => {
                s.choose_tool(DesignTool::Objects.into());
                select(s, vec![id], mode);
            }
            DesignEdit::SelectAll => {
                if is_strokes(s) {
                    s.stroke_selection.select_all(&s.doc);
                } else {
                    s.set_selection(
                        s.doc
                            .items
                            .iter()
                            .filter(|item| item.visible)
                            .map(|item| item.id)
                            .collect(),
                    );
                }
            }
            DesignEdit::ClearSelection => {
                s.set_selection(vec![]);
            }
            DesignEdit::Cycle { backwards } => {
                let visible: Vec<_> = s
                    .doc
                    .items
                    .iter()
                    .rev()
                    .filter(|item| item.visible)
                    .map(|item| item.id)
                    .collect();
                if !visible.is_empty() {
                    let i = visible.iter().position(|id| Some(*id) == s.selected);
                    let next = i.map_or(if backwards { visible.len() - 1 } else { 0 }, |i| {
                        (i + if backwards { visible.len() - 1 } else { 1 }) % visible.len()
                    });
                    s.set_selection(vec![visible[next]]);
                }
            }
            DesignEdit::Draw { points } => add_draw(s, points),
            DesignEdit::TextBox { start, end } => add_text(s, start.into(), end.map(P::from)),
            DesignEdit::CreateShape { index, start, end } => {
                add_shape(s, index as usize, start.into(), end.into())
            }
            DesignEdit::Translate { delta } => {
                let delta = bounded_point(delta);
                if is_strokes(s) {
                    s.stroke_selection.move_by(&mut s.doc, delta);
                } else {
                    for item in unlocked(s, &ids) {
                        item.place.pos = item.place.pos + delta;
                    }
                }
            }
            DesignEdit::Transform {
                anchor,
                factor,
                angle,
            } => {
                let anchor = bounded_point(anchor);
                for item in unlocked(s, &ids) {
                    let factor = bounded(factor, 0.01 / item.place.scale, 100.0 / item.place.scale);
                    item.place = item
                        .place
                        .around(anchor, factor, bounded(angle, -360.0, 360.0));
                }
            }
            DesignEdit::ResizeText {
                id,
                anchor,
                delta,
                centered,
            } => {
                if let Some(item) = unlocked(s, &[id]).next() {
                    let old_anchor = item.place.inverse(anchor.into());
                    let vector = bounded_point(delta).rotate(-item.place.rotation_deg.to_radians())
                        * (1.0 / item.place.scale);
                    if let Geometry::Text(spec) = &mut item.geometry {
                        let w = spec.wrap_mm;
                        let h = spec.frame_height_mm;
                        let x = if old_anchor.x < w * 0.25 {
                            1.0
                        } else if old_anchor.x > w * 0.75 {
                            -1.0
                        } else {
                            0.0
                        };
                        let y = if old_anchor.y < h * 0.25 {
                            1.0
                        } else if old_anchor.y > h * 0.75 {
                            -1.0
                        } else {
                            0.0
                        };
                        let multiplier = if centered { 2.0 } else { 1.0 };
                        spec.wrap_mm = bounded(w + x * vector.x * multiplier, 8.0, 2000.0);
                        spec.frame_height_mm = bounded(h + y * vector.y * multiplier, 8.0, 2000.0);
                        let offset = p(
                            if centered {
                                (w - spec.wrap_mm) / 2.0
                            } else if x < 0.0 {
                                w - spec.wrap_mm
                            } else {
                                0.0
                            },
                            if centered {
                                (h - spec.frame_height_mm) / 2.0
                            } else if y < 0.0 {
                                h - spec.frame_height_mm
                            } else {
                                0.0
                            },
                        );
                        item.place.pos = item.place.apply(offset);
                    }
                }
            }
            DesignEdit::Placement {
                id,
                position,
                scale,
                angle,
            } => {
                if let Some(item) = unlocked(s, &[id]).next() {
                    item.place.pos = bounded_point(position);
                    item.place.scale = bounded(scale, 0.01, 100.0);
                    item.place.rotation_deg = bounded(angle, -360.0, 360.0);
                }
            }
            DesignEdit::Property {
                id,
                group,
                key,
                value,
            } => {
                if let Some(item) = unlocked(s, &[id]).next() {
                    property(item, group, &key, value);
                }
            }
            DesignEdit::Rename { id, name } => {
                if let Some(item) = s.doc.get_mut(id).filter(|_| !name.trim().is_empty()) {
                    item.name = name.trim().chars().take(256).collect();
                }
            }
            DesignEdit::Visibility { id } => {
                if let Some(item) = s.doc.get_mut(id) {
                    item.visible = !item.visible;
                }
            }
            DesignEdit::Lock { id } => {
                let lock_ids = id.map_or(ids, |id| vec![id]);
                let lock = lock_ids
                    .iter()
                    .any(|id| s.doc.get(*id).is_some_and(|item| !item.locked));
                for item in s
                    .doc
                    .items
                    .iter_mut()
                    .filter(|item| lock_ids.contains(&item.id))
                {
                    item.locked = lock;
                }
            }
            DesignEdit::Duplicate => s.duplicate_selected(),
            DesignEdit::Delete => {
                if is_strokes(s) {
                    s.stroke_selection.delete(&mut s.doc);
                } else {
                    s.delete_selected();
                }
            }
            DesignEdit::Order { forward, edge } => s.reorder_selection(forward, edge),
            DesignEdit::Reorder { ids, anchor } => {
                let anchor = anchor.map(|id| (id, true)).or_else(|| {
                    s.doc
                        .items
                        .iter()
                        .find(|item| !ids.contains(&item.id) || item.locked)
                        .map(|item| (item.id, false))
                });
                s.doc.move_items(&ids, anchor);
            }
            DesignEdit::Separate => {
                let ids = s
                    .stroke_selection
                    .separate(&mut s.doc, |name| format!("{name} · separado"));
                if !ids.is_empty() {
                    s.set_selection(ids);
                }
            }
            DesignEdit::FreezePhoto => {
                if let Some(id) = s.stroke_selection.live.take() {
                    strokes::freeze_live(&mut s.doc, id);
                }
            }
            DesignEdit::AlternateText => {
                for item in unlocked(s, &ids) {
                    if let Geometry::Text(spec) = &mut item.geometry {
                        spec.seed = spec.seed.wrapping_add(1);
                    }
                }
            }
            DesignEdit::ActiveInk { ink } => {
                if (ink as usize) < s.doc.pens.len() {
                    s.active_pen = ink as usize;
                }
            }
            DesignEdit::ApplyInk { ids, ink, fill } => {
                for id in ids {
                    if let Some(ink) = ink {
                        s.doc.assign_pen(id, ink as usize, fill);
                    } else if let Some(item) = unlocked(s, &[id]).next() {
                        if fill && !item.is_screened() {
                            item.fill.style = FillStyle::None;
                        } else if !fill {
                            item.stroke = None;
                        }
                    }
                }
            }
            DesignEdit::IndependentInk { id, fill } => {
                if let Some(index) = s.doc.isolate_ink(id, fill) {
                    s.active_pen = index;
                }
            }
            DesignEdit::WriteInk { index, ink } => {
                let pen = pen(ink);
                if let Some(index) = index {
                    if let Some(old) = s.doc.pens.get_mut(index as usize) {
                        *old = pen;
                    }
                } else if s.doc.pens.len() < palettes::MAX_INKS {
                    s.doc.pens.push(pen);
                }
            }
            DesignEdit::DeleteInk { index } => s.remove_pen(index as usize),
            DesignEdit::Paste { data } => paste(s, &data)?,
            DesignEdit::Paper {
                name,
                width,
                height,
                margin,
            } => {
                let paper = &mut s.doc.paper;
                paper.name = name;
                paper.width_mm = bounded(width, 10.0, 5000.0);
                paper.height_mm = bounded(height, 10.0, 5000.0);
                paper.margin_mm = bounded(margin, 0.0, paper.width_mm.min(paper.height_mm) * 0.49);
            }
            DesignEdit::ApplyPalette { index, saved } => {
                let presets;
                let list = if saved {
                    &self.palettes.saved
                } else {
                    presets = palettes::presets();
                    &presets
                };
                if let Some(palette) = list.get(index as usize) {
                    palette.apply(&mut s.doc);
                }
            }
            DesignEdit::SavePalette { index, name, inks } => {
                self.palettes
                    .store(
                        index.map(|i| i as usize),
                        Palette {
                            name,
                            pens: inks.into_iter().map(pen).collect(),
                        },
                    )
                    .map_err(operation)?;
            }
            DesignEdit::DeletePalette { index } => {
                self.palettes.remove(index as usize).map_err(operation)?
            }
        }
        s.stroke_selection.index.invalidate();
        Ok(())
    }
}

fn bounded(value: f64, min: f64, max: f64) -> f64 {
    if value.is_finite() {
        value.clamp(min, max)
    } else {
        min
    }
}

fn bounded_point(value: DesignPoint) -> P {
    p(
        bounded(value.x, -10000.0, 10000.0),
        bounded(value.y, -10000.0, 10000.0),
    )
}

fn is_strokes(s: &Session) -> bool {
    matches!(DesignTool::from(s.tool), DesignTool::Strokes)
}

fn unlocked<'a>(s: &'a mut Session, ids: &'a [u64]) -> impl Iterator<Item = &'a mut Item> {
    s.doc
        .items
        .iter_mut()
        .filter(|it| !it.locked && ids.contains(&it.id))
}

fn select(s: &mut Session, hits: Vec<u64>, mode: SelectionMode) {
    let mut ids = if matches!(mode, SelectionMode::Replace) {
        Vec::new()
    } else {
        s.selection()
    };
    for hit in hits.into_iter().filter(|id| s.doc.get(*id).is_some()) {
        match (&mode, ids.iter().position(|id| *id == hit)) {
            (SelectionMode::Toggle | SelectionMode::Subtract, Some(index)) => {
                ids.remove(index);
            }
            (SelectionMode::Replace | SelectionMode::Add | SelectionMode::Toggle, None) => {
                ids.push(hit)
            }
            _ => {}
        }
    }
    s.set_selection(ids);
}

fn pick(s: &mut Session, point: P, tol: f64, mode: SelectionMode) {
    if is_strokes(s) {
        let selection = &mut s.stroke_selection;
        selection.index.refresh(&s.doc);
        let hit = selection.index.nearest(&s.doc, point, tol);
        match mode {
            SelectionMode::Replace | SelectionMode::Toggle => {
                selection.pick(hit, matches!(mode, SelectionMode::Toggle))
            }
            SelectionMode::Add => selection.combine(hit, Combine::Add),
            SelectionMode::Subtract => selection.combine(hit, Combine::Remove),
        }
        selection.live = hit
            .is_none()
            .then(|| strokes::live_photo_at(&s.doc, point, tol))
            .flatten();
    } else {
        let hit = s
            .doc
            .items
            .iter()
            .rev()
            .find(|it| it.visible && it.hit(point, tol))
            .map(|it| it.id);
        select(s, hit.into_iter().collect(), mode);
    }
}

fn marquee(s: &mut Session, a: P, b: P, mode: SelectionMode) {
    if is_strokes(s) {
        let selection = &mut s.stroke_selection;
        selection.index.refresh(&s.doc);
        let hits = selection.index.in_rect(&s.doc, a, b);
        selection.combine(
            hits,
            match mode {
                SelectionMode::Replace => Combine::Replace,
                SelectionMode::Subtract => Combine::Remove,
                _ => Combine::Add,
            },
        );
        return;
    }
    let rect = rectangle(a, b);
    let ids = s
        .doc
        .items
        .iter()
        .filter(|it| it.visible)
        .filter(|it| {
            let bb = it.bbox();
            !bb.is_empty()
                && rect.min.x <= bb.max.x
                && rect.max.x >= bb.min.x
                && rect.min.y <= bb.max.y
                && rect.max.y >= bb.min.y
        })
        .map(|it| it.id)
        .collect();
    select(s, ids, mode);
}

fn rectangle(a: P, b: P) -> BBox {
    BBox {
        min: p(a.x.min(b.x), a.y.min(b.y)),
        max: p(a.x.max(b.x), a.y.max(b.y)),
    }
}

fn add(s: &mut Session, name: &str, geometry: Geometry, origin: P) {
    let mut item = Item::new(name, geometry, origin);
    item.stroke = Some(s.active_pen);
    item.fill.pen = s.active_pen;
    s.add_item(item);
}

fn add_draw(s: &mut Session, points: Vec<DesignPoint>) {
    let input: Vec<_> = points
        .into_iter()
        .take(200_000)
        .map(bounded_point)
        .collect();
    if input.len() < 2 {
        return;
    }
    let closed =
        input.len() > 8 && input[0].dist(*input.last().unwrap()) < 3.0 && length(&input) > 15.0;
    let mut line = simplify(&input, 0.2);
    if closed {
        line.pop();
    }
    let mut line = chaikin(&line, 2, closed);
    if line.len() < 2 {
        return;
    }
    if closed {
        line.push(line[0]);
    }
    let center = BBox::of([&line]).center();
    for q in &mut line {
        *q = *q - center;
    }
    add(
        s,
        "Trazo",
        Geometry::Path {
            lines: vec![line],
            closed,
        },
        center,
    );
}

fn add_text(s: &mut Session, start: P, end: Option<P>) {
    let bounds = end.map(|end| rectangle(start, end));
    let spec = TextSpec {
        text: String::new(),
        size_mm: 4.0,
        seed: s.doc.next_id,
        padding_mm: 2.0,
        hyphenate: true,
        wrap_mm: bounds.map_or(80.0, |b| b.width().max(20.0)),
        frame_height_mm: bounds.map_or(36.0, |b| b.height().max(15.0)),
        ..TextSpec::default()
    };
    add(
        s,
        "Caja de texto",
        Geometry::Text(spec),
        bounds.map_or(start, |b| b.min),
    );
    s.choose_tool(DesignTool::Objects.into());
}

fn add_shape(s: &mut Session, index: usize, start: P, end: P) {
    let Some(mut shape) = Shape::presets().into_iter().nth(index) else {
        return;
    };
    let bounds = rectangle(start, end);
    let mut center = start;
    if bounds.width().max(bounds.height()) >= 2.0 {
        shape.fit(bounds.width(), bounds.height());
        center = bounds.center();
    }
    add(s, shape.label(), Geometry::Shape(shape), center);
    s.choose_tool(DesignTool::Objects.into());
}

fn clean_bindings(doc: &mut Document) {
    let ids: std::collections::HashSet<_> = doc.items.iter().map(|it| it.id).collect();
    for volume in &mut doc.volumes {
        volume.bindings.retain(|b| ids.contains(&b.item));
    }
    for recipe in &mut doc.generated {
        recipe.parts.retain(|_, id| ids.contains(id));
    }
}

fn paste(session: &mut Session, data: &str) -> Result<(), EngineError> {
    let source = Document::from_json(data).map_err(operation)?;
    let doc = &mut session.doc;
    let palette = Palette {
        name: String::new(),
        pens: source.pens,
    };
    let pen_map = palette.apply(doc);
    let offset = p(8.0, 8.0);
    let mut groups = BTreeMap::new();
    for photo in source.photos {
        groups.insert(photo.id, doc.add_photo(photo));
    }
    let mut ids = BTreeMap::new();
    let mut selection = Vec::new();
    for item in &source.items {
        let mut copy = item.clone();
        copy.stroke = item.stroke.and_then(|i| pen_map.get(i).copied());
        copy.fill.pen = pen_map.get(item.fill.pen).copied().unwrap_or(0);
        copy.place.pos = copy.place.pos + offset;
        copy.group = item.group.and_then(|id| groups.get(&id).copied());
        let id = doc.add(copy);
        ids.insert(item.id, id);
        selection.push(id);
    }
    for mut recipe in source.generated {
        let old = recipe.id;
        recipe.id = doc.next_id;
        doc.next_id += 1;
        recipe.placement.pos = recipe.placement.pos + offset;
        for ink in recipe.inks.values_mut() {
            *ink = ink.and_then(|index| pen_map.get(index).copied());
        }
        recipe.parts.retain(|_, id| {
            ids.get(id).is_some_and(|next| {
                *id = *next;
                true
            })
        });
        groups.insert(old, recipe.id);
        doc.generated.push(recipe);
    }
    for mut volume in source.volumes {
        let old = volume.id;
        volume.id = doc.next_id;
        doc.next_id += 1;
        volume.placement.pos = volume.placement.pos + offset;
        volume.bindings.retain_mut(|binding| {
            ids.get(&binding.item).is_some_and(|next| {
                binding.item = *next;
                true
            })
        });
        groups.insert(old, volume.id);
        doc.volumes.push(volume);
    }
    for item in &source.items {
        if let Some(copy) = doc.get_mut(ids[&item.id]) {
            copy.group = item.group.and_then(|id| groups.get(&id).copied());
        }
    }
    session.set_selection(selection);
    Ok(())
}

fn choices<T: Serialize>(values: impl IntoIterator<Item = (T, &'static str)>) -> Vec<FieldChoice> {
    values
        .into_iter()
        .filter_map(|(value, label)| {
            Some(FieldChoice {
                value: serde_json::to_value(value).ok()?.as_str()?.to_owned(),
                label: label.to_owned(),
            })
        })
        .collect()
}

fn variants(group: &PropertyGroup, key: &str) -> Vec<FieldChoice> {
    match (group, key) {
        (PropertyGroup::Text, "style") => choices(FontStyle::ALL.map(|i| (i, i.label()))),
        (PropertyGroup::Text, "align") => choices([
            (Align::Left, "Izquierda"),
            (Align::Center, "Centro"),
            (Align::Right, "Derecha"),
            (Align::Justify, "Justificado"),
        ]),
        (PropertyGroup::Fill, "style") => choices(FillStyle::ALL.map(|i| (i, i.label()))),
        (PropertyGroup::Trace, "style") => choices(TraceStyle::ALL.map(|i| (i, i.label()))),
        (PropertyGroup::Trace, "dot_shape") => {
            choices(vectorio_core::DotShape::ALL.map(|i| (i, i.label())))
        }
        (PropertyGroup::Trace, "vibe") => choices(vectorio_core::Vibe::ALL.map(|i| (i, i.label()))),
        _ => vec![],
    }
}

fn fields(value: &Value, group: PropertyGroup) -> Vec<DesignField> {
    let Some(map) = value.as_object() else {
        return vec![];
    };
    let mut result: Vec<_> = map
        .iter()
        .filter_map(|(key, value)| {
            if key == "pen" || key == "seed" {
                return None;
            }
            let value = match value {
                Value::Number(n) => n
                    .as_u64()
                    .map(|value| FieldValue::Integer { value })
                    .unwrap_or_else(|| FieldValue::Number {
                        value: n.as_f64().unwrap_or_default(),
                    }),
                Value::String(value) => FieldValue::Text {
                    value: value.clone(),
                },
                Value::Bool(value) => FieldValue::Flag { value: *value },
                _ => return None,
            };
            Some(DesignField {
                key: key.clone(),
                value,
                choices: variants(&group, key),
            })
        })
        .collect();
    if let Some(center) = map.get("center").and_then(Value::as_array) {
        for (index, key) in ["center_x", "center_y"].into_iter().enumerate() {
            if let Some(value) = center.get(index).and_then(Value::as_f64) {
                result.push(DesignField {
                    key: key.to_owned(),
                    value: FieldValue::Number { value },
                    choices: vec![],
                });
            }
        }
    }
    result
}

fn as_json(value: impl Serialize) -> Value {
    serde_json::to_value(value).unwrap_or_default()
}

fn update(value: &mut Value, key: &str, change: FieldValue) {
    if ["seed", "pen"].contains(&key) {
        return;
    }
    if key == "center_x" || key == "center_y" {
        if let FieldValue::Number { value: coordinate } = change {
            if let Some(center) = value.get_mut("center").and_then(Value::as_array_mut) {
                if let Some(component) = center.get_mut(usize::from(key == "center_y")) {
                    *component = as_json(bounded(coordinate, 0.0, 1.0));
                }
            }
        }
        return;
    }
    let Some(current) = value.get_mut(key) else {
        return;
    };
    let nonnegative = key.ends_with("_mm") && !["echo_mm"].contains(&key)
        || [
            "w",
            "h",
            "r",
            "rx",
            "ry",
            "radius",
            "size",
            "offset",
            "inner",
            "outer",
            "line_height",
            "turns",
            "jitter",
            "tone",
            "weight",
        ]
        .contains(&key);
    let next = match change {
        FieldValue::Number { value } if current.is_f64() => {
            let min = if [
                "w",
                "h",
                "rx",
                "ry",
                "r",
                "inner",
                "outer",
                "size",
                "size_mm",
                "spacing_mm",
                "line_height",
                "turns",
            ]
            .contains(&key)
            {
                0.1
            } else if key == "tone_curve" {
                -1.0
            } else if nonnegative || ["dash_vary", "phase", "tone_floor"].contains(&key) {
                0.0
            } else {
                -2000.0
            };
            let max = if [
                "tone",
                "tone_curve",
                "tone_floor",
                "dash_vary",
                "phase",
                "weight",
            ]
            .contains(&key)
            {
                1.0
            } else if key == "turns" {
                60.0
            } else {
                2000.0
            };
            as_json(bounded(value, min, max))
        }
        FieldValue::Integer { value } if current.is_u64() => {
            let (min, max) = match key {
                "sides" | "points" => (3, 128),
                "d" | "n" | "a" | "b" | "big_r" | "small_r" => (1, 150),
                "passes" => (1, 4),
                _ => (0, 1000),
            };
            as_json(value.clamp(min, max))
        }
        FieldValue::Text { value } if current.is_string() => {
            as_json(value.chars().take(100_000).collect::<String>())
        }
        FieldValue::Flag { value } if current.is_boolean() => as_json(value),
        _ => return,
    };
    *current = next;
}

fn patch<T: Serialize + DeserializeOwned>(
    target: &mut T,
    key: &str,
    change: FieldValue,
    nested_shape: bool,
) {
    let mut json = as_json(&*target);
    if nested_shape {
        if let Some(fields) = json.as_object_mut().and_then(|obj| obj.values_mut().next()) {
            update(fields, key, change);
        }
    } else {
        update(&mut json, key, change);
    }
    if let Ok(updated) = serde_json::from_value(json) {
        *target = updated;
    }
}

fn property(item: &mut Item, group: PropertyGroup, key: &str, change: FieldValue) {
    match group {
        PropertyGroup::Shape => {
            if let Geometry::Shape(shape) = &mut item.geometry {
                patch(shape, key, change, true);
            }
        }
        PropertyGroup::Text => {
            if let Geometry::Text(spec) = &mut item.geometry {
                patch(spec, key, change, false);
                if key == "text" {
                    spec.page = 0;
                }
            }
        }
        PropertyGroup::Fill => patch(&mut item.fill, key, change, false),
        PropertyGroup::Trace => {
            if let Some(traced) = item.traced_mut() {
                patch(&mut traced.trace, key, change, false);
            } else {
                patch(&mut item.fill.trace, key, change, false);
            }
        }
    }
}

pub(crate) fn info(session: &Session) -> DesignInfo {
    let selected = session.selection();
    let mut box_ = BBox::empty();
    let mut has_unlocked = false;
    for id in &selected {
        if let Some(item) = session.doc.get(*id) {
            if item.visible {
                box_.union(&item.bbox());
            }
            has_unlocked |= !item.locked;
        }
    }
    let properties = session.selected_item().map(|item| {
        let shape = if let Geometry::Shape(shape) = &item.geometry {
            as_json(shape)
                .as_object()
                .and_then(|outer| outer.values().next())
                .map(|inside| fields(inside, PropertyGroup::Shape))
                .unwrap_or_default()
        } else {
            vec![]
        };
        let text = if let Geometry::Text(spec) = &item.geometry {
            fields(&as_json(spec), PropertyGroup::Text)
        } else {
            vec![]
        };
        let can_fill = item.is_fillable() || item.is_screened();
        let fill = if can_fill && !item.is_screened() {
            fields(&as_json(&item.fill), PropertyGroup::Fill)
        } else {
            vec![]
        };
        let trace = if let Some(traced) = item.traced() {
            fields(&as_json(&traced.trace), PropertyGroup::Trace)
        } else if item.fill.style == FillStyle::Trace {
            fields(&as_json(&item.fill.trace), PropertyGroup::Trace)
        } else {
            vec![]
        };
        DesignProperties {
            id: item.id,
            can_stroke: !item.is_screened(),
            can_fill,
            position: item.place.pos.into(),
            scale: item.place.scale,
            rotation: item.place.rotation_deg,
            text_frame: matches!(&item.geometry, Geometry::Text(spec) if spec.is_frame()),
            shape,
            text,
            fill,
            trace,
        }
    });
    let selected_strokes = session
        .stroke_selection
        .ids
        .iter()
        .filter_map(|id| {
            let item = session.doc.get(id.0)?;
            let line = strokes::lines(item)?.get(id.1)?;
            Some(StrokePreview {
                points: line.iter().map(|p| item.place.apply(*p).into()).collect(),
            })
        })
        .collect::<Vec<_>>();
    let selected_group = selected.first()
        .and_then(|id| session.doc.get(*id))
        .and_then(|item| item.group)
        .filter(|group| selected.iter().all(|id| session.doc.get(*id).and_then(|item| item.group) == Some(*group)));
    let live_photo = session.stroke_selection.live.or_else(|| selected_group.filter(|id| session.doc.photo(*id).is_some()));
    let live_volume = selected_group.filter(|id| session.doc.volume(*id).is_some());
    DesignInfo {
        tool: session.tool.into(),
        active_ink: session.active_pen as u32,
        selected,
        bounds: (!box_.is_empty()).then(|| box_.into()),
        properties,
        has_unlocked,
        stroke_count: selected_strokes.len() as u64,
        selected_strokes,
        can_separate: session.stroke_selection.can_separate(&session.doc),
        live_photo,
        live_volume,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{
        path::Path,
        sync::{Arc, Mutex},
    };

    fn engine() -> VectorioEngine {
        VectorioEngine {
            state: Mutex::new(State {
                session: Session::new(Document::default(), Arc::new(|| {})),
                preferences: Default::default(),
                recovery: Default::default(),
                recovery_dir: None,
                recovered_from: None,
                transaction: None,
                palettes: Default::default(),
                workshops: crate::workshops::Workshops::new(Arc::new(|| {})),
            }),
        }
    }

    fn line_doc(engine: &VectorioEngine) -> u64 {
        let mut state = engine.state.lock().unwrap();
        let geometry = Geometry::Path {
            closed: false,
            lines: vec![
                vec![p(4.0, 5.0), p(12.0, 5.0)],
                vec![p(4.0, 15.0), p(12.0, 15.0)],
            ],
        };
        let id = state
            .session
            .add_item(Item::new("Trazo", geometry, p(0.0, 0.0)));
        state.session.track_changes(false);
        id
    }

    #[test]
    fn transaction_groups_moves_and_cancel_preserves_document_and_history() {
        let engine = engine();
        let id = line_doc(&engine);
        engine.begin_design_edit();
        for _ in 0..3 {
            engine
                .design_edit(DesignEdit::Translate {
                    delta: p(1.0, 2.0).into(),
                })
                .unwrap();
            engine.refresh();
        }
        engine.commit_design_edit();
        assert_eq!(engine.state.lock().unwrap().session.undo_depth(), 2);
        engine.undo();
        assert_eq!(
            engine
                .state
                .lock()
                .unwrap()
                .session
                .doc
                .get(id)
                .unwrap()
                .place
                .pos,
            p(0.0, 0.0)
        );
        engine.redo();
        assert_eq!(
            engine
                .state
                .lock()
                .unwrap()
                .session
                .doc
                .get(id)
                .unwrap()
                .place
                .pos,
            p(3.0, 6.0)
        );
        engine.begin_design_edit();
        engine
            .design_edit(DesignEdit::Translate {
                delta: p(6.0, 7.0).into(),
            })
            .unwrap();
        engine.cancel_design_edit();
        let state = engine.state.lock().unwrap();
        assert_eq!(state.session.doc.get(id).unwrap().place.pos, p(3.0, 6.0));
        assert_eq!(state.session.undo_depth(), 2);
    }

    #[test]
    fn picks_a_single_stroke_and_separates_it_from_the_other() {
        let engine = engine();
        let id = line_doc(&engine);
        engine
            .design_edit(DesignEdit::Tool {
                tool: DesignTool::Strokes,
            })
            .unwrap();
        engine
            .design_edit(DesignEdit::Pick {
                point: p(8.0, 5.0).into(),
                tolerance: 1.0,
                mode: SelectionMode::Replace,
            })
            .unwrap();
        let info = engine.design_info();
        assert_eq!(info.stroke_count, 1);
        assert!(info.can_separate);
        engine.design_edit(DesignEdit::Separate).unwrap();
        let state = engine.state.lock().unwrap();
        assert_eq!(state.session.doc.items.len(), 2);
        assert_eq!(
            strokes::lines(state.session.doc.get(id).unwrap())
                .unwrap()
                .len(),
            1
        );
    }

    #[test]
    fn making_an_ink_independent_preserves_other_objects_and_the_selection() {
        let engine = engine();
        let id = line_doc(&engine);
        engine.design_edit(DesignEdit::Duplicate).unwrap();
        let duplicate = engine.design_info().selected[0];
        let index = engine.state.lock().unwrap().session.doc.pens.len();
        engine
            .design_edit(DesignEdit::IndependentInk {
                id: duplicate,
                fill: false,
            })
            .unwrap();
        let ink = InkInfo {
            name: "Otra tinta".into(),
            rgba: 0xff773311,
            width_mm: 0.65,
            custom_name: true,
        };
        engine
            .design_edit(DesignEdit::WriteInk {
                index: Some(index as u32),
                ink,
            })
            .unwrap();
        assert_eq!(engine.design_info().selected, vec![duplicate]);
        let state = engine.state.lock().unwrap();
        assert_eq!(state.session.doc.get(id).unwrap().stroke, Some(0));
        assert_eq!(
            state.session.doc.get(duplicate).unwrap().stroke,
            Some(index)
        );
        assert_eq!(state.session.doc.pens[index].color, [0x11, 0x33, 0x77]);
    }

    #[test]
    fn drawing_text_and_shapes_can_be_copied_and_saved_as_a_normal_project() {
        let engine = engine();
        engine
            .design_edit(DesignEdit::Draw {
                points: vec![p(10.0, 10.0).into(), p(20.0, 22.0).into()],
            })
            .unwrap();
        engine
            .design_edit(DesignEdit::CreateShape {
                index: 0,
                start: p(30.0, 30.0).into(),
                end: p(50.0, 60.0).into(),
            })
            .unwrap();
        engine
            .design_edit(DesignEdit::TextBox {
                start: p(70.0, 70.0).into(),
                end: None,
            })
            .unwrap();
        let id = engine.design_info().selected[0];
        engine
            .design_edit(DesignEdit::Property {
                id,
                group: PropertyGroup::Text,
                key: "text".into(),
                value: FieldValue::Text {
                    value: "Vectorio".into(),
                },
            })
            .unwrap();
        engine.design_edit(DesignEdit::SelectAll).unwrap();
        engine
            .design_edit(DesignEdit::Paste {
                data: engine.design_clipboard().unwrap(),
            })
            .unwrap();
        let folder = tempfile::tempdir().unwrap();
        let target = folder.path().join("dibujo.vectorio");
        engine
            .save_project(target.to_string_lossy().into_owned())
            .unwrap();
        let reopened = Session::read_document(Path::new(&target)).unwrap();
        assert_eq!(reopened.items.len(), 6);
        for item in reopened
            .items
            .iter()
            .filter(|item| matches!(item.geometry, Geometry::Text(_)))
        {
            let Geometry::Text(spec) = &item.geometry else {
                unreachable!()
            };
            assert_eq!(spec.text, "Vectorio");
        }
    }
}
