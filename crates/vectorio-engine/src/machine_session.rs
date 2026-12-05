//! Hilo de una conexión USB o Wi-Fi. El protocolo y Control viven en el núcleo.
use crate::Wake;
use std::sync::mpsc;
use std::time::{Duration, Instant};
use vectorio_core::machine::{
    remote,
    session::{self, Command},
    Link, MachineError, MachineSettings, Notice,
};

pub struct Worker<N> {
    pub tx: mpsc::Sender<Command>,
    pub rx: mpsc::Receiver<N>,
    thread: std::thread::JoinHandle<()>,
}

impl<N> Worker<N> {
    /// Cierra el canal y deja acabar la limpieza de la conexión dentro del plazo.
    pub fn close(self, timeout: Duration) {
        let Self { tx, thread, .. } = self;
        drop(tx);
        let start = Instant::now();
        while !thread.is_finished() && start.elapsed() < timeout {
            std::thread::sleep(Duration::from_millis(20));
        }
    }
}

pub fn connect_wifi<N: Send + 'static>(
    settings: MachineSettings,
    map: impl Fn(Notice) -> N + Send + 'static,
    wake: Wake,
) -> Worker<N> {
    connect_wifi_port(settings, remote::SERVICE_PORT, map, wake)
}

pub fn connect_wifi_port<N: Send + 'static>(
    settings: MachineSettings,
    port: u16,
    map: impl Fn(Notice) -> N + Send + 'static,
    wake: Wake,
) -> Worker<N> {
    let host = settings.wifi_host.trim().to_owned();
    spawn(
        move |commands, send| remote::run_with(remote::Bridge::with_port(&host, port), settings, commands, send),
        map,
        Some(wake),
    )
}

pub fn connect_usb<L: Link + 'static, N: Send + 'static>(
    open: impl FnOnce() -> Result<L, MachineError> + Send + 'static,
    settings: MachineSettings,
    map: impl Fn(Notice) -> N + Send + 'static,
    wake: Option<Wake>,
) -> Worker<N> {
    spawn(
        move |commands, send| session::run(open, settings, commands, send),
        map,
        wake,
    )
}

pub fn power_off(host: &str, wake: Wake) -> mpsc::Receiver<Result<remote::PowerOff, MachineError>> {
    let (tx, rx) = mpsc::channel();
    let host = host.trim().to_owned();
    std::thread::spawn(move || {
        if tx.send(remote::Bridge::new(&host).poweroff()).is_ok() {
            wake();
        }
    });
    rx
}

/// Hilo de la máquina: `run` es la sesión local (`session::run`) o la de la Raspberry
/// (`remote::run`); las dos atienden las mismas órdenes y dan los mismos avisos.
fn spawn<N: Send + 'static>(
    run: impl FnOnce(mpsc::Receiver<Command>, &dyn Fn(Notice)) + Send + 'static,
    map: impl Fn(Notice) -> N + Send + 'static,
    wake: Option<Wake>,
) -> Worker<N> {
    let (tx, cmds) = mpsc::channel();
    let (notes, rx) = mpsc::channel();
    let thread = std::thread::spawn(move || {
        let send = |notice: Notice| {
            if notes.send(map(notice)).is_ok() {
                if let Some(wake) = &wake {
                    wake();
                }
            }
        };
        run(cmds, &send);
    });
    Worker { tx, rx, thread }
}
