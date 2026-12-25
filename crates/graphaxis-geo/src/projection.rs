//! Proyección de Mercator en unidades del lienzo.

use crate::LatLon;
use std::f64::consts::PI;

/// Anchura del mundo en unidades. El origen es el cruce del ecuador y Greenwich.
pub const WORLD: f64 = 4096.0;
/// Latitud a la que el mapa es cuadrado; más allá Mercator no tiene sentido.
pub const MAX_LAT: f64 = 85.051_128_779_806_6;

/// Hacia el norte la coordenada vertical disminuye, como en la pantalla.
pub fn project64(p: LatLon) -> [f64; 2] {
    let lat = p.lat.clamp(-MAX_LAT, MAX_LAT).to_radians();
    let y = lat.sin().atanh();
    [p.lon / 360.0 * WORLD, -y / (2.0 * PI) * WORLD]
}

pub fn project(p: LatLon) -> [f32; 2] {
    project64(p).map(|x| x as f32)
}

/// Punto de la Tierra bajo una posición del lienzo; fuera del mapa, el más cercano.
pub fn unproject(w: [f32; 2]) -> LatLon {
    let y = -f64::from(w[1]) / WORLD * 2.0 * PI;
    LatLon {
        lat: (2.0 * y.exp().atan() - PI / 2.0)
            .to_degrees()
            .clamp(-MAX_LAT, MAX_LAT),
        lon: (f64::from(w[0]) / WORLD * 360.0).clamp(-180.0, 180.0),
    }
}

/// Kilómetros que mide una unidad del lienzo a una latitud.
pub fn km_per_unit(lat: f64) -> f64 {
    2.0 * PI * crate::distance::EARTH_KM * lat.to_radians().cos() / WORLD
}
