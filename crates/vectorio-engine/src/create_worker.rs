//! Cálculo de escenas y miniaturas, con resultados versionados.
use crate::Wake;
use serde::{Deserialize, Serialize};
use std::{
    collections::{BTreeMap, BTreeSet},
    sync::{
        atomic::{AtomicU64, Ordering},
        mpsc, Arc,
    },
    time::Instant,
};
use vectorio_core::{
    generate::{self, Detail, GenContext, GenOutput, Generator, InkChoice, Params},
    p, BBox,
};

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct CreatePrefs {
    pub generator: String,
    pub params: BTreeMap<String, Params>,
    pub seed: u64,
    pub locks: BTreeSet<String>,
    /// Juego de tintas por generador. Ausente: el juego propio del generador;
    /// `None`: reparte los rotuladores del documento, como las recetas antiguas.
    pub inks: BTreeMap<String, Option<InkChoice>>,
}
impl Default for CreatePrefs {
    fn default() -> Self {
        Self {
            generator: "blocks".into(),
            params: BTreeMap::new(),
            seed: 1,
            locks: BTreeSet::new(),
            inks: BTreeMap::new(),
        }
    }
}
impl CreatePrefs {
    pub fn ink_choice(&self, generator: &dyn Generator) -> Option<InkChoice> {
        let plan = generator.inks();
        self.inks
            .get(generator.id())
            .cloned()
            .unwrap_or_else(|| Some(plan.default_choice()))
            .map(|c| plan.normalized(&c))
    }
}
#[derive(Clone, Debug, PartialEq)]
pub struct Request {
    pub generator: String,
    pub params: Params,
    pub context: GenContext,
}
pub struct Reply {
    pub version: u64,
    pub request: Request,
    pub result: Result<GenOutput, String>,
    pub seconds: f64,
}
pub struct Worker {
    tx: mpsc::Sender<(u64, Request)>,
    rx: mpsc::Receiver<Reply>,
    version: Arc<AtomicU64>,
}
fn protect(action: impl FnOnce() -> Result<GenOutput, String>) -> Result<GenOutput, String> {
    std::panic::catch_unwind(std::panic::AssertUnwindSafe(action)).unwrap_or_else(|_| {
        Err("El generador falló. Cambia los parámetros o prueba otra semilla.".into())
    })
}
pub fn calculate(request: &Request) -> Result<GenOutput, String> {
    protect(|| {
        generate::find(&request.generator)
            .ok_or_else(|| "No se encuentra el generador".to_owned())?
            .generate(&request.params, &request.context)
    })
}
impl Worker {
    pub fn invalidate(&self, version: u64) {
        self.version.store(version, Ordering::Relaxed);
    }

    pub fn request(&self, version: u64, request: Request) -> bool {
        self.invalidate(version);
        self.tx.send((version, request)).is_ok()
    }

    pub fn replies(&self) -> impl Iterator<Item = Reply> + '_ {
        self.rx
            .try_iter()
            .filter(|reply| reply.version == self.version.load(Ordering::Relaxed))
    }

    pub fn new(wake: Wake) -> Self {
        let (tx, rx) = mpsc::channel::<(u64, Request)>();
        let (out, input) = mpsc::channel();
        let version = Arc::new(AtomicU64::new(0));
        let latest = version.clone();
        std::thread::spawn(move || {
            while let Ok(mut job) = rx.recv() {
                // Solo el pedido más reciente de la cola merece cálculo.
                for next in rx.try_iter() {
                    job = next;
                }
                let (version, request) = job;
                if latest.load(Ordering::Relaxed) != version {
                    continue;
                }
                let start = Instant::now();
                let result = calculate(&request);
                if latest.load(Ordering::Relaxed) == version {
                    if out
                        .send(Reply {
                            version,
                            request,
                            result,
                            seconds: start.elapsed().as_secs_f64(),
                        })
                        .is_err()
                    {
                        break;
                    }
                    wake();
                }
            }
        });
        Self {
            tx,
            rx: input,
            version,
        }
    }
}
impl Drop for Worker {
    fn drop(&mut self) {
        self.version.fetch_add(1, Ordering::Relaxed);
    }
}

// Las miniaturas tienen su propio trabajador: nunca se encolan delante del
// Preview/Final principal. Se calculan bajo demanda, una vez por variante y sesión.
type ThumbnailReply = (String, Result<GenOutput, String>);
type ThumbnailRequest = (String, Request);
struct ThumbnailWorker {
    tx: mpsc::Sender<ThumbnailRequest>,
    rx: mpsc::Receiver<ThumbnailReply>,
}
#[derive(Default)]
pub struct ThumbnailCache {
    worker: Option<ThumbnailWorker>,
    requested: BTreeSet<String>,
    pub outputs: BTreeMap<String, GenOutput>,
}
impl ThumbnailCache {
    pub fn poll(&mut self) {
        if let Some(worker) = &self.worker {
            for (id, result) in worker.rx.try_iter() {
                if let Ok(out) = result {
                    self.outputs.insert(id, out);
                }
            }
        }
    }
    pub fn request(&mut self, wake: Wake, choice: &crate::create_catalog::Choice) {
        let key = choice.key();
        if !self.requested.insert(key.clone()) {
            return;
        }
        let worker = self.worker.get_or_insert_with(|| {
            let (tx, rx) = mpsc::channel::<ThumbnailRequest>();
            let (out, input) = mpsc::channel();
            std::thread::spawn(move || {
                while let Ok((id, request)) = rx.recv() {
                    if out.send((id, calculate(&request))).is_err() {
                        break;
                    }
                    wake();
                }
            });
            ThumbnailWorker { tx, rx: input }
        });
        let request = Request {
            generator: choice.generator.into(),
            params: choice.params(),
            context: GenContext {
                area: BBox {
                    min: p(3.0, 3.0),
                    max: p(97.0, 67.0),
                },
                seed: 0,
                pen_mm: 0.35,
                detail: Detail::Preview,
            },
        };
        let _ = worker.tx.send((key, request));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    #[test]
    fn cancelled_scene_does_not_publish_a_queued_reply() {
        let (ready, notifications) = mpsc::channel();
        let worker = Worker::new(Arc::new(move || ready.send(()).unwrap()));
        let mut request = Request {
            generator: "blocks".into(),
            params: Params::default(),
            context: GenContext {
                area: BBox {
                    min: p(3.0, 3.0),
                    max: p(97.0, 67.0),
                },
                seed: 1,
                pen_mm: 0.35,
                detail: Detail::Preview,
            },
        };
        assert!(worker.request(1, request.clone()));
        notifications.recv_timeout(Duration::from_secs(5)).unwrap();
        worker.invalidate(2);
        assert!(worker.replies().next().is_none());

        request.context.seed = 2;
        assert!(worker.request(3, request));
        notifications.recv_timeout(Duration::from_secs(5)).unwrap();
        let reply = worker.replies().next().unwrap();
        assert_eq!(reply.version, 3);
        assert_eq!(reply.request.context.seed, 2);
        assert!(reply.result.is_ok());
    }

    #[test]
    fn a_generator_panic_is_reported_as_an_error() {
        assert!(protect(|| panic!("Generador de prueba roto")).is_err());
    }
}
