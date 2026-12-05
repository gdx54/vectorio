//! Puente de documentos y lienzo entre el motor Rust y la aplicación nativa.

mod canvas;
mod photo;
mod scenes;
mod workshops;
mod volume;
mod output;
mod machine;
mod preferences;
mod design;

use std::{
    path::{Path, PathBuf},
    sync::{Arc, Mutex},
    time::UNIX_EPOCH,
};
use vectorio_core::Geometry;
use vectorio_engine::{
    files, paths,
    prefs::{Appearance, Preferences, PAPER_TINTS},
    recovery::{self, Recovery},
    session::SvgImportError,
    Session,
};

uniffi::setup_scaffolding!();

/// Se llama desde el worker. El cliente recoge el estado cuando recibe el aviso.
#[uniffi::export(with_foreign)]
pub trait EngineObserver: Send + Sync {
    fn engine_did_change(&self);
}

#[derive(uniffi::Error, Debug)]
pub enum EngineError {
    Operation { detail: String },
    EmptySvg,
    ExportUnavailable,
    MissingRecovery,
}

impl std::fmt::Display for EngineError {
    fn fmt(&self, out: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Operation { detail } => out.write_str(detail),
            Self::EmptySvg => out.write_str("El SVG no contiene trazados."),
            Self::ExportUnavailable => out.write_str("El dibujo no está listo para exportar."),
            Self::MissingRecovery => {
                out.write_str("La copia de recuperación ya no está disponible.")
            }
        }
    }
}

impl std::error::Error for EngineError {}

fn operation(detail: impl ToString) -> EngineError {
    EngineError::Operation {
        detail: detail.to_string(),
    }
}

#[derive(uniffi::Enum)]
pub enum LayerKind {
    Path,
    Shape,
    Text,
    Photo,
}

#[derive(uniffi::Record)]
pub struct LayerInfo {
    pub id: u64,
    pub name: String,
    pub kind: LayerKind,
    pub visible: bool,
    pub locked: bool,
    pub stroke_ink: Option<u32>,
    pub fill_ink: Option<u32>,
}

#[derive(uniffi::Record)]
pub struct InkInfo {
    pub name: String,
    pub custom_name: bool,
    pub rgba: u32,
    pub width_mm: f64,
}

#[derive(uniffi::Record)]
pub struct DocumentInfo {
    pub revision: u64,
    pub rendered_revision: u64,
    pub path: Option<String>,
    pub modified: bool,
    pub computing: bool,
    pub can_export: bool,
    pub can_undo: bool,
    pub can_redo: bool,
    pub paper_name: String,
    pub paper_width_mm: f64,
    pub paper_height_mm: f64,
    pub paper_margin_mm: f64,
    pub paper_tint: u8,
    pub layers: Vec<LayerInfo>,
    pub inks: Vec<InkInfo>,
    pub drawing_mm: f64,
    pub strokes: u64,
    pub inks_used: u32,
    pub seconds: f64,
    pub next_recovery_ms: Option<u64>,
    pub design: design::DesignInfo,
}

#[derive(uniffi::Record)]
pub struct RecoveryInfo {
    pub path: String,
    pub document_path: Option<String>,
    pub timestamp: u64,
}

#[derive(uniffi::Enum)]
pub enum NativeAppearance {
    System,
    Light,
    Dark,
}

#[derive(uniffi::Enum)]
pub enum ExportKind {
    Svg,
    PerInk,
    TextPages,
}

struct State {
    session: Session,
    preferences: Preferences,
    recovery: Recovery,
    recovery_dir: Option<PathBuf>,
    recovered_from: Option<PathBuf>,
    transaction: Option<design::Transaction>,
    palettes: vectorio_engine::palettes::Library,
    workshops: workshops::Workshops,
}

impl State {
    fn flush_source(&mut self) {
        if let Some(path) = self.recovered_from.take() {
            let _ = std::fs::remove_file(path);
        }
    }

    fn replace(&mut self, doc: vectorio_core::Document, file: Option<PathBuf>) {
        self.flush_source();
        self.transaction = None;
        self.workshops.reset_document();
        self.session.replace_document(doc, file);
    }

    fn check_recovery_path(&self, path: &Path) -> Result<(), EngineError> {
        if self
            .recovery_dir
            .as_ref()
            .is_some_and(|dir| recovery::candidates(dir).iter().any(|entry| entry == path))
        {
            return Ok(());
        }
        Err(EngineError::MissingRecovery)
    }
}

/// Cada instancia posee la sesión de un documento. La interfaz ejecuta las llamadas fuera de su actor principal.
#[derive(uniffi::Object)]
pub struct VectorioEngine {
    state: Mutex<State>,
}

