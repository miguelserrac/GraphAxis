//! ForceAtlas2 y Fruchterman-Reingold con repulsión de Barnes-Hut.

use crate::quadtree::QuadTree;
use graphaxis_core::{topology::Topology, BitSet, Rng};
use rayon::prelude::*;
use serde::{Deserialize, Serialize};
use std::sync::Arc;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ForceKind {
    #[default]
    ForceAtlas2,
    FruchtermanReingold,
}

/// Parámetros ajustables en vivo.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct ForceParams {
    pub kind: ForceKind,
    /// Apertura de Barnes-Hut: 0 es exacto, valores altos son más rápidos.
    pub theta: f32,
    /// Escala de la repulsión.
    pub scaling: f32,
    pub gravity: f32,
    pub strong_gravity: bool,
    pub lin_log: bool,
    pub prevent_overlap: bool,
    /// Atracción hacia el centroide de la comunidad (0 la desactiva).
    pub community_pull: f32,
    /// Exponente del peso de arista en la atracción.
    pub weight_influence: f32,
}

impl Default for ForceParams {
    fn default() -> Self {
        Self {
            kind: ForceKind::ForceAtlas2,
            theta: 0.8,
            scaling: 12.0,
            gravity: 1.0,
            strong_gravity: false,
            lin_log: false,
            prevent_overlap: false,
            community_pull: 0.0,
            weight_influence: 0.0,
        }
    }
}

/// Simulación de fuerzas sobre buffers `f32` contiguos.
pub struct ForceSim {
    topo: Arc<Topology>,
    pub params: ForceParams,
    pub pos_x: Vec<f32>,
    pub pos_y: Vec<f32>,
    /// Fuerza del tick anterior, usada para medir oscilación.
    vel_x: Vec<f32>,
    vel_y: Vec<f32>,
    /// Fuerza acumulada en el tick actual.
    disp_x: Vec<f32>,
    disp_y: Vec<f32>,
    mass: Vec<f32>,
    /// Masas unitarias para Fruchterman-Reingold.
    ones: Vec<f32>,
    radius: Vec<f32>,
    edge_pull: Vec<f32>,
    active: Vec<u32>,
    active_mask: BitSet,
    edge_mask: BitSet,
    /// Nodos fijados: ejercen fuerza pero no se desplazan.
    pinned: BitSet,
    community: Vec<u32>,
    centroids: Vec<[f32; 3]>,
    tree: QuadTree,
    grid: OverlapGrid,
    speed: f32,
    efficiency: f32,
    /// Factor de enfriamiento en `(0, 1]`.
    cooling: f32,
    ticks: u64,
    best_motion: f32,
    stale: u32,
    calm: u32,
    motion: f32,
}

/// Disposición inicial uniforme en un disco.
pub fn initial_positions(n: usize, seed: u64) -> Vec<[f32; 2]> {
    let mut r = Rng::new(seed);
    let radius = (n as f32).sqrt() * 14.0;
    (0..n)
        .map(|_| {
            let (a, d) = (r.f32() * std::f32::consts::TAU, r.f32().sqrt() * radius);
            [a.cos() * d, a.sin() * d]
        })
        .collect()
}

impl ForceSim {
    pub fn new(topo: Arc<Topology>, positions: &[[f32; 2]], params: ForceParams) -> Self {
        let (n, m) = (topo.node_count(), topo.edge_count());
        assert_eq!(positions.len(), n);
        let mut s = Self {
            params,
            pos_x: positions.iter().map(|p| p[0]).collect(),
            pos_y: positions.iter().map(|p| p[1]).collect(),
            vel_x: vec![0.0; n],
            vel_y: vec![0.0; n],
            disp_x: vec![0.0; n],
            disp_y: vec![0.0; n],
            mass: vec![1.0; n],
            ones: vec![1.0; n],
            radius: vec![4.0; n],
            edge_pull: Vec::new(),
            active: Vec::new(),
            active_mask: BitSet::full(n),
            edge_mask: BitSet::full(m),
            pinned: BitSet::new(n),
            community: Vec::new(),
            centroids: Vec::new(),
            tree: QuadTree::default(),
            grid: OverlapGrid::default(),
            speed: 1.0,
            efficiency: 1.0,
            cooling: 1.0,
            ticks: 0,
            best_motion: f32::MAX,
            stale: 0,
            calm: 0,
            motion: f32::MAX,
            topo,
        };
        s.refresh_masses();
        s.refresh_pull();
        s
    }

