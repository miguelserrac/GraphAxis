//! Costas y fronteras, listas para dibujar.

use crate::{projection::project64, reader::Reader, LatLon};

/// Nivel de detalle del mapa base.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Detail {
    /// Escala 1:110 millones.
    Coarse,
    /// Escala 1:50 millones.
    Fine,
}

/// Triángulos de tierra y segmentos de costa y frontera, en unidades del lienzo.
#[derive(Clone, Debug, Default)]
pub struct MapMesh {
    pub vertices: Vec<[f32; 2]>,
    pub triangles: Vec<u32>,
    /// Extremos de cada segmento de costa.
    pub coast: Vec<[f32; 4]>,
    pub borders: Vec<[f32; 4]>,
    /// Anillos de tierra, para exportar a vectorial. Rango dentro de `vertices`.
    pub rings: Vec<std::ops::Range<u32>>,
    /// Líneas de frontera completas, para exportar.
    pub lines: Vec<Vec<[f32; 2]>>,
}

fn flat(p: [f64; 2]) -> [f32; 2] {
    project64(LatLon {
        lon: p[0],
        lat: p[1],
    })
    .map(|x| x as f32)
}

/// El borde del mapa no es costa: los polígonos cortados en el antimeridiano o
/// en el polo se cierran por ahí.
fn on_edge(a: [f64; 2], b: [f64; 2]) -> bool {
    (a[0] == b[0] && a[0].abs() == 180.0) || (a[1] < -89.9 && b[1] < -89.9)
}

impl MapMesh {
    pub fn load(d: Detail) -> Self {
        let data: &[u8] = match d {
            Detail::Coarse => include_bytes!("../data/world110.bin"),
            Detail::Fine => include_bytes!("../data/world50.bin"),
        };
        let mut r = Reader::new(data, b"GXW1");
        let steps = r.uint() as f64;
        let polygons: Vec<Vec<Vec<[f64; 2]>>> = (0..r.uint())
            .map(|_| (0..r.uint()).map(|_| r.line(steps)).collect())
            .collect();
        let borders: Vec<Vec<[f64; 2]>> = (0..r.uint()).map(|_| r.line(steps)).collect();
        let mut m = Self::default();
        let mut cut = earcut::Earcut::new();
        for rings in &polygons {
            let base = m.vertices.len() as u32;
            let mut holes = Vec::new();
            for ring in rings {
                let start = m.vertices.len() as u32;
                if start > base {
                    holes.push(start - base);
                }
                m.vertices.extend(ring.iter().map(|&p| flat(p)));
                m.rings.push(start..m.vertices.len() as u32);
                for (i, &p) in ring.iter().enumerate() {
                    let q = ring[(i + 1) % ring.len()];
                    if !on_edge(p, q) {
                        let (a, b) = (flat(p), flat(q));
                        m.coast.push([a[0], a[1], b[0], b[1]]);
                    }
                }
            }
            let mut tri: Vec<u32> = Vec::new();
            let points = m.vertices[base as usize..].iter().copied();
            cut.earcut(points, &holes, &mut tri);
            m.triangles.extend(tri.into_iter().map(|i| i + base));
        }
        for line in &borders {
            let line: Vec<[f32; 2]> = line.iter().map(|&p| flat(p)).collect();
            for w in line.windows(2) {
                m.borders.push([w[0][0], w[0][1], w[1][0], w[1][1]]);
            }
            m.lines.push(line);
        }
        m.vertices.shrink_to_fit();
        m.triangles.shrink_to_fit();
        m.coast.shrink_to_fit();
        m.borders.shrink_to_fit();
        m
    }
}
