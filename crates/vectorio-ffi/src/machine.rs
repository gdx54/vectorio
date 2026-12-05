use std::{
    process::{Child, Stdio},
    sync::{mpsc::TryRecvError, Arc},
    time::{Duration, Instant},
};

use vectorio_core::{
    machine::{
        remote, Command, Control, MachineError, MachineSettings, Notice, Outcome, SerialLink,
    },
    output::OutputPlan,
};
use vectorio_engine::machine_session::{self, Worker};

use crate::{operation, EngineError, VectorioEngine};

#[derive(Clone, Copy, PartialEq, uniffi::Enum)]
pub enum MachinePhase {
    Offline,
    Connecting,
    Ready,
    Busy,
    Plotting,
}

#[derive(Clone, uniffi::Record)]
pub struct MachineSnapshot {
    pub phase: MachinePhase,
    pub version: String,
    pub wifi: bool,
    pub engaged: bool,
    pub paused: bool,
    pub stopping: bool,
    pub away_from_origin: bool,
    pub waiting_pen: Option<String>,
    pub drying_seconds: Option<f64>,
    pub progress: u64,
    pub total: u64,
    pub position_seconds: f64,
    pub message: Option<String>,
}

#[derive(uniffi::Enum)]
pub enum MachineAction {
    Connect,
    Disconnect,
    PenUp,
    PenDown,
    Release,
    Home,
}

#[derive(uniffi::Object)]
pub struct MachineControl {
    inner: Arc<Control>,
}

#[uniffi::export]
impl MachineControl {
    pub fn pause(&self) {
        self.inner.pause();
    }
    pub fn resume(&self) {
        self.inner.resume();
    }
    pub fn stop(&self) {
        self.inner.stop();
        self.inner.resume();
    }
}

pub(crate) struct MachineState {
    phase: MachinePhase,
    worker: Option<Worker<Notice>>,
    settings: MachineSettings,
    control: Option<Arc<Control>>,
    awake: Option<Child>,
    plan: Option<Arc<OutputPlan>>,
    version: String,
    message: Option<String>,
    waiting_pen: Option<String>,
    drying_until: Option<Instant>,
    step: usize,
    step_elapsed: Duration,
    step_clock: Option<Instant>,
    running_since: Option<Instant>,
    paused: bool,
    engaged: bool,
    away: bool,
    homing: bool,
    close_after: bool,
}

impl Default for MachineState {
    fn default() -> Self {
        Self {
            phase: MachinePhase::Offline,
            worker: None,
            settings: MachineSettings::default(),
            control: None,
            awake: None,
            plan: None,
            version: String::new(),
            message: None,
            waiting_pen: None,
            drying_until: None,
            step: 0,
            step_elapsed: Duration::ZERO,
            step_clock: None,
            running_since: None,
            paused: false,
            engaged: false,
            away: false,
            homing: false,
            close_after: false,
        }
    }
}

fn describe(error: MachineError, wifi: bool) -> String {
    match error {
        MachineError::NotFound if wifi => "La Raspberry no encuentra la placa USB.".into(),
        MachineError::NotFound => "No se encuentra una placa conectada por USB.".into(),
        MachineError::Unreachable => "No responde el servicio del plóter por Wi-Fi.".into(),
        MachineError::Busy => "Otra aplicación o sesión está usando la máquina.".into(),
        MachineError::OutOfBounds => "El plan queda fuera del recorrido de la máquina.".into(),
        MachineError::InvalidSettings => "Los ajustes de la máquina no son válidos.".into(),
        MachineError::Io(detail)
        | MachineError::Unexpected(detail)
        | MachineError::Device(detail)
        | MachineError::Timeout(detail) => detail,
    }
}

impl MachineState {
    pub fn can_configure(&self) -> bool {
        self.phase == MachinePhase::Offline
    }

    fn send(&self, action: Command) -> Result<(), EngineError> {
        self.worker
            .as_ref()
            .and_then(|worker| worker.tx.send(action).ok())
            .ok_or_else(|| operation("La máquina está desconectada."))
    }

    fn stop_awake(&mut self) {
        if let Some(mut child) = self.awake.take() {
            let _ = child.kill();
            let _ = child.wait();
        }
    }

    fn finish_plot(&mut self) {
        self.control = None;
        self.plan = None;
        self.waiting_pen = None;
        self.drying_until = None;
        self.paused = false;
        self.running_since = None;
        self.step_clock = None;
        self.stop_awake();
    }