    pub fn len(&self) -> usize {
        self.pos_x.len()
    }

    pub fn is_empty(&self) -> bool {
        self.pos_x.is_empty()
    }

    pub fn ticks(&self) -> u64 {
        self.ticks
    }

    /// Desplazamiento medio del último tick, relativo al radio del grafo.
    pub fn motion(&self) -> f32 {
        self.motion
    }

    pub fn position(&self, i: usize) -> [f32; 2] {
        [self.pos_x[i], self.pos_y[i]]
    }

    pub fn set_positions(&mut self, p: &[[f32; 2]]) {
        for (i, p) in p.iter().enumerate().take(self.len()) {
            self.pos_x[i] = p[0];
            self.pos_y[i] = p[1];
        }
        self.reheat();
    }

    pub fn set_pinned(&mut self, nodes: BitSet) {
        self.pinned = nodes;
    }

    pub fn is_pinned(&self, u: u32) -> bool {
        self.pinned.get(u)
    }

    /// Coloca nodos sueltos sin devolver energía al resto.
    pub fn place(&mut self, nodes: &[(u32, [f32; 2])]) {
        for &(u, p) in nodes {
            let u = u as usize;
            if u < self.len() {
                (self.pos_x[u], self.pos_y[u]) = (p[0], p[1]);
                (self.vel_x[u], self.vel_y[u]) = (0.0, 0.0);
            }
        }
    }

    /// Anula el enfriamiento para que la física reaccione a un arrastre.
    pub fn stir(&mut self) {
        self.cooling = self.cooling.max(0.35);
        self.best_motion = f32::MAX;
        self.stale = 0;
        self.calm = 0;
    }

    pub fn set_params(&mut self, p: ForceParams) {
        let pull = p.weight_influence != self.params.weight_influence;
        if p.kind != self.params.kind {
            self.vel_x.fill(0.0);
            self.vel_y.fill(0.0);
        }
        self.params = p;
        if pull {
            self.refresh_pull();
        }
        self.reheat();
    }

    pub fn set_radii(&mut self, r: &[f32]) {
        self.radius.copy_from_slice(r);
    }

    /// Comunidad por nodo; una lista vacía desactiva la atracción por clúster.
    pub fn set_communities(&mut self, c: &[i64]) {
        self.community.clear();
        if c.len() == self.len() {
            let mut ids: Vec<i64> = c.to_vec();
            ids.sort_unstable();
            ids.dedup();
            self.community
                .extend(c.iter().map(|v| ids.binary_search(v).unwrap_or(0) as u32));
            self.centroids = vec![[0.0; 3]; ids.len()];
        }
        self.reheat();
    }

    /// Restringe la simulación; los nodos inactivos permanecen inmóviles.
    pub fn set_active(&mut self, nodes: BitSet, edges: BitSet) {
        self.active_mask = nodes;
        self.edge_mask = edges;
        self.refresh_masses();
        self.reheat();
    }

    fn refresh_masses(&mut self) {
        self.active.clear();
        self.active.extend(self.active_mask.iter());
        for (u, m) in self.mass.iter_mut().enumerate() {
            let u = u as u32;
            let d = self
                .topo
                .raw_out(u)
                .chain(self.topo.raw_in(u))
                .filter(|&(v, e)| self.edge_mask.get(e) && self.active_mask.get(v))
                .count();
            *m = 1.0 + d as f32;
        }
    }

    fn refresh_pull(&mut self) {
        let k = self.params.weight_influence;
        self.edge_pull.clear();
        self.edge_pull
            .extend(self.topo.edge_weights.iter().map(|&w| {
                if k == 0.0 {
                    1.0
                } else {
                    w.max(0.0).powf(k)
                }
            }));
        // Normaliza por la media para que la escala no dependa de las unidades.
        let mean = self.edge_pull.iter().sum::<f32>() / self.edge_pull.len().max(1) as f32;
        if k != 0.0 && mean > 0.0 {
            self.edge_pull.iter_mut().for_each(|w| *w /= mean);
        }
    }

