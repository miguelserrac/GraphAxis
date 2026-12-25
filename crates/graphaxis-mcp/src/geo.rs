//! Ubicación de los nodos: resolver lugares, situarlos y medir distancias.

use crate::state::SharedGraphState;
use graphaxis_core::{Error, Graph, Result};
use graphaxis_geo::{
    resolve::{self, Resolution},
    LatLon, Precision,
};

impl SharedGraphState {
    fn graph_or_error(&self) -> Result<Graph> {
        self.graph
            .clone()
            .ok_or_else(|| Error::invalid("No hay ningún grafo abierto", "No graph is open"))
    }

    /// Escribe coordenadas y su precisión en columnas de los nodos.
    pub fn locate(&mut self, spots: &[(u32, LatLon, Precision)]) -> Result<()> {
        let g = self.graph_or_error()?;
        let cols = self.geo_columns();
        let (used, _) = self.apply_edit("Situar en el mapa", "Place on the map", |e| {
            resolve::write(e, &g, &cols, spots)
        })?;
        self.use_coordinates(used);
        Ok(())
    }

    /// Recuerda las columnas escritas sin fijar las que ya se detectan solas.
    fn use_coordinates(&mut self, used: graphaxis_geo::GeoColumns) {
        if self.geo_columns() != used {
            self.geo.lat = used.lat;
            self.geo.lon = used.lon;
        }
    }

    /// Lugares de los nodos que aún no tienen coordenadas, sin escribir nada.
    pub fn find_places(&self, nodes: Option<&[u32]>) -> Resolution {
        let Some(g) = &self.graph else {
            return Resolution::default();
        };
        let cols = self.geo_columns();
        match nodes {
            Some(v) => resolve::resolve(g, &cols, v.iter().copied()),
            None => resolve::resolve(g, &cols, 0..g.node_count() as u32),
        }
    }

    /// Sitúa lo que se resuelve sin dudas y devuelve lo que queda por revisar.
    pub fn resolve_places(&mut self, nodes: Option<&[u32]>) -> Result<Resolution> {
        let g = self.graph_or_error()?;
        let r = self.find_places(nodes);
        if !r.found.is_empty() {
            let spots: Vec<_> = r
                .found
                .iter()
                .map(|(u, s)| (*u, s.at, s.precision))
                .collect();
            let cols = self.geo_columns();
            let (used, _) = self.apply_edit("Buscar ubicaciones", "Find locations", |e| {
                resolve::write(e, &g, &cols, &spots)
            })?;
            self.use_coordinates(used);
        }
        Ok(r)
    }

    /// Escribe la longitud en kilómetros de cada arista. Devuelve cuántas la tienen.
    pub fn measure_distances(&mut self) -> Result<usize> {
        let g = self.graph_or_error()?;
        let cols = self.geo_columns();
        let es = "Calcular distancias";
        let (n, _) = self.apply_edit(es, "Calculate distances", |e| {
            resolve::write_distances(e, &g, &cols)
        })?;
        Ok(n)
    }
}
