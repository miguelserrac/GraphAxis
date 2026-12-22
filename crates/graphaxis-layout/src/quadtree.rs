//! Quadtree plano en arena para la aproximación de Barnes-Hut.

const NONE: u32 = u32::MAX;
const MAX_DEPTH: u32 = 24;

#[derive(Clone, Copy, Debug)]
pub struct QuadNode {
    /// Centro de masas (suma ponderada hasta `finalize`).
    cx: f32,
    cy: f32,
    mass: f32,
    /// Lado de la celda.
    size: f32,
    /// Primer hijo; los cuatro son contiguos. `NONE` si es hoja.
    child: u32,
    /// Cabeza de la lista de cuerpos en hojas.
    body: u32,
}

/// Árbol reutilizable: tras la primera iteración no vuelve a pedir memoria.
#[derive(Default)]
pub struct QuadTree {
    nodes: Vec<QuadNode>,
    /// Siguiente cuerpo dentro de la misma hoja.
    next: Vec<u32>,
}

impl QuadTree {
    /// Reconstruye el árbol con los cuerpos `ids`.
    pub fn build(&mut self, x: &[f32], y: &[f32], mass: &[f32], ids: &[u32]) {
        self.nodes.clear();
        self.next.resize(x.len(), NONE);
        let (mut lo, mut hi) = ([f32::MAX; 2], [f32::MIN; 2]);
        for &i in ids {
            let p = [x[i as usize], y[i as usize]];
            for k in 0..2 {
                lo[k] = lo[k].min(p[k]);
                hi[k] = hi[k].max(p[k]);
            }
        }
        if ids.is_empty() {
            return;
        }
        let size = (hi[0] - lo[0]).max(hi[1] - lo[1]).max(1e-3) * 1.0001;
        let origin = [(lo[0] + hi[0]) * 0.5, (lo[1] + hi[1]) * 0.5];
        self.push_cell(size);
        for &i in ids {
            self.insert(i, x, y, mass, origin, size);
        }
        for n in &mut self.nodes {
            if n.mass > 0.0 {
                n.cx /= n.mass;
                n.cy /= n.mass;
            }
        }
    }

    fn push_cell(&mut self, size: f32) {
        self.nodes.push(QuadNode {
            cx: 0.0,
            cy: 0.0,
            mass: 0.0,
            size,
            child: NONE,
            body: NONE,
        });
    }

    fn insert(&mut self, i: u32, x: &[f32], y: &[f32], mass: &[f32], origin: [f32; 2], size: f32) {
        let (px, py, m) = (x[i as usize], y[i as usize], mass[i as usize]);
        let (mut cur, mut c, mut half) = (0usize, origin, size * 0.5);
        let mut depth = 0;
        let add = |n: &mut QuadNode, px: f32, py: f32, m: f32| {
            n.cx += px * m;
            n.cy += py * m;
            n.mass += m;
        };
        let quadrant =
            |c: [f32; 2], px: f32, py: f32| usize::from(px >= c[0]) | usize::from(py >= c[1]) << 1;
        loop {
            add(&mut self.nodes[cur], px, py, m);
            if self.nodes[cur].child == NONE {
                let occupant = self.nodes[cur].body;
                if occupant == NONE || depth >= MAX_DEPTH {
                    self.next[i as usize] = occupant;
                    self.nodes[cur].body = i;
                    return;
                }
                // Hoja ocupada: se subdivide y el ocupante baja un nivel.
                let first = self.nodes.len() as u32;
                for _ in 0..4 {
                    self.push_cell(half);
                }
                self.nodes[cur].child = first;
                self.nodes[cur].body = NONE;
                let (ox, oy, om) = (
                    x[occupant as usize],
                    y[occupant as usize],
                    mass[occupant as usize],
                );
                let q = first as usize + quadrant(c, ox, oy);
                add(&mut self.nodes[q], ox, oy, om);
                self.nodes[q].body = occupant;
                self.next[occupant as usize] = NONE;
            }
            let q = quadrant(c, px, py);
            cur = self.nodes[cur].child as usize + q;
            half *= 0.5;
            c[0] += if q & 1 != 0 { half } else { -half };
            c[1] += if q & 2 != 0 { half } else { -half };
            depth += 1;
        }
    }

