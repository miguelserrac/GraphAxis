//! Reconoce por el nombre qué papel tiene una columna, en español o inglés.

use crate::{
    cell::parse_number,
    columns::ColumnData,
    names::fold,
    table::{Column, ColumnKind, Table},
};
use serde::{Deserialize, Serialize};

/// Columnas de los nodos que dicen dónde están. Lo que falte se detecta por el nombre.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct GeoColumns {
    pub lat: Option<String>,
    pub lon: Option<String>,
    pub city: Option<String>,
    pub country: Option<String>,
}

const LAT: &[&str] = &["lat", "latitud", "latitude", "latitut"];
const LON: &[&str] = &["lon", "lng", "long", "longitud", "longitude", "longitut"];
const CITY: &[&str] = &[
    "city",
    "ciudad",
    "municipio",
    "localidad",
    "town",
    "municipality",
    "poblacion",
    "plaza",
];
const COUNTRY: &[&str] = &["country", "pais", "nation", "nacion", "iso", "iso2", "iso3"];

/// Palabras de un nombre de columna: `latOrigen`, `lat_origen` y `Lat. origen`
/// empiezan todas por `lat`.
fn tokens(name: &str) -> Vec<String> {
    let mut spaced = String::with_capacity(name.len() + 4);
    let mut lower = false;
    for c in name.chars() {
        if c.is_uppercase() && lower {
            spaced.push(' ');
        }
        lower = c.is_lowercase();
        spaced.push(c);
    }
    fold(&spaced)
        .split(|c: char| !c.is_alphanumeric())
        .filter(|w| !w.is_empty())
        .map(str::to_owned)
        .collect()
}

/// Número de una celda, también si se importó como texto con coma decimal.
pub fn number(c: &ColumnData, r: u32) -> Option<f64> {
    match c {
        ColumnData::Text(_) => (!c.is_null(r)).then(|| parse_number(&c.text(r)))?,
        _ => c.num(r),
    }
}

fn find(t: &Table, keys: &[&str], fits: impl Fn(&Column) -> bool) -> Option<String> {
    let score = |c: &Column| {
        let w = tokens(&c.name);
        // El nombre exacto gana al que solo lo contiene.
        let at = w.iter().position(|w| keys.contains(&w.as_str()))?;
        Some((w.len(), at))
    };
    t.columns()
        .iter()
        .filter(|c| c.kind == ColumnKind::Attribute && fits(c))
        .filter_map(|c| Some((score(c)?, c)))
        .min_by_key(|x| x.0)
        .map(|x| x.1.name.to_string())
}

/// La mayoría de los valores que hay son números dentro del rango.
fn degrees(c: &Column, max: f64) -> bool {
    let rows = c.data.len().min(2000) as u32;
    let (mut some, mut good) = (0, 0);
    for r in (0..rows).filter(|&r| !c.data.is_null(r)) {
        some += 1;
        good += usize::from(number(&c.data, r).is_some_and(|x| x.abs() <= max));
    }
    some == 0 || good * 2 >= some
}

impl GeoColumns {
    pub fn is_empty(&self) -> bool {
        *self == Self::default()
    }

    /// Columnas por su nombre en español o inglés.
    pub fn detect(t: &Table) -> Self {
        let text = |c: &Column| matches!(*c.data, ColumnData::Text(_));
        let lat = find(t, LAT, |c| degrees(c, 90.0));
        let lon = find(t, LON, |c| degrees(c, 180.0));
        let pair = lat.is_some() && lon.is_some();
        Self {
            lat: lat.filter(|_| pair),
            lon: lon.filter(|_| pair),
            city: find(t, CITY, text),
            country: find(t, COUNTRY, text),
        }
    }

    /// Lo elegido si sigue existiendo y lo detectado para el resto.
    pub fn or_detected(&self, t: &Table) -> Self {
        let d = Self::detect(t);
        let keep = |c: &Option<String>| c.clone().filter(|c| t.data(c).is_some());
        let (lat, lon) = match (keep(&self.lat), keep(&self.lon)) {
            (Some(a), Some(b)) => (Some(a), Some(b)),
            _ => (d.lat, d.lon),
        };
        Self {
            lat,
            lon,
            city: keep(&self.city).or(d.city),
            country: keep(&self.country).or(d.country),
        }
    }
}
