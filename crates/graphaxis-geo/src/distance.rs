//! Distancias y arcos de círculo máximo.

use crate::{
    projection::{project64, WORLD},
    LatLon,
};

/// Radio medio de la Tierra (IUGG).
pub const EARTH_KM: f64 = 6371.0088;

/// Distancia sobre la esfera entre dos puntos.
pub fn haversine_km(a: LatLon, b: LatLon) -> f64 {
    let (la, lb) = (a.lat.to_radians(), b.lat.to_radians());
    let (dy, dx) = (lb - la, (b.lon - a.lon).to_radians());
    let h = (dy / 2.0).sin().powi(2) + la.cos() * lb.cos() * (dx / 2.0).sin().powi(2);
    2.0 * EARTH_KM * h.min(1.0).sqrt().asin()
}

fn vector(p: LatLon) -> [f64; 3] {
    let (s, c) = p.lat.to_radians().sin_cos();
    let (sl, cl) = p.lon.to_radians().sin_cos();
    [c * cl, c * sl, s]
}

fn point([x, y, z]: [f64; 3]) -> LatLon {
    LatLon {
        lat: z.atan2(x.hypot(y)).to_degrees(),
        lon: y.atan2(x).to_degrees(),
    }
}

/// Círculo máximo entre dos puntos.
struct Great {
    a: [f64; 3],
    b: [f64; 3],
    angle: f64,
}

impl Great {
    fn at(&self, t: f64) -> LatLon {
        let s = self.angle.sin();
        let (u, v) = (
            ((1.0 - t) * self.angle).sin() / s,
            (t * self.angle).sin() / s,
        );
        point([0, 1, 2].map(|k| u * self.a[k] + v * self.b[k]))
    }
}

/// Trazado proyectado del camino más corto entre dos puntos, con un error menor
/// que `tolerance` unidades. Si cruza el antimeridiano se parte en el borde del
/// mapa y sigue por el otro lado.
///
/// `bend` separa aristas paralelas: desvía el centro del trazado esa fracción de
/// su longitud, hacia la izquierda si es positiva.
pub fn arc(a: LatLon, b: LatLon, tolerance: f64, bend: f64) -> Vec<Vec<[f32; 2]>> {
    let (va, vb) = (vector(a), vector(b));
    // Con la cuerda, y no con el coseno, no se pierde precisión entre puntos cercanos.
    let chord: f64 = (0..3).map(|k| (va[k] - vb[k]).powi(2)).sum::<f64>().sqrt();
    let g = Great {
        a: va,
        b: vb,
        angle: 2.0 * (chord / 2.0).min(1.0).asin(),
    };
    let start = plane(a.lon, a.lat);
    // Las abscisas son continuas: pueden salirse del mapa y se recolocan al final.
    let mut out = vec![start];
    let straight = g.angle < 1e-9 || g.angle > std::f64::consts::PI - 1e-7;
    if !straight {
        // Cuatro tramos iniciales garantizan que ninguno dé media vuelta.
        for i in 0..4 {
            let (t0, t1) = (f64::from(i) / 4.0, f64::from(i + 1) / 4.0);
            refine(&g, t0, t1, tolerance, 0, &mut out);
        }
        out.pop();
    }
    // El último punto es exactamente el destino, visto desde el lado al que se llega.
    let from = out[out.len() - 1][0];
    let [x, y] = plane(b.lon, b.lat);
    let end = [from + turn(from, x), y];
    let away = |p: &[f64; 2]| off_line(*p, start, end) > tolerance;
    if !out.iter().any(away) {
        out.truncate(1);
    }
    out.push(end);
    if bend != 0.0 {
        out = bow(&out, bend);
    }
    split(&out)
}

/// Diferencia de abscisas por el camino corto.
fn turn(from: f64, to: f64) -> f64 {
    (to - from + 1.5 * WORLD).rem_euclid(WORLD) - WORLD / 2.0
}

fn plane(lon: f64, lat: f64) -> [f64; 2] {
    project64(LatLon { lat, lon })
}

