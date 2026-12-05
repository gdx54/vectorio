//! Estado de un documento, historial y cálculo de sus trazos.
use crate::{files, strokes, Wake};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{mpsc, Arc};
use vectorio_core::optimize::{self, Stats};
use vectorio_core::trace::{TraceKey, Traced};
use vectorio_core::{svg_in, svg_out, Document, Geometry, Item, PlotLayer, Polyline, Shared, P};

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Tool {
    Select,
    Strokes,
    Draw,
    Text,
    Shape,
}

/// Resultado de convertir el documento en capas de plotter.
#[derive(Default)]
pub struct Rendered {
    pub rev: u64,
    pub layers: Vec<PlotLayer>,
    pub stats: Stats,
    /// Trazos de cada objeto tal como estaba al calcularlos, para dibujarlo en el lienzo
    /// (si el objeto se ha movido desde entonces se transforma sin recalcular).
    pub items: HashMap<u64, ItemPlot>,
}

pub struct ItemPlot {
    pub snapshot: Item,
    pub parts: Vec<(usize, Vec<Polyline>)>,
}

#[derive(Debug)]
pub enum SvgImportError {
    Read(std::io::Error),
    Invalid(String),
    Empty,
}

pub struct Session {
    pub doc: Document,
    pub file: Option<PathBuf>,
    saved: Document,
    recovered: bool,
    committed: Document,
    shown: Document,
    history: Vec<Document>,
    future: Vec<Document>,
    pub rev: u64,
    pub rendered: Rendered,
    job: Option<mpsc::Receiver<Rendered>>,
    trace_jobs: HashMap<u64, (TraceKey, mpsc::Receiver<Vec<Polyline>>)>,
    pub selected: Option<u64>,
    also: Vec<u64>,
    also_anchor: Option<u64>,
    pub active_pen: usize,
    pub stroke_selection: strokes::Selection,
    pub tool: Tool,
    pub pen_focus: bool,
    wake: Wake,
}

impl Default for Session {
    fn default() -> Self {
        Self::new(Document::default(), Arc::new(|| {}))
    }
}

impl Session {
    pub fn new(doc: Document, wake: Wake) -> Self {
        Self {
            saved: doc.clone(),
            recovered: false,
            committed: doc.clone(),
            shown: doc.clone(),
            doc,
            file: None,
            history: vec![],
            future: vec![],
            rev: 1,
            rendered: Rendered::default(),
            job: None,
            trace_jobs: HashMap::new(),
            selected: None,
            also: vec![],
            also_anchor: None,
            active_pen: 0,
            stroke_selection: strokes::Selection::default(),
            tool: Tool::Select,
            pen_focus: false,
            wake,
        }
    }

    /// Empieza otro historial. Los receptores anteriores se descartan con la sesión.
    pub fn replace_document(&mut self, doc: Document, file: Option<PathBuf>) {
        let rev = self.rev.wrapping_add(1);
        let active_pen = self.active_pen.min(doc.pens.len().saturating_sub(1));
        *self = Self::new(doc, self.wake.clone());
        self.file = file;
        self.rev = rev;
        self.active_pen = active_pen;
    }

    pub fn mark_recovered(&mut self) {
        self.recovered = true;
    }

    pub fn read_document(path: &Path) -> Result<Document, String> {
        Document::from_json(&files::read_project(path).map_err(|error| error.to_string())?)
    }

    pub fn modified(&self) -> bool {
        self.recovered || self.doc != self.saved
    }

    pub fn undo_depth(&self) -> usize {
        self.history.len()
    }

    pub fn export_ready(&self) -> bool {
        self.doc.traces_current() && !self.tracing()
    }

    pub fn canvas_has_content(&self) -> bool {
        self.doc.items.iter().any(|item| item.visible)
    }

    pub fn choose_tool(&mut self, tool: Tool) {
        if self.tool != tool {
            self.stroke_selection = Default::default();
            if tool == Tool::Strokes {
                self.set_selection(vec![]);
                self.pen_focus = false;
            }
            self.tool = tool;
        }
    }

    pub fn remove_pen(&mut self, pen: usize) {
        if self.doc.pens.len() <= 1 || pen >= self.doc.pens.len() {
            return;
        }
        self.active_pen = if self.active_pen == pen {
            0
        } else if self.active_pen > pen {
            self.active_pen - 1
        } else {
            self.active_pen
        };
        self.doc.remove_pen(pen);
    }

