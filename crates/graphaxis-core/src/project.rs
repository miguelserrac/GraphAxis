//! Proyecto reproducible `.graphaxis` (JSON).

use crate::{
    bitset::BitSet,
    columns::{ColumnData, TextColumn, NULL_CODE, NULL_INT},
    detect::{GeoColumns, Roles},
    error::{Error, Result},
    graph::{Graph, GraphBuilder},
    io::{self, Imported, Mapping},
    table::{ColumnKind, Table},
    view::{CameraBookmark, FilterState, Finding, LayoutKind, Relations, Stale, VisualStyle},
};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

/// Versión del esquema del archivo de proyecto.
pub const SCHEMA_VERSION: u32 = 3;

/// Origen de los datos del proyecto.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Source {
    #[default]
    Embedded,
    Demo {
        demo: String,
    },
    File {
        edges: PathBuf,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        nodes: Option<PathBuf>,
        /// Tabla o consulta de SQLite, u hoja de aristas de un libro.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        query: Option<String>,
        /// Hoja de nodos de un libro.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        node_sheet: Option<String>,
    },
}

/// Columna serializada: diccionario para textos y nulos explícitos.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
enum ColumnRepr {
    Int { values: Vec<Option<i64>> },
    Float { values: Vec<Option<f64>> },
    Timestamp { values: Vec<Option<i64>> },
    Bool { values: Vec<u8> },
    Text { pool: Vec<String>, codes: Vec<i64> },
}

#[derive(Clone, Debug, Serialize, Deserialize)]
struct NamedColumn {
    name: String,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    metric: bool,
    #[serde(flatten)]
    data: ColumnRepr,
}

/// Instantánea compacta de los datos.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Snapshot {
    directed: bool,
    ids: Vec<String>,
    source: Vec<u32>,
    target: Vec<u32>,
    weight: Vec<f32>,
    node_columns: Vec<NamedColumn>,
    edge_columns: Vec<NamedColumn>,
    label: Option<String>,
    category: Option<String>,
    timestamp: Option<String>,
}

fn to_repr(c: &ColumnData) -> ColumnRepr {
    let ints = |v: &[i64]| v.iter().map(|&x| (x != NULL_INT).then_some(x)).collect();
    match c {
        ColumnData::Int64(v) => ColumnRepr::Int { values: ints(v) },
        ColumnData::Timestamp(v) => ColumnRepr::Timestamp { values: ints(v) },
        ColumnData::Float64(v) => ColumnRepr::Float {
            values: v.iter().map(|&x| x.is_finite().then_some(x)).collect(),
        },
        ColumnData::Bool(b) => ColumnRepr::Bool {
            values: (0..b.len() as u32).map(|i| u8::from(b.get(i))).collect(),
        },
        ColumnData::Text(t) => ColumnRepr::Text {
            pool: (0..t.pool_len() as u32)
                .map(|c| t.pool(c).to_owned())
                .collect(),
            codes: t
                .codes
                .iter()
                .map(|&c| if c == NULL_CODE { -1 } else { i64::from(c) })
                .collect(),
        },
    }
}

fn from_repr(r: ColumnRepr) -> ColumnData {
    let ints = |v: Vec<Option<i64>>| v.into_iter().map(|x| x.unwrap_or(NULL_INT)).collect();
    match r {
        ColumnRepr::Int { values } => ColumnData::Int64(ints(values)),
        ColumnRepr::Timestamp { values } => ColumnData::Timestamp(ints(values)),
        ColumnRepr::Float { values } => {
            ColumnData::Float64(values.into_iter().map(|x| x.unwrap_or(f64::NAN)).collect())
        }
        ColumnRepr::Bool { values } => {
            ColumnData::Bool(BitSet::from_fn(values.len(), |i| values[i] != 0))
        }
        ColumnRepr::Text { pool, codes } => ColumnData::Text(
            codes
                .iter()
                .map(|&c| {
                    usize::try_from(c)
                        .ok()
                        .and_then(|c| pool.get(c))
                        .map(String::as_str)
                })
                .collect::<TextColumn>(),
        ),
    }
}

fn columns(t: &Table) -> Vec<NamedColumn> {
    t.columns()
        .iter()
        .map(|c| NamedColumn {
            name: c.name.to_string(),
            metric: c.kind == ColumnKind::Metric,
            data: to_repr(&c.data),
        })
        .collect()
}

impl Snapshot {
    pub fn capture(g: &Graph) -> Self {
        Self {
            directed: g.topo.directed,
            ids: (0..g.node_count() as u32).map(|u| g.id(u).into()).collect(),
            source: g.topo.edge_sources.clone(),
            target: g.topo.edge_targets.clone(),
            weight: g.topo.edge_weights.clone(),
            node_columns: columns(&g.nodes),
            edge_columns: columns(&g.edges),
            label: g.label_col.clone(),
            category: g.category_col.clone(),
            timestamp: g.timestamp_col.clone(),
        }
    }

