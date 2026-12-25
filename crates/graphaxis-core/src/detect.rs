//! Reconoce por el nombre qué papel tiene una columna, en español o inglés.

use crate::{
    cell::parse_number,
    columns::ColumnData,
    names::fold,
    table::{Column, ColumnKind, Table},
};
use serde::{Deserialize, Serialize};

/// Columnas de los nodos que dicen dónde están. Lo que falte se detecta por el
/// nombre; un texto vacío significa que se ha elegido no usar ninguna.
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

const COST: &[&str] = &[
    "cost", "coste", "costes", "costo", "costs", "price", "precio", "tarifa", "rate",
];
const TIME: &[&str] = &[
    "time", "tiempo", "lead", "duration", "duracion", "days", "dias", "hours", "horas", "plazo",
];
const DISTANCE: &[&str] = &["distance", "distancia", "km", "kilometers", "kilometros"];
const CAPACITY: &[&str] = &["capacity", "capacidad", "cap"];
const SUPPLY: &[&str] = &["supply", "oferta", "production", "produccion"];
const DEMAND: &[&str] = &["demand", "demanda", "consumption", "consumo"];

/// Qué se minimiza al recorrer la red.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Measure {
    #[default]
    Hops,
    Weight,
    Cost,
    Time,
    Distance,
}

impl Measure {
    pub const ALL: [Self; 5] = [
        Self::Hops,
        Self::Weight,
        Self::Cost,
        Self::Time,
        Self::Distance,
    ];

    pub fn key(self) -> &'static str {
        match self {
            Self::Hops => "hops",
            Self::Weight => "weight",
            Self::Cost => "cost",
            Self::Time => "time",
            Self::Distance => "distance",
        }
    }

    pub fn from_key(k: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|m| m.key() == k)
    }
}

/// Papel de cada columna en la red de suministro: cuatro de las aristas y dos
/// de los nodos. Lo que falte se detecta por el nombre; un texto vacío significa
/// que se ha elegido no usar ninguna.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Roles {
    pub cost: Option<String>,
    pub time: Option<String>,
    pub distance: Option<String>,
    pub capacity: Option<String>,
    pub supply: Option<String>,
    pub demand: Option<String>,
    /// Lo que se minimiza. Sin elegir, la primera columna disponible.
    pub measure: Option<Measure>,
    /// No aplicar la oferta y la demanda como límites de los nodos elegidos.
    pub unlimited: bool,
}

impl Roles {
    pub fn is_default(&self) -> bool {
        *self == Self::default()
    }

    /// Lo elegido si sigue existiendo y lo detectado para el resto.
    pub fn or_detected(&self, nodes: &Table, edges: &Table) -> Self {
        let pick = |t: &Table, chosen: &Option<String>, keys: &[&str]| match chosen {
            Some(c) if c.is_empty() => None,
            Some(c) if t.data(c).is_some_and(|d| amounts(d)) => Some(c.clone()),
            _ => find(t, keys, |c| amounts(&c.data)),
        };
        Self {
            cost: pick(edges, &self.cost, COST),
            time: pick(edges, &self.time, TIME),
            distance: pick(edges, &self.distance, DISTANCE),
            capacity: pick(edges, &self.capacity, CAPACITY),
            supply: pick(nodes, &self.supply, SUPPLY),
            demand: pick(nodes, &self.demand, DEMAND),
            measure: self.measure,
            unlimited: self.unlimited,
        }
    }

    /// Lo que se minimiza: lo elegido si sigue disponible y, si no, coste,
    /// tiempo o distancia. Sin esas columnas se cuentan saltos.
    pub fn measure(&self) -> Measure {
        let known = |m: &Measure| self.column(*m).is_some();
        let chosen = self
            .measure
            .filter(|m| matches!(m, Measure::Hops | Measure::Weight) || known(m));
        let auto = [Measure::Cost, Measure::Time, Measure::Distance];
        chosen
            .or_else(|| auto.into_iter().find(known))
            .unwrap_or_default()
    }

    /// Columna de arista que corresponde a una medida.
    pub fn column(&self, m: Measure) -> Option<&str> {
        match m {
            Measure::Hops | Measure::Weight => None,
            Measure::Cost => self.cost.as_deref(),
            Measure::Time => self.time.as_deref(),
            Measure::Distance => self.distance.as_deref(),
        }
    }

    /// Todas las columnas, con `true` para las de las aristas.
    pub fn columns_mut(&mut self) -> [(bool, &mut Option<String>); 6] {
        [
            (true, &mut self.cost),
            (true, &mut self.time),
            (true, &mut self.distance),
            (true, &mut self.capacity),
            (false, &mut self.supply),
            (false, &mut self.demand),
        ]
    }
}

/// Cantidades, y no fechas, textos ni marcas.
pub fn amounts(c: &ColumnData) -> bool {
    matches!(c, ColumnData::Int64(_) | ColumnData::Float64(_))
}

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
        let none = |c: &Option<String>| c.as_deref() == Some("");
        let (lat, lon) = match (keep(&self.lat), keep(&self.lon)) {
            (Some(a), Some(b)) => (Some(a), Some(b)),
            _ if none(&self.lat) || none(&self.lon) => (None, None),
            _ => (d.lat, d.lon),
        };
        let or = |c: &Option<String>, d| if none(c) { None } else { keep(c).or(d) };
        Self {
            lat,
            lon,
            city: or(&self.city, d.city),
            country: or(&self.country, d.country),
        }
    }
}