#[uniffi::export]
impl VectorioEngine {
    #[uniffi::constructor]
    pub fn new(observer: Arc<dyn EngineObserver>) -> Arc<Self> {
        let support = paths::support_dir();
        let preferences = support
            .as_ref()
            .map(|dir| Preferences::load_from(dir))
            .unwrap_or_default();
        let dir = support.map(|dir| dir.join("Recuperacion"));
        let wake: vectorio_engine::Wake = Arc::new(move || observer.engine_did_change());
        let session = Session::new(
            preferences.new_document.document(),
            wake.clone(),
        );
        let recovery = dir.clone().map(Recovery::start).unwrap_or_default();
        Arc::new(Self {
            state: Mutex::new(State {
                session,
                preferences,
                recovery,
                recovery_dir: dir,
                recovered_from: None,
                transaction: None,
                palettes: vectorio_engine::palettes::Library::load_user(),
                workshops: workshops::Workshops::new(wake),
            }),
        })
    }

    pub fn appearance(&self) -> NativeAppearance {
        match self.state.lock().unwrap().preferences.appearance {
            Appearance::System => NativeAppearance::System,
            Appearance::Light => NativeAppearance::Light,
            Appearance::Dark => NativeAppearance::Dark,
        }
    }

    pub fn refresh(&self) -> DocumentInfo {
        let mut state = self.state.lock().unwrap();
        let State {
            session,
            preferences,
            recovery,
            transaction,
            ..
        } = &mut *state;
        session.update_traces();
        session.track_changes(transaction.is_some());
        let next_recovery = if transaction.is_none() {
            recovery.update(&session.doc, session.rev, session.file.as_deref(), session.modified())
        } else {
            None
        };
        let current = session.rev == session.rendered.rev;
        let doc = &session.doc;
        let paper = &doc.paper;
        DocumentInfo {
            revision: session.rev,
            rendered_revision: session.rendered.rev,
            path: session
                .file
                .as_ref()
                .map(|p| p.to_string_lossy().into_owned()),
            modified: session.modified(),
            computing: session.is_computing() || session.tracing(),
            can_export: current && session.export_ready() && !session.rendered.layers.is_empty(),
            can_undo: session.can_undo(),
            can_redo: session.can_redo(),
            paper_name: paper.name.clone(),
            paper_width_mm: paper.width_mm,
            paper_height_mm: paper.height_mm,
            paper_margin_mm: paper.margin_mm,
            paper_tint: preferences.paper_tint as u8,
            layers: doc
                .items
                .iter()
                .rev()
                .map(|item| LayerInfo {
                    id: item.id,
                    name: item.name.clone(),
                    kind: match &item.geometry {
                        Geometry::Shape(_) => LayerKind::Shape,
                        Geometry::Text(_) => LayerKind::Text,
                        Geometry::Screened { .. } | Geometry::Traced(_) => LayerKind::Photo,
                        Geometry::Path { .. } => LayerKind::Path,
                    },
                    visible: item.visible,
                    locked: item.locked,
                    stroke_ink: item.stroke.map(|index| index as u32),
                    fill_ink: item.has_fill().then_some(item.fill.pen as u32),
                })
                .collect(),
            inks: doc
                .pens
                .iter()
                .map(|pen| InkInfo {
                    name: pen.name.clone(),
                    custom_name: pen.custom_name,
                    rgba: u32::from_le_bytes([pen.color[0], pen.color[1], pen.color[2], 255]),
                    width_mm: pen.width_mm,
                })
                .collect(),
            drawing_mm: if current {
                session.rendered.stats.draw_mm
            } else {
                0.0
            },
            strokes: if current {
                session.rendered.stats.lifts as u64
            } else {
                0
            },
            inks_used: if current {
                session.rendered.layers.len() as u32
            } else {
                0
            },
            seconds: if current {
                session.rendered.stats.seconds
            } else {
                0.0
            },
            design: design::info(session),
            next_recovery_ms: next_recovery.map(|delay| delay.as_millis() as u64),
        }
    }

    pub fn canvas_render_buffer(&self) -> Vec<u8> {
        canvas::encode(&self.state.lock().unwrap().session)
    }

    pub fn new_document(&self) {
        let mut state = self.state.lock().unwrap();
        let doc = state.preferences.new_document.document();
        state.replace(doc, None);
    }

    pub fn open_project(&self, path: String) -> Result<(), EngineError> {
        let path = PathBuf::from(path);
        let doc = Session::read_document(&path).map_err(operation)?;
        self.state.lock().unwrap().replace(doc, Some(path));
        Ok(())
    }

