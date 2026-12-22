//! Motores de disposición de GraphAxis.
//!
//! Física de fuerzas con Barnes-Hut sobre un quadtree en arena, layouts
//! estructurales deterministas y ventana temporal incremental.

pub mod engine;
pub mod force;
pub mod frames;
pub mod quadtree;
pub mod structural;
pub mod timeline;

pub use engine::{EngineStatus, LayoutEngine};
pub use force::{ForceKind, ForceParams, ForceSim};
pub use frames::PositionFrames;
pub use timeline::{TimeIndex, TimeMode, Timeline};
