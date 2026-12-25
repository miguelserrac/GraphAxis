//! Nodos de un país o de los alrededores de un punto.

use crate::{haversine_km, locate, GeoColumns, LatLon, Places};
use graphaxis_core::{view::Lang, Graph};
use std::collections::BTreeMap;

/// País tal como figura en los datos o reconocido entre sus nombres y códigos.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Country {
    Known(u16),
    /// No se reconoce: se compara el texto tal cual.
    Text(String),
}

impl Country {
    pub fn name(&self, l: Lang) -> String {
        match self {
            Self::Known(i) => Places::get().countries[*i as usize].name(l).to_owned(),
            Self::Text(t) => t.clone(),
        }
    }

    /// El que nombra un texto. Un nombre ambiguo se deja como está.
    pub fn parse(text: &str) -> Option<Self> {
        let t = text.trim();
        if t.is_empty() {
            return None;
        }
        Some(match Places::get().country(t) {
            [i] => Self::Known(*i),
            _ => Self::Text(t.to_owned()),
        })
    }
}

/// Países de los nodos, con los nodos de cada uno. «España» y «ES» son el mismo.
pub fn countries(g: &Graph, c: &GeoColumns) -> BTreeMap<Country, Vec<u32>> {
    let mut out: BTreeMap<Country, Vec<u32>> = BTreeMap::new();
    let Some(d) = c.country.as_ref().and_then(|c| g.nodes.data(c)) else {
        return out;
    };
    for u in 0..g.node_count() as u32 {
        if let Some(k) = Country::parse(&d.text(u)) {
            out.entry(k).or_default().push(u);
        }
    }
    out
}

/// Nodos a `km` o menos de un punto, en línea recta sobre la Tierra.
pub fn within(g: &Graph, c: &GeoColumns, center: LatLon, km: f64) -> Vec<u32> {
    let at = locate(c, g).into_iter().enumerate();
    at.filter(|(_, p)| p.is_some_and(|p| haversine_km(center, p) <= km))
        .map(|(u, _)| u as u32)
        .collect()
}
