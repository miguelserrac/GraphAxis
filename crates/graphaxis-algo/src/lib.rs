//! Teoría de grafos, auditoría y resiliencia.
//!
//! Todos los algoritmos trabajan sobre un [`GraphView`](graphaxis_core::GraphView),
//! por lo que respetan filtros, ventana temporal y nodos caídos; son
//! deterministas para una misma semilla y admiten cancelación.

pub mod anomaly;
pub mod centrality;
pub mod community;
pub mod connectivity;
pub mod duplicates;
pub mod flow;
pub mod paths;
pub mod regional;
pub mod report;
pub mod resilience;
pub mod similarity;
mod simple;
mod simplex;
pub mod structure;
pub mod task;

pub use task::{AlgoError, AlgoResult, Task};