    pub fn import_svg(&self, path: String) -> Result<(), EngineError> {
        self.state
            .lock()
            .unwrap()
            .session
            .import_svg(Path::new(&path))
            .map_err(|error| match error {
                SvgImportError::Read(detail) => operation(detail),
                SvgImportError::Invalid(detail) => operation(detail),
                SvgImportError::Empty => EngineError::EmptySvg,
            })?;
        Ok(())
    }

    pub fn save_project(&self, path: String) -> Result<(), EngineError> {
        let mut state = self.state.lock().unwrap();
        state.session.save_to(Path::new(&path)).map_err(operation)?;
        state.flush_source();
        Ok(())
    }

    pub fn export(
        &self,
        kind: ExportKind,
        path: String,
        text_id: Option<u64>,
    ) -> Result<String, EngineError> {
        let state = self.state.lock().unwrap();
        let session = &state.session;
        if session.rendered.rev != session.rev
            || !session.export_ready()
            || session.rendered.layers.is_empty()
        {
            return Err(EngineError::ExportUnavailable);
        }
        let path = Path::new(&path);
        let layers = &session.rendered.layers;
        if matches!(kind, ExportKind::Svg) {
            session.write_svg(path, layers).map_err(operation)?;
            return Ok(path.to_string_lossy().into_owned());
        }
        let files = match kind {
            ExportKind::PerInk => session.svg_per_pen(layers),
            ExportKind::TextPages => text_id.map_or_else(Vec::new, |id| session.text_pages(id)),
            ExportKind::Svg => unreachable!(),
        };
        if files.is_empty() {
            return Err(EngineError::ExportUnavailable);
        }
        let stem = session
            .file
            .as_deref()
            .and_then(Path::file_stem)
            .and_then(|name| name.to_str())
            .unwrap_or("Vectorio");
        let suffix = if matches!(kind, ExportKind::TextPages) {
            "páginas"
        } else {
            "rotuladores"
        };
        let folder = format!("{} · {suffix}", files::file_stem(stem, "Vectorio"));
        let files: Vec<_> = files
            .into_iter()
            .map(|(name, svg)| (name, svg.into_bytes()))
            .collect();
        files::write_batch(path, &folder, &files)
            .map(|p| p.to_string_lossy().into_owned())
            .map_err(operation)
    }

    pub fn undo(&self) {
        self.state.lock().unwrap().session.undo();
    }

    pub fn redo(&self) {
        self.state.lock().unwrap().session.redo();
    }

    pub fn set_appearance(&self, appearance: NativeAppearance) -> Result<(), EngineError> {
        let mut state = self.state.lock().unwrap();
        let mut preferences = state.preferences.clone();
        preferences.appearance = match appearance {
            NativeAppearance::System => Appearance::System,
            NativeAppearance::Light => Appearance::Light,
            NativeAppearance::Dark => Appearance::Dark,
        };
        preferences.save().map_err(operation)?;
        state.preferences = preferences;
        Ok(())
    }

    pub fn set_paper_tint(&self, index: u8) -> Result<(), EngineError> {
        let mut state = self.state.lock().unwrap();
        let mut preferences = state.preferences.clone();
        preferences.paper_tint = usize::from(index).min(PAPER_TINTS.len() - 1);
        preferences.save().map_err(operation)?;
        state.preferences = preferences;
        Ok(())
    }

    pub fn recovery_candidate(&self) -> Option<RecoveryInfo> {
        let state = self.state.lock().unwrap();
        let dir = state.recovery_dir.as_ref()?;
        recovery::candidates(dir).into_iter().find_map(|path| {
            let snapshot = recovery::read(&path).ok()?;
            let timestamp = std::fs::metadata(&path)
                .ok()?
                .modified()
                .ok()?
                .duration_since(UNIX_EPOCH)
                .ok()?
                .as_secs();
            Some(RecoveryInfo {
                path: path.to_string_lossy().into_owned(),
                document_path: snapshot.file.map(|p| p.to_string_lossy().into_owned()),
                timestamp,
            })
        })
    }

    pub fn restore_recovery(&self, path: String) -> Result<(), EngineError> {
        let path = PathBuf::from(path);
        let mut state = self.state.lock().unwrap();
        state.check_recovery_path(&path)?;
        let snapshot = recovery::read(&path).map_err(operation)?;
        state.replace(snapshot.doc, snapshot.file);
        state.session.mark_recovered();
        state.recovered_from = Some(path);
        Ok(())
    }

    pub fn discard_recovery(&self, path: String) -> Result<(), EngineError> {
        let path = Path::new(&path);
        self.state.lock().unwrap().check_recovery_path(path)?;
        std::fs::remove_file(path).map_err(operation)
    }

    pub fn finish_recovery(&self) {
        let mut state = self.state.lock().unwrap();
        state.workshops.machine.shutdown();
        state.recovery.finish();
        state.flush_source();
    }
}
