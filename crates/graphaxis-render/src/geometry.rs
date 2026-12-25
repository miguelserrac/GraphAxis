//! Forma de las aristas en CPU, idéntica a la que dibuja `graph.wgsl`.
//!
//! Todas las medidas están en puntos lógicos respecto al centro del lienzo.

use crate::scene::{edge_flag, EdgeInstance};
use std::f32::consts::TAU;

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum EdgeShape {
    /// Curva cuadrática `inicio, control, final`; recta si el control es el centro.
    Quad([[f32; 2]; 3]),
    /// Circunferencia apoyada en el nodo, de `from` a `from + sweep`.
    Loop {
        center: [f32; 2],
        radius: f32,
        from: f32,
        sweep: f32,
    },
}

/// Curvatura relativa a la longitud para el índice de una arista paralela.
pub fn bend_factor(k: i32) -> f32 {
    k.signum() as f32 * 0.14 * (k.abs() as f32).powf(0.8)
}

impl EdgeShape {
    /// `radius` es el radio en pantalla del nodo de origen.
    pub fn new(e: &EdgeInstance, a: [f32; 2], b: [f32; 2], radius: f32) -> Self {
        if e.width_flags & edge_flag::LOOP != 0 {
            let r = (radius * 0.9 + 6.0) * (1.0 + 0.3 * e.bend() as f32);
            let near = radius + 1.5;
            let from = (1.0 - near * near / (2.0 * r * r)).clamp(-1.0, 1.0).acos();
            return Self::Loop {
                center: [a[0], a[1] - r],
                radius: r,
                from,
                sweep: TAU - 2.0 * from,
            };
        }
        let mid = [(a[0] + b[0]) * 0.5, (a[1] + b[1]) * 0.5];
        let k = if e.is_curved() {
            bend_factor(e.bend())
        } else {
            0.0
        };
        let d = [b[0] - a[0], b[1] - a[1]];
        Self::Quad([a, [mid[0] + d[1] * k, mid[1] - d[0] * k], b])
    }

    pub fn point(&self, t: f32) -> [f32; 2] {
        match *self {
            Self::Quad([a, c, b]) => {
                let (u, v, w) = ((1.0 - t) * (1.0 - t), 2.0 * t * (1.0 - t), t * t);
                [
                    u * a[0] + v * c[0] + w * b[0],
                    u * a[1] + v * c[1] + w * b[1],
                ]
            }
            Self::Loop {
                center,
                radius,
                from,
                sweep,
            } => {
                let (s, c) = (from + sweep * t).sin_cos();
                [center[0] + radius * s, center[1] + radius * c]
            }
        }
    }

    /// Distancia de un punto a la arista.
    pub fn distance(&self, p: [f32; 2]) -> f32 {
        let steps = match self {
            Self::Quad([a, c, b]) => {
                // Descarta por la caja del polígono de control.
                let gap = |i: usize| {
                    let (lo, hi) = (a[i].min(b[i]).min(c[i]), a[i].max(b[i]).max(c[i]));
                    (lo - p[i]).max(p[i] - hi).max(0.0)
                };
                let far = gap(0).hypot(gap(1));
                if far > 16.0 {
                    return far;
                }
                let straight = (a[0] + b[0]) * 0.5 == c[0] && (a[1] + b[1]) * 0.5 == c[1];
                if straight {
                    1
                } else {
                    16
                }
            }
            Self::Loop { .. } => 24,
        };
        let mut best = f32::MAX;
        let mut prev = self.point(0.0);
        for i in 1..=steps {
            let next = self.point(i as f32 / steps as f32);
            best = best.min(segment_distance(p, prev, next));
            prev = next;
        }
        best
    }

