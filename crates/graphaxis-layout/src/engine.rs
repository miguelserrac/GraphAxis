//! Hilo de física: único escritor de las posiciones publicadas.

use crate::{
    force::{ForceParams, ForceSim},
    frames::PositionFrames,
};
use crossbeam_channel::{Receiver, Sender, TryRecvError};
use graphaxis_core::{BitSet, Topology};
use std::{
    sync::{
        atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering},
        Arc,
    },
    time::{Duration, Instant},
};

enum Command {
    Run(bool),
    Params(ForceParams),
    Active(BitSet, BitSet),
    Radii(Vec<f32>),
    Communities(Vec<i64>),
    MoveTo(Vec<[f32; 2]>, Duration),
    Stop,
}

/// Estado del motor, legible sin bloqueos.
#[derive(Default)]
pub struct EngineStatus {
    running: AtomicBool,
    converged: AtomicBool,
    animating: AtomicBool,
    ticks: AtomicU64,
    tick_micros: AtomicU32,
    motion: AtomicU32,
}

impl EngineStatus {
    pub fn running(&self) -> bool {
        self.running.load(Ordering::Relaxed)
    }
    pub fn converged(&self) -> bool {
        self.converged.load(Ordering::Relaxed)
    }
    /// Hay una transición hacia un layout estructural en curso.
    pub fn animating(&self) -> bool {
        self.animating.load(Ordering::Relaxed)
    }
    pub fn ticks(&self) -> u64 {
        self.ticks.load(Ordering::Relaxed)
    }
    pub fn tick_micros(&self) -> u32 {
        self.tick_micros.load(Ordering::Relaxed)
    }
    pub fn motion(&self) -> f32 {
        f32::from_bits(self.motion.load(Ordering::Relaxed))
    }
}

/// Controlador del hilo de layout. Al soltarlo, el hilo termina.
pub struct LayoutEngine {
    pub frames: Arc<PositionFrames>,
    pub status: Arc<EngineStatus>,
    tx: Sender<Command>,
}

impl LayoutEngine {
    /// `on_frame` se invoca tras cada publicación para pedir un repintado.
    pub fn new(
        topo: Arc<Topology>,
        positions: &[[f32; 2]],
        params: ForceParams,
        on_frame: impl Fn() + Send + 'static,
    ) -> Self {
        let frames = Arc::new(PositionFrames::new(positions));
        let status = Arc::new(EngineStatus::default());
        let (tx, rx) = crossbeam_channel::unbounded();
        let sim = ForceSim::new(topo, positions, params);
        let (f, s) = (frames.clone(), status.clone());
        std::thread::Builder::new()
            .name("graphaxis-layout".into())
            .spawn(move || run(sim, &rx, &f, &s, &on_frame))
            .expect("no se pudo crear el hilo de layout");
        Self { frames, status, tx }
    }

    fn send(&self, c: Command) {
        // Solo falla si el hilo ya terminó, y entonces no hay nada que mover.
        let _ = self.tx.send(c);
    }

    pub fn set_running(&self, on: bool) {
        self.status.running.store(on, Ordering::Relaxed);
        if on {
            self.status.converged.store(false, Ordering::Relaxed);
        }
        self.send(Command::Run(on));
    }

    pub fn set_params(&self, p: ForceParams) {
        self.send(Command::Params(p));
    }

    pub fn set_active(&self, nodes: BitSet, edges: BitSet) {
        self.send(Command::Active(nodes, edges));
    }

    pub fn set_radii(&self, r: Vec<f32>) {
        self.send(Command::Radii(r));
    }

    pub fn set_communities(&self, c: Vec<i64>) {
        self.send(Command::Communities(c));
    }

    /// Detiene la física y anima los nodos hasta `target`.
    pub fn move_to(&self, target: Vec<[f32; 2]>, duration: Duration) {
        self.status.running.store(false, Ordering::Relaxed);
        self.status.animating.store(true, Ordering::Relaxed);
        self.send(Command::MoveTo(target, duration));
    }
}

impl Drop for LayoutEngine {
    fn drop(&mut self) {
        self.send(Command::Stop);
    }
}

struct Transition {
    from: Vec<[f32; 2]>,
    to: Vec<[f32; 2]>,
    start: Instant,
    duration: Duration,
}