    pub fn selected_item(&self) -> Option<&Item> {
        self.selected.and_then(|id| self.doc.get(id))
    }

    /// Todos los objetos seleccionados, en el orden del documento.
    pub fn selection(&self) -> Vec<u64> {
        let Some(main) = self.selected else {
            return vec![];
        };
        let extra: &[u64] = if self.also_anchor == Some(main) {
            &self.also
        } else {
            &[]
        };
        self.doc
            .items
            .iter()
            .map(|it| it.id)
            .filter(|id| *id == main || extra.contains(id))
            .collect()
    }

    pub fn is_selected(&self, id: u64) -> bool {
        self.selected == Some(id) || (self.also_anchor == self.selected && self.also.contains(&id))
    }

    /// Selecciona varios objetos; el último pasa a ser el principal.
    pub fn set_selection(&mut self, mut ids: Vec<u64>) {
        self.stroke_selection = Default::default();
        if (!ids.is_empty() || self.pen_focus) && self.tool == Tool::Strokes {
            self.tool = Tool::Select;
        }
        ids.dedup();
        self.selected = ids.pop();
        self.also = ids;
        self.also_anchor = self.selected;
    }

    /// Añade o quita un objeto de la selección (⇧ o ⌘ clic).
    pub fn toggle_selected(&mut self, id: u64) {
        let mut ids = self.selection();
        if let Some(i) = ids.iter().position(|x| *x == id) {
            ids.remove(i);
        } else {
            ids.push(id);
        }
        self.set_selection(ids);
    }

    pub fn add_item(&mut self, item: Item) -> u64 {
        let id = self.doc.add(item);
        self.selected = Some(id);
        id
    }

    /// Borra los objetos seleccionados que no están bloqueados.
    pub fn delete_selected(&mut self) {
        let ids = self.selection();
        self.doc
            .items
            .retain(|it| !(ids.contains(&it.id) && !it.locked));
        let left: Vec<u64> = ids
            .into_iter()
            .filter(|id| self.doc.get(*id).is_some())
            .collect();
        self.set_selection(left);
    }

    pub fn reorder_selection(&mut self, forward: bool, edge: bool) {
        self.doc.reorder_items(&self.selection(), forward, edge);
    }

    pub fn duplicate_selected(&mut self) {
        let new = self
            .doc
            .duplicate(&self.selection(), vectorio_core::p(8.0, 8.0));
        if !new.is_empty() {
            self.set_selection(new);
        }
    }

    pub fn undo(&mut self) {
        if let Some(prev) = self.history.pop() {
            self.future.push(std::mem::replace(&mut self.doc, prev));
            self.committed = self.doc.clone();
            self.fix_selection();
        }
    }

    pub fn redo(&mut self) {
        if let Some(next) = self.future.pop() {
            self.history.push(std::mem::replace(&mut self.doc, next));
            self.committed = self.doc.clone();
            self.fix_selection();
        }
    }

    pub fn can_undo(&self) -> bool {
        !self.history.is_empty()
    }
    pub fn can_redo(&self) -> bool {
        !self.future.is_empty()
    }

    fn fix_selection(&mut self) {
        self.stroke_selection = Default::default();
        if self.selected.is_some_and(|id| self.doc.get(id).is_none()) {
            self.selected = None;
        }
        let doc = &self.doc;
        self.also.retain(|id| doc.get(*id).is_some());
        self.active_pen = self.active_pen.min(self.doc.pens.len().saturating_sub(1));
    }