    fn disconnected(&mut self) {
        self.finish_plot();
        self.phase = MachinePhase::Offline;
        self.worker = None;
        self.engaged = false;
        self.homing = false;
        self.close_after = false;
        self.version.clear();
    }

    pub fn shutdown(&mut self) {
        if let Some(control) = &self.control {
            control.stop();
            control.resume();
        }
        if let Some(worker) = self.worker.take() {
            worker.close(Duration::from_secs(3));
        }
        self.disconnected();
    }

    fn hold(&mut self) {
        if let Some(clock) = self.step_clock.take() {
            self.step_elapsed += clock.elapsed();
        }
        self.paused = true;
    }

    fn resume(&mut self) {
        self.paused = false;
        self.waiting_pen = None;
        self.step_clock = Some(Instant::now());
        self.running_since = self.step_clock;
    }

    fn poll(&mut self) {
        while let Some(notice) = self.worker.as_ref().map(|worker| worker.rx.try_recv()) {
            match notice {
                Ok(Notice::Connected(version)) => {
                    self.phase = MachinePhase::Ready;
                    self.version = version;
                }
                Ok(Notice::Lost(error)) => {
                    let lost_during_plot =
                        self.settings.wifi && self.phase == MachinePhase::Plotting;
                    self.away |= self.phase == MachinePhase::Plotting || self.homing;
                    self.message = Some(if lost_during_plot {
                        "Se perdió el Wi-Fi durante el trazado. La Raspberry puede seguir trazando."
                            .into()
                    } else {
                        describe(error, self.settings.wifi)
                    });
                    self.disconnected();
                }
                Ok(Notice::Closed) | Err(TryRecvError::Disconnected) => self.disconnected(),
                Err(TryRecvError::Empty) => break,
                Ok(Notice::Ready { engaged }) => {
                    self.engaged = engaged;
                    self.phase = MachinePhase::Ready;
                    self.finish_plot();
                    if std::mem::take(&mut self.homing) && self.message.is_none() {
                        self.away = false;
                    }
                    if std::mem::take(&mut self.close_after)
                        && self.send(Command::Disconnect).is_ok()
                    {
                        self.phase = MachinePhase::Busy;
                    }
                }
                Ok(Notice::Failed(error)) => {
                    self.away |= self.phase == MachinePhase::Plotting;
                    self.message = Some(describe(error, self.settings.wifi));
                }
                Ok(Notice::Step { index, .. }) => {
                    self.step = index;
                    self.step_elapsed = Duration::ZERO;
                    self.step_clock = (!self.paused).then(Instant::now);
                    self.drying_until = None;
                }
                Ok(Notice::PenChange(pen)) => {
                    self.hold();
                    self.waiting_pen = self
                        .plan
                        .as_ref()
                        .and_then(|plan| plan.pens.get(pen))
                        .map(|ink| ink.name.clone());
                }
                Ok(Notice::Drying(ms)) => {
                    self.drying_until = Some(Instant::now() + Duration::from_millis(u64::from(ms)))
                }
                Ok(Notice::Paused | Notice::Button) => self.hold(),
                Ok(Notice::Resumed | Notice::ButtonResumed) => self.resume(),
                Ok(Notice::Done(Outcome::Finished)) => {
                    self.away = !self.settings.return_home;
                    self.message = Some("Trazado terminado.".into());
                    self.close_after = self.settings.disconnect_when_done;
                }
                Ok(Notice::Done(Outcome::Stopped)) => {
                    self.away = true;
                    self.message = Some("Trazado detenido. La pluma queda arriba.".into());
                }
            }
        }
        if self.phase == MachinePhase::Plotting
            && self.settings.break_minutes > 0
            && !self.paused
            && self.running_since.is_some_and(|since| {
                since.elapsed().as_secs() >= u64::from(self.settings.break_minutes) * 60
            })
        {
            if let Some(control) = &self.control {
                control.pause();
            }
        }
    }

    fn snapshot(&self) -> MachineSnapshot {
        let duration = self
            .plan
            .as_ref()
            .and_then(|plan| plan.steps.get(self.step))
            .map_or(0., |step| {
                let (start, end) = step.times();
                let elapsed = self.step_elapsed
                    + self
                        .step_clock
                        .map_or(Duration::ZERO, |clock| clock.elapsed());
                (start + elapsed.as_secs_f64()).min(end)
            });
        MachineSnapshot {
            phase: self.phase,
            version: self.version.clone(),
            wifi: self.settings.wifi,
            engaged: self.engaged,
            paused: self.paused,
            stopping: self
                .control
                .as_ref()
                .is_some_and(|control| control.is_stopped()),
            away_from_origin: self.away,
            waiting_pen: self.waiting_pen.clone(),
            drying_seconds: self
                .drying_until
                .map(|time| time.saturating_duration_since(Instant::now()).as_secs_f64()),
            progress: self.step as u64,
            total: self.plan.as_ref().map_or(0, |plan| plan.steps.len() as u64),
            position_seconds: duration,
            message: self.message.clone(),
        }
    }
}

