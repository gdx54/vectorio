//! Vista previa vectorizada, conversión a trazos y miniaturas de foto.
use crate::Wake;
use image::DynamicImage;
use rayon::prelude::*;
use std::sync::{mpsc, Arc};
use vectorio_core::{
    fill,
    mix::{self, Screen, ScreenParams},
    p,
    vectorize::{self, VecParams, VecResult},
    Fill, FillStyle, Polyline,
};

const THUMB_MM: f64 = 90.0;

/// Cómo se convierte cada capa en trazos (todo lo que no requiere volver a vectorizar).
#[derive(Clone, PartialEq)]
pub struct Look {
    pub fill: FillStyle,
    pub spacing: f64,
    pub angle: f64,
    pub vary_angle: bool,
    pub outline: bool,
    pub screen: ScreenParams,
}

impl Default for Look {
    fn default() -> Self {
        Look {
            fill: FillStyle::Hatch,
            spacing: 1.2,
            angle: 45.0,
            vary_angle: false,
            outline: false,
            screen: ScreenParams {
                screen: Screen::Hatch,
                spacing_mm: 0.9,
                angle_deg: 15.0,
                pen_width_mm: 0.6,
                ..Default::default()
            },
        }
    }
}

impl Look {
    pub fn fill_for(&self, i: usize) -> Fill {
        let angle = if self.vary_angle {
            (self.angle + 37.0 * i as f64).rem_euclid(180.0)
        } else {
            self.angle
        };
        Fill {
            style: self.fill,
            pen: 0,
            spacing_mm: self.spacing,
            angle_deg: angle,
            inset_mm: 0.0,
            ..Default::default()
        }
    }
}

/// Clave de la vista previa: si cambia, se recalcula.
#[derive(Clone, PartialEq)]
pub struct PlotKey {
    pub result: u64,
    pub look: Look,
    pub scale: f64,
    pub widths: Vec<f64>,
}

/// Trazos finales de cada capa en mm (origen en la esquina de la imagen).
pub struct PlotPreview {
    pub layers: Vec<Vec<Polyline>>,
}

#[derive(Clone, PartialEq)]
pub struct ThumbKey {
    pub params: VecParams,
    pub look: Look,
}

/// Trazos de una miniatura en mm, con el color de cada capa.
pub struct Thumb {
    pub size: [f32; 2],
    pub layers: Vec<([u8; 3], Vec<Polyline>)>,
}

pub fn vectorize(
    image: Arc<DynamicImage>,
    params: VecParams,
    wake: Wake,
) -> mpsc::Receiver<VecResult> {
    spawn(wake, move || vectorize::vectorize(&image, &params))
}

pub fn plot(result: Arc<VecResult>, key: PlotKey, wake: Wake) -> mpsc::Receiver<PlotPreview> {
    spawn(wake, move || plot_lines(&result, &key))
}

fn spawn<T: Send + 'static>(
    wake: Wake,
    run: impl FnOnce() -> T + Send + 'static,
) -> mpsc::Receiver<T> {
    let (tx, rx) = mpsc::channel();
    std::thread::spawn(move || {
        if tx.send(run()).is_ok() {
            wake();
        }
    });
    rx
}

pub type ThumbWorker = (
    mpsc::Sender<(Arc<DynamicImage>, ThumbKey)>,
    mpsc::Receiver<(ThumbKey, Thumb)>,
);

pub fn thumbnails<S: PartialEq>(
    wake: Wake,
    style: impl Fn(&ThumbKey) -> S + Send + 'static,
) -> ThumbWorker {
    let (tx, rx) = mpsc::channel::<(Arc<DynamicImage>, ThumbKey)>();
    let (out, input) = mpsc::channel();
    std::thread::spawn(move || {
        while let Ok(first) = rx.recv() {
            // De lo que se haya acumulado, solo cuenta lo último de cada estilo.
            let mut batch: Vec<(Arc<DynamicImage>, ThumbKey)> = Vec::new();
            for job in std::iter::once(first).chain(rx.try_iter()) {
                batch.retain(|(_, k)| style(k) != style(&job.1));
                batch.push(job);
            }
            for (image, key) in batch {
                let thumb = make_thumb(&image, &key);
                if out.send((key, thumb)).is_err() {
                    return;
                }
                wake();
            }
        }
    });
    (tx, input)
}

fn make_thumb(image: &DynamicImage, key: &ThumbKey) -> Thumb {
    let res = vectorize::vectorize(image, &key.params);
    let scale = THUMB_MM / res.width.max(res.height).max(1.0);
    let widths = vec![0.35; res.layers.len()];
    let plot = plot_lines(
        &res,
        &PlotKey {
            result: 0,
            look: key.look.clone(),
            scale,
            widths,
        },
    );
    Thumb {
        size: [(res.width * scale) as f32, (res.height * scale) as f32],
        layers: res
            .layers
            .iter()
            .map(|l| l.color)
            .zip(plot.layers)
            .collect(),
    }
}

/// Trazos finales de cada capa (en mm), en paralelo: una capa por núcleo.
pub fn plot_lines(res: &VecResult, key: &PlotKey) -> PlotPreview {
    let s = key.scale;
    let n = res.layers.len();
    let layers = res
        .layers
        .par_iter()
        .enumerate()
        .map(|(i, layer)| {
            let w = key.widths.get(i).copied().unwrap_or(0.8);
            if let Some(cov) = &layer.coverage {
                let screen = ScreenParams {
                    pen_width_mm: w,
                    ..key.look.screen.clone()
                };
                return mix::render(cov, s, &screen, i, n);
            }
            let mm: Vec<Polyline> = layer
                .lines
                .iter()
                .map(|l| l.iter().map(|q| p(q.x * s, q.y * s)).collect())
                .collect();
            if !layer.closed || key.look.fill == FillStyle::None {
                return mm;
            }
            let mut out = fill::generate(&mm, &key.look.fill_for(i), w, i as u64 + 1);
            if key.look.outline {
                out.extend(mm);
            }
            out
        })
        .collect();
    PlotPreview { layers }
}