    pub fn restore(self, name: &str) -> Result<Graph> {
        let (n, m) = (self.ids.len(), self.source.len());
        let bad = |es: &str, en: &str| {
            Error::invalid(
                format!("Proyecto dañado: {es}"),
                format!("Damaged project: {en}"),
            )
        };
        if self.target.len() != m || self.weight.len() != m {
            return Err(bad(
                "listas de aristas de distinta longitud",
                "edge lists of different length",
            ));
        }
        if self
            .source
            .iter()
            .chain(&self.target)
            .any(|&u| u as usize >= n)
        {
            return Err(bad(
                "arista con un extremo inexistente",
                "edge with a missing endpoint",
            ));
        }
        let mut b = GraphBuilder::new(name, self.directed);
        for id in &self.ids {
            b.node(id);
        }
        if b.node_count() != n {
            return Err(bad("identificadores duplicados", "duplicate identifiers"));
        }
        for i in 0..m {
            b.edge(self.source[i], self.target[i], self.weight[i]);
        }
        b.label_col = self.label;
        b.category_col = self.category;
        b.timestamp_col = self.timestamp;
        let split = |cols: Vec<NamedColumn>| {
            cols.into_iter()
                .map(|c| (c.name, c.metric, from_repr(c.data)))
                .partition::<Vec<_>, _>(|c| !c.1)
        };
        let ((na, nm), (ea, em)) = (split(self.node_columns), split(self.edge_columns));
        let strip = |v: Vec<(String, bool, ColumnData)>| {
            v.into_iter().map(|(n, _, d)| (n, d)).collect::<Vec<_>>()
        };
        let mut g = b.finish(strip(na), strip(ea))?;
        for (name, _, d) in nm {
            if d.len() != n {
                return Err(bad("métrica de nodos incompleta", "incomplete node metric"));
            }
            g.nodes.set(&name, ColumnKind::Metric, d);
        }
        for (name, _, d) in em {
            if d.len() != m {
                return Err(bad(
                    "métrica de aristas incompleta",
                    "incomplete edge metric",
                ));
            }
            g.edges.set(&name, ColumnKind::Metric, d);
        }
        Ok(g)
    }
}

/// Contenido completo de un archivo `.graphaxis`.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Project {
    pub schema_version: u32,
    pub name: String,
    pub seed: u64,
    pub data_hash: String,
    #[serde(default)]
    pub source: Source,
    #[serde(default)]
    pub mapping: Mapping,
    /// Ausente cuando los datos se releen desde `source`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub data: Option<Snapshot>,
    /// Coordenadas `x, y` alternadas.
    #[serde(default)]
    pub positions: Vec<f32>,
    #[serde(default)]
    pub layout: LayoutKind,
    /// Parámetros físicos del motor de layout.
    #[serde(default)]
    pub layout_params: serde_json::Value,
    #[serde(default)]
    pub filters: FilterState,
    #[serde(default)]
    pub style: VisualStyle,
    #[serde(default)]
    pub bookmarks: Vec<CameraBookmark>,
    #[serde(default)]
    pub dropped_nodes: Vec<u32>,
    #[serde(default)]
    pub dropped_edges: Vec<u32>,
    #[serde(default)]
    pub findings: Vec<Finding>,
    /// Hallazgos revisados que el último cálculo no devolvió.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub reviewed: Vec<Finding>,
    /// Nodos que la física no desplaza.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub pinned: Vec<u32>,
    /// Resultados calculados antes de la última edición.
    #[serde(default, skip_serializing_if = "Stale::is_empty")]
    pub stale: Stale,
    /// Enlaces sugeridos y posibles duplicados.
    #[serde(default, skip_serializing_if = "Relations::is_empty")]
    pub relations: Relations,
    /// Columnas con la posición geográfica de los nodos.
    #[serde(default, skip_serializing_if = "GeoColumns::is_empty")]
    pub geo: GeoColumns,
    /// Papel de las columnas en caminos y flujo.
    #[serde(default, skip_serializing_if = "Roles::is_default")]
    pub roles: Roles,
    /// Se guardó viendo el mapa.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub map_mode: bool,
}

/// Resultado de abrir un proyecto.
#[derive(Debug)]
pub struct Loaded {
    pub project: Project,
    pub graph: Graph,
    pub positions: Option<Vec<[f32; 2]>>,
    /// `false` si el contenido ya no coincide con el `data_hash` guardado.
    pub hash_matches: bool,
}

