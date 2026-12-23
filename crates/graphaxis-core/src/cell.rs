//! Valores sueltos, tipos de columna y conversiones entre ellos.

use crate::{
    bitset::BitSet,
    columns::{decimal_comma, ColumnData, TextColumn, NULL_INT},
    datetime,
    view::Lang,
};
use serde::{Deserialize, Serialize};

/// Tipo de una columna editable.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ColumnType {
    #[default]
    Text,
    Int,
    Float,
    Bool,
    Timestamp,
}

/// Contenido de una celda.
#[derive(Clone, Debug, Default, PartialEq)]
pub enum Value {
    #[default]
    Null,
    Int(i64),
    Float(f64),
    /// Segundos epoch UTC.
    Time(i64),
    Bool(bool),
    Text(String),
}

impl From<&str> for Value {
    fn from(s: &str) -> Self {
        Self::Text(s.to_owned())
    }
}

impl Value {
    pub fn is_null(&self) -> bool {
        matches!(self, Self::Null)
    }

    /// Texto editable equivalente; vacío si no hay valor.
    pub fn text(&self) -> String {
        match self {
            Self::Null => String::new(),
            Self::Int(x) => x.to_string(),
            Self::Float(x) => x.to_string(),
            Self::Time(x) => short_time(*x),
            Self::Bool(x) => x.to_string(),
            Self::Text(s) => s.clone(),
        }
    }

    /// Adapta el valor a un tipo de columna; `None` si se perdería información.
    pub fn cast(&self, ty: ColumnType) -> Option<Self> {
        use ColumnType as T;
        Some(match (self, ty) {
            (Self::Null, T::Bool) => Self::Bool(false),
            (Self::Null, _) => Self::Null,
            (Self::Int(_), T::Int)
            | (Self::Float(_), T::Float)
            | (Self::Time(_), T::Timestamp)
            | (Self::Bool(_), T::Bool)
            | (Self::Text(_), T::Text) => self.clone(),
            (Self::Int(x), T::Float) => Self::Float(*x as f64),
            (Self::Int(x), T::Timestamp) => Self::Time(datetime::normalize_epoch(*x)),
            (Self::Int(x), T::Bool) if *x == 0 || *x == 1 => Self::Bool(*x == 1),
            (Self::Float(x), T::Int) if x.fract() == 0.0 && x.abs() < 9e15 => Self::Int(*x as i64),
            (Self::Time(x), T::Int) => Self::Int(*x),
            (Self::Time(x), T::Float) => Self::Float(*x as f64),
            (Self::Bool(x), T::Int) => Self::Int(i64::from(*x)),
            (Self::Bool(x), T::Float) => Self::Float(f64::from(u8::from(*x))),
            (Self::Text(s), _) => ty.parse(s)?,
            (_, T::Text) => Self::Text(self.text()),
            _ => return None,
        })
    }
}

/// Fecha sin hora cuando es medianoche.
pub fn short_time(epoch: i64) -> String {
    if epoch.rem_euclid(86_400) == 0 {
        datetime::format_date(epoch)
    } else {
        datetime::format_iso(epoch)
    }
}

impl ColumnType {
    pub const ALL: [Self; 5] = [
        Self::Text,
        Self::Int,
        Self::Float,
        Self::Bool,
        Self::Timestamp,
    ];

    pub fn key(self) -> &'static str {
        match self {
            Self::Text => "text",
            Self::Int => "int",
            Self::Float => "float",
            Self::Bool => "bool",
            Self::Timestamp => "timestamp",
        }
    }

    pub fn from_key(k: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|t| t.key() == k)
    }

    pub fn name(self, l: Lang) -> &'static str {
        match self {
            Self::Text => l.t("Texto", "Text"),
            Self::Int => l.t("Entero", "Integer"),
            Self::Float => l.t("Decimal", "Decimal"),
            Self::Bool => l.t("Sí / no", "Yes / no"),
            Self::Timestamp => l.t("Fecha", "Date"),
        }
    }

    /// Interpreta lo escrito por el usuario. Un texto vacío es un valor ausente.
    pub fn parse(self, s: &str) -> Option<Value> {
        let t = s.trim();
        if t.is_empty() {
            return Value::Null.cast(self);
        }
        Some(match self {
            Self::Text => Value::Text(s.to_owned()),
            Self::Int => Value::Int(t.parse().ok().filter(|&v| v != NULL_INT)?),
            Self::Float => Value::Float(parse_number(t)?),
            Self::Timestamp => Value::Time(datetime::parse_timestamp(t)?),
            Self::Bool => Value::Bool(match t.to_lowercase().as_str() {
                "true" | "1" | "sí" | "si" | "yes" | "verdadero" | "✓" => true,
                "false" | "0" | "no" | "falso" | "–" => false,
                _ => return None,
            }),
        })
    }

    /// Columna de `n` valores ausentes.
    pub fn empty(self, n: usize) -> ColumnData {
        match self {
            Self::Text => ColumnData::Text(std::iter::repeat_n(None, n).collect::<TextColumn>()),
            Self::Int => ColumnData::Int64(vec![NULL_INT; n]),
            Self::Float => ColumnData::Float64(vec![f64::NAN; n]),
            Self::Bool => ColumnData::Bool(BitSet::new(n)),
            Self::Timestamp => ColumnData::Timestamp(vec![NULL_INT; n]),
        }
    }
}

