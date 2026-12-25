//! Geografía sin conexión: mapa base, proyección, lugares y distancias.
//!
//! Los datos salen de Natural Earth (dominio público) y van incluidos en el
//! binario; `scripts/build_geodata.py` los genera. Nada se carga hasta usarse.

pub mod columns;
pub mod distance;
pub mod places;
pub mod projection;
mod reader;
pub mod resolve;
pub mod world;
pub mod zones;

pub use columns::{locate, precision};
pub use distance::{arc, haversine_km};
pub use graphaxis_core::detect::GeoColumns;
pub use places::{City, Country, Places};
pub use projection::{project, unproject, WORLD};
pub use resolve::{resolve, Precision, Resolution};
pub use world::{Detail, MapMesh};

/// Atribución que acompaña a los mapas.
pub const ATTRIBUTION: &str = "Natural Earth";

/// Coordenadas geográficas en grados.
#[derive(Clone, Copy, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct LatLon {
    pub lat: f64,
    pub lon: f64,
}

impl LatLon {
    /// `None` si los valores no son un punto de la Tierra.
    pub fn new(lat: f64, lon: f64) -> Option<Self> {
        let ok = lat.is_finite() && lon.is_finite();
        (ok && lat.abs() <= 90.0 && lon.abs() <= 180.0).then_some(Self { lat, lon })
    }
}
