//! Ingesta y exportación.

mod delimited;
mod gexf;
mod graphml;
mod json;
mod mapping;
mod parquet_io;
mod sqlite;
mod xml;

pub use delimited::{read_delimited, write_changes_csv, write_edges_csv, write_nodes_csv};
pub use gexf::{read_gexf, write_gexf};
pub use graphml::{read_graphml, write_graphml};
pub use json::read_json;
pub use mapping::{build_graph, guess_mapping, Mapping};
pub use parquet_io::read_parquet;
pub use sqlite::{is_read_only_select, sqlite_query, sqlite_tables};

use crate::{
    columns::ColumnData,
    error::{Error, Result},
    graph::Graph,
};
use std::path::Path;

/// Tabla importada, todavía sin interpretar como grafo.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct RawTable {
    pub names: Vec<String>,
    pub cols: Vec<ColumnData>,
}

impl RawTable {
    pub fn rows(&self) -> usize {
        self.cols.first().map_or(0, ColumnData::len)
    }

    pub fn col(&self, name: &str) -> Option<&ColumnData> {
        self.names
            .iter()
            .position(|n| n == name)
            .map(|i| &self.cols[i])
    }
}

/// Contenido de un archivo importado.
#[derive(Debug)]
pub enum Imported {
    /// Tabla de aristas y, opcionalmente, de nodos: requiere mapeo de columnas.
    Tables {
        edges: RawTable,
        nodes: Option<RawTable>,
    },
    /// Formato de grafo autocontenido.
    Graph(Box<Graph>),
    /// Base de datos: hay que elegir tabla o consulta.
    Database { tables: Vec<String> },
}

pub(crate) fn stem(path: &Path) -> String {
    path.file_stem()
        .map_or_else(|| "grafo".into(), |s| s.to_string_lossy().into_owned())
}

/// Extensiones admitidas en la importación.
pub const IMPORT_EXTENSIONS: &[&str] = &[
    "csv", "tsv", "txt", "parquet", "pq", "json", "ndjson", "jsonl", "db", "sqlite", "sqlite3",
    "graphml", "gexf",
];

/// Abre un archivo detectando el formato por su extensión.
pub fn open(path: &Path) -> Result<Imported> {
    let ext = path
        .extension()
        .map(|e| e.to_string_lossy().to_lowercase())
        .unwrap_or_default();
    let tables = |edges| Imported::Tables { edges, nodes: None };
    Ok(match ext.as_str() {
        "csv" | "tsv" | "txt" => tables(read_delimited(path)?),
        "parquet" | "pq" => tables(read_parquet(path)?),
        "json" | "ndjson" | "jsonl" => {
            let (edges, nodes) = read_json(path)?;
            Imported::Tables { edges, nodes }
        }
        "db" | "sqlite" | "sqlite3" => Imported::Database {
            tables: sqlite_tables(path)?,
        },
        "graphml" => Imported::Graph(Box::new(read_graphml(path)?)),
        "gexf" => Imported::Graph(Box::new(read_gexf(path)?)),
        _ => {
            return Err(Error::invalid(
                format!(
                    "Formato no admitido: «.{ext}» ({})",
                    IMPORT_EXTENSIONS.join(", ")
                ),
                format!(
                    "Unsupported format: \".{ext}\" ({})",
                    IMPORT_EXTENSIONS.join(", ")
                ),
            ))
        }
    })
}

/// Lee una tabla de nodos o aristas de cualquier formato tabular de un solo archivo.
pub fn read_table(path: &Path) -> Result<RawTable> {
    match open(path)? {
        Imported::Tables { edges, .. } => Ok(edges),
        _ => Err(Error::invalid(
            "Se esperaba un archivo tabular (CSV, TSV, Parquet, JSON o NDJSON)",
            "A tabular file was expected (CSV, TSV, Parquet, JSON or NDJSON)",
        )),
    }
}
