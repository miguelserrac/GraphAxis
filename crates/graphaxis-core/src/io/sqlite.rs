//! SQLite en modo de solo lectura.

use super::RawTable;
use crate::{
    columns::TextBuilder,
    error::{Error, Result},
};
use rusqlite::{types::ValueRef, Connection, OpenFlags};
use std::path::Path;

fn open_ro(path: &Path) -> Result<Connection> {
    Ok(Connection::open_with_flags(
        path,
        OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX,
    )?)
}

/// Tablas y vistas de usuario.
pub fn sqlite_tables(path: &Path) -> Result<Vec<String>> {
    let db = open_ro(path)?;
    let mut st = db.prepare(
        "SELECT name FROM sqlite_master WHERE type IN ('table','view') \
         AND name NOT LIKE 'sqlite_%' ORDER BY name",
    )?;
    let names = st
        .query_map([], |r| r.get(0))?
        .collect::<rusqlite::Result<_>>()?;
    Ok(names)
}

/// Comprobación léxica previa: una única sentencia `SELECT` o `WITH`.
pub fn is_read_only_select(sql: &str) -> bool {
    let s = sql.trim().trim_end_matches(';').trim_end().to_lowercase();
    let starts = |k: &str| {
        s.strip_prefix(k)
            .is_some_and(|r| r.starts_with(|c: char| !c.is_alphanumeric() && c != '_'))
    };
    starts("select") || starts("with")
}

/// Ejecuta una consulta de solo lectura o vuelca una tabla por su nombre.
pub fn sqlite_query(path: &Path, table_or_sql: &str) -> Result<RawTable> {
    let db = open_ro(path)?;
    let sql = if sqlite_tables(path)?.iter().any(|t| t == table_or_sql) {
        format!("SELECT * FROM \"{}\"", table_or_sql.replace('"', "\"\""))
    } else {
        table_or_sql.to_owned()
    };
    if !is_read_only_select(&sql) {
        return Err(Error::invalid(
            "Solo se admite una consulta SELECT de solo lectura o el nombre de una tabla",
            "Only a read-only SELECT query or a table name is allowed",
        ));
    }
    // `prepare` rechaza varias sentencias; `readonly` descarta cualquier escritura.
    let mut st = db.prepare(&sql)?;
    if !st.readonly() {
        return Err(Error::invalid(
            "La consulta intenta modificar la base de datos",
            "The query tries to modify the database",
        ));
    }
    let names: Vec<String> = st.column_names().iter().map(|s| s.to_string()).collect();
    let mut cols: Vec<TextBuilder> = names.iter().map(|_| TextBuilder::default()).collect();
    let mut rows = st.query([])?;
    while let Some(r) = rows.next()? {
        for (i, c) in cols.iter_mut().enumerate() {
            match r.get_ref(i)? {
                ValueRef::Null | ValueRef::Blob(_) => c.push(None),
                ValueRef::Integer(v) => c.push(Some(&v.to_string())),
                ValueRef::Real(v) => c.push(Some(&v.to_string())),
                ValueRef::Text(t) => {
                    let s = String::from_utf8_lossy(t);
                    c.push(Some(&*s).filter(|s| !s.is_empty()));
                }
            }
        }
    }
    Ok(RawTable {
        names,
        cols: cols.into_iter().map(|c| c.finish().infer()).collect(),
    })
}
