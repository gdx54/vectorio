use std::{path::Path, sync::Arc};

use vectorio_core::{
    geom::length,
    output::{HeatGrid, OutputError, OutputPlan, OutputSettings, OutputStep},
    Document, PlotSettings, P,
};
use vectorio_engine::output_worker::{Job, Key};

use crate::{
    operation,
    workshops::{Ticket, Worker},
    EngineError, VectorioEngine,
};

#[derive(Clone, uniffi::Record)]
pub struct OutputOptions {
    pub draw_speed: f64,
    pub travel_speed: f64,
    pub lift_time: f64,
    pub optimize: bool,
    pub join_tolerance: f64,
    pub drying: bool,
    pub reorder: bool,
    pub dry_seconds: f64,
    pub max_wet_passes: u16,
    pub soak_mm: f64,
    pub cell_mm: f64,
    pub chunk_mm: f64,
    pub pen_change_seconds: f64,
    pub canvas_order: bool,
}

impl OutputOptions {
    pub(crate) fn read(plot: &PlotSettings, cfg: &OutputSettings) -> Self {
        Self {
            draw_speed: plot.draw_speed,
            travel_speed: plot.travel_speed,
            lift_time: plot.lift_time,
            optimize: plot.optimize,
            join_tolerance: plot.join_tolerance,
            drying: cfg.drying,
            reorder: cfg.reorder,
            dry_seconds: cfg.dry_seconds,
            max_wet_passes: cfg.max_wet_passes,
            soak_mm: cfg.soak_mm,
            cell_mm: cfg.cell_mm,
            chunk_mm: cfg.chunk_mm,
            pen_change_seconds: cfg.pen_change_seconds,
            canvas_order: cfg.canvas_order,
        }
    }

    pub(crate) fn validated(self) -> Result<(PlotSettings, OutputSettings), EngineError> {
        let limits = [
            (self.draw_speed, 1., 200.),
            (self.travel_speed, 1., 400.),
            (self.lift_time, 0., 3.),
            (self.join_tolerance, 0., 3.),
            (self.dry_seconds, 1., 600.),
            (self.soak_mm, 0., 5.),
            (self.cell_mm, 0.05, 5.),
            (self.chunk_mm, 1., 500.),
            (self.pen_change_seconds, 0., 1200.),
        ];
        if limits
            .iter()
            .any(|&(n, min, max)| !(min..=max).contains(&n))
            || !(1..=64).contains(&self.max_wet_passes)
        {
            return Err(operation("Los ajustes de salida están fuera de rango."));
        }
        Ok((
            PlotSettings {
                draw_speed: self.draw_speed,
                travel_speed: self.travel_speed,
                lift_time: self.lift_time,
                optimize: self.optimize,
                join_tolerance: self.join_tolerance,
            },
            OutputSettings {
                drying: self.drying,
                reorder: self.reorder,
                dry_seconds: self.dry_seconds,
                max_wet_passes: self.max_wet_passes,
                soak_mm: self.soak_mm,
                cell_mm: self.cell_mm,
                chunk_mm: self.chunk_mm,
                pen_change_seconds: self.pen_change_seconds,
                canvas_order: self.canvas_order,
            },
        ))
    }
}

#[derive(Clone, uniffi::Record)]
pub struct OutputHeat {
    pub width: u32,
    pub height: u32,
    pub cell_mm: f64,
    pub rgba: Vec<u8>,
    pub max: u16,
    pub inked: u64,
    pub above_limit: u64,
}

#[derive(Clone, uniffi::Record)]
pub struct OutputSummary {
    pub seconds: f64,
    pub draw_mm: f64,
    pub travel_mm: f64,
    pub wait_seconds: f64,
    pub waits: u64,
    pub changes: u64,
    pub strokes: u64,
    pub outside: u64,
}

#[derive(uniffi::Record)]
pub struct OutputFrame {
    pub revision: u64,
    pub route: Vec<u8>,
    pub times: Vec<u8>,
    pub timeline: Vec<u8>,
    pub maps: Vec<OutputHeat>,
    pub summary: OutputSummary,
}

#[derive(uniffi::Enum)]
pub enum OutputExport {
    Plan,
    RouteSvg,
}

#[derive(Default)]
pub(crate) struct OutputState {
    next_id: u64,
    current: Option<(u64, Key)>,
    job: Option<Job>,
    packing: Option<(Worker<OutputFrame>, u64)>,
    pub plan: Option<Arc<OutputPlan>>,
    packed: bool,
}

impl OutputState {
    pub(crate) fn cancel(&mut self) {
        self.current = None;
        self.job = None;
        self.packing = None;
        self.plan = None;
        self.packed = false;
    }

