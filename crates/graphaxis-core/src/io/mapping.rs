//! Interpretación de tablas como grafo.

use super::RawTable;
use crate::{
    columns::ColumnData,
    datetime,
    error::{Error, Result},
    graph::{Graph, GraphBuilder, ParallelPolicy},
};
use serde::{Deserialize, Serialize};

/// Asignación de columnas a los papeles del grafo.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Mapping {
    pub source: String,
    pub target: String,
    pub weight: Option<String>,
    pub timestamp: Option<String>,
    pub node_id: Option<String>,
    pub label: Option<String>,
    pub category: Option<String>,
    pub directed: bool,
    pub parallel: ParallelPolicy,
}

impl Default for Mapping {
    fn default() -> Self {
        Self {
            source: String::new(),
            target: String::new(),
            weight: None,
            timestamp: None,
            node_id: None,
            label: None,
            category: None,
            directed: true,
            parallel: ParallelPolicy::Keep,
        }
    }
}

const SOURCE: &[&str] = &[
    "source",
    "src",
    "from",
    "origen",
    "emisor",
    "sender",
    "ordenante",
    "supplier",
    "proveedor",
    "caller",
    "start",
    "source_id",
    "from_id",
];
const TARGET: &[&str] = &[
    "target",
    "dst",
    "to",
    "destino",
    "receptor",
    "receiver",
    "beneficiario",
    "customer",
    "cliente",
    "callee",
    "end",
    "target_id",
    "to_id",
];
const WEIGHT: &[&str] = &[
    "weight",
    "peso",
    "amount",
    "importe",
    "value",
    "valor",
    "capacity",
    "capacidad",
    "cost",
    "coste",
    "volume",
    "volumen",
    "count",
    "cantidad",
];
const TIME: &[&str] = &[
    "timestamp",
    "date",
    "fecha",
    "time",
    "hora",
    "datetime",
    "created_at",
    "fecha_hora",
];
const ID: &[&str] = &[
    "id", "node", "node_id", "nodo", "key", "codigo", "código", "name",
];
const LABEL: &[&str] = &[
    "label", "etiqueta", "name", "nombre", "title", "titulo", "título",
];
const CATEGORY: &[&str] = &[
    "category",
    "categoria",
    "categoría",
    "type",
    "tipo",
    "group",
    "grupo",
    "class",
    "clase",
    "sector",
    "kind",
];

fn guess(t: &RawTable, keys: &[&str], used: &[&str]) -> Option<String> {
    let free = |n: &&String| !used.contains(&n.as_str());
    for k in keys {
        if let Some(n) = t.names.iter().filter(free).find(|n| n.to_lowercase() == *k) {
            return Some(n.clone());
        }
    }
    keys.iter().filter(|k| k.len() > 3).find_map(|k| {
        t.names
            .iter()
            .filter(free)
            .find(|n| n.to_lowercase().contains(k))
            .cloned()
    })
}

/// Si las cabeceras son las de una lista de aristas o las de una de nodos.
pub(super) fn looks_like(t: &RawTable) -> (bool, bool) {
    let has = |keys: &[&str]| {
        let low = |n: &String| n.trim().to_lowercase();
        t.names.iter().any(|n| keys.contains(&&*low(n)))
    };
    let edges = has(SOURCE) && has(TARGET);
    (edges, !edges && has(ID))
}

/// Propone un mapeo a partir de los nombres y tipos de columna.
pub fn guess_mapping(edges: &RawTable, nodes: Option<&RawTable>) -> Mapping {
    let nth = |i: usize| edges.names.get(i).cloned().unwrap_or_default();
    let source = guess(edges, SOURCE, &[]).unwrap_or_else(|| nth(0));
    let target = guess(edges, TARGET, &[&source]).unwrap_or_else(|| {
        let i = usize::from(source == nth(0) || source != nth(1));
        nth(i)
    });
    let used = [source.as_str(), target.as_str()];
    let numeric = |n: &String| edges.col(n).is_some_and(ColumnData::is_numeric);
    let weight = guess(edges, WEIGHT, &used).filter(numeric);
    let timestamp = guess(edges, TIME, &used)
        .filter(|n| {
            matches!(
                edges.col(n),
                Some(ColumnData::Timestamp(_) | ColumnData::Int64(_))
            )
        })
        .or_else(|| {
            let i = edges
                .cols
                .iter()
                .position(|c| matches!(c, ColumnData::Timestamp(_)))?;
            Some(edges.names[i].clone())
        });
    let node_id = nodes.map(|n| guess(n, ID, &[]).unwrap_or_else(|| n.names[0].clone()));
    let id = node_id.clone().unwrap_or_default();
    Mapping {
        label: nodes.and_then(|n| guess(n, LABEL, &[&id])),
        category: nodes.and_then(|n| guess(n, CATEGORY, &[&id])),
        node_id,
        weight,
        timestamp,
        source,
        target,
        ..Mapping::default()
    }
}