    /// Devuelve la energía al sistema tras un cambio.
    pub fn reheat(&mut self) {
        self.cooling = 1.0;
        self.best_motion = f32::MAX;
        self.stale = 0;
        self.calm = 0;
        self.speed = self.speed.max(0.1);
        self.efficiency = 1.0;
    }

    pub fn converged(&self) -> bool {
        self.active.len() < 2 || self.calm >= 12
    }

    /// Avanza un tick. Sin asignaciones en heap una vez calentados los buffers.
    pub fn step(&mut self) {
        if self.active.is_empty() {
            return;
        }
        self.ticks += 1;
        let mass = match self.params.kind {
            ForceKind::ForceAtlas2 => &self.mass,
            ForceKind::FruchtermanReingold => &self.ones,
        };
        self.tree
            .build(&self.pos_x, &self.pos_y, mass, &self.active);
        self.update_centroids();
        std::mem::swap(&mut self.vel_x, &mut self.disp_x);
        std::mem::swap(&mut self.vel_y, &mut self.disp_y);
        self.compute_forces();
        let moved = match self.params.kind {
            ForceKind::ForceAtlas2 => self.integrate_fa2(),
            ForceKind::FruchtermanReingold => self.integrate_fr(),
        };
        if self.params.prevent_overlap {
            self.grid.relax(
                &mut self.pos_x,
                &mut self.pos_y,
                &self.radius,
                &self.active,
                &self.pinned,
            );
        }
        self.cool_down(moved);
    }

    fn update_centroids(&mut self) {
        if self.params.community_pull <= 0.0 || self.community.is_empty() {
            return;
        }
        self.centroids.fill([0.0; 3]);
        for &i in &self.active {
            let c = &mut self.centroids[self.community[i as usize] as usize];
            c[0] += self.pos_x[i as usize];
            c[1] += self.pos_y[i as usize];
            c[2] += 1.0;
        }
        for c in &mut self.centroids {
            let n = c[2].max(1.0);
            c[0] /= n;
            c[1] /= n;
        }
    }

    /// Longitud de arista ideal en Fruchterman-Reingold.
    fn fr_k(&self) -> f32 {
        8.0 * self.params.scaling.max(0.01).sqrt()
    }

    /// Radio cuadrático medio de los nodos activos respecto al centro.
    fn spread(&self) -> f32 {
        let sum: f64 = self
            .active
            .iter()
            .map(|&i| {
                let (x, y) = (self.pos_x[i as usize], self.pos_y[i as usize]);
                f64::from(x * x + y * y)
            })
            .sum();
        (sum / self.active.len().max(1) as f64).sqrt().max(1.0) as f32
    }

