//! Coordenadas de los nodos según las columnas elegidas.

use crate::{LatLon, Precision};
use graphaxis_core::{
    detect::{number, GeoColumns},
    view::column,
    Graph,
};

/// Coordenadas de cada nodo; `None` si faltan o no son válidas.
pub fn locate(cols: &GeoColumns, g: &Graph) -> Vec<Option<LatLon>> {
    let get = |c: &Option<String>| c.as_ref().and_then(|c| g.nodes.data(c));
    let (Some(lat), Some(lon)) = (get(&cols.lat), get(&cols.lon)) else {
        return vec![None; g.node_count()];
    };
    (0..g.node_count() as u32)
        .map(|u| LatLon::new(number(lat, u)?, number(lon, u)?))
        .collect()
}

/// Precisión guardada para un nodo; sin columna, sus coordenadas son un dato.
pub fn precision(g: &Graph, u: u32) -> Precision {
    g.nodes
        .data(column::PRECISION)
        .filter(|c| !c.is_null(u))
        .and_then(|c| Precision::from_key(&c.text(u)))
        .unwrap_or(Precision::Exact)
}
