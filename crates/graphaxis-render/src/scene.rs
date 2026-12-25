//! Datos que consume el renderer.

use bytemuck::{Pod, Zeroable};
use std::sync::Arc;

/// Indicadores de nodo. Deben coincidir con `graph.wgsl`.
pub mod node_flag {
    pub const SELECTED: u32 = 1;
    pub const FOCUS: u32 = 2;
    pub const ALERT: u32 = 4;
    pub const GHOST: u32 = 8;
    /// La física no lo desplaza.
    pub const PINNED: u32 = 16;
}

/// Indicadores de arista, sobre los 8 bits de grosor.
pub mod edge_flag {
    pub const CURVED: u32 = 256;
    pub const DASHED: u32 = 512;
    pub const DIRECTED: u32 = 1024;
    /// Ignora la opacidad global de aristas.
    pub const FOCUS: u32 = 2048;
    /// Arista de un nodo a sí mismo; se marca además como curva.
    pub const LOOP: u32 = 4096;
    /// Último tramo de un arco del mapa: lleva la flecha aunque sea corto.
    pub const ARC: u32 = 8192;

    /// Separación de una arista paralela, en `-15..=15`. En los bucles es su
    /// número de orden.
    pub const fn bend(k: i32) -> u32 {
        let k = if k < -15 {
            -15
        } else if k > 15 {
            15
        } else {
            k
        };
        ((k + 16) as u32) << 16
    }
}

#[repr(C)]
#[derive(Clone, Copy, Debug, Pod, Zeroable)]
pub struct NodeInstance {
    pub id: u32,
    /// RGBA8 little-endian.
    pub color: u32,
    pub flags: u32,
}

#[repr(C)]
#[derive(Clone, Copy, Debug, Pod, Zeroable)]
pub struct EdgeInstance {
    pub src: u32,
    pub dst: u32,
    pub color: u32,
    pub width_flags: u32,
}

impl EdgeInstance {
    /// `width` en puntos lógicos, con resolución de 1/16.
    pub fn new(src: u32, dst: u32, color: u32, width: f32, flags: u32) -> Self {
        Self {
            src,
            dst,
            color,
            width_flags: ((width * 16.0).round() as u32).clamp(1, 255) | flags,
        }
    }

    pub fn bend(&self) -> i32 {
        (self.width_flags >> 16 & 31) as i32 - 16
    }

    pub fn is_curved(&self) -> bool {
        self.width_flags & edge_flag::CURVED != 0
    }
}

pub const fn pack_rgba(c: [u8; 3], a: u8) -> u32 {
    c[0] as u32 | (c[1] as u32) << 8 | (c[2] as u32) << 16 | (a as u32) << 24
}

/// Radio en puntos lógicos de un nodo; idéntico al del sombreador.
pub fn node_radius_px(radius: f32, zoom: f32) -> f32 {
    (radius * zoom).clamp(1.1, 64.0)
}

/// Contenido estático de la escena. Cambia con el estilo o las máscaras, no
/// con la física.
#[derive(Clone, Debug, Default)]
pub struct Scene {
    /// Identificador de contenido: si no cambia, no se vuelve a subir.
    pub version: u64,
    pub nodes: Vec<NodeInstance>,
    /// Primero las rectas y después las curvas.
    pub edges: Vec<EdgeInstance>,
    pub straight_edges: u32,
    /// Radio de mundo por identificador de nodo.
    pub radii: Arc<Vec<f32>>,
}

impl Scene {
    /// Separa rectas y curvas conservando el orden relativo.
    pub fn set_edges(&mut self, edges: Vec<EdgeInstance>) {
        let (straight, mut curved): (Vec<_>, Vec<_>) =
            edges.into_iter().partition(|e| !e.is_curved());
        self.straight_edges = straight.len() as u32;
        self.edges = straight;
        self.edges.append(&mut curved);
    }
}

/// Colores de la escena en `[0, 1]`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Theme {
    pub background: [f32; 4],
    /// Puntos de la retícula; el alfa regula su intensidad.
    pub grid: [f32; 4],
    pub border: [f32; 4],
    pub accent: [f32; 4],
    pub alert: [f32; 4],
    /// Mapa base: tierra, costa y fronteras.
    pub land: [f32; 4],
    pub coast: [f32; 4],
    pub boundary: [f32; 4],
}

pub const fn rgb(c: [u8; 3], a: f32) -> [f32; 4] {
    [
        c[0] as f32 / 255.0,
        c[1] as f32 / 255.0,
        c[2] as f32 / 255.0,
        a,
    ]
}

impl Theme {
    /// Colores del tema con el acento de la interfaz.
    pub fn new(dark: bool, accent: [u8; 3]) -> Self {
        Self {
            accent: rgb(accent, 1.0),
            ..if dark { Self::DARK } else { Self::LIGHT }
        }
    }

    pub const DARK: Self = Self {
        background: rgb([0x0B, 0x0D, 0x10], 1.0),
        grid: rgb([0x3A, 0x44, 0x50], 0.55),
        border: rgb([0x0B, 0x0D, 0x10], 0.7),
        accent: rgb([0xE6, 0xEA, 0xF0], 1.0),
        alert: rgb([0xC8, 0x5A, 0x56], 1.0),
        land: rgb([0x1A, 0x1F, 0x26], 1.0),
        coast: rgb([0x46, 0x51, 0x5E], 1.0),
        boundary: rgb([0x2F, 0x38, 0x43], 1.0),
    };
    pub const LIGHT: Self = Self {
        background: rgb([0xF3, 0xF5, 0xF7], 1.0),
        grid: rgb([0xB4, 0xBF, 0xCB], 0.8),
        border: rgb([0xFF, 0xFF, 0xFF], 0.85),
        accent: rgb([0x14, 0x19, 0x20], 1.0),
        alert: rgb([0xB0, 0x4A, 0x48], 1.0),
        land: rgb([0xE3, 0xE8, 0xED], 1.0),
        coast: rgb([0x9A, 0xA7, 0xB5], 1.0),
        boundary: rgb([0xC2, 0xCB, 0xD5], 1.0),
    };
}
