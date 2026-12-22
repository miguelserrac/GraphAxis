//! JSON y NDJSON.

use super::RawTable;
use crate::{
    columns::TextBuilder,
    error::{Error, Result},
};
use serde_json::{Map, Value};
use std::{
    collections::HashMap,
    io::{BufRead, BufReader},
    path::Path,
};

#[derive(Default)]
struct RowSink {
    names: Vec<String>,
    index: HashMap<String, usize>,
    cols: Vec<TextBuilder>,
    rows: usize,
}

impl RowSink {
    fn push(&mut self, row: &Map<String, Value>) {
        for (k, v) in row {
            let i = *self.index.entry(k.clone()).or_insert_with(|| {
                self.names.push(k.clone());
                self.cols.push(TextBuilder::default());
                self.cols.len() - 1
            });
            let col = &mut self.cols[i];
            while col.len() < self.rows {
                col.push(None);
            }
            match v {
                Value::Null => col.push(None),
                Value::String(s) if s.is_empty() => col.push(None),
                Value::String(s) => col.push(Some(s)),
                other => col.push(Some(&other.to_string())),
            }
        }
        self.rows += 1;
    }

    fn push_value(&mut self, v: &Value) -> Result<()> {
        self.push(v.as_object().ok_or_else(|| {
            Error::invalid(
                "Cada elemento JSON debe ser un objeto",
                "Every JSON item must be an object",
            )
        })?);
        Ok(())
    }

    fn finish(mut self) -> RawTable {
        for c in &mut self.cols {
            while c.len() < self.rows {
                c.push(None);
            }
        }
        RawTable {
            names: self.names,
            cols: self.cols.into_iter().map(|c| c.finish().infer()).collect(),
        }
    }
}

/// Lee una lista de objetos, NDJSON o `{ "nodes": [...], "edges": [...] }`.
/// Devuelve `(aristas, nodos)`.
pub fn read_json(path: &Path) -> Result<(RawTable, Option<RawTable>)> {
    let line_mode = path
        .extension()
        .is_some_and(|e| e.eq_ignore_ascii_case("ndjson") || e.eq_ignore_ascii_case("jsonl"));
    if !line_mode {
        match serde_json::from_reader(BufReader::new(std::fs::File::open(path)?)) {
            Ok(v) => return from_value(&v),
            // Un `.json` con un objeto por línea falla por contenido sobrante.
            Err(e) if e.is_syntax() => {}
            Err(e) => return Err(e.into()),
        }
    }
    let mut sink = RowSink::default();
    for line in BufReader::new(std::fs::File::open(path)?).lines() {
        let line = line?;
        let line = line.trim_start_matches('\u{feff}').trim();
        if !line.is_empty() {
            sink.push_value(&serde_json::from_str(line)?)?;
        }
    }
    if sink.rows == 0 {
        return Err(Error::invalid(
            "El archivo no contiene registros",
            "The file contains no records",
        ));
    }
    Ok((sink.finish(), None))
}

fn from_value(v: &Value) -> Result<(RawTable, Option<RawTable>)> {
    let list = |v: &Value| -> Result<RawTable> {
        let mut sink = RowSink::default();
        for item in v.as_array().ok_or_else(|| {
            Error::invalid(
                "Se esperaba una lista de objetos",
                "A list of objects was expected",
            )
        })? {
            sink.push_value(item)?;
        }
        Ok(sink.finish())
    };
    match v {
        Value::Array(_) => Ok((list(v)?, None)),
        Value::Object(o) => {
            let edges = o.get("edges").or_else(|| o.get("links")).ok_or_else(|| {
                Error::invalid("Falta la lista «edges»", "The \"edges\" list is missing")
            })?;
            let nodes = o.get("nodes").map(list).transpose()?;
            Ok((list(edges)?, nodes.filter(|n| n.rows() > 0)))
        }
        _ => Err(Error::invalid(
            "Estructura JSON no reconocida",
            "Unrecognised JSON structure",
        )),
    }
}