    pub(crate) fn ready_for(
        &self,
        rev: u64,
        doc: &Document,
        dynamics: vectorio_core::output::Dynamics,
    ) -> bool {
        self.packed
            && self.job.is_none()
            && self.packing.is_none()
            && self.current.as_ref().is_some_and(|(_, key)| {
                key.rev == rev && key.settings == doc.output && key.dynamics == dynamics
            })
            && self
                .plan
                .as_ref()
                .is_some_and(|plan| plan.motion == doc.plot && plan.stats.strokes > 0)
    }
}

fn describe(error: OutputError) -> EngineError {
    operation(match error {
        OutputError::InvalidSettings => "Los ajustes de salida están fuera de rango.",
        OutputError::MissingPen => "El dibujo utiliza una tinta que ya no existe.",
        OutputError::InvalidPenWidth => "El grosor de una tinta no es válido.",
        OutputError::InvalidCoordinates => "El dibujo contiene coordenadas no válidas.",
        OutputError::InvalidLength => "El dibujo contiene un trazo cuya longitud no es válida.",
        OutputError::Cancelled => "Cálculo cancelado.",
    })
}

fn heat(grid: &HeatGrid, limit: u16) -> OutputHeat {
    let (width, height, rgba) = grid.pixels(1200);
    OutputHeat {
        width: width as u32,
        height: height as u32,
        cell_mm: grid.cell_mm * grid.cols.max(grid.rows).div_ceil(1200).max(1) as f64,
        rgba: rgba.into_iter().flatten().collect(),
        max: grid.max(),
        inked: grid.inked() as u64,
        above_limit: grid.at_least(limit.saturating_add(1)) as u64,
    }
}

struct Route {
    bytes: Vec<u8>,
    times: Vec<u8>,
    count: u32,
}

impl Route {
    fn new(plan: &OutputPlan, rev: u64) -> Self {
        let mut bytes = Vec::with_capacity(crate::canvas::HEADER);
        bytes.extend(b"VCNV");
        bytes.extend(1u16.to_le_bytes());
        bytes.extend((crate::canvas::HEADER as u16).to_le_bytes());
        bytes.extend(rev.to_le_bytes());
        for v in [
            plan.paper.width_mm,
            plan.paper.height_mm,
            plan.paper.margin_mm,
        ] {
            bytes.extend((v as f32).to_le_bytes());
        }
        bytes.resize(crate::canvas::HEADER, 0);
        Self {
            bytes,
            times: Vec::new(),
            count: 0,
        }
    }

    fn segment(&mut self, points: [P; 2], width: f64, color: [u8; 3], flags: u32, time: [f64; 2]) {
        self.count += 1;
        for v in [points[0].x, points[0].y, points[1].x, points[1].y, width] {
            self.bytes.extend((v as f32).to_le_bytes());
        }
        self.bytes.extend([color[0], color[1], color[2], 255]);
        self.bytes.extend(flags.to_le_bytes());
        for v in time {
            self.times.extend((v as f32).to_le_bytes());
        }
    }
}

fn packed(plan: &OutputPlan, rev: u64, ticket: &Ticket) -> Result<OutputFrame, String> {
    let mut route = Route::new(plan, rev);
    let mut timeline = vec![[0u8; 5]; 768];
    let mut current_ink = [120, 122, 128];
    let duration = plan.stats.total_seconds.max(1e-9);
    for step in &plan.steps {
        ticket.check()?;
        let (start, end) = step.times();
        let kind = match *step {
            OutputStep::Draw { stroke, .. } => {
                let s = &plan.strokes[stroke];
                let pen = &plan.pens[s.pen];
                let total = length(&s.path).max(1e-9);
                let mut time = start;
                for (i, pair) in s.path.windows(2).enumerate() {
                    if i % 4096 == 0 {
                        ticket.check()?;
                    }
                    let next = (time + pair[0].dist(pair[1]) / total * (end - start)).min(end);
                    let flags = u32::from(i == 0) | (u32::from(i + 2 == s.path.len()) << 1);
                    route.segment(
                        [pair[0], pair[1]],
                        pen.width_mm,
                        pen.color,
                        flags,
                        [time, next],
                    );
                    time = next;
                }
                1
            }
            OutputStep::Travel { from, to, .. } => {
                route.segment([from, to], 0.24, [113, 141, 183], 7, [start, end]);
                2
            }
            OutputStep::Wait { .. } => 3,
            OutputStep::ChangePen { pen, .. } => {
                current_ink = plan.pens[pen].color;
                4
            }
        };
        let bin = |time: f64| (time / duration * 768.).floor().clamp(0., 767.) as usize;
        for sample in &mut timeline[bin(start)..=bin(end)] {
            if sample[0] <= kind {
                sample.copy_from_slice(&[
                    kind,
                    current_ink[0],
                    current_ink[1],
                    current_ink[2],
                    255,
                ]);
            }
        }
    }
    route.bytes[28..32].copy_from_slice(&route.count.to_le_bytes());
    let mut maps = vec![];
    for map in [&plan.total_heat, &plan.wet_before, &plan.wet_after] {
        ticket.check()?;
        maps.push(heat(map, plan.settings.max_wet_passes));
    }
    let s = &plan.stats;
    Ok(OutputFrame {
        revision: rev,
        route: route.bytes,
        times: route.times,
        timeline: timeline.into_iter().flatten().collect(),
        maps,
        summary: OutputSummary {
            seconds: s.total_seconds,
            draw_mm: s.draw_mm,
            travel_mm: s.travel_mm,
            wait_seconds: s.wait_seconds,
            waits: s.waits as u64,
            changes: s.pen_changes as u64,
            strokes: s.strokes as u64,
            outside: s.outside_points as u64,
        },
    })
}

