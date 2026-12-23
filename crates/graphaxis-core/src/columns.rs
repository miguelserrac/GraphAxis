//! Columnas tipadas y textos internados.

use crate::{bitset::BitSet, datetime};
use std::collections::HashMap;

/// Código que representa un texto ausente.
pub const NULL_CODE: u32 = u32::MAX;
/// Entero o marca temporal ausente.
pub const NULL_INT: i64 = i64::MIN;

/// Textos internados: un único bloque contiguo más un código por fila.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct TextColumn {
    blob: String,
    ends: Vec<u32>,
    pub codes: Vec<u32>,
}

impl TextColumn {
    pub fn len(&self) -> usize {
        self.codes.len()
    }

    pub fn is_empty(&self) -> bool {
        self.codes.is_empty()
    }

    /// Número de textos distintos.
    pub fn pool_len(&self) -> usize {
        self.ends.len()
    }

    #[inline]
    pub fn pool(&self, code: u32) -> &str {
        let c = code as usize;
        let start = if c == 0 { 0 } else { self.ends[c - 1] as usize };
        &self.blob[start..self.ends[c] as usize]
    }

    #[inline]
    pub fn get(&self, row: u32) -> Option<&str> {
        let c = self.codes[row as usize];
        (c != NULL_CODE).then(|| self.pool(c))
    }

    pub fn iter(&self) -> impl Iterator<Item = Option<&str>> + '_ {
        (0..self.codes.len() as u32).map(|i| self.get(i))
    }

    pub fn memory_bytes(&self) -> usize {
        self.blob.len() + (self.ends.len() + self.codes.len()) * 4
    }

    /// Copia con las filas indicadas. `u32::MAX` produce un nulo.
    pub fn take(&self, rows: &[u32]) -> Self {
        let pick = |&r: &u32| self.codes.get(r as usize).copied().unwrap_or(NULL_CODE);
        Self {
            blob: self.blob.clone(),
            ends: self.ends.clone(),
            codes: rows.iter().map(pick).collect(),
        }
    }

    /// Sobrescribe filas sin duplicar textos ya presentes.
    pub fn patch<'a>(&mut self, edits: impl Iterator<Item = (u32, Option<&'a str>)>) {
        let edits: Vec<_> = edits.collect();
        let mut known: HashMap<&str, u32> = edits
            .iter()
            .filter_map(|e| Some((e.1?, NULL_CODE)))
            .collect();
        if !known.is_empty() {
            for c in 0..self.pool_len() as u32 {
                if let Some(k) = known.get_mut(self.pool(c)) {
                    *k = c;
                }
            }
        }
        for (row, s) in edits {
            self.codes[row as usize] = match s {
                None => NULL_CODE,
                Some(s) => {
                    let code = known.entry(s).or_insert(NULL_CODE);
                    if *code == NULL_CODE {
                        *code = self.ends.len() as u32;
                        self.blob.push_str(s);
                        self.ends.push(self.blob.len() as u32);
                    }
                    *code
                }
            };
        }
        // Tras muchas ediciones se sueltan los textos que ya nadie usa.
        if self.pool_len() > 2 * self.len() + 1024 {
            *self = self.iter().collect();
        }
    }

    /// Deduce el tipo de la columna analizando solo los textos distintos.
    pub fn infer(self) -> ColumnData {
        let used = self.ends.len();
        let nulls = self.codes.contains(&NULL_CODE);
        let texts = || (0..used as u32).map(|c| self.pool(c));
        if used == 0 {
            return ColumnData::Text(self);
        }
        if !nulls && texts().all(|s| parse_bool(s).is_some()) {
            return ColumnData::Bool(BitSet::from_fn(self.len(), |i| {
                parse_bool(self.pool(self.codes[i])) == Some(true)
            }));
        }
        if let Some(v) = texts().map(parse_int).collect::<Option<Vec<_>>>() {
            return ColumnData::Int64(self.decode(&v, NULL_INT));
        }
        if let Some(v) = texts().map(parse_float).collect::<Option<Vec<_>>>() {
            return ColumnData::Float64(self.decode(&v, f64::NAN));
        }
        if let Some(v) = texts()
            .map(datetime::parse_timestamp)
            .collect::<Option<Vec<_>>>()
        {
            return ColumnData::Timestamp(self.decode(&v, NULL_INT));
        }
        ColumnData::Text(self)
    }

    fn decode<T: Copy>(&self, pool: &[T], null: T) -> Vec<T> {
        self.codes
            .iter()
            .map(|&c| {
                if c == NULL_CODE {
                    null
                } else {
                    pool[c as usize]
                }
            })
            .collect()
    }
}

