//! Almacén columnar (estructura de arrays) para nodos y aristas.

use crate::columns::ColumnData;
use std::sync::Arc;

/// Procedencia de una columna.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ColumnKind {
    /// Atributo de los datos de origen.
    Attribute,
    /// Resultado calculado por un algoritmo.
    Metric,
}

#[derive(Clone, Debug)]
pub struct Column {
    pub name: Arc<str>,
    pub kind: ColumnKind,
    pub data: Arc<ColumnData>,
}

/// Tabla columnar. Clonarla solo copia punteros, nunca los datos.
#[derive(Clone, Debug, Default)]
pub struct Table {
    len: usize,
    columns: Vec<Column>,
}

pub type NodeTable = Table;
pub type EdgeTable = Table;

impl Table {
    pub fn new(len: usize) -> Self {
        Self {
            len,
            columns: Vec::new(),
        }
    }

    pub fn len(&self) -> usize {
        self.len
    }

    pub fn is_empty(&self) -> bool {
        self.len == 0
    }

    pub fn columns(&self) -> &[Column] {
        &self.columns
    }

    pub fn column(&self, name: &str) -> Option<&Column> {
        self.columns.iter().find(|c| &*c.name == name)
    }

    pub fn data(&self, name: &str) -> Option<&Arc<ColumnData>> {
        self.column(name).map(|c| &c.data)
    }

    /// Añade la columna o reemplaza la que tenga el mismo nombre.
    pub fn set(&mut self, name: &str, kind: ColumnKind, data: ColumnData) {
        self.set_shared(name, kind, Arc::new(data));
    }

    /// Como [`Table::set`], sin copiar datos ya compartidos.
    pub fn set_shared(&mut self, name: &str, kind: ColumnKind, data: Arc<ColumnData>) {
        assert_eq!(data.len(), self.len, "longitud de la columna {name}");
        match self.columns.iter_mut().find(|c| &*c.name == name) {
            Some(c) => {
                c.kind = kind;
                c.data = data;
            }
            None => self.columns.push(Column {
                name: name.into(),
                kind,
                data,
            }),
        }
    }

    pub fn set_metric(&mut self, name: &str, values: Vec<f64>) {
        self.set(name, ColumnKind::Metric, ColumnData::Float64(values));
    }

    pub fn set_metric_int(&mut self, name: &str, values: Vec<i64>) {
        self.set(name, ColumnKind::Metric, ColumnData::Int64(values));
    }

    pub fn remove(&mut self, name: &str) {
        self.columns.retain(|c| &*c.name != name);
    }

    pub fn metrics(&self) -> impl Iterator<Item = &Column> {
        self.columns.iter().filter(|c| c.kind == ColumnKind::Metric)
    }

    pub fn attributes(&self) -> impl Iterator<Item = &Column> {
        self.columns
            .iter()
            .filter(|c| c.kind == ColumnKind::Attribute)
    }

    pub fn memory_bytes(&self) -> usize {
        self.columns.iter().map(|c| c.data.memory_bytes()).sum()
    }
}