/// Número finito con punto o coma decimal.
pub fn parse_number(s: &str) -> Option<f64> {
    let s = s.trim();
    s.parse::<f64>()
        .ok()
        .or_else(|| decimal_comma(s)?.parse().ok())
        .filter(|x| x.is_finite())
}

impl ColumnData {
    pub fn column_type(&self) -> ColumnType {
        match self {
            Self::Int64(_) => ColumnType::Int,
            Self::Float64(_) => ColumnType::Float,
            Self::Timestamp(_) => ColumnType::Timestamp,
            Self::Bool(_) => ColumnType::Bool,
            Self::Text(_) => ColumnType::Text,
        }
    }

    pub fn value(&self, row: u32) -> Value {
        if self.is_null(row) {
            return Value::Null;
        }
        let i = row as usize;
        match self {
            Self::Int64(v) => Value::Int(v[i]),
            Self::Float64(v) => Value::Float(v[i]),
            Self::Timestamp(v) => Value::Time(v[i]),
            Self::Bool(b) => Value::Bool(b.get(row)),
            Self::Text(t) => t.get(row).map_or(Value::Null, Value::from),
        }
    }

    /// Sobrescribe filas. Los valores deben tener ya el tipo de la columna;
    /// uno de otro tipo cuenta como ausente.
    pub fn patch(&mut self, edits: &[(u32, Value)]) {
        match self {
            Self::Int64(v) => {
                for (r, x) in edits {
                    v[*r as usize] = if let Value::Int(x) = x { *x } else { NULL_INT };
                }
            }
            Self::Timestamp(v) => {
                for (r, x) in edits {
                    v[*r as usize] = if let Value::Time(x) = x { *x } else { NULL_INT };
                }
            }
            Self::Float64(v) => {
                for (r, x) in edits {
                    v[*r as usize] = if let Value::Float(x) = x {
                        *x
                    } else {
                        f64::NAN
                    };
                }
            }
            Self::Bool(b) => {
                for (r, x) in edits {
                    b.set(*r, *x == Value::Bool(true));
                }
            }
            Self::Text(t) => t.patch(edits.iter().map(|(r, x)| {
                let s = if let Value::Text(s) = x {
                    Some(s.as_str())
                } else {
                    None
                };
                (*r, s)
            })),
        }
    }

    /// Igualdad de dos celdas; un nulo solo es igual a otro nulo.
    pub fn same(&self, row: u32, other: &Self, other_row: u32) -> bool {
        let (i, j) = (row as usize, other_row as usize);
        match (self, other) {
            (Self::Int64(a), Self::Int64(b)) | (Self::Timestamp(a), Self::Timestamp(b)) => {
                a[i] == b[j]
            }
            (Self::Float64(a), Self::Float64(b)) => {
                a[i].to_bits() == b[j].to_bits() || a[i].is_nan() && b[j].is_nan()
            }
            (Self::Bool(a), Self::Bool(b)) => a.get(row) == b.get(other_row),
            (Self::Text(a), Self::Text(b)) => a.get(row) == b.get(other_row),
            _ => false,
        }
    }

    /// Convierte la columna. Devuelve también las filas cuyo valor no se pudo
    /// interpretar, que quedan vacías.
    pub fn convert(&self, ty: ColumnType) -> (Self, Vec<u32>) {
        let mut out = ty.empty(self.len());
        let (mut edits, mut lost) = (Vec::new(), Vec::new());
        for r in 0..self.len() as u32 {
            let v = self.value(r);
            match v.cast(ty) {
                Some(Value::Null) => {}
                Some(x) => edits.push((r, x)),
                None => lost.push(r),
            }
        }
        out.patch(&edits);
        (out, lost)
    }
}