    /// Suma `f(dx, dy, dist², masa)` sobre las celdas y cuerpos que actúan sobre `i`.
    #[inline]
    pub fn accumulate(
        &self,
        i: u32,
        pos: (&[f32], &[f32]),
        mass: &[f32],
        theta: f32,
        f: impl Fn(f32, f32, f32, f32) -> f32,
    ) -> [f32; 2] {
        let (x, y) = pos;
        let (px, py) = (x[i as usize], y[i as usize]);
        let mut acc = [0.0f32; 2];
        if self.nodes.is_empty() {
            return acc;
        }
        let theta2 = theta * theta;
        // Pila fija: como mucho tres hermanos pendientes por nivel.
        let mut stack = [0u32; 4 + 3 * MAX_DEPTH as usize];
        let mut top = 1;
        while top > 0 {
            top -= 1;
            let n = &self.nodes[stack[top] as usize];
            if n.mass <= 0.0 {
                continue;
            }
            if n.child != NONE {
                let (dx, dy) = (px - n.cx, py - n.cy);
                let d2 = dx * dx + dy * dy;
                if n.size * n.size < theta2 * d2 {
                    let k = f(dx, dy, d2, n.mass);
                    acc[0] += dx * k;
                    acc[1] += dy * k;
                } else {
                    for q in 0..4 {
                        stack[top] = n.child + q;
                        top += 1;
                    }
                }
                continue;
            }
            let mut b = n.body;
            while b != NONE {
                if b != i {
                    let (mut dx, mut dy) = (px - x[b as usize], py - y[b as usize]);
                    let mut d2 = dx * dx + dy * dy;
                    if d2 < 1e-6 {
                        // Cuerpos coincidentes: separación determinista por índice.
                        let a = (i.wrapping_mul(2_654_435_761) ^ b) as f32 * 1e-3;
                        let s = if i < b { 1e-2 } else { -1e-2 };
                        (dx, dy) = (a.cos() * s, a.sin() * s);
                        d2 = 1e-4;
                    }
                    let k = f(dx, dy, d2, mass[b as usize]);
                    acc[0] += dx * k;
                    acc[1] += dy * k;
                }
                b = self.next[b as usize];
            }
        }
        acc
    }

    pub fn total_mass(&self) -> f32 {
        self.nodes.first().map_or(0.0, |n| n.mass)
    }

    pub fn capacity(&self) -> usize {
        self.nodes.capacity()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use graphaxis_core::Rng;

    fn cloud(n: usize) -> (Vec<f32>, Vec<f32>, Vec<f32>, Vec<u32>) {
        let mut r = Rng::new(5);
        let x = (0..n).map(|_| r.f32() * 100.0).collect();
        let y = (0..n).map(|_| r.f32() * 100.0).collect();
        let m = (0..n).map(|_| 1.0 + r.f32() * 4.0).collect();
        (x, y, m, (0..n as u32).collect())
    }

    #[test]
    fn mass_is_conserved_with_coincident_points() {
        let mut t = QuadTree::default();
        let x = vec![1.0; 50];
        t.build(&x, &x, &[2.0; 50], &(0..50).collect::<Vec<_>>());
        assert!((t.total_mass() - 100.0).abs() < 1e-3);
        let f = t.accumulate(0, (&x, &x), &[2.0; 50], 0.8, |_, _, d2, m| m / d2);
        assert!(f[0].is_finite() && f[1].is_finite());
    }

    #[test]
    fn theta_zero_is_exact_and_default_is_close() {
        let (x, y, m, ids) = cloud(400);
        let mut t = QuadTree::default();
        t.build(&x, &y, &m, &ids);
        let law = |_: f32, _: f32, d2: f32, m: f32| m / d2;
        for i in (0..400).step_by(37) {
            let mut exact = [0.0f64; 2];
            for j in 0..400 {
                if j != i {
                    let (dx, dy) = (f64::from(x[i] - x[j]), f64::from(y[i] - y[j]));
                    let k = f64::from(m[j]) / (dx * dx + dy * dy);
                    exact[0] += dx * k;
                    exact[1] += dy * k;
                }
            }
            let norm = exact[0].hypot(exact[1]).max(1.0);
            for (theta, tol) in [(0.0, 1e-3), (0.8, 0.08)] {
                let a = t.accumulate(i as u32, (&x, &y), &m, theta, law);
                let err = (f64::from(a[0]) - exact[0]).hypot(f64::from(a[1]) - exact[1]);
                assert!(err / norm < tol, "theta {theta}: error {}", err / norm);
            }
        }
    }

    #[test]
    fn rebuild_does_not_allocate() {
        let (x, y, m, ids) = cloud(2000);
        let mut t = QuadTree::default();
        t.build(&x, &y, &m, &ids);
        let cap = t.capacity();
        for _ in 0..5 {
            t.build(&x, &y, &m, &ids);
        }
        assert_eq!(cap, t.capacity());
    }
}