/// Constructor incremental de [`TextColumn`].
#[derive(Default)]
pub struct TextBuilder {
    col: TextColumn,
    map: HashMap<Box<str>, u32>,
}

impl TextBuilder {
    pub fn push(&mut self, s: Option<&str>) {
        let code = match s {
            Some(s) => self.intern(s),
            None => NULL_CODE,
        };
        self.col.codes.push(code);
    }

    pub fn intern(&mut self, s: &str) -> u32 {
        if let Some(&c) = self.map.get(s) {
            return c;
        }
        let c = self.col.ends.len() as u32;
        self.col.blob.push_str(s);
        self.col.ends.push(self.col.blob.len() as u32);
        self.map.insert(s.into(), c);
        c
    }

    pub fn len(&self) -> usize {
        self.col.codes.len()
    }

    pub fn is_empty(&self) -> bool {
        self.col.codes.is_empty()
    }

    /// Número de textos distintos internados.
    pub fn distinct(&self) -> usize {
        self.col.ends.len()
    }

    pub fn finish(mut self) -> TextColumn {
        self.col.blob.shrink_to_fit();
        self.col.ends.shrink_to_fit();
        self.col.codes.shrink_to_fit();
        self.col
    }
}

impl<'a> FromIterator<Option<&'a str>> for TextColumn {
    fn from_iter<I: IntoIterator<Item = Option<&'a str>>>(iter: I) -> Self {
        let mut b = TextBuilder::default();
        for s in iter {
            b.push(s);
        }
        b.finish()
    }
}

fn parse_bool(s: &str) -> Option<bool> {
    match s.trim() {
        "true" | "True" | "TRUE" => Some(true),
        "false" | "False" | "FALSE" => Some(false),
        _ => None,
    }
}

/// Entero sin ceros a la izquierda, para no destruir códigos como `00123`.
fn parse_int(s: &str) -> Option<i64> {
    let s = s.trim();
    let body = s.strip_prefix('-').unwrap_or(s);
    if body.len() > 1 && body.starts_with('0') || s.starts_with('+') {
        return None;
    }
    s.parse().ok().filter(|&v| v != NULL_INT)
}

fn parse_float(s: &str) -> Option<f64> {
    let s = s.trim();
    let body = s.trim_start_matches(['-', '+']);
    // Exige un dígito inicial: evita interpretar "nan" o "inf" como números.
    if !body.starts_with(|c: char| c.is_ascii_digit() || c == '.') {
        return None;
    }
    if body.len() > 1 && body.starts_with('0') && !body[1..].starts_with(['.', 'e', 'E']) {
        return None;
    }
    s.parse().ok()
}

/// Normaliza un número con coma decimal (`1.234,56` → `1234.56`).
pub fn decimal_comma(s: &str) -> Option<String> {
    let s = s.trim();
    let (int, frac) = s.split_once(',')?;
    let ok = |t: &str| t.bytes().all(|b| b.is_ascii_digit());
    let digits = int.trim_start_matches('-');
    if frac.is_empty() || !ok(frac) || digits.is_empty() {
        return None;
    }
    let groups: Vec<&str> = digits.split('.').collect();
    if !groups.iter().all(|g| ok(g) && !g.is_empty())
        || groups.len() > 1 && !groups[1..].iter().all(|g| g.len() == 3)
    {
        return None;
    }
    Some(format!("{}.{frac}", int.replace('.', "")))
}

/// Datos de una columna.
#[derive(Clone, Debug, PartialEq)]
pub enum ColumnData {
    Int64(Vec<i64>),
    Float64(Vec<f64>),
    /// Segundos epoch UTC.
    Timestamp(Vec<i64>),
    Bool(BitSet),
    Text(TextColumn),
}

impl ColumnData {
    pub fn len(&self) -> usize {
        match self {
            Self::Int64(v) | Self::Timestamp(v) => v.len(),
            Self::Float64(v) => v.len(),
            Self::Bool(b) => b.len(),
            Self::Text(t) => t.len(),
        }
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    pub fn type_name(&self) -> &'static str {
        match self {
            Self::Int64(_) => "int",
            Self::Float64(_) => "float",
            Self::Timestamp(_) => "timestamp",
            Self::Bool(_) => "bool",
            Self::Text(_) => "text",
        }
    }

    pub fn is_numeric(&self) -> bool {
        matches!(self, Self::Int64(_) | Self::Float64(_) | Self::Timestamp(_))
    }