    fn compute_forces(&mut self) {
        let k = self.fr_k();
        let spread = self.spread();
        let fa2 = self.params.kind == ForceKind::ForceAtlas2;
        let source = if fa2 { &self.mass } else { &self.ones };
        let total: f32 = self.active.iter().map(|&i| source[i as usize]).sum();
        let Self {
            topo,
            params: p,
            pos_x: x,
            pos_y: y,
            disp_x,
            disp_y,
            mass,
            ones,
            radius,
            edge_pull,
            active_mask,
            edge_mask,
            community,
            centroids,
            tree,
            ..
        } = self;
        let (p, x, y) = (*p, &x[..], &y[..]);
        let pull_on = p.community_pull > 0.0 && !community.is_empty();
        disp_x
            .par_iter_mut()
            .zip(disp_y.par_iter_mut())
            .enumerate()
            .with_min_len(256)
            .for_each(|(i, (fx, fy))| {
                let u = i as u32;
                if !active_mask.get(u) {
                    (*fx, *fy) = (0.0, 0.0);
                    return;
                }
                let (px, py, m) = (x[i], y[i], mass[i]);
                let mut f = if fa2 {
                    let kr = p.scaling * m;
                    tree.accumulate(u, (x, y), mass, p.theta, |_, _, d2, mb| kr * mb / d2)
                } else {
                    // Repulsión clásica k² / d con masa unitaria por cuerpo.
                    tree.accumulate(u, (x, y), ones, p.theta, |_, _, d2, mb| k * k * mb / d2)
                };
                for (v, e) in topo.raw_out(u).chain(topo.raw_in(u)) {
                    if v == u || !edge_mask.get(e) || !active_mask.get(v) {
                        continue;
                    }
                    let (dx, dy) = (px - x[v as usize], py - y[v as usize]);
                    let d = (dx * dx + dy * dy).sqrt().max(1e-3);
                    if p.prevent_overlap && d < radius[i] + radius[v as usize] {
                        continue;
                    }
                    let w = edge_pull[e as usize];
                    let a = match (fa2, p.lin_log) {
                        (true, true) => w * d.ln_1p() / d,
                        (true, false) => w,
                        (false, true) => w * k * d.ln_1p() / d,
                        (false, false) => w * d / k,
                    };
                    f[0] -= dx * a;
                    f[1] -= dy * a;
                }
                if p.gravity > 0.0 {
                    let d = (px * px + py * py).sqrt().max(1e-3);
                    let g = p.gravity * m * if p.strong_gravity { 0.05 } else { 1.0 / d };
                    f[0] -= px * g;
                    f[1] -= py * g;
                    // Los nodos sueltos se frenan a poca distancia del grafo: a
                    // 2,2 radios medios la contención iguala a toda la repulsión.
                    let out = ((d / spread - 1.6) / 0.6).clamp(0.0, 3.0);
                    if out > 0.0 {
                        let kr = if fa2 { p.scaling * m } else { k * k };
                        let c = kr * total / (d * d) * out * out;
                        f[0] -= px * c;
                        f[1] -= py * c;
                    }
                }
                if pull_on {
                    let c = centroids[community[i] as usize];
                    let g = p.community_pull * m.sqrt();
                    f[0] -= (px - c[0]) * g;
                    f[1] -= (py - c[1]) * g;
                }
                (*fx, *fy) = (f[0], f[1]);
            });
    }

    /// Velocidad adaptativa de ForceAtlas2: global por tracción y local por oscilación.
    fn integrate_fa2(&mut self) -> f32 {
        let (mut swing, mut traction) = (0.0f64, 0.0f64);
        // Suma secuencial: el resultado no depende del reparto entre hilos.
        for &i in &self.active {
            let i = i as usize;
            let (dx, dy) = (self.disp_x[i], self.disp_y[i]);
            let (ox, oy) = (self.vel_x[i], self.vel_y[i]);
            let m = f64::from(self.mass[i]);
            swing += m * f64::from((dx - ox).hypot(dy - oy));
            traction += m * 0.5 * f64::from((dx + ox).hypot(dy + oy));
        }
        let n = self.active.len() as f64;
        let est = 0.05 * n.sqrt();
        let mut jitter = est.sqrt().max((est * traction / (n * n)).min(10.0));
        if swing > 2.0 * traction {
            if self.efficiency > 0.05 {
                self.efficiency *= 0.5;
            }
            jitter = jitter.max(1.0);
        }
        let target = jitter * f64::from(self.efficiency) * traction / swing.max(1e-9);
        if swing > jitter * traction {
            if self.efficiency > 0.05 {
                self.efficiency *= 0.7;
            }
        } else if self.speed < 1000.0 {
            self.efficiency *= 1.3;
        }
        let target = target.min(1e4) as f32;
        self.speed += (target - self.speed).min(0.5 * self.speed);
        let speed = self.speed;
        let cap = 10.0 * (n as f32).sqrt().max(4.0);
        let mut moved = 0.0f64;
        for &i in &self.active {
            if self.pinned.get(i) {
                continue;
            }
            let i = i as usize;
            let (dx, dy) = (self.disp_x[i], self.disp_y[i]);
            let sw = self.mass[i] * (dx - self.vel_x[i]).hypot(dy - self.vel_y[i]);
            let mut f = self.cooling * speed / (1.0 + (speed * sw).sqrt());
            let len = dx.hypot(dy);
            if len * f > cap {
                f = cap / len;
            }
            self.pos_x[i] += dx * f;
            self.pos_y[i] += dy * f;
            moved += f64::from(len * f);
        }
        moved as f32 / self.active.len() as f32
    }

