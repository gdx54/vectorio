use std::sync::{
    atomic::{AtomicU64, Ordering},
    mpsc, Arc,
};

use vectorio_core::{p, BBox, Paper};
use vectorio_engine::{create_worker::ThumbnailCache, Wake};

use crate::{machine::MachineState, output::OutputState,photo::PhotoWorkshop, scenes::SceneDraft, volume::VolumeWorkshop};

#[derive(Clone, uniffi::Record)]
pub struct WorkshopOption {
    pub id: String,
    pub label: String,
}

#[derive(uniffi::Record)]
pub struct DraftResult {
    pub canvas: Vec<u8>,
    pub message: Option<String>,
    pub can_place: bool,
}

pub(crate) struct Workshops {
    pub scene: Worker<SceneDraft>,
    pub scene_ready: Option<(u64, SceneDraft)>,
    pub thumbnails: ThumbnailCache,
    pub photo: PhotoWorkshop,
    pub volume: VolumeWorkshop,
    pub output: OutputState,
    pub machine: MachineState,
    pub wake: Wake,
}

impl Workshops {
    pub fn new(wake: Wake) -> Self {
        Self {
            scene: Worker::new(),
            scene_ready: None,
            thumbnails: ThumbnailCache::default(),
            photo: PhotoWorkshop::default(),
            volume: VolumeWorkshop::new(),
            output: OutputState::default(),
            machine: MachineState::default(),
            wake,
        }
    }

    pub fn reset_document(&mut self) {
        self.volume.reset();
        self.output.cancel();
        self.photo.reset();
        self.scene.cancel();
        self.scene_ready = None;
    }
}

pub(crate) fn printable_area(paper: &Paper) -> BBox {
    let margin = paper
        .margin_mm
        .clamp(0.0, paper.width_mm.min(paper.height_mm) * 0.45);
    BBox {
        min: p(margin, margin),
        max: p(paper.width_mm - margin, paper.height_mm - margin),
    }
}

type Job<T> = Box<dyn FnOnce(&Ticket) -> Result<T, String> + Send>;
type Reply<T> = (u64, Result<T, String>);

pub(crate) struct Ticket {
    id: u64,
    latest: Arc<AtomicU64>,
}

impl Ticket {
    pub fn cancelled(&self) -> bool {
        self.latest.load(Ordering::Relaxed) != self.id
    }

    pub fn check(&self) -> Result<(), String> {
        if self.cancelled() {
            Err("Cálculo cancelado.".into())
        } else {
            Ok(())
        }
    }
}

/// One calculation per workshop. New requests invalidate pending and completed
/// work; expensive stages check the ticket before starting the next stage.
pub(crate) struct Worker<T> {
    latest: Arc<AtomicU64>,
    send: Option<mpsc::Sender<(u64, Job<T>)>>,
    receive: Option<mpsc::Receiver<Reply<T>>>,
}

impl<T: Send + 'static> Worker<T> {
    pub fn new() -> Self {
        Self {
            latest: Arc::new(AtomicU64::new(0)),
            send: None,
            receive: None,
        }
    }

    pub fn submit(
        &mut self,
        work: impl FnOnce(&Ticket) -> Result<T, String> + Send + 'static,
    ) -> u64 {
        let id = self.latest.fetch_add(1, Ordering::Relaxed).wrapping_add(1);
        let sender = self.send.get_or_insert_with(|| {
            let (send, receive) = mpsc::channel::<(u64, Job<T>)>();
            let (out, replies) = mpsc::channel();
            self.receive = Some(replies);
            let latest = self.latest.clone();
            std::thread::spawn(move || {
                while let Ok(mut job) = receive.recv() {
                    for next in receive.try_iter() {
                        job = next;
                    }
                    let (id, work) = job;
                    let ticket = Ticket {
                        id,
                        latest: latest.clone(),
                    };
                    if ticket.cancelled() {
                        continue;
                    }
                    let result =
                        std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| work(&ticket)))
                            .unwrap_or_else(|_| Err("El cálculo del borrador falló.".into()));
                    if !ticket.cancelled() && out.send((id, result)).is_err() {
                        break;
                    }
                }
            });
            send
        });
        let _ = sender.send((id, Box::new(work)));
        id
    }

    pub fn is_current(&self, id: u64) -> bool {
        self.latest.load(Ordering::Relaxed) == id
    }

    pub fn take(&self, id: u64) -> Option<Result<T, String>> {
        if !self.is_current(id) {
            return None;
        }
        self.receive
            .as_ref()?
            .try_iter()
            .find_map(|(reply, result)| (reply == id).then_some(result))
    }

    pub fn cancel(&self) {
        self.latest.fetch_add(1, Ordering::Relaxed);
    }
}

impl<T> Drop for Worker<T> {
    fn drop(&mut self) {
        self.latest.fetch_add(1, Ordering::Relaxed);
    }
}
