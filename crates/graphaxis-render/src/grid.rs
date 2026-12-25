//! Rejilla espacial uniforme para selección en CPU, sin leer de la GPU.

use crate::scene::node_radius_px;

#[derive(Default)]
pub struct SpatialGrid {
    origin: [f32; 2],
    cell: f32,
    dim: [usize; 2],
    starts: Vec<u32>,
    items: Vec<u32>,
    max_radius: f32,
}

impl SpatialGrid {
    /// Reindexa los nodos `ids`. Reutiliza la memoria de llamadas anteriores.
    pub fn rebuild(
        &mut self,
        pos: &[[f32; 2]],
        radii: &[f32],
        ids: impl Iterator<Item = u32> + Clone,
    ) {
        self.starts.clear();
        self.items.clear();
        self.dim = [0, 0];
        self.max_radius = 0.0;
        let Some((lo, hi)) = crate::camera::bounds(ids.clone().map(|u| pos[u as usize])) else {
            return;
        };
        let n = ids.clone().count();
        let (w, h) = ((hi[0] - lo[0]).max(1.0), (hi[1] - lo[1]).max(1.0));
        self.origin = lo;
        self.cell = (w * h / n as f32).sqrt().max(w.max(h) / 1024.0) * 1.5;
        self.dim = [(w / self.cell) as usize + 1, (h / self.cell) as usize + 1];
        self.starts.resize(self.dim[0] * self.dim[1] + 1, 0);
        for u in ids.clone() {
            let c = self.cell_of(pos[u as usize]);
            self.starts[c + 1] += 1;
            self.max_radius = self.max_radius.max(radii[u as usize]);
        }
        for i in 1..self.starts.len() {
            self.starts[i] += self.starts[i - 1];
        }
        self.items.resize(n, 0);
        // `starts[c]` avanza como cursor y después se recoloca.
        for u in ids {
            let c = self.cell_of(pos[u as usize]);
            self.items[self.starts[c] as usize] = u;
            self.starts[c] += 1;
        }
        self.starts.rotate_right(1);
        self.starts[0] = 0;
    }

    fn cell_of(&self, p: [f32; 2]) -> usize {
        let f = |k: usize| {
            let c = (p[k] - self.origin[k]) / self.cell;
            (c.max(0.0) as usize).min(self.dim[k] - 1)
        };
        f(1) * self.dim[0] + f(0)
    }

    fn visit(&self, lo: [f32; 2], hi: [f32; 2], mut f: impl FnMut(u32)) {
        if self.dim[0] == 0 {
            return;
        }
        let end = |k: usize| self.origin[k] + self.cell * self.dim[k] as f32;
        if (0..2).any(|k| hi[k] < self.origin[k] || lo[k] > end(k)) {
            return;
        }
        let (a, b) = (self.cell_of(lo), self.cell_of(hi));
        for y in a / self.dim[0]..=b / self.dim[0] {
            let row = y * self.dim[0];
            let (s, e) = (
                self.starts[row + a % self.dim[0]],
                self.starts[row + b % self.dim[0] + 1],
            );
            self.items[s as usize..e as usize]
                .iter()
                .for_each(|&u| f(u));
        }
    }

    /// Nodo bajo el punto `w` de mundo, con `slack` puntos de tolerancia.
    pub fn pick(
        &self,
        pos: &[[f32; 2]],
        radii: &[f32],
        w: [f32; 2],
        // Puntos por unidad de las posiciones y de los radios.
        (zoom, scale): (f32, f32),
        slack: f32,
    ) -> Option<u32> {
        let reach = (node_radius_px(self.max_radius, scale) + slack) / zoom;
        let mut best: Option<(f32, u32)> = None;
        self.visit(
            [w[0] - reach, w[1] - reach],
            [w[0] + reach, w[1] + reach],
            |u| {
                let p = pos[u as usize];
                let d = (p[0] - w[0]).hypot(p[1] - w[1]) * zoom;
                // Distancia al borde: favorece al nodo pequeño dibujado sobre otro.
                let gap = d - node_radius_px(radii[u as usize], scale);
                if gap <= slack && best.is_none_or(|b| (d, u) < (b.0, b.1)) {
                    best = Some((d, u));
                }
            },
        );
        best.map(|b| b.1)
    }

    /// Nodos con el centro dentro del rectángulo de mundo.
    pub fn in_rect(&self, pos: &[[f32; 2]], lo: [f32; 2], hi: [f32; 2]) -> Vec<u32> {
        let mut out = Vec::new();
        self.visit(lo, hi, |u| {
            let p = pos[u as usize];
            if p[0] >= lo[0] && p[0] <= hi[0] && p[1] >= lo[1] && p[1] <= hi[1] {
                out.push(u);
            }
        });
        out.sort_unstable();
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use graphaxis_core::Rng;

    #[test]
    fn matches_brute_force() {
        let mut r = Rng::new(9);
        let n = 3000;
        let pos: Vec<[f32; 2]> = (0..n)
            .map(|_| [r.f32() * 900.0 - 300.0, r.f32() * 500.0])
            .collect();
        let radii: Vec<f32> = (0..n).map(|_| 2.0 + r.f32() * 8.0).collect();
        let mut g = SpatialGrid::default();
        let ids = (0..n as u32).filter(|u| u % 5 != 0);
        g.rebuild(&pos, &radii, ids.clone());
        for _ in 0..400 {
            let w = [r.f32() * 1000.0 - 350.0, r.f32() * 600.0 - 50.0];
            for zoom in [0.05, 0.7, 3.0] {
                let brute = ids
                    .clone()
                    .map(|u| {
                        let p = pos[u as usize];
                        ((p[0] - w[0]).hypot(p[1] - w[1]) * zoom, u)
                    })
                    .filter(|&(d, u)| d - node_radius_px(radii[u as usize], zoom) <= 2.0)
                    .min_by(|a, b| a.0.total_cmp(&b.0).then(a.1.cmp(&b.1)));
                assert_eq!(
                    g.pick(&pos, &radii, w, (zoom, zoom), 2.0),
                    brute.map(|b| b.1)
                );
            }
            let hi = [w[0] + 120.0, w[1] + 60.0];
            let brute: Vec<u32> = ids
                .clone()
                .filter(|&u| {
                    let p = pos[u as usize];
                    p[0] >= w[0] && p[0] <= hi[0] && p[1] >= w[1] && p[1] <= hi[1]
                })
                .collect();
            assert_eq!(g.in_rect(&pos, w, hi), brute);
        }
    }
}