    /// Integración con temperatura: el paso máximo se reduce al enfriarse.
    fn integrate_fr(&mut self) -> f32 {
        let temp = self.fr_k() * 1.5 * self.cooling;
        let mut moved = 0.0f64;
        for &i in &self.active {
            if self.pinned.get(i) {
                continue;
            }
            let i = i as usize;
            let (dx, dy) = (self.disp_x[i], self.disp_y[i]);
            let len = dx.hypot(dy).max(1e-6);
            let step = (len * 0.1).min(temp);
            self.pos_x[i] += dx / len * step;
            self.pos_y[i] += dy / len * step;
            moved += f64::from(step);
        }
        moved as f32 / self.active.len() as f32
    }

    /// Enfría cuando el movimiento deja de disminuir y detecta la convergencia.
    fn cool_down(&mut self, moved: f32) {
        let mut r2 = 0.0f64;
        for &i in &self.active {
            let (x, y) = (self.pos_x[i as usize], self.pos_y[i as usize]);
            r2 += f64::from(x * x + y * y);
        }
        let radius = (r2 / self.active.len() as f64).sqrt().max(1.0) as f32;
        self.motion = moved / radius;
        if self.motion < self.best_motion * 0.97 {
            self.best_motion = self.motion;
            self.stale = 0;
        } else {
            self.stale += 1;
            if self.stale >= 25 {
                self.cooling *= 0.93;
            }
        }
        if self.motion < 2.5e-4 {
            self.calm += 1;
        } else {
            self.calm = 0;
        }
    }

    /// Suma vectorial de las fuerzas del último tick.
    pub fn net_force(&self) -> [f64; 2] {
        self.active.iter().fold([0.0; 2], |a, &i| {
            [
                a[0] + f64::from(self.disp_x[i as usize]),
                a[1] + f64::from(self.disp_y[i as usize]),
            ]
        })
    }
}

/// Rejilla uniforme reutilizable para separar nodos solapados.
#[derive(Default)]
struct OverlapGrid {
    starts: Vec<u32>,
    items: Vec<u32>,
    cell: Vec<u32>,
    shift: Vec<[f32; 2]>,
}

