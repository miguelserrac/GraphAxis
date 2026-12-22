//! Núcleo de datos de GraphAxis.
//!
//! Topología en doble CSR, tablas columnares, máscaras por bitsets, ingesta y
//! exportación de formatos, proyectos reproducibles y datasets de demostración.

pub mod bitset;
pub mod columns;
pub mod datetime;
pub mod demos;
pub mod error;
pub mod filter;
pub mod graph;
pub mod io;
pub mod project;
pub mod rng;
pub mod table;
pub mod topology;
pub mod view;

pub use bitset::BitSet;
pub use columns::{ColumnData, TextColumn};
pub use error::{Error, Msg, Result};
pub use graph::{Graph, GraphBuilder, ParallelPolicy};
pub use rng::Rng;
pub use table::{ColumnKind, EdgeTable, NodeTable, Table};
pub use topology::{GraphView, Masks, Topology};
