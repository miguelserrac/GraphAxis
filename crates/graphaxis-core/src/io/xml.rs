//! Utilidades XML compartidas por GraphML y GEXF.

use crate::{
    columns::{ColumnData, TextBuilder},
    error::Result,
    table::Table,
};
use quick_xml::{
    escape::resolve_predefined_entity,
    events::{BytesRef, BytesStart},
};
use std::{borrow::Cow, collections::HashMap};

/// Atributo XML por nombre local, con entidades resueltas.
pub fn attr(e: &BytesStart<'_>, name: &str) -> Result<Option<String>> {
    for a in e.attributes().with_checks(false) {
        let a = a?;
        if a.key.local_name().as_ref() == name.as_bytes() {
            let raw =
                std::str::from_utf8(&a.value).map_err(|e| crate::Error::Xml(e.to_string()))?;
            return Ok(Some(quick_xml::escape::unescape(raw)?.into_owned()));
        }
    }
    Ok(None)
}

/// Añade a `buf` el carácter que representa una referencia `&...;`.
pub fn push_ref(buf: &mut String, r: &BytesRef<'_>) -> Result<()> {
    if let Some(c) = r.resolve_char_ref()? {
        buf.push(c);
    } else {
        let name = r.decode()?;
        match resolve_predefined_entity(&name) {
            Some(s) => buf.push_str(s),
            None => {
                buf.push('&');
                buf.push_str(&name);
                buf.push(';');
            }
        }
    }
    Ok(())
}

pub fn esc(s: &str) -> Cow<'_, str> {
    quick_xml::escape::escape(s)
}

/// Atributo declarado en el documento.
#[derive(Clone, Debug)]
pub struct KeyDef {
    pub name: String,
    pub ty: String,
}

/// Recolector disperso de valores por fila.
#[derive(Default)]
pub struct AttrSink {
    order: Vec<String>,
    defs: HashMap<String, KeyDef>,
    cols: HashMap<String, TextBuilder>,
}

impl AttrSink {
    pub fn declare(&mut self, key: &str, name: String, ty: String) {
        if self
            .defs
            .insert(key.to_owned(), KeyDef { name, ty })
            .is_none()
        {
            self.order.push(key.to_owned());
        }
    }

    pub fn name_of(&self, key: &str) -> Option<&str> {
        self.defs.get(key).map(|d| d.name.as_str())
    }

    pub fn put(&mut self, key: &str, row: usize, value: &str) {
        if !self.defs.contains_key(key) {
            self.declare(key, key.to_owned(), "string".into());
        }
        let c = self.cols.entry(key.to_owned()).or_default();
        if c.len() > row {
            return;
        }
        while c.len() < row {
            c.push(None);
        }
        c.push(Some(value));
    }

    pub fn finish(mut self, rows: usize) -> Vec<(String, ColumnData)> {
        let mut out: Vec<(String, ColumnData)> = Vec::new();
        for key in &self.order {
            let def = &self.defs[key];
            let mut b = self.cols.remove(key).unwrap_or_default();
            while b.len() < rows {
                b.push(None);
            }
            let text = b.finish();
            let col = match def.ty.as_str() {
                "string" | "anyURI" | "liststring" => match text.clone().infer() {
                    t @ ColumnData::Timestamp(_) => t,
                    _ => ColumnData::Text(text),
                },
                "float" | "double" => match text.infer() {
                    ColumnData::Int64(v) => ColumnData::Float64(
                        v.iter()
                            .map(|&x| if x == i64::MIN { f64::NAN } else { x as f64 })
                            .collect(),
                    ),
                    c => c,
                },
                _ => text.infer(),
            };
            let mut name = def.name.clone();
            while out.iter().any(|(n, _)| *n == name) {
                name.push('_');
            }
            out.push((name, col));
        }
        out
    }
}

/// Tipo declarado para una columna.
pub fn xml_type(c: &ColumnData, long: &'static str) -> &'static str {
    match c {
        ColumnData::Int64(_) => long,
        ColumnData::Float64(_) => "double",
        ColumnData::Bool(_) => "boolean",
        ColumnData::Timestamp(_) | ColumnData::Text(_) => "string",
    }
}

/// Valores presentes de una fila: `(índice de columna, texto escapado)`.
pub fn row_values(t: &Table, row: u32) -> impl Iterator<Item = (usize, String)> + '_ {
    t.columns()
        .iter()
        .enumerate()
        .filter(move |(_, c)| !c.data.is_null(row))
        .map(move |(i, c)| (i, esc(&c.data.text(row)).into_owned()))
}
