//! Coordenadas a partir del nombre de la ciudad o del país.
//!
//! No se adivina: si un nombre puede ser más de un lugar, se devuelve la lista
//! para que alguien elija.

use crate::{haversine_km, locate, places::Places, precision, GeoColumns, LatLon};
use graphaxis_core::{
    edit::{Edit, On},
    view::{column, Lang},
    ColumnType, Error, Graph, Result, Value,
};
use serde::{Deserialize, Serialize};

/// De dónde salen las coordenadas de un nodo.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Precision {
    /// Venían en los datos o alguien las escribió.
    Exact,
    /// Centro de la ciudad.
    City,
    /// Un punto dentro del país.
    Country,
    /// Situado a mano sobre el mapa.
    Manual,
}

impl Precision {
    pub const ALL: [Self; 4] = [Self::Exact, Self::City, Self::Country, Self::Manual];

    pub fn key(self) -> &'static str {
        match self {
            Self::Exact => "exact",
            Self::City => "city",
            Self::Country => "country",
            Self::Manual => "manual",
        }
    }

    pub fn from_key(k: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|p| p.key() == k)
    }

    pub fn name(self, l: Lang) -> &'static str {
        match self {
            Self::Exact => l.t("exacta", "exact"),
            Self::City => l.t("ciudad", "city"),
            Self::Country => l.t("país", "country"),
            Self::Manual => l.t("a mano", "by hand"),
        }
    }
}

/// Lugar posible de un nodo.
#[derive(Clone, Debug, PartialEq)]
pub struct Spot {
    pub at: LatLon,
    pub precision: Precision,
    /// Ciudad de la tabla, o país si no hay ciudad.
    pub city: Option<u16>,
    pub country: u16,
}

impl Spot {
    pub fn city(p: &Places, i: u16) -> Self {
        let c = &p.cities[i as usize];
        Self {
            at: c.at,
            precision: Precision::City,
            city: Some(i),
            country: c.country,
        }
    }

    pub fn country(p: &Places, i: u16) -> Self {
        Self {
            at: p.countries[i as usize].at,
            precision: Precision::Country,
            city: None,
            country: i,
        }
    }

