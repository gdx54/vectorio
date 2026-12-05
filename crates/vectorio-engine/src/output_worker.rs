//! Preparación de la ruta y análisis de secado fuera del hilo de interfaz.
use crate::{session::Rendered, Wake};
use std::sync::{
    atomic::{AtomicBool, Ordering},
    mpsc, Arc,
};
use vectorio_core::{
    output::{self, OutputError, OutputPlan, OutputSettings},
    Document,
};

#[derive(Clone, PartialEq)]
pub struct Key {
    pub rev: u64,
    pub settings: OutputSettings,
    pub dynamics: output::Dynamics,
}

pub struct Job {
    pub key: Key,
    cancel: Arc<AtomicBool>,
    rx: mpsc::Receiver<Result<OutputPlan, OutputError>>,
}

impl Job {
    pub fn start(
        doc: &Document,
        rendered: &Rendered,
        dynamics: output::Dynamics,
        wake: Wake,
    ) -> Self {
        let key = Key {
            rev: rendered.rev,
            settings: doc.output.clone(),
            dynamics,
        };
        let (tx, rx) = mpsc::channel();
        let cancel = Arc::new(AtomicBool::new(false));
        // En el orden del lienzo, los trazos de cada objeto (ya calculados) se recorren
        // de abajo arriba; si no, sirven las capas por tinta del dibujo.
        let stacked = doc.output.canvas_order.then(|| {
            let per_item: Vec<_> = doc
                .items
                .iter()
                .map(|it| {
                    rendered
                        .items
                        .get(&it.id)
                        .map(|plot| plot.parts.clone())
                        .unwrap_or_default()
                })
                .collect();
            (doc.clone(), per_item)
        });
        let (layers, paper, pens, motion, cfg, flag) = (
            if stacked.is_some() {
                vec![]
            } else {
                rendered.layers.clone()
            },
            doc.paper.clone(),
            doc.pens.clone(),
            doc.plot.clone(),
            doc.output.clone(),
            cancel.clone(),
        );
        std::thread::spawn(move || {
            let layers = match stacked {
                Some((doc, per_item)) => doc.canvas_layers_from(per_item),
                None => layers,
            };
            let result = output::prepare_cancellable(
                &layers, &paper, &pens, &motion, &cfg, &dynamics, &flag,
            );
            if !flag.load(Ordering::Relaxed) && tx.send(result).is_ok() {
                wake();
            }
        });
        Self { key, cancel, rx }
    }

    pub fn try_recv(&self) -> Result<Result<OutputPlan, OutputError>, mpsc::TryRecvError> {
        self.rx.try_recv()
    }
}

impl Drop for Job {
    fn drop(&mut self) {
        self.cancel.store(true, Ordering::Relaxed);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn discarding_an_output_job_signals_cancellation() {
        let doc = Document::default();
        let job = Job::start(
            &doc,
            &Rendered::default(),
            Default::default(),
            Arc::new(|| {}),
        );
        let flag = job.cancel.clone();
        assert!(!flag.load(Ordering::Relaxed));
        drop(job);
        assert!(flag.load(Ordering::Relaxed));
    }
}
