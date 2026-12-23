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
    Pinned(BitSet),
    Place(Vec<(u32, [f32; 2])>),
    /// Simulación nueva y marco donde publicarla.
    Topology(Box<ForceSim>, Arc<PositionFrames>),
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
            .spawn(move || run(sim, &rx, f, &s, &on_frame))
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

    pub fn set_pinned(&self, nodes: BitSet) {
        self.send(Command::Pinned(nodes));
    }

    /// Mueve nodos sueltos, por ejemplo al arrastrarlos.
    pub fn place(&self, nodes: Vec<(u32, [f32; 2])>) {
        self.send(Command::Place(nodes));
    }

    /// Cambia el grafo sin perder posiciones, parámetros ni el estado de marcha.
    /// Radios, comunidades y máscara activa deben enviarse de nuevo.
    pub fn set_topology(
        &mut self,
        topo: Arc<Topology>,
        positions: &[[f32; 2]],
        params: ForceParams,
        pinned: BitSet,
    ) {
        self.frames = Arc::new(PositionFrames::new(positions));
        let mut sim = ForceSim::new(topo, positions, params);
        sim.set_pinned(pinned);
        self.status.animating.store(false, Ordering::Relaxed);
        self.send(Command::Topology(Box::new(sim), self.frames.clone()));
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

impl Transition {
    /// Fracción de tiempo transcurrida; a partir de 1 ha terminado.
    fn progress(&self) -> f32 {
        self.start.elapsed().as_secs_f32() / self.duration.as_secs_f32().max(1e-6)
    }

    fn at(&self, i: usize, k: f32) -> [f32; 2] {
        let k = k.clamp(0.0, 1.0);
        let k = k * k * (3.0 - 2.0 * k);
        let (a, b) = (self.from[i], self.to[i]);
        [a[0] + (b[0] - a[0]) * k, a[1] + (b[1] - a[1]) * k]
    }
}

/// Intervalo mínimo entre publicaciones (unos 120 fotogramas por segundo).
const FRAME: Duration = Duration::from_micros(8_300);

fn run(
    mut sim: ForceSim,
    rx: &Receiver<Command>,
    mut frames: Arc<PositionFrames>,
    st: &EngineStatus,
    on_frame: &dyn Fn(),
) {
    let mut running = false;
    let mut moving: Option<Transition> = None;
    let publish = |sim: &ForceSim, frames: &PositionFrames| {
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
        let mut placed = false;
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
                    let from: Vec<_> = (0..sim.len()).map(|i| sim.position(i)).collect();
                    let keep = |(i, p)| if sim.is_pinned(i as u32) { from[i] } else { p };
                    let to = to.into_iter().enumerate().map(keep).collect();
                    moving = Some(Transition {
                        from,
                        to,
                        start: Instant::now(),
                        duration,
                    });
                }
                Command::MoveTo(..) => {}
                Command::Pinned(p) if p.len() == sim.len() => sim.set_pinned(p),
                Command::Pinned(_) => {}
                Command::Place(p) => {
                    if let Some(t) = moving.take() {
                        // Arrastrar interrumpe la transición donde esté.
                        let k = t.progress();
                        let at: Vec<_> = (0..sim.len()).map(|i| t.at(i, k)).collect();
                        sim.set_positions(&at);
                    }
                    sim.place(&p);
                    sim.stir();
                    placed = true;
                }
                Command::Topology(s, f) => {
                    (sim, frames) = (*s, f);
                    moving = None;
                }
                Command::Stop => return,
            }
        }
        st.running.store(running, Ordering::Relaxed);
        st.animating.store(moving.is_some(), Ordering::Relaxed);
        let start = Instant::now();
        if let Some(t) = &moving {
            let k = t.progress();
            if k >= 1.0 {
                sim.set_positions(&t.to);
                moving = None;
                st.animating.store(false, Ordering::Relaxed);
                publish(&sim, &frames);
            } else {
                frames.publish(|i| t.at(i, k));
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
            publish(&sim, &frames);
            std::thread::sleep(FRAME.saturating_sub(start.elapsed()));
        } else if placed {
            publish(&sim, &frames);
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
    fn swaps_the_topology_keeping_positions_and_pins() {
        let g = Demo::SupplyChain.build();
        let n = g.node_count();
        let pos = initial_positions(n, 1);
        let mut e = LayoutEngine::new(g.topo.clone(), &pos, ForceParams::default(), || {});
        e.place(vec![(2, [9.0, 9.0])]);
        wait(|| e.frames.get(2) == [9.0, 9.0]);
        assert_eq!(e.frames.get(3), pos[3]);
        // Un nodo más, en reposo: nada se mueve hasta que se pida.
        let mut edit = graphaxis_core::Edit::new(&g);
        let u = edit.add_node("nuevo", None).unwrap();
        edit.add_edge(u, 0, 1.0).unwrap();
        let h = edit.finish().unwrap().graph;
        let mut at = e.frames.snapshot();
        at.push([1.0, 2.0]);
        let pins = BitSet::from_indices(n + 1, [0]);
        e.set_topology(h.topo.clone(), &at, ForceParams::default(), pins);
        assert_eq!(e.frames.snapshot(), at);
        e.set_running(true);
        wait(|| e.frames.generation() > 5);
        e.set_running(false);
        assert_eq!(e.frames.len(), n + 1);
        assert_eq!(e.frames.get(0), at[0]);
        assert_ne!(e.frames.get(u), at[u as usize]);
        // Un layout estructural también respeta los nodos fijados.
        e.move_to(vec![[7.0, 7.0]; n + 1], Duration::from_millis(10));
        wait(|| !e.status.animating());
        assert_eq!((e.frames.get(0), e.frames.get(5)), (at[0], [7.0, 7.0]));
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