    /// Valor numérico; `None` si falta o la columna es de texto.
    #[inline]
    pub fn num(&self, row: u32) -> Option<f64> {
        let i = row as usize;
        match self {
            Self::Int64(v) | Self::Timestamp(v) => (v[i] != NULL_INT).then_some(v[i] as f64),
            Self::Float64(v) => (!v[i].is_nan()).then_some(v[i]),
            Self::Bool(b) => Some(f64::from(u8::from(b.get(row)))),
            Self::Text(_) => None,
        }
    }

    /// Valor formateado para tablas y exportación; vacío si falta.
    pub fn text(&self, row: u32) -> String {
        let i = row as usize;
        match self {
            Self::Int64(v) if v[i] != NULL_INT => v[i].to_string(),
            Self::Timestamp(v) if v[i] != NULL_INT => datetime::format_iso(v[i]),
            Self::Float64(v) if !v[i].is_nan() => v[i].to_string(),
            Self::Bool(b) => b.get(row).to_string(),
            Self::Text(t) => t.get(row).unwrap_or_default().to_owned(),
            _ => String::new(),
        }
    }

    pub fn is_null(&self, row: u32) -> bool {
        let i = row as usize;
        match self {
            Self::Int64(v) | Self::Timestamp(v) => v[i] == NULL_INT,
            Self::Float64(v) => v[i].is_nan(),
            Self::Bool(_) => false,
            Self::Text(t) => t.codes[i] == NULL_CODE,
        }
    }

    /// Rango `[mín, máx]` de los valores presentes.
    pub fn range(&self) -> Option<(f64, f64)> {
        if !self.is_numeric() {
            return None;
        }
        (0..self.len() as u32)
            .filter_map(|i| self.num(i))
            .fold(None, |acc, v| match acc {
                None => Some((v, v)),
                Some((a, b)) => Some((f64::min(a, v), f64::max(b, v))),
            })
    }

    /// Copia con las filas indicadas, en ese orden. `u32::MAX` produce un nulo.
    pub fn take(&self, rows: &[u32]) -> Self {
        fn pick<T: Copy>(v: &[T], rows: &[u32], null: T) -> Vec<T> {
            rows.iter()
                .map(|&r| v.get(r as usize).copied().unwrap_or(null))
                .collect()
        }
        match self {
            Self::Int64(v) => Self::Int64(pick(v, rows, NULL_INT)),
            Self::Timestamp(v) => Self::Timestamp(pick(v, rows, NULL_INT)),
            Self::Float64(v) => Self::Float64(pick(v, rows, f64::NAN)),
            Self::Bool(b) => Self::Bool(BitSet::from_fn(rows.len(), |i| {
                (rows[i] as usize) < b.len() && b.get(rows[i])
            })),
            Self::Text(t) => Self::Text(t.take(rows)),
        }
    }

    pub fn memory_bytes(&self) -> usize {
        match self {
            Self::Int64(v) | Self::Timestamp(v) => v.len() * 8,
            Self::Float64(v) => v.len() * 8,
            Self::Bool(b) => b.memory_bytes(),
            Self::Text(t) => t.memory_bytes(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn col(v: &[&str]) -> ColumnData {
        v.iter()
            .map(|s| (!s.is_empty()).then_some(*s))
            .collect::<TextColumn>()
            .infer()
    }

    #[test]
    fn infers_types() {
        assert_eq!(
            col(&["1", "", "-3"]),
            ColumnData::Int64(vec![1, NULL_INT, -3])
        );
        assert!(matches!(col(&["1.5", "2"]), ColumnData::Float64(_)));
        assert!(matches!(col(&["007", "012"]), ColumnData::Text(_)));
        assert!(matches!(col(&["true", "false"]), ColumnData::Bool(_)));
        assert!(matches!(col(&["2024-01-01", ""]), ColumnData::Timestamp(_)));
        assert!(matches!(col(&["nan", "inf"]), ColumnData::Text(_)));
    }

    #[test]
    fn interning_shares_storage() {
        let t: TextColumn = std::iter::repeat_n(Some("categoría"), 1000).collect();
        assert_eq!(t.pool_len(), 1);
        assert!(t.memory_bytes() < 4100);
        assert_eq!(t.get(999), Some("categoría"));
    }

    #[test]
    fn decimal_comma_forms() {
        assert_eq!(decimal_comma("1.234,56").as_deref(), Some("1234.56"));
        assert_eq!(decimal_comma("-0,5").as_deref(), Some("-0.5"));
        assert_eq!(decimal_comma("a,b"), None);
        assert_eq!(decimal_comma("12.34,5"), None);
    }
}