    /// Recalcula en segundo plano los trazos de las tintas vivas cuyos ajustes o grosor
    /// de rotulador han cambiado. Un solo cálculo por tinta a la vez: si los ajustes
    /// cambian mientras tanto (un deslizador), al terminar se lanza el siguiente.
    pub fn update_traces(&mut self) {
        let mut done = Vec::new();
        self.trace_jobs.retain(|id, (key, rx)| match rx.try_recv() {
            Ok(lines) => {
                done.push((*id, key.clone(), Shared::new(lines)));
                false
            }
            Err(mpsc::TryRecvError::Empty) => true,
            Err(mpsc::TryRecvError::Disconnected) => false,
        });
        if !done.is_empty() {
            // También en la versión confirmada: el resultado no es un paso de deshacer.
            for doc in [&mut self.doc, &mut self.committed, &mut self.saved] {
                let keys = doc.trace_keys();
                for (id, key, lines) in &done {
                    if keys.get(id) != Some(key) {
                        continue;
                    }
                    if let Some(t) = doc.get_mut(*id).and_then(|it| it.traced_mut()) {
                        t.lines = lines.clone();
                        t.made = Some(key.clone());
                    }
                }
            }
        }
        // Las tintas en relevo dependen de sus compañeras: si cambia una, se recalculan todas.
        let keys = self.doc.trace_keys();
        for it in &self.doc.items {
            let (Some(t), Some(key)) = (it.traced(), keys.get(&it.id)) else {
                continue;
            };
            if t.made.as_ref() == Some(key) || self.trace_jobs.contains_key(&it.id) {
                continue;
            }
            let (tx, rx) = mpsc::channel();
            let (key, coverage, seed) = (key.clone(), t.coverage.clone(), t.seed);
            let wake = self.wake.clone();
            let job = key.clone();
            std::thread::spawn(move || {
                if tx.send(Traced::generate(&coverage, &job, seed)).is_ok() {
                    wake();
                }
            });
            self.trace_jobs.insert(it.id, (key, rx));
        }
    }

    /// ¿Hay tintas vivas recalculándose?
    pub fn tracing(&self) -> bool {
        !self.trace_jobs.is_empty()
    }

    /// Registra el historial cuando termina un gesto y actualiza las capas en segundo plano.
    pub fn track_changes(&mut self, gesture: bool) {
        if self.doc != self.shown {
            self.shown = self.doc.clone();
            self.rev = self.rev.wrapping_add(1);
        }
        if !gesture && self.doc != self.committed {
            self.history
                .push(std::mem::replace(&mut self.committed, self.doc.clone()));
            if self.history.len() > 120 {
                self.history.remove(0);
            }
            self.future.clear();
        }
        if let Some(rx) = &self.job {
            match rx.try_recv() {
                Ok(r) => {
                    self.rendered = r;
                    self.job = None;
                }
                Err(mpsc::TryRecvError::Empty) => {}
                Err(mpsc::TryRecvError::Disconnected) => self.job = None,
            }
        }
        if self.job.is_none() && self.rendered.rev != self.rev {
            let (tx, rx) = mpsc::channel();
            let doc = self.doc.clone();
            let rev = self.rev;
            let wake = self.wake.clone();
            std::thread::spawn(move || {
                let per_item = doc.plot_items();
                let items = doc
                    .items
                    .iter()
                    .zip(per_item.iter())
                    .map(|(it, parts)| {
                        (
                            it.id,
                            ItemPlot {
                                snapshot: it.clone(),
                                parts: parts.clone(),
                            },
                        )
                    })
                    .collect();
                let layers = doc.layers_from(per_item);
                let stats = optimize::stats(&layers, &doc.plot);
                if tx
                    .send(Rendered {
                        rev,
                        layers,
                        stats,
                        items,
                    })
                    .is_ok()
                {
                    wake();
                }
            });
            self.job = Some(rx);
        }
    }

    pub fn is_computing(&self) -> bool {
        self.job.is_some()
    }

    pub fn save_to(&mut self, path: &Path) -> Result<(), String> {
        crate::files::atomic_write(path, self.doc.to_json().as_bytes())
            .map_err(|e| e.to_string())?;
        self.saved = self.doc.clone();
        self.recovered = false;
        self.file = Some(path.to_path_buf());
        Ok(())
    }

    /// Importa los trazos como objetos y conserva la asignación de tintas del documento.
    pub fn import_svg(&mut self, path: &Path) -> Result<(usize, String), SvgImportError> {
        let data = std::fs::read(path).map_err(SvgImportError::Read)?;
        let paths = svg_in::import(&data).map_err(SvgImportError::Invalid)?;
        if paths.is_empty() {
            return Err(SvgImportError::Empty);
        }
        let count = paths.len();
        let name = path
            .file_stem()
            .and_then(|s| s.to_str())
            .unwrap_or("SVG")
            .to_owned();
        let mut last = None;
        for (i, path) in paths.into_iter().enumerate() {
            let pen = self.doc.nearest_pen(path.color);
            let mut item = Item::new(
                format!("{name} {}", i + 1),
                Geometry::Path {
                    lines: path.lines,
                    closed: path.closed,
                },
                P::default(),
            );
            item.stroke = Some(pen);
            item.fill.pen = pen;
            last = Some(self.doc.add(item));
        }
        self.set_selection(last.into_iter().collect());
        Ok((count, name))
    }