    pub fn name(&self, l: Lang) -> String {
        let p = Places::get();
        match self.city {
            Some(i) => p.city_name(i, l),
            None => p.countries[self.country as usize].name(l).to_owned(),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Problem {
    /// El nombre corresponde a varios lugares.
    Ambiguous,
    /// El nombre no está en la tabla.
    Unknown,
    /// El nodo no trae ni ciudad ni país.
    Empty,
}

/// Nodo que alguien tiene que situar.
#[derive(Clone, Debug, PartialEq)]
pub struct Pending {
    pub node: u32,
    pub text: String,
    pub problem: Problem,
    /// Lugares posibles, del más al menos poblado.
    pub options: Vec<Spot>,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Resolution {
    pub found: Vec<(u32, Spot)>,
    pub pending: Vec<Pending>,
    /// Nodos que ya tenían coordenadas.
    pub located: usize,
}

/// Busca los nodos `rows` que aún no tienen coordenadas.
pub fn resolve(g: &Graph, c: &GeoColumns, rows: impl Iterator<Item = u32>) -> Resolution {
    let p = Places::get();
    let at = locate(c, g);
    let text = |name: &Option<String>, u: u32| {
        let c = g.nodes.data(name.as_ref()?)?;
        let t = c.text(u);
        (!c.is_null(u) && !t.trim().is_empty()).then(|| t.trim().to_owned())
    };
    let mut out = Resolution::default();
    for u in rows {
        if at[u as usize].is_some() {
            out.located += 1;
            continue;
        }
        let (city, country) = (text(&c.city, u), text(&c.country, u));
        let mut lands = country.as_deref().map_or(&[][..], |t| p.country(t));
        // Un país que no existe no permite saber qué ciudad es.
        let lost = country.is_some() && lands.is_empty();
        let cities: Vec<u16> = match &city {
            Some(t) if !lost => {
                let mut v = match lands {
                    [] => p.city(t, None),
                    l => l.iter().flat_map(|&k| p.city(t, Some(k))).collect(),
                };
                v.sort_unstable();
                v
            }
            _ => Vec::new(),
        };
        // Una columna de ciudad puede contener el nombre de un país.
        if let (true, None, Some(t)) = (cities.is_empty(), &country, &city) {
            lands = p.country(t);
        }
        let shown = [city, country].into_iter().flatten().collect::<Vec<_>>();
        let mut pend = |problem, options| {
            out.pending.push(Pending {
                node: u,
                text: shown.join(", "),
                problem,
                options,
            });
        };
        match (cities.as_slice(), lands) {
            ([one], _) => out.found.push((u, Spot::city(p, *one))),
            ([], [one]) => out.found.push((u, Spot::country(p, *one))),
            ([], []) if shown.is_empty() => pend(Problem::Empty, Vec::new()),
            ([], []) => pend(Problem::Unknown, Vec::new()),
            ([], many) => pend(
                Problem::Ambiguous,
                many.iter().map(|&i| Spot::country(p, i)).collect(),
            ),
            (many, _) => pend(
                Problem::Ambiguous,
                many.iter().map(|&i| Spot::city(p, i)).collect(),
            ),
        }
    }
    out
}

/// Prepara columnas numéricas de latitud y longitud, conservando las que haya.
fn writable(e: &mut Edit, g: &Graph, c: &GeoColumns) -> Result<GeoColumns> {
    let mut out = c.clone();
    let numeric = |e: &Edit, n: &Option<String>| {
        n.as_ref()
            .and_then(|n| e.column_type(On::Nodes, n))
            .is_some_and(|t| t == ColumnType::Float)
    };
    if !(numeric(e, &c.lat) && numeric(e, &c.lon)) {
        // Una columna de texto o de enteros no admite decimales: se crean otras.
        let at = locate(c, g);
        let free = |e: &Edit, n: &str| {
            let taken = |n: &str| e.column_type(On::Nodes, n).is_some();
            let mut name = n.to_owned();
            let mut k = 2;
            while taken(&name) {
                name = format!("{n}_{k}");
                k += 1;
            }
            name
        };
        let (lat, lon) = (free(e, "latitude"), free(e, "longitude"));
        e.add_column(On::Nodes, &lat, ColumnType::Float)?;
        e.add_column(On::Nodes, &lon, ColumnType::Float)?;
        for (u, p) in at.iter().enumerate() {
            if let Some(p) = p {
                e.set(On::Nodes, u as u32, &lat, &Value::Float(p.lat))?;
                e.set(On::Nodes, u as u32, &lon, &Value::Float(p.lon))?;
            }
        }
        (out.lat, out.lon) = (Some(lat), Some(lon));
    }
    if e.column_type(On::Nodes, column::PRECISION).is_none() {
        e.add_column(On::Nodes, column::PRECISION, ColumnType::Text)?;
        for (u, p) in locate(c, g).iter().enumerate() {
            if p.is_some() {
                let v = Value::Text(precision(g, u as u32).key().into());
                e.set(On::Nodes, u as u32, column::PRECISION, &v)?;
            }
        }
    }
    Ok(out)
}

/// Escribe coordenadas y su precisión. Devuelve las columnas usadas.
pub fn write(
    e: &mut Edit,
    g: &Graph,
    c: &GeoColumns,
    spots: &[(u32, LatLon, Precision)],
) -> Result<GeoColumns> {
    let out = writable(e, g, c)?;
    if let (Some(lat), Some(lon)) = (&out.lat, &out.lon) {
        for &(u, at, p) in spots {
            // Un millonésimo de grado son 11 cm.
            let round = |x: f64| Value::Float((x * 1e6).round() / 1e6);
            e.set(On::Nodes, u, lat, &round(at.lat))?;
            e.set(On::Nodes, u, lon, &round(at.lon))?;
            e.set(
                On::Nodes,
                u,
                column::PRECISION,
                &Value::Text(p.key().into()),
            )?;
        }
    }
    if g.edges.data(column::DISTANCE).is_some() {
        // Las distancias de sus aristas ya no valían.
        let mut at = locate(c, g);
        for &(u, p, _) in spots.iter().filter(|x| (x.0 as usize) < g.node_count()) {
            at[u as usize] = Some(p);
        }
        for &(u, ..) in spots.iter().filter(|x| (x.0 as usize) < g.node_count()) {
            for (_, x) in g.topo.raw_out(u).chain(g.topo.raw_in(u)) {
                e.set(On::Edges, x, column::DISTANCE, &distance(g, &at, x))?;
            }
        }
    }
    Ok(out)
}

fn distance(g: &Graph, at: &[Option<LatLon>], e: u32) -> Value {
    let end = |v: &[u32]| at[v[e as usize] as usize];
    match (end(&g.topo.edge_sources), end(&g.topo.edge_targets)) {
        (Some(a), Some(b)) => Value::Float((haversine_km(a, b) * 1000.0).round() / 1000.0),
        _ => Value::Null,
    }
}

/// Columna con la longitud de cada arista en kilómetros. Devuelve cuántas la
/// tienen; el resto queda vacío.
pub fn write_distances(e: &mut Edit, g: &Graph, c: &GeoColumns) -> Result<usize> {
    let at = locate(c, g);
    if at.iter().all(Option::is_none) {
        return Err(Error::invalid(
            "Ningún nodo tiene coordenadas",
            "No node has coordinates",
        ));
    }
    let name = column::DISTANCE;
    if e.column_type(On::Edges, name)
        .is_some_and(|t| t != ColumnType::Float)
    {
        e.remove_column(On::Edges, name)?;
    }
    if e.column_type(On::Edges, name).is_none() {
        e.add_column(On::Edges, name, ColumnType::Float)?;
    }
    let mut n = 0;
    for x in 0..g.edge_count() as u32 {
        let v = distance(g, &at, x);
        n += usize::from(v != Value::Null);
        e.set(On::Edges, x, name, &v)?;
    }
    Ok(n)
}