impl Project {
    pub fn save(&self, path: &Path) -> Result<()> {
        // Escritura atómica: un fallo a mitad no destruye el proyecto anterior.
        let tmp = path.with_extension("graphaxis.tmp");
        {
            let mut w = std::io::BufWriter::new(std::fs::File::create(&tmp)?);
            serde_json::to_writer(&mut w, self)?;
            std::io::Write::flush(&mut w)?;
        }
        std::fs::rename(&tmp, path)?;
        Ok(())
    }

    pub fn load(path: &Path) -> Result<Loaded> {
        let f = std::io::BufReader::new(std::fs::File::open(path)?);
        let mut p: Self = serde_json::from_reader(f)?;
        if p.schema_version > SCHEMA_VERSION {
            return Err(Error::invalid(
                format!(
                    "El proyecto usa el esquema {} y esta versión admite hasta el {SCHEMA_VERSION}",
                    p.schema_version
                ),
                format!(
                    "The project uses schema {} and this version supports up to {SCHEMA_VERSION}",
                    p.schema_version
                ),
            ));
        }
        let graph = match p.data.take() {
            Some(s) => s.restore(&p.name)?,
            None => load_source(&p.source, &p.mapping, &p.name)?,
        };
        let n = graph.node_count();
        let positions =
            (p.positions.len() == n * 2 && n > 0).then(|| p.positions.as_chunks::<2>().0.to_vec());
        let m = graph.edge_count();
        p.dropped_nodes.retain(|&u| (u as usize) < n);
        p.dropped_edges.retain(|&e| (e as usize) < m);
        p.pinned.retain(|&u| (u as usize) < n);
        let whole = |f: &Finding| {
            f.nodes.iter().all(|&u| (u as usize) < n) && f.edges.iter().all(|&e| (e as usize) < m)
        };
        p.findings.retain(whole);
        p.reviewed.retain(whole);
        let same: Vec<u32> = (0..n as u32).collect();
        p.relations.follow(&same);
        Ok(Loaded {
            hash_matches: graph.hash() == p.data_hash,
            project: p,
            graph,
            positions,
        })
    }
}

/// Reconstruye un grafo desde su origen y mapeo.
pub fn load_source(source: &Source, mapping: &Mapping, name: &str) -> Result<Graph> {
    match source {
        Source::Embedded => Err(Error::invalid(
            "El proyecto no contiene datos ni origen",
            "The project has neither data nor a source",
        )),
        Source::Demo { demo } => crate::demos::Demo::from_key(demo)
            .map(crate::demos::Demo::build)
            .ok_or_else(|| {
                Error::invalid(
                    format!("Dataset demo desconocido: {demo}"),
                    format!("Unknown demo dataset: {demo}"),
                )
            }),
        Source::File { .. } => match read_file(source)? {
            Imported::Tables { edges, nodes } => {
                io::build_graph(name, &edges, nodes.as_ref(), mapping)
            }
            Imported::Graph(g) => Ok(*g),
            _ => unreachable!("read_file resuelve tablas y hojas"),
        },
    }
}

/// Lee un origen de archivo: un grafo completo o sus tablas ya elegidas.
pub fn read_file(source: &Source) -> Result<Imported> {
    let Source::File {
        edges,
        nodes,
        query,
        node_sheet,
    } = source
    else {
        return Err(Error::invalid(
            "El origen no es un archivo",
            "The source is not a file",
        ));
    };
    let (et, nt) = match io::open(edges)? {
        Imported::Tables { edges, nodes } => (edges, nodes),
        Imported::Database { tables } => {
            let q = match query {
                Some(q) => q.clone(),
                None if tables.len() == 1 => tables[0].clone(),
                None => {
                    let list = tables.join(", ");
                    return Err(Error::invalid(
                        format!("Indica una tabla o consulta SELECT. Tablas: {list}"),
                        format!("Provide a table or a SELECT query. Tables: {list}"),
                    ));
                }
            };
            (io::sqlite_query(edges, &q)?, None)
        }
        Imported::Workbook { sheets } => {
            let guess = io::guess_sheets(edges, &sheets);
            let et = match query.as_ref().or(guess.0.as_ref()) {
                Some(q) => io::read_sheet(edges, q)?,
                None => io::read_sheet(edges, "")?,
            };
            let nt = match node_sheet {
                Some(n) if nodes.is_none() => Some(io::read_sheet(edges, n)?),
                _ => None,
            };
            (et, nt)
        }
        g => return Ok(g),
    };
    let nt = match nodes {
        Some(p) => Some(io::read_table(p, node_sheet.as_deref())?),
        None => nt,
    };
    Ok(Imported::Tables {
        edges: et,
        nodes: nt,
    })
}