    /// Punta de flecha: vértice y sus dos bases. `None` si no cabe.
    /// Con `always` se dibuja aunque el tramo sea corto, como al final de un arco.
    pub fn arrow(&self, target_radius: f32, size: f32, always: bool) -> Option<[[f32; 2]; 3]> {
        let (tip, dir) = match *self {
            Self::Quad([a, c, b]) => {
                if !always && (b[0] - a[0]).hypot(b[1] - a[1]) < target_radius + size * 2.0 {
                    return None;
                }
                let d = [b[0] - c[0], b[1] - c[1]];
                let len = d[0].hypot(d[1]).max(1e-3);
                let d = [d[0] / len, d[1] / len];
                (
                    [b[0] - d[0] * target_radius, b[1] - d[1] * target_radius],
                    d,
                )
            }
            Self::Loop { from, sweep, .. } => {
                let (s, c) = (from + sweep - 0.25).sin_cos();
                (self.point(1.0), [c, -s])
            }
        };
        let n = [-dir[1], dir[0]];
        let base = [tip[0] - dir[0] * size, tip[1] - dir[1] * size];
        let k = size * 0.42;
        Some([
            tip,
            [base[0] + n[0] * k, base[1] + n[1] * k],
            [base[0] - n[0] * k, base[1] - n[1] * k],
        ])
    }
}

fn segment_distance(p: [f32; 2], a: [f32; 2], b: [f32; 2]) -> f32 {
    let (dx, dy) = (b[0] - a[0], b[1] - a[1]);
    let len = dx * dx + dy * dy;
    let t = if len > 0.0 {
        (((p[0] - a[0]) * dx + (p[1] - a[1]) * dy) / len).clamp(0.0, 1.0)
    } else {
        0.0
    };
    (p[0] - a[0] - t * dx).hypot(p[1] - a[1] - t * dy)
}

/// Semigrosor y tamaño de flecha en pantalla, como en el sombreador.
pub fn edge_half_width(e: &EdgeInstance, zoom: f32) -> f32 {
    (e.width_flags & 255) as f32 / 32.0 * zoom.sqrt().clamp(0.55, 2.2)
}

pub fn arrow_size(half_width: f32) -> f32 {
    (half_width * 4.0 + 3.0).clamp(4.0, 13.0)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn edge(flags: u32) -> EdgeInstance {
        EdgeInstance::new(0, 1, 0, 1.0, flags)
    }

    #[test]
    fn parallel_edges_do_not_overlap() {
        let (a, b) = ([0.0, 0.0], [100.0, 0.0]);
        let mid = |k| {
            let e = edge(edge_flag::CURVED | edge_flag::bend(k));
            assert_eq!(e.bend(), k);
            EdgeShape::new(&e, a, b, 5.0).point(0.5)[1]
        };
        let y: Vec<f32> = (-3..=3).map(mid).collect();
        assert!(y.windows(2).all(|w| w[0] - w[1] > 3.0), "{y:?}");
        assert_eq!(EdgeShape::new(&edge(0), a, b, 5.0).point(0.5), [50.0, 0.0]);
    }

    #[test]
    fn loops_stand_outside_the_node() {
        for r in [1.1, 6.0, 40.0, 64.0] {
            for k in [0, 1, 6, 15] {
                let e = edge(edge_flag::CURVED | edge_flag::LOOP | edge_flag::bend(k));
                let s = EdgeShape::new(&e, [10.0, 20.0], [10.0, 20.0], r);
                let far = |p: [f32; 2]| (p[0] - 10.0).hypot(p[1] - 20.0);
                assert!((far(s.point(0.0)) - r - 1.5).abs() < 0.05);
                assert!((far(s.point(1.0)) - r - 1.5).abs() < 0.05);
                assert!(far(s.point(0.5)) > r + 8.0);
                assert!(s.arrow(r, 6.0, false).is_some());
            }
        }
    }

    #[test]
    fn distances() {
        let s = EdgeShape::new(&edge(0), [0.0, 0.0], [10.0, 0.0], 1.0);
        assert_eq!(s.distance([5.0, 3.0]), 3.0);
        assert_eq!(s.distance([13.0, 4.0]), 5.0);
        assert!(s.distance([5.0, 90.0]) > 80.0);
    }
}