#[uniffi::export]
impl VectorioEngine {
    pub fn output_options(&self) -> OutputOptions {
        let state = self.state.lock().unwrap();
        OutputOptions::read(&state.session.doc.plot, &state.session.doc.output)
    }

    pub fn configure_output(&self, options: OutputOptions) -> Result<(), EngineError> {
        let mut state = self.state.lock().unwrap();
        let (plot, output) = options.validated()?;
        state.session.doc.plot = plot;
        state.session.doc.output = output;
        state.workshops.output.cancel();
        Ok(())
    }

    pub fn output_ready(&self) -> bool {
        let state = self.state.lock().unwrap();
        let session = &state.session;
        session.export_ready()
            && state.workshops.output.ready_for(
                session.rev,
                &session.doc,
                state.preferences.machine.dynamics(),
            )
    }

    pub fn request_output(&self, revision: u64) -> Result<Option<u64>, EngineError> {
        let mut state = self.state.lock().unwrap();
        let crate::State {
            session,
            preferences,
            workshops,
            ..
        } = &mut *state;
        if session.rev != revision || session.rendered.rev != revision || !session.export_ready() {
            return Ok(None);
        }
        let output = &mut workshops.output;
        output.cancel();
        output.next_id = output.next_id.wrapping_add(1);
        let id = output.next_id;
        let job = Job::start(
            &session.doc,
            &session.rendered,
            preferences.machine.dynamics(),
            Arc::new(|| {}),
        );
        output.current = Some((id, job.key.clone()));
        output.job = Some(job);
        Ok(Some(id))
    }

    pub fn poll_output(&self, request: u64) -> Result<Option<OutputFrame>, EngineError> {
        let mut state = self.state.lock().unwrap();
        let revision = state.session.rev;
        let output = &mut state.workshops.output;
        if output
            .current
            .as_ref()
            .is_none_or(|(id, key)| *id != request || key.rev != revision)
        {
            return Err(operation("Cálculo cancelado."));
        }
        if let Some(job) = &output.job {
            use std::sync::mpsc::TryRecvError;
            let plan = match job.try_recv() {
                Ok(plan) => Arc::new(plan.map_err(describe)?),
                Err(TryRecvError::Empty) => return Ok(None),
                Err(TryRecvError::Disconnected) => {
                    return Err(operation("El análisis de salida se interrumpió."))
                }
            };
            output.job = None;
            let mut worker = Worker::new();
            let id = worker.submit({
                let plan = plan.clone();
                move |ticket| packed(&plan, revision, ticket)
            });
            output.plan = Some(plan);
            output.packing = Some((worker, id));
        }
        if let Some((worker, id)) = &output.packing {
            let Some(frame) = worker.take(*id) else {
                return Ok(None);
            };
            output.packing = None;
            let frame = frame.map_err(operation)?;
            output.packed = true;
            return Ok(Some(frame));
        }
        Ok(None)
    }

    pub fn cancel_output(&self, request: u64) {
        let mut state = self.state.lock().unwrap();
        let output = &mut state.workshops.output;
        if output
            .current
            .as_ref()
            .is_some_and(|(id, _)| *id == request)
        {
            output.cancel();
        }
    }

    pub fn export_output(&self, kind: OutputExport, path: String) -> Result<(), EngineError> {
        let state = self.state.lock().unwrap();
        let session = &state.session;
        let output = &state.workshops.output;
        if !session.export_ready()
            || !output.ready_for(
                session.rev,
                &session.doc,
                state.preferences.machine.dynamics(),
            )
        {
            return Err(operation("Espera al plan de salida actualizado."));
        }
        let plan = output.plan.as_ref().unwrap().clone();
        drop(state);
        let bytes = match kind {
            OutputExport::Plan => serde_json::to_vec_pretty(plan.as_ref()).map_err(operation)?,
            OutputExport::RouteSvg => {
                let doc = Document {
                    paper: plan.paper.clone(),
                    pens: plan.pens.clone(),
                    ..Document::default()
                };
                vectorio_core::svg_out::export(&doc, &plan.layers()).into_bytes()
            }
        };
        vectorio_engine::files::atomic_write(Path::new(&path), &bytes).map_err(operation)
    }
}