/// Intervalo mínimo entre publicaciones (unos 120 fotogramas por segundo).
const FRAME: Duration = Duration::from_micros(8_300);

fn run(
    mut sim: ForceSim,
    rx: &Receiver<Command>,
    frames: &PositionFrames,
    st: &EngineStatus,
    on_frame: &dyn Fn(),
) {
    let mut running = false;
    let mut moving: Option<Transition> = None;
    let publish = |sim: &ForceSim| {
        frames.publish(|i| sim.position(i));
        on_frame();
    };
    loop {
        let idle = !running && moving.is_none();
        let first = if idle {
            match rx.recv() {
                Ok(c) => Some(c),
                Err(_) => return,
            }
        } else {
            match rx.try_recv() {
                Ok(c) => Some(c),
                Err(TryRecvError::Empty) => None,
                Err(TryRecvError::Disconnected) => return,
            }
        };
        for c in first.into_iter().chain(rx.try_iter()) {
            match c {
                Command::Run(on) => {
                    running = on;
                    if on {
                        moving = None;
                        sim.reheat();
                    }
                }
                Command::Params(p) => sim.set_params(p),
                Command::Active(n, e) => sim.set_active(n, e),
                Command::Radii(r) if r.len() == sim.len() => sim.set_radii(&r),
                Command::Radii(_) => {}
                Command::Communities(c) => sim.set_communities(&c),
                Command::MoveTo(to, duration) if to.len() == sim.len() => {
                    running = false;
                    moving = Some(Transition {
                        from: (0..sim.len()).map(|i| sim.position(i)).collect(),
                        to,
                        start: Instant::now(),
                        duration,
                    });
                }
                Command::MoveTo(..) => {}
                Command::Stop => return,
            }
        }
        st.running.store(running, Ordering::Relaxed);
        st.animating.store(moving.is_some(), Ordering::Relaxed);
        let start = Instant::now();
        if let Some(t) = &moving {
            let k = t.start.elapsed().as_secs_f32() / t.duration.as_secs_f32().max(1e-6);
            if k >= 1.0 {
                sim.set_positions(&t.to);
                moving = None;
                st.animating.store(false, Ordering::Relaxed);
                publish(&sim);
            } else {
                let k = k * k * (3.0 - 2.0 * k);
                frames.publish(|i| {
                    let (a, b) = (t.from[i], t.to[i]);
                    [a[0] + (b[0] - a[0]) * k, a[1] + (b[1] - a[1]) * k]
                });
                on_frame();
                std::thread::sleep(FRAME.saturating_sub(start.elapsed()));
            }
        } else if running {
            sim.step();
            st.ticks.store(sim.ticks(), Ordering::Relaxed);
            st.tick_micros
                .store(start.elapsed().as_micros() as u32, Ordering::Relaxed);
            st.motion.store(sim.motion().to_bits(), Ordering::Relaxed);
            if sim.converged() {
                running = false;
                st.converged.store(true, Ordering::Relaxed);
                st.running.store(false, Ordering::Relaxed);
            }
            publish(&sim);
            std::thread::sleep(FRAME.saturating_sub(start.elapsed()));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::force::initial_positions;
    use graphaxis_core::demos::Demo;

    fn wait(mut done: impl FnMut() -> bool) {
        let t = Instant::now();
        while !done() {
            assert!(t.elapsed() < Duration::from_secs(20), "tiempo agotado");
            std::thread::sleep(Duration::from_millis(2));
        }
    }

    #[test]
    fn runs_pauses_and_animates() {
        let g = Demo::SupplyChain.build();
        let pos = initial_positions(g.node_count(), 1);
        let e = LayoutEngine::new(g.topo.clone(), &pos, ForceParams::default(), || {});
        e.set_running(true);
        wait(|| e.status.ticks() > 5);
        e.set_running(false);
        let target: Vec<[f32; 2]> = (0..g.node_count()).map(|i| [i as f32, 0.5]).collect();
        e.move_to(target.clone(), Duration::from_millis(30));
        wait(|| !e.status.animating());
        assert_eq!(e.frames.snapshot(), target);
        assert!(!e.status.running());
    }
}
