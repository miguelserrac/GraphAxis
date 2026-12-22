//! Parquet, leído por grupos de filas.

use super::RawTable;
use crate::{
    bitset::BitSet,
    columns::{ColumnData, TextBuilder, NULL_INT},
    error::Result,
};
use arrow_array::{
    cast::AsArray,
    types::{Float64Type, Int64Type},
    ArrayRef,
};
use arrow_schema::{DataType, TimeUnit};
use parquet::arrow::arrow_reader::ParquetRecordBatchReaderBuilder;
use std::path::Path;

enum Sink {
    Int(Vec<i64>),
    Float(Vec<f64>),
    Time(Vec<i64>),
    Bool(Vec<bool>),
    Text(TextBuilder),
}

impl Sink {
    fn new(t: &DataType, nullable: bool) -> Self {
        match t {
            t if t.is_integer() => Self::Int(Vec::new()),
            t if t.is_floating() => Self::Float(Vec::new()),
            DataType::Decimal128(..) | DataType::Decimal256(..) => Self::Float(Vec::new()),
            DataType::Timestamp(..) | DataType::Date32 | DataType::Date64 => Self::Time(Vec::new()),
            DataType::Boolean if !nullable => Self::Bool(Vec::new()),
            _ => Self::Text(TextBuilder::default()),
        }
    }

    fn append(&mut self, a: &ArrayRef) -> Result<()> {
        match self {
            Self::Int(v) => {
                let a = arrow_cast::cast(a, &DataType::Int64)?;
                v.extend(
                    a.as_primitive::<Int64Type>()
                        .iter()
                        .map(|x| x.unwrap_or(NULL_INT)),
                );
            }
            Self::Float(v) => {
                let a = arrow_cast::cast(a, &DataType::Float64)?;
                v.extend(
                    a.as_primitive::<Float64Type>()
                        .iter()
                        .map(|x| x.unwrap_or(f64::NAN)),
                );
            }
            Self::Time(v) => {
                let a = arrow_cast::cast(a, &DataType::Timestamp(TimeUnit::Second, None))?;
                let a = arrow_cast::cast(&a, &DataType::Int64)?;
                v.extend(
                    a.as_primitive::<Int64Type>()
                        .iter()
                        .map(|x| x.unwrap_or(NULL_INT)),
                );
            }
            Self::Bool(v) => v.extend(a.as_boolean().iter().map(|x| x.unwrap_or(false))),
            Self::Text(b) => {
                let a = arrow_cast::cast(a, &DataType::Utf8)?;
                for s in a.as_string::<i32>() {
                    b.push(s.filter(|s| !s.is_empty()));
                }
            }
        }
        Ok(())
    }

    fn finish(self) -> ColumnData {
        match self {
            Self::Int(v) => ColumnData::Int64(v),
            Self::Float(v) => ColumnData::Float64(v),
            Self::Time(v) => ColumnData::Timestamp(v),
            Self::Bool(v) => ColumnData::Bool(BitSet::from_fn(v.len(), |i| v[i])),
            Self::Text(b) => b.finish().infer(),
        }
    }
}

pub fn read_parquet(path: &Path) -> Result<RawTable> {
    let file = std::fs::File::open(path)?;
    let builder = ParquetRecordBatchReaderBuilder::try_new(file)?;
    let groups = builder.metadata().num_row_groups();
    let metadata = parquet::arrow::arrow_reader::ArrowReaderMetadata::load(
        &std::fs::File::open(path)?,
        Default::default(),
    )?;
    let schema = builder.schema().clone();
    let mut sinks: Vec<Sink> = schema
        .fields()
        .iter()
        .map(|f| Sink::new(f.data_type(), f.is_nullable()))
        .collect();
    // Un lector por grupo: solo un grupo descomprimido en memoria a la vez.
    for g in 0..groups {
        let reader = ParquetRecordBatchReaderBuilder::new_with_metadata(
            std::fs::File::open(path)?,
            metadata.clone(),
        )
        .with_row_groups(vec![g])
        .with_batch_size(16_384)
        .build()?;
        for batch in reader {
            for (s, a) in sinks.iter_mut().zip(batch?.columns()) {
                s.append(a)?;
            }
        }
    }
    Ok(RawTable {
        names: schema.fields().iter().map(|f| f.name().clone()).collect(),
        cols: sinks.into_iter().map(Sink::finish).collect(),
    })
}