impl Drop for MachineState {
    fn drop(&mut self) {
        if let Some(control) = &self.control {
            control.stop();
            control.resume();
        }
        self.stop_awake();
    }
}

#[uniffi::export]
impl VectorioEngine {
    pub fn machine_status(&self) -> MachineSnapshot {
        let mut state = self.state.lock().unwrap();
        let machine = &mut state.workshops.machine;
        machine.poll();
        machine.snapshot()
    }

    pub fn machine_action(&self, action: MachineAction) -> Result<MachineSnapshot, EngineError> {
        let mut state = self.state.lock().unwrap();
        let settings = state.preferences.machine.clone();
        let port = state.preferences.wifi_port;
        let machine = &mut state.workshops.machine;
        machine.poll();
        if matches!(action, MachineAction::Connect) {
            if machine.phase != MachinePhase::Offline {
                return Err(operation("La máquina ya tiene una conexión activa."));
            }
            if !settings.valid() || (settings.wifi && !remote::valid_host(&settings.wifi_host)) {
                return Err(operation(
                    "Revisa el host, el puerto y las medidas de la máquina.",
                ));
            }
            let worker = if settings.wifi {
                machine_session::connect_wifi_port(
                    settings.clone(),
                    port,
                    |notice| notice,
                    Arc::new(|| {}),
                )
            } else {
                machine_session::connect_usb(
                    || SerialLink::open_first().map(|(link, _)| link),
                    settings.clone(),
                    |notice| notice,
                    None,
                )
            };
            machine.settings = settings;
            machine.worker = Some(worker);
            machine.message = None;
            machine.phase = MachinePhase::Connecting;
        } else if machine.phase == MachinePhase::Connecting
            && matches!(action, MachineAction::Disconnect)
        {
            machine.disconnected();
        } else {
            if machine.phase != MachinePhase::Ready {
                return Err(operation("La máquina está ocupada o desconectada."));
            }
            machine.message = None;
            let order = match action {
                MachineAction::Disconnect if machine.away && machine.engaged => {
                    machine.close_after = true;
                    machine.homing = true;
                    Command::Home
                }
                MachineAction::Disconnect => Command::Disconnect,
                MachineAction::PenUp => Command::Pen(true),
                MachineAction::PenDown => Command::Pen(false),
                MachineAction::Release => Command::Release,
                MachineAction::Home => {
                    machine.homing = true;
                    Command::Home
                }
                MachineAction::Connect => unreachable!(),
            };
            machine.send(order)?;
            machine.phase = MachinePhase::Busy;
        }
        Ok(machine.snapshot())
    }

    pub fn start_machine_plot(&self) -> Result<Arc<MachineControl>, EngineError> {
        let mut state = self.state.lock().unwrap();
        let crate::State {
            session,
            preferences,
            workshops,
            ..
        } = &mut *state;
        if session.rendered.rev != session.rev
            || !session.export_ready()
            || !workshops.output.ready_for(
                session.rev,
                &session.doc,
                preferences.machine.dynamics(),
            )
        {
            return Err(operation("Espera al plan de salida actualizado."));
        }
        let plan = workshops.output.plan.as_ref().unwrap().clone();
        let machine = &mut workshops.machine;
        machine.poll();
        if machine.phase != MachinePhase::Ready {
            return Err(operation("La máquina no está lista para trazar."));
        }
        let control = Arc::new(Control::default());
        machine.send(Command::Plot(
            plan.clone(),
            session.doc.plot.clone(),
            control.clone(),
        ))?;
        machine.control = Some(control.clone());
        machine.plan = Some(plan);
        machine.step = 0;
        machine.step_elapsed = Duration::ZERO;
        machine.step_clock = None;
        machine.running_since = Some(Instant::now());
        machine.phase = MachinePhase::Plotting;
        machine.message = None;
        machine.awake = std::process::Command::new("/usr/bin/caffeinate")
            .args(["-i", "-w", &std::process::id().to_string()])
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .ok();
        Ok(Arc::new(MachineControl { inner: control }))
    }
}