fn need<'a>(t: &'a RawTable, name: &str, role: &str) -> Result<&'a ColumnData> {
    t.col(name).ok_or_else(|| {
        Error::invalid(
            format!("No existe la columna «{name}» ({role})"),
            format!("Column \"{name}\" does not exist ({role})"),
        )
    })
}

/// Construye el grafo. Las filas de aristas sin origen o destino se descartan.
pub fn build_graph(
    name: &str,
    edges: &RawTable,
    nodes: Option<&RawTable>,
    m: &Mapping,
) -> Result<Graph> {
    let src = need(edges, &m.source, "origen")?;
    let dst = need(edges, &m.target, "destino")?;
    let weight = match &m.weight {
        Some(w) => {
            let c = need(edges, w, "peso")?;
            if !c.is_numeric() {
                return Err(Error::invalid(
                    format!("La columna de peso «{w}» no es numérica"),
                    format!("Weight column \"{w}\" is not numeric"),
                ));
            }
            Some(c)
        }
        None => None,
    };
    let mut b = GraphBuilder::new(name, m.directed);
    b.policy = m.parallel;

    let mut node_cols = Vec::new();
    if let Some(t) = nodes {
        let id_name = m.node_id.as_deref().ok_or_else(|| {
            Error::invalid(
                "Falta la columna identificadora de nodos",
                "The node identifier column is missing",
            )
        })?;
        let ids = need(t, id_name, "id")?;
        // Primera fila de cada identificador; los duplicados se ignoran.
        let mut rows = Vec::with_capacity(t.rows());
        for r in 0..t.rows() as u32 {
            if !ids.is_null(r) && b.node(&ids.text(r)) as usize == rows.len() {
                rows.push(r);
            }
        }
        for (n, c) in t.names.iter().zip(&t.cols) {
            if n != id_name {
                let c = c.take(&rows);
                // La etiqueta se guarda siempre como texto.
                let c = if m.label.as_ref() == Some(n) && !matches!(c, ColumnData::Text(_)) {
                    let s: Vec<String> = (0..c.len() as u32).map(|i| c.text(i)).collect();
                    ColumnData::Text(s.iter().map(|s| Some(s.as_str())).collect())
                } else {
                    c
                };
                node_cols.push((n.clone(), c));
            }
        }
        b.label_col.clone_from(&m.label);
        b.category_col.clone_from(&m.category);
        b.positions = extract_positions(&node_cols);
    }

    let mut kept = Vec::with_capacity(edges.rows());
    for r in 0..edges.rows() as u32 {
        if src.is_null(r) || dst.is_null(r) {
            continue;
        }
        let (s, d) = match (src, dst) {
            (ColumnData::Text(a), ColumnData::Text(z)) => (
                b.node(a.get(r).unwrap_or_default()),
                b.node(z.get(r).unwrap_or_default()),
            ),
            _ => (b.node(&src.text(r)), b.node(&dst.text(r))),
        };
        b.edge(s, d, weight.and_then(|w| w.num(r)).unwrap_or(1.0) as f32);
        kept.push(r);
    }
    if kept.is_empty() && nodes.is_none() {
        return Err(Error::invalid(
            "La tabla no contiene ninguna arista válida",
            "The table contains no valid edges",
        ));
    }
    let mut edge_cols = Vec::new();
    for (n, c) in edges.names.iter().zip(&edges.cols) {
        if *n == m.source || *n == m.target {
            continue;
        }
        let mut c = c.take(&kept);
        if m.timestamp.as_ref() == Some(n) {
            c = match c {
                ColumnData::Int64(v) => {
                    ColumnData::Timestamp(v.into_iter().map(datetime::normalize_epoch).collect())
                }
                c @ ColumnData::Timestamp(_) => c,
                _ => {
                    return Err(Error::invalid(
                        format!("La columna temporal «{n}» no contiene fechas reconocibles"),
                        format!("Time column \"{n}\" contains no recognisable dates"),
                    ))
                }
            };
        }
        edge_cols.push((n.clone(), c));
    }
    b.timestamp_col.clone_from(&m.timestamp);
    b.finish(node_cols, edge_cols)
}

/// Usa columnas `x`/`y` completas como posiciones iniciales.
fn extract_positions(cols: &[(String, ColumnData)]) -> Option<Vec<[f32; 2]>> {
    let get = |k: &str| cols.iter().find(|(n, _)| n.eq_ignore_ascii_case(k));
    let (x, y) = (&get("x")?.1, &get("y")?.1);
    (0..x.len() as u32)
        .map(|i| Some([x.num(i)? as f32, y.num(i)? as f32]))
        .collect()
}
