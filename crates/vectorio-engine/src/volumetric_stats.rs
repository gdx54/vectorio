//! Estimación de tiempos con la configuración de salida del documento.
use crate::Wake;
use std::sync::{
    atomic::{AtomicU64, Ordering},
    mpsc, Arc,
};
use vectorio_core::{volumetric::Drawing, Paper, Pen};

#[derive(Clone, PartialEq)]
pub struct Key {
    pub version: u64,
    pub passes: Vec<(u64, usize, bool, Vec<usize>)>,
    pub paper: Paper,
    pub pens: Vec<Pen>,
    pub plot: vectorio_core::PlotSettings,
    pub output: vectorio_core::output::OutputSettings,
    pub dynamics: vectorio_core::output::Dynamics,
}
type EstimateRequest = (u64, Key, Drawing, Arc<std::sync::atomic::AtomicBool>);
type EstimateWorker = (
    mpsc::Sender<EstimateRequest>,
    mpsc::Receiver<(u64, Option<f64>)>,
    Arc<AtomicU64>,
);

#[derive(Default)]
pub struct Estimate {
    cancel: Arc<std::sync::atomic::AtomicBool>,
    key: Option<Key>,
    pub seconds: Option<f64>,
    /// La última petición ya respondió (con o sin tiempo).
    pub done: bool,
    version: u64,
    worker: Option<EstimateWorker>,
}
impl Estimate {
    pub fn is_for(&self, key: &Key) -> bool {
        self.key.as_ref() == Some(key)
    }

    pub fn request(&mut self, wake: Wake, key: Key, drawing: Drawing) {
        if self.key.as_ref() == Some(&key) {
            return;
        }
        if self.worker.is_none() {
            let (tx, rx) = mpsc::channel::<EstimateRequest>();
            let (out, input) = mpsc::channel();
            let latest = Arc::new(AtomicU64::new(0));
            let active = latest.clone();

            std::thread::spawn(move || {
                while let Ok(mut job) = rx.recv() {
                    for next in rx.try_iter() {
                        job = next;
                    }
                    let (v, key, drawing, abort) = job;
                    let cancel = || active.load(Ordering::Relaxed) != v;
                    if cancel() {
                        continue;
                    }
                    let seconds = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                        let doc = drawing.document(key.paper.clone(), key.pens.clone(), []);
                        let layers = doc.layers();
                        vectorio_core::output::prepare_cancellable(
                            &layers,
                            &key.paper,
                            &key.pens,
                            &key.plot,
                            &key.output,
                            &key.dynamics,
                            &abort,
                        )
                        .ok()
                        .map(|p| p.stats.total_seconds)
                    }))
                    .ok()
                    .flatten();
                    if !cancel() {
                        let _ = out.send((v, seconds));
                        wake();
                    }
                }
            });
            self.worker = Some((tx, input, latest));
        }
        self.cancel.store(true, Ordering::Relaxed);
        self.cancel = Arc::new(std::sync::atomic::AtomicBool::new(false));
        self.version = self.version.wrapping_add(1);
        self.seconds = None;
        self.done = false;
        let (tx, _, latest) = self.worker.as_ref().unwrap();
        latest.store(self.version, Ordering::Relaxed);
        if tx
            .send((self.version, key.clone(), drawing, self.cancel.clone()))
            .is_ok()
        {
            self.key = Some(key);
        }
    }
    pub fn poll(&mut self) {
        if let Some((_, rx, _)) = &self.worker {
            for (v, seconds) in rx.try_iter() {
                if v == self.version {
                    self.seconds = seconds;
                    self.done = true;
                }
            }
        }
    }
}
impl Drop for Estimate {
    fn drop(&mut self) {
        self.cancel.store(true, Ordering::Relaxed);
        if let Some((_, _, latest)) = &self.worker {
            latest.fetch_add(1, Ordering::Relaxed);
        }
    }
}
