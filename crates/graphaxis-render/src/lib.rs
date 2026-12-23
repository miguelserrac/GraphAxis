//! Renderizado GPU del grafo sobre `wgpu`.
//!
//! El único buffer que se reescribe en cada tick de física es el de posiciones
//! (8 bytes por nodo); los sombreadores componen nodos y aristas a partir de él.

pub mod camera;
pub mod geometry;
pub mod grid;
pub mod offscreen;
pub mod pipeline;
pub mod scene;

pub use camera::Camera;
pub use grid::SpatialGrid;
pub use pipeline::{GraphCallback, GraphRenderer};
pub use scene::{edge_flag, node_flag, node_radius_px, EdgeInstance, NodeInstance, Scene, Theme};
