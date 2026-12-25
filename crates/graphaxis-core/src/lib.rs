//! Núcleo de datos de GraphAxis.
//!
//! Topología en doble CSR, tablas columnares, máscaras por bitsets, ingesta y
//! exportación de formatos, proyectos reproducibles y datasets de demostración.

pub mod bitset;
pub mod cell;
pub mod clip;
pub mod columns;
pub mod combine;
pub mod compare;
pub mod datetime;
pub mod demos;
pub mod detect;
pub mod edit;
pub mod error;
pub mod filter;
pub mod generate;
pub mod graph;
pub mod io;
pub mod names;
pub mod project;
pub mod quick;
pub mod rng;
pub mod sheet;
pub mod table;
pub mod templates;
pub mod topology;
pub mod view;

pub use bitset::BitSet;
pub use cell::{ColumnType, Value};
pub use columns::{ColumnData, TextColumn};
pub use edit::{Edit, On};
pub use error::{Error, Msg, Result};
pub use graph::{Graph, GraphBuilder, ParallelPolicy};
pub use rng::Rng;
pub use table::{ColumnKind, EdgeTable, NodeTable, Table};
pub use topology::{GraphView, Masks, Topology};