    pub fn svg_layers(&self) -> Vec<PlotLayer> {
        self.doc.layers()
    }

    pub fn write_svg(&self, path: &Path, layers: &[PlotLayer]) -> std::io::Result<()> {
        files::atomic_write(path, svg_out::export(&self.doc, layers).as_bytes())
    }

    pub fn svg_per_pen(&self, layers: &[PlotLayer]) -> Vec<(String, String)> {
        svg_out::export_per_pen(&self.doc, layers)
    }

    pub fn text_pages(&self, id: u64) -> Vec<(String, String)> {
        let Some(item) = self.doc.get(id) else {
            return vec![];
        };
        let Geometry::Text(spec) = &item.geometry else {
            return vec![];
        };
        let count = vectorio_core::font::compose(spec).page_count;
        let name: String = item
            .name
            .chars()
            .filter(|c| c.is_alphanumeric() || *c == '-' || *c == '_')
            .take(50)
            .collect();
        let name = if name.is_empty() {
            "texto".to_owned()
        } else {
            name
        };
        let mut doc = self.doc.clone();
        let mut files = Vec::new();
        for page in 0..count {
            if let Some(Item {
                geometry: Geometry::Text(spec),
                ..
            }) = doc.get_mut(id)
            {
                spec.page = page;
            }
            files.push((
                format!("{name}-pagina-{:03}.svg", page + 1),
                svg_out::export(&doc, &doc.layers()),
            ));
        }
        files
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn collecting_a_trace_cache_does_not_mark_an_unchanged_project_as_modified() {
        let mut app = Session::default();
        let mut doc = Document::default();
        let traced = Traced::new(
            vectorio_core::Coverage {
                map: vectorio_core::raster::Grid::new(2, 2),
                mm_per_px: 1.0,
            },
            Default::default(),
            42,
        );
        let id = doc.add(Item::new(
            "Tinta",
            Geometry::Traced(Box::new(traced)),
            P::default(),
        ));
        app.replace_document(doc, None);
        let key = app.doc.trace_keys()[&id].clone();
        let (tx, rx) = mpsc::channel();
        tx.send(vec![vec![
            vectorio_core::p(0.0, 0.0),
            vectorio_core::p(1.0, 1.0),
        ]])
        .unwrap();
        app.trace_jobs.insert(id, (key, rx));
        app.update_traces();
        assert!(!app.modified());
        app.track_changes(false);
        assert!(!app.can_undo());
    }

    #[test]
    fn edits_save_export_and_reopen_without_old_undo_steps() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("dibujo.vectorio");
        let svg = dir.path().join("dibujo.svg");
        let mut session = Session::default();
        session.add_item(Item::new(
            "Trazo",
            Geometry::Path {
                lines: vec![vec![
                    vectorio_core::p(5.0, 5.0),
                    vectorio_core::p(15.0, 15.0),
                ]],
                closed: false,
            },
            P::default(),
        ));
        session.track_changes(true);
        assert!(!session.can_undo());
        session.doc.items[0].name = "Trazo editado".into();
        session.track_changes(true);
        session.track_changes(false);
        assert_eq!(session.undo_depth(), 1);
        session.undo();
        assert!(session.doc.items.is_empty());
        session.redo();
        assert!(session.modified());
        assert!(session.save_to(dir.path()).is_err());
        assert!(session.modified());
        session.save_to(&path).unwrap();
        assert!(!session.modified());
        let layers = session.svg_layers();
        session.write_svg(&svg, &layers).unwrap();
        assert!(std::fs::read_to_string(&svg).unwrap().contains("<svg"));
        let doc = Session::read_document(&path).unwrap();
        session.replace_document(doc, Some(path));
        assert_eq!(session.doc.items[0].name, "Trazo editado");
        assert!(!session.can_undo() && !session.can_redo());
        session.replace_document(Document::default(), None);
        let (count, _) = session.import_svg(&svg).unwrap();
        assert_eq!(count, 1);
        assert_eq!(session.selection().len(), 1);
    }
}
