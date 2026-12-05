//! Cálculo de pasadas e importación de modelos y recetas.
use crate::Wake;
use std::{
    io::Read,
    path::PathBuf,
    sync::{
        atomic::{AtomicU64, Ordering},
        mpsc, Arc,
    },
};
use vectorio_core::{
    generate::{GenContext, Params},
    volumetric::*,
    Paper, Pen,
};

#[derive(Clone, PartialEq)]
pub struct Request {
    pub mesh: Arc<Mesh>,
    pub settings: Settings,
    pub paper: Paper,
    pub passes: Vec<(u64, Pass)>,
}
pub struct Reply {
    pub version: u64,
    pub result: Result<Drawing, String>,
}
pub struct Worker {
    tx: mpsc::Sender<(u64, Request)>,
    rx: mpsc::Receiver<Reply>,
    latest: Arc<AtomicU64>,
}
impl Worker {
    pub fn invalidate(&self, version: u64) {
        self.latest.store(version, Ordering::Relaxed);
    }

    pub fn request(&self, version: u64, request: Request) -> bool {
        self.invalidate(version);
        self.tx.send((version, request)).is_ok()
    }

    pub fn replies(&self) -> impl Iterator<Item = Reply> + '_ {
        self.rx
            .try_iter()
            .filter(|reply| reply.version == self.latest.load(Ordering::Relaxed))
    }

    pub fn new(wake: Wake) -> Self {
        let (tx, rx) = mpsc::channel::<(u64, Request)>();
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
                if cancel() {
                    continue;
                }
                let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                    engine.draw_passes(
                        request.mesh,
                        &request.settings,
                        &request
                            .passes
                            .iter()
                            .map(|(_, p)| p.clone())
                            .collect::<Vec<_>>(),
                        &request.paper,
                        &cancel,
                    )
                }))
                .unwrap_or_else(|_| {
                    Err("No se pudo calcular el dibujo. Reduce la complejidad del modelo.".into())
                });
                if !cancel() {
                    if out.send(Reply { version, result }).is_err() {
                        break;
                    }
                    wake();
                }
            }
        });
        Self {
            tx,
            rx: input,
            latest,
        }
    }
}
impl Drop for Worker {
    fn drop(&mut self) {
        self.latest.fetch_add(1, Ordering::Relaxed);
    }
}
pub struct Loaded {
    pub mesh: Mesh,
    pub report: MeshReport,
    pub recipe: Option<Recipe>,
}

pub fn open_scene(
    epoch: Arc<AtomicU64>,
    generator: String,
    params: Params,
    context: GenContext,
    paper: Paper,
    pens: Vec<Pen>,
    wake: Wake,
) -> mpsc::Receiver<Result<Loaded, String>> {
    let (tx, rx) = mpsc::channel();
    let version = epoch.fetch_add(1, Ordering::Relaxed).wrapping_add(1);
    std::thread::spawn(move || {
        let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            let generator =
                vectorio_core::generate::find(&generator).ok_or("No se encuentra el generador")?;
            let (mesh, camera) = generator.volume(&params, &context)?;
            let (mesh, report) = mesh.validated()?;
            let settings = Settings {
                yaw: camera.yaw_deg,
                elevation: camera.elev_deg,
                seed: context.seed,
                ..Settings::default()
            };
            let mut recipe = Recipe::new(mesh.clone(), settings);
            recipe.paper = paper;
            recipe.inks = pens;
            recipe.passes = vec![
                Pass::new(
                    "Contorno",
                    PassKind::Outline(OutlineParams::Surface { facets: 320 }),
                    0,
                ),
                Pass::new("Aristas", PassKind::Edges { angle: 25. }, 0),
            ];
            Ok(Loaded {
                mesh,
                report,
                recipe: Some(recipe),
            })
        }))
        .unwrap_or_else(|_| Err("No se pudo preparar la escena 3D. Reduce su complejidad.".into()));
        if epoch.load(Ordering::Relaxed) == version && tx.send(result).is_ok() {
            wake();
        }
    });
    rx
}

pub fn load(
    active: Arc<AtomicU64>,
    path: PathBuf,
    wake: Wake,
) -> mpsc::Receiver<Result<Loaded, String>> {
    let (tx, rx) = mpsc::channel();
    let epoch = active.fetch_add(1, Ordering::Relaxed).wrapping_add(1);
    std::thread::spawn(move || {
        let cancel = || active.load(Ordering::Relaxed) != epoch;
        let result = (|| {
            if path
                .extension()
                .is_some_and(|e| e.eq_ignore_ascii_case("obj") || e.eq_ignore_ascii_case("stl"))
            {
                let (mesh, report) = load_mesh_cancellable(&path, &cancel)?;
                return Ok(Loaded {
                    mesh,
                    report,
                    recipe: None,
                });
            }
            let mut text = String::new();
            std::fs::File::open(path)
                .map_err(|e| e.to_string())?
                .take(MAX_RECIPE_BYTES + 1)
                .read_to_string(&mut text)
                .map_err(|e| e.to_string())?;
            let recipe = Recipe::from_json(&text)?;
            let (mesh, report) = recipe.mesh.clone().validated()?;
            if cancel() {
                return Err("Cálculo cancelado.".into());
            }
            Ok(Loaded {
                mesh,
                report,
                recipe: Some(recipe),
            })
        })();
        if !cancel() && tx.send(result).is_ok() {
            wake();
        }
    });
    rx
}