/// Distancia de un punto a la recta que une otros dos.
fn off_line(m: [f64; 2], p: [f64; 2], q: [f64; 2]) -> f64 {
    let (dx, dy) = (q[0] - p[0], q[1] - p[1]);
    let (mx, my) = (m[0] - p[0], m[1] - p[1]);
    let len = dx.hypot(dy);
    if len > 0.0 {
        (mx * dy - my * dx).abs() / len
    } else {
        mx.hypot(my)
    }
}

fn refine(g: &Great, t0: f64, t1: f64, tol: f64, depth: u8, out: &mut Vec<[f64; 2]>) {
    let start = out[out.len() - 1];
    let next = |t: f64, from: f64| {
        let p = g.at(t);
        let [x, y] = plane(p.lon, p.lat);
        [from + turn(from, x), y]
    };
    let mid = next((t0 + t1) / 2.0, start[0]);
    let end = next(t1, mid[0]);
    if off_line(mid, start, end) > tol && depth < 9 {
        let half = (t0 + t1) / 2.0;
        refine(g, t0, half, tol, depth + 1, out);
        refine(g, half, t1, tol, depth + 1, out);
    } else {
        out.push(end);
    }
}

/// Arquea un trazado hacia un lado sin mover sus extremos.
fn bow(points: &[[f64; 2]], bend: f64) -> Vec<[f64; 2]> {
    let (a, b) = (points[0], points[points.len() - 1]);
    let d = [b[0] - a[0], b[1] - a[1]];
    let len = d[0].hypot(d[1]);
    if len == 0.0 {
        return points.to_vec();
    }
    // Un tramo recto se parte en doce para que se vea curvo.
    let steps = 12usize.div_ceil(points.len() - 1);
    let mut fine = vec![a];
    for w in points.windows(2) {
        for i in 1..=steps {
            let t = i as f64 / steps as f64;
            fine.push([0, 1].map(|k| w[0][k] + (w[1][k] - w[0][k]) * t));
        }
    }
    let n = (fine.len() - 1) as f64;
    for (i, p) in fine.iter_mut().enumerate() {
        let t = i as f64 / n;
        let k = 2.0 * t * (1.0 - t) * bend;
        *p = [p[0] + d[1] * k, p[1] - d[0] * k];
    }
    fine
}

/// Reparte el trazado en tramos dentro del mapa.
fn split(points: &[[f64; 2]]) -> Vec<Vec<[f32; 2]>> {
    let half = WORLD / 2.0;
    let flat = |x: f64, y: f64| [x as f32, y as f32];
    let mut shift = 0.0;
    let mut parts = vec![vec![flat(points[0][0], points[0][1])]];
    for w in points.windows(2) {
        let [p, q] = [w[0], w[1]];
        while (q[0] - shift).abs() > half + 1e-6 {
            let side = half.copysign(q[0] - shift);
            let k = ((shift + side - p[0]) / (q[0] - p[0])).clamp(0.0, 1.0);
            let y = p[1] + (q[1] - p[1]) * k;
            if let Some(last) = parts.last_mut() {
                last.push(flat(side, y));
            }
            parts.push(vec![flat(-side, y)]);
            shift += 2.0 * side;
        }
        if let Some(last) = parts.last_mut() {
            last.push(flat(q[0] - shift, q[1]));
        }
    }
    parts
}

/// Contorno cerrado de los puntos que están a `km` del centro.
pub fn circle(center: LatLon, km: f64, steps: usize) -> Vec<LatLon> {
    let (lat, lon, d) = (
        center.lat.to_radians(),
        center.lon.to_radians(),
        km / EARTH_KM,
    );
    (0..=steps)
        .map(|i| {
            let turn = i as f64 / steps as f64 * std::f64::consts::TAU;
            let s = (lat.sin() * d.cos() + lat.cos() * d.sin() * turn.cos()).clamp(-1.0, 1.0);
            let y = turn.sin() * d.sin() * lat.cos();
            let x = d.cos() - lat.sin() * s;
            let lon = (lon + y.atan2(x)).to_degrees();
            LatLon {
                lat: s.asin().to_degrees(),
                lon: (lon + 540.0).rem_euclid(360.0) - 180.0,
            }
        })
        .collect()
}