impl OverlapGrid {
    fn relax(&mut self, x: &mut [f32], y: &mut [f32], r: &[f32], ids: &[u32], pinned: &BitSet) {
        let max_r = ids.iter().fold(0.0f32, |a, &i| a.max(r[i as usize]));
        if max_r <= 0.0 {
            return;
        }
        let (mut lo, mut hi) = ([f32::MAX; 2], [f32::MIN; 2]);
        for &i in ids {
            let i = i as usize;
            lo = [lo[0].min(x[i]), lo[1].min(y[i])];
            hi = [hi[0].max(x[i]), hi[1].max(y[i])];
        }
        let span = (hi[0] - lo[0]).max(hi[1] - lo[1]).max(1.0);
        let size = (2.0 * max_r).max(span / 512.0);
        let dim = (span / size) as usize + 1;
        self.cell.resize(x.len(), 0);
        self.starts.clear();
        self.starts.resize(dim * dim + 1, 0);
        for &i in ids {
            let u = i as usize;
            let cx = (((x[u] - lo[0]) / size) as usize).min(dim - 1);
            let cy = (((y[u] - lo[1]) / size) as usize).min(dim - 1);
            self.cell[u] = (cy * dim + cx) as u32;
            self.starts[cy * dim + cx + 1] += 1;
        }
        for c in 0..dim * dim {
            self.starts[c + 1] += self.starts[c];
        }
        self.items.clear();
        self.items.resize(ids.len(), 0);
        // Reparto estable: se rellena hacia atrás desde el final de cada celda.
        for &i in ids.iter().rev() {
            let c = self.cell[i as usize] as usize + 1;
            self.starts[c] -= 1;
            self.items[self.starts[c] as usize] = i;
        }
        // Tras el reparto, `starts[c + 1]` marca el inicio de la celda `c`.
        let total = ids.len() as u32;
        let bounds = |c: usize| {
            let a = self.starts[c + 1];
            let b = self.starts.get(c + 2).copied().unwrap_or(total);
            (a as usize, b as usize)
        };
        let mut shift = std::mem::take(&mut self.shift);
        shift.resize(x.len(), [0.0; 2]);
        for &i in ids {
            let u = i as usize;
            let c = self.cell[u] as usize;
            let (cx, cy) = ((c % dim) as isize, (c / dim) as isize);
            let mut acc = [0.0f32; 2];
            for oy in -1..=1 {
                for ox in -1..=1 {
                    let (qx, qy) = (cx + ox, cy + oy);
                    if qx < 0 || qy < 0 || qx >= dim as isize || qy >= dim as isize {
                        continue;
                    }
                    let (a, b) = bounds(qy as usize * dim + qx as usize);
                    for &j in &self.items[a..b] {
                        if j == i {
                            continue;
                        }
                        let v = j as usize;
                        let (mut dx, mut dy) = (x[u] - x[v], y[u] - y[v]);
                        let need = (r[u] + r[v]) * 1.05;
                        let mut d2 = dx * dx + dy * dy;
                        if d2 >= need * need {
                            continue;
                        }
                        if d2 < 1e-6 {
                            let s = if i < j { 1.0 } else { -1.0 };
                            let a = (i ^ j) as f32;
                            (dx, dy) = (a.cos() * s * 0.1, a.sin() * s * 0.1);
                            d2 = 0.01;
                        }
                        let d = d2.sqrt();
                        let k = 0.45 * (need - d) / d;
                        acc[0] += dx * k;
                        acc[1] += dy * k;
                    }
                }
            }
            shift[u] = acc;
        }
        for &i in ids {
            if pinned.get(i) {
                continue;
            }
            let u = i as usize;
            x[u] += shift[u][0];
            y[u] += shift[u][1];
        }
        self.shift = shift;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use graphaxis_core::demos::Demo;

    fn pair(params: ForceParams) -> f32 {
        let t = Arc::new(Topology::from_edges(2, false, &[(0, 1, 1.0)]));
        let mut s = ForceSim::new(t, &[[-60.0, 3.0], [55.0, -2.0]], params);
        for _ in 0..3000 {
            s.step();
        }
        (s.pos_x[0] - s.pos_x[1]).hypot(s.pos_y[0] - s.pos_y[1])
    }

    #[test]
    fn two_bodies_reach_the_analytic_equilibrium() {
        // FA2: d = k_r · m₁ · m₂ / d con m = grado + 1 = 2.
        let p = ForceParams {
            gravity: 0.0,
            ..Default::default()
        };
        let d = pair(p);
        assert!((d - (4.0 * p.scaling).sqrt()).abs() < 0.1, "FA2: {d}");
        // FR: k² / d = d² / k implica d = k.
        let p = ForceParams {
            kind: ForceKind::FruchtermanReingold,
            ..p
        };
        let (d, k) = (pair(p), 8.0 * p.scaling.sqrt());
        assert!((d - k).abs() < 0.5, "FR: {d} frente a {k}");
    }

    #[test]
    fn internal_forces_cancel_out() {
        let g = Demo::SupplyChain.build();
        let p = ForceParams {
            theta: 0.0,
            gravity: 0.0,
            ..Default::default()
        };
        let pos = initial_positions(g.node_count(), 1);
        let mut s = ForceSim::new(g.topo.clone(), &pos, p);
        s.step();
        let [fx, fy] = s.net_force();
        let scale: f64 = s.disp_x.iter().map(|v| f64::from(v.abs())).sum();
        assert!(fx.hypot(fy) / scale < 1e-4, "resultante {fx}, {fy}");
    }

    #[test]
    fn converges_and_stays_finite() {
        let g = Demo::Fraud.build();
        let pos = initial_positions(g.node_count(), 7);
        for kind in [ForceKind::ForceAtlas2, ForceKind::FruchtermanReingold] {
            let mut s = ForceSim::new(
                g.topo.clone(),
                &pos,
                ForceParams {
                    kind,
                    ..Default::default()
                },
            );
            let mut early = 0.0;
            for t in 0..4000 {
                s.step();
                if t == 5 {
                    early = s.motion();
                }
                if s.converged() {
                    break;
                }
            }
            assert!(s.converged(), "{kind:?} no converge: {}", s.motion());
            assert!(s.motion() < early * 0.2);
            assert!(s.pos_x.iter().chain(&s.pos_y).all(|v| v.is_finite()));
        }
    }

    #[test]
    fn same_seed_same_layout() {
        let g = Demo::SupplyChain.build();
        let run = || {
            let pos = initial_positions(g.node_count(), 99);
            let mut s = ForceSim::new(g.topo.clone(), &pos, ForceParams::default());
            (0..60).for_each(|_| s.step());
            (s.pos_x, s.pos_y)
        };
        assert_eq!(run(), run());
    }

    #[test]
    fn overlap_removal_separates_nodes() {
        let t = Arc::new(Topology::from_edges(60, false, &[(0, 1, 1.0)]));
        let pos: Vec<_> = initial_positions(60, 3)
            .iter()
            .map(|p| [p[0] * 0.02, p[1] * 0.02])
            .collect();
        let p = ForceParams {
            prevent_overlap: true,
            ..Default::default()
        };
        let mut s = ForceSim::new(t, &pos, p);
        s.set_radii(&[6.0; 60]);
        (0..800).for_each(|_| s.step());
        let mut worst = f32::MAX;
        for i in 0..60 {
            for j in 0..i {
                worst = worst.min((s.pos_x[i] - s.pos_x[j]).hypot(s.pos_y[i] - s.pos_y[j]));
            }
        }
        assert!(worst > 11.0, "distancia mínima {worst}");
    }

    #[test]
    fn isolated_nodes_stay_near_the_graph() {
        // Una malla conexa y un par de nodos sin aristas hacia ella.
        let n = 602;
        let mut e: Vec<(u32, u32, f32)> = (0..600)
            .flat_map(|i| [(i, (i + 1) % 600, 1.0), (i, (i * 7 + 3) % 600, 1.0)])
            .collect();
        e.push((600, 601, 1.0));
        let topo = Arc::new(Topology::from_edges(n, true, &e));
        let mut s = ForceSim::new(topo, &initial_positions(n, 1), Default::default());
        for _ in 0..400 {
            s.step();
        }
        let r = |i: usize| s.pos_x[i].hypot(s.pos_y[i]);
        let main = (0..600).map(r).fold(0.0, f32::max);
        assert!(r(600) < 3.0 * main, "{} frente a {main}", r(600));
    }

    #[test]
    fn pinned_nodes_stay_put_while_the_rest_moves() {
        for kind in [ForceKind::ForceAtlas2, ForceKind::FruchtermanReingold] {
            let g = Demo::SupplyChain.build();
            let pos = initial_positions(g.node_count(), 5);
            let params = ForceParams {
                kind,
                prevent_overlap: true,
                ..Default::default()
            };
            let mut s = ForceSim::new(g.topo.clone(), &pos, params);
            s.set_radii(&vec![20.0; g.node_count()]);
            s.set_pinned(BitSet::from_indices(g.node_count(), [3, 40]));
            s.place(&[(40, [500.0, -20.0])]);
            for _ in 0..30 {
                s.step();
            }
            assert_eq!(s.position(3), pos[3]);
            assert_eq!(s.position(40), [500.0, -20.0]);
            assert_ne!(s.position(4), pos[4]);
        }
    }

    #[test]
    fn inactive_nodes_do_not_move() {
        let g = Demo::SupplyChain.build();
        let pos = initial_positions(g.node_count(), 2);
        let mut s = ForceSim::new(g.topo.clone(), &pos, ForceParams::default());
        let mut mask = BitSet::full(g.node_count());
        mask.remove(10);
        s.set_active(mask, BitSet::full(g.edge_count()));
        (0..20).for_each(|_| s.step());
        assert_eq!(s.position(10), pos[10]);
        assert_ne!(s.position(11), pos[11]);
    }
}
