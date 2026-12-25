//! Estado visual serializable: estilo, filtros, marcadores y hallazgos.

use crate::columns::ColumnData;
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;

/// Nombres canónicos de las métricas que escriben los algoritmos.
pub mod metric {
    pub const DEGREE: &str = "degree";
    pub const IN_DEGREE: &str = "in_degree";
    pub const OUT_DEGREE: &str = "out_degree";
    pub const STRENGTH: &str = "strength";
    pub const IN_STRENGTH: &str = "in_strength";
    pub const OUT_STRENGTH: &str = "out_strength";
    pub const PAGERANK: &str = "pagerank";
    pub const HUB: &str = "hub";
    pub const AUTHORITY: &str = "authority";
    pub const BETWEENNESS: &str = "betweenness";
    pub const HARMONIC: &str = "harmonic";
    pub const KCORE: &str = "kcore";
    pub const CLUSTERING: &str = "clustering";
    pub const TRIANGLES: &str = "triangles";
    pub const COMMUNITY: &str = "community";
    pub const WCC: &str = "component_weak";
    pub const SCC: &str = "component_strong";
    pub const ARTICULATION: &str = "articulation";
    pub const PARTICIPATION: &str = "participation";
    pub const PASS_THROUGH: &str = "pass_through_retention";
    pub const OUTLIER: &str = "outlier_z";
    pub const BRIDGE: &str = "bridge";
    pub const FLOW: &str = "flow";
    pub const MIN_CUT: &str = "min_cut";
    pub const SATURATED: &str = "saturated";
    pub const EDGE_OUTLIER: &str = "outlier_z";
    pub const EIGENVECTOR: &str = "eigenvector";
    pub const KATZ: &str = "katz";
    pub const TOPO_ORDER: &str = "topological_order";
    pub const CRITICAL: &str = "critical_path";
    pub const FOREST: &str = "min_spanning_forest";
    pub const FOREST_MAX: &str = "max_spanning_forest";

    /// Nombres que escriben los algoritmos y no puede usar una columna propia.
    pub const ALL: [&str; 31] = [
        DEGREE,
        IN_DEGREE,
        OUT_DEGREE,
        STRENGTH,
        IN_STRENGTH,
        OUT_STRENGTH,
        PAGERANK,
        HUB,
        AUTHORITY,
        BETWEENNESS,
        HARMONIC,
        KCORE,
        CLUSTERING,
        TRIANGLES,
        COMMUNITY,
        WCC,
        SCC,
        ARTICULATION,
        PARTICIPATION,
        PASS_THROUGH,
        OUTLIER,
        BRIDGE,
        FLOW,
        MIN_CUT,
        SATURATED,
        EIGENVECTOR,
        KATZ,
        TOPO_ORDER,
        CRITICAL,
        FOREST,
        FOREST_MAX,
    ];

    pub fn is_reserved(name: &str) -> bool {
        ALL.contains(&name)
    }

    /// Métricas cuyos valores son etiquetas y no magnitudes.
    pub fn is_categorical(name: &str) -> bool {
        matches!(
            name,
            COMMUNITY
                | WCC
                | SCC
                | ARTICULATION
                | BRIDGE
                | MIN_CUT
                | SATURATED
                | CRITICAL
                | FOREST
                | FOREST_MAX
        )
    }
}

/// Columnas de atributos que la aplicación crea y sabe leer. Son datos como
/// los demás: se editan, se exportan y se deshacen.
pub mod column {
    /// Nota escrita durante la revisión.
    pub const NOTE: &str = "note";
    /// De dónde sale una arista; vacío si venía en los datos.
    pub const LINK_ORIGIN: &str = "link_origin";
    /// Cómo se han obtenido las coordenadas de un nodo.
    pub const PRECISION: &str = "location_precision";
    /// Longitud de una arista en kilómetros.
    pub const DISTANCE: &str = "distance_km";
    const SUGGESTED: &str = "suggested";

    /// Valor de [`LINK_ORIGIN`] para una sugerencia aceptada.
    pub fn suggested_by(metric: &str) -> String {
        format!("{SUGGESTED} ({metric})")
    }

    pub fn is_suggested(origin: &str) -> bool {
        origin.starts_with(SUGGESTED)
    }
}

/// Idioma de la interfaz y de los informes.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Lang {
    #[default]
    Es,
    En,
}

impl Lang {
    /// Elige entre el texto en español y en inglés.
    #[inline]
    pub fn t<'a>(self, es: &'a str, en: &'a str) -> &'a str {
        match self {
            Self::Es => es,
            Self::En => en,
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Palette {
    /// Grises neutros; es la paleta de los proyectos nuevos.
    Mono,
    /// Verde bosque de la suite. Los proyectos sin paleta guardada usan esta.
    #[default]
    Forest,
    /// Pizarra azulada.
    Slate,
    /// Ámbar a óxido.
    Ember,
    /// Divergente pizarra – neutro – óxido.
    Diverging,
}

impl Palette {
    pub const ALL: [Self; 5] = [
        Self::Mono,
        Self::Forest,
        Self::Slate,
        Self::Ember,
        Self::Diverging,
    ];

    pub fn key(self) -> &'static str {
        match self {
            Self::Mono => "mono",
            Self::Forest => "forest",
            Self::Slate => "slate",
            Self::Ember => "ember",
            Self::Diverging => "diverging",
        }
    }

    pub fn from_key(k: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|p| p.key() == k)
    }

    /// Color sobre el fondo del tema. La monocroma se invierte en el claro para
    /// que los valores altos sean siempre los que más destacan.
    pub fn sample_on(self, t: f32, dark: bool) -> [u8; 3] {
        if self == Self::Mono && !dark {
            self.sample(0.9 - 0.9 * t.clamp(0.0, 1.0))
        } else {
            self.sample(t)
        }
    }

    /// Color RGB para `t` en `[0, 1]`.
    pub fn sample(self, t: f32) -> [u8; 3] {
        let stops: &[[u8; 3]] = match self {
            Self::Mono => &[
                [60, 68, 78],
                [98, 108, 120],
                [146, 156, 168],
                [216, 222, 230],
            ],
            Self::Forest => &[[62, 74, 80], [43, 110, 92], [70, 165, 130], [196, 226, 208]],
            Self::Slate => &[
                [62, 70, 80],
                [74, 107, 138],
                [120, 156, 184],
                [208, 222, 233],
            ],
            Self::Ember => &[[78, 70, 62], [154, 123, 79], [176, 98, 72], [226, 176, 150]],
            Self::Diverging => &[
                [74, 107, 138],
                [140, 156, 168],
                [176, 160, 140],
                [176, 74, 72],
            ],
        };
        let x = t.clamp(0.0, 1.0) * (stops.len() - 1) as f32;
        let i = (x as usize).min(stops.len() - 2);
        let f = x - i as f32;
        std::array::from_fn(|c| {
            (f32::from(stops[i][c]) * (1.0 - f) + f32::from(stops[i + 1][c]) * f).round() as u8
        })
    }
}

/// Colores para comunidades y categorías.
pub const CATEGORY_COLORS: [[u8; 3]; 8] = [
    [0x4A, 0x7B, 0xA6],
    [0x9A, 0x7B, 0x4F],
    [0x7E, 0x62, 0x96],
    [0x8F, 0x5C, 0x50],
    [0x4B, 0x8C, 0xA3],
    [0xA3, 0x70, 0x8A],
    [0x5F, 0x68, 0x9E],
    [0x6B, 0x77, 0x85],
];

/// Color categórico; a partir de ocho categorías varía la luminosidad.
pub fn category_color(i: usize) -> [u8; 3] {
    let base = CATEGORY_COLORS[i % 8];
    let k = [1.0, 1.28, 0.74, 1.5][(i / 8) % 4];
    base.map(|c| (f32::from(c) * k).min(235.0) as u8)
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LayoutKind {
    #[default]
    ForceAtlas2,
    FruchtermanReingold,
    Circular,
    Radial,
    Hierarchical,
}

impl LayoutKind {
    pub const ALL: [Self; 5] = [
        Self::ForceAtlas2,
        Self::FruchtermanReingold,
        Self::Circular,
        Self::Radial,
        Self::Hierarchical,
    ];

    pub fn key(self) -> &'static str {
        match self {
            Self::ForceAtlas2 => "force_atlas2",
            Self::FruchtermanReingold => "fruchterman_reingold",
            Self::Circular => "circular",
            Self::Radial => "radial",
            Self::Hierarchical => "hierarchical",
        }
    }

    pub fn from_key(k: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|p| p.key() == k)
    }

    pub fn is_physics(self) -> bool {
        matches!(self, Self::ForceAtlas2 | Self::FruchtermanReingold)
    }
}

/// Mapeo visual de atributos.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct VisualStyle {
    pub color_by: Option<String>,
    pub size_by: Option<String>,
    /// Columna numérica que da el grosor de las aristas; sin ella, el peso.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub width_by: Option<String>,
    pub palette: Palette,
    pub edge_opacity: f32,
    pub node_scale: f32,
    pub show_arrows: bool,
    pub show_labels: bool,
}

impl Default for VisualStyle {
    fn default() -> Self {
        Self {
            color_by: None,
            size_by: Some(metric::DEGREE.into()),
            width_by: None,
            palette: Palette::Forest,
            edge_opacity: 0.45,
            node_scale: 1.0,
            show_arrows: true,
            show_labels: true,
        }
    }
}

/// Condición sobre un atributo o métrica.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "op", rename_all = "snake_case")]
pub enum AttrOp {
    Range { min: f64, max: f64 },
    OneOf { values: Vec<String> },
    Contains { text: String },
}

impl AttrOp {
    /// Si la operación tiene sentido sobre esa columna.
    pub fn accepts(&self, c: &ColumnData) -> bool {
        !matches!(self, Self::Range { .. }) || c.is_numeric()
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct AttrFilter {
    /// `true` si se aplica a aristas en lugar de a nodos.
    #[serde(default)]
    pub on_edges: bool,
    pub column: String,
    #[serde(flatten)]
    pub op: AttrOp,
}

/// Filtros dinámicos activos.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct FilterState {
    pub degree: Option<[f64; 2]>,
    pub weight: Option<[f64; 2]>,
    /// Comunidades visibles; vacío equivale a todas.
    pub communities: Vec<i64>,
    pub attributes: Vec<AttrFilter>,
}

impl FilterState {
    pub fn is_empty(&self) -> bool {
        *self == Self::default()
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct CameraBookmark {
    pub name: String,
    pub center: [f32; 2],
    pub zoom: f32,
    /// Ausente en los marcadores antiguos, que solo guardan la cámara.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub state: Option<Box<ViewState>>,
    /// La vista se incluye en el informe.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub in_report: bool,
}

/// Lo que se está viendo, además del encuadre.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct ViewState {
    pub filters: FilterState,
    pub style: VisualStyle,
    /// Identificadores de los nodos aislados.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub isolated: Option<Vec<String>>,
    /// Se muestra el mapa en lugar del grafo.
    pub map: bool,
}

/// Qué se ha decidido sobre un hallazgo.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ReviewStatus {
    #[default]
    Pending,
    Reviewed,
    Confirmed,
    Dismissed,
}

impl ReviewStatus {
    pub const ALL: [Self; 4] = [
        Self::Pending,
        Self::Reviewed,
        Self::Confirmed,
        Self::Dismissed,
    ];

    pub fn key(self) -> &'static str {
        match self {
            Self::Pending => "pending",
            Self::Reviewed => "reviewed",
            Self::Confirmed => "confirmed",
            Self::Dismissed => "dismissed",
        }
    }

    pub fn from_key(k: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|s| s.key() == k)
    }

    pub fn name(self, l: Lang) -> &'static str {
        match self {
            Self::Pending => l.t("Pendiente", "Pending"),
            Self::Reviewed => l.t("Revisado", "Reviewed"),
            Self::Confirmed => l.t("Confirmado", "Confirmed"),
            Self::Dismissed => l.t("Descartado", "Dismissed"),
        }
    }

    pub fn is_pending(&self) -> bool {
        *self == Self::Pending
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FindingKind {
    Cycle,
    PassThrough,
    Broker,
    NodeOutlier,
    EdgeOutlier,
    Articulation,
    Bridge,
    MinCut,
}

impl FindingKind {
    pub fn key(self) -> &'static str {
        match self {
            Self::Cycle => "cycle",
            Self::PassThrough => "pass_through",
            Self::Broker => "broker",
            Self::NodeOutlier => "node_outlier",
            Self::EdgeOutlier => "edge_outlier",
            Self::Articulation => "articulation",
            Self::Bridge => "bridge",
            Self::MinCut => "min_cut",
        }
    }
}

/// Resultados anteriores a la última edición de los datos.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Stale {
    /// Métricas de nodos o aristas.
    pub metrics: BTreeSet<String>,
    pub findings: Vec<FindingKind>,
    /// Curvas de percolación.
    pub curves: bool,
    /// Enlaces probables.
    pub links: bool,
    /// Posibles duplicados.
    pub duplicates: bool,
}

impl Stale {
    pub fn is_empty(&self) -> bool {
        *self == Self::default()
    }
}

/// Resultado de auditoría localizable en el lienzo.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Finding {
    pub kind: FindingKind,
    /// Severidad comparable dentro del mismo tipo.
    pub score: f64,
    /// Magnitudes relevantes, con claves neutras respecto al idioma.
    pub details: Vec<(String, f64)>,
    pub nodes: Vec<u32>,
    pub edges: Vec<u32>,
    #[serde(default)]
    pub pinned: bool,
    #[serde(default, skip_serializing_if = "ReviewStatus::is_pending")]
    pub status: ReviewStatus,
    /// Nota escrita durante la revisión.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub note: String,
}

impl Finding {
    /// Si alguien ha trabajado ya sobre él.
    pub fn is_reviewed(&self) -> bool {
        !self.status.is_pending() || !self.note.is_empty()
    }
}

/// Enlace que no está en los datos y podría existir. No es un hecho: mientras
/// no se acepta, no cuenta en ningún cálculo.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Suggestion {
    pub source: u32,
    pub target: u32,
    pub score: f64,
    /// Medida que lo propone.
    pub metric: String,
    /// Vecinos comunes que lo explican.
    pub common: Vec<u32>,
}

/// Dos nodos que podrían ser la misma entidad.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Duplicate {
    pub a: u32,
    pub b: u32,
    pub score: f64,
    /// Parecido del nombre en `[0, 1]`.
    pub name: f64,
    /// Parte de los vecinos de ambos que comparten.
    pub neighbors: f64,
    pub common: usize,
}

/// Propuestas pendientes de decidir y las ya rechazadas, para no repetirlas.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Relations {
    pub links: Vec<Suggestion>,
    /// Pares descartados, con el índice menor delante.
    pub discarded: Vec<(u32, u32)>,
    pub duplicates: Vec<Duplicate>,
    /// Pares que se ha dicho que son entidades distintas.
    pub distinct: Vec<(u32, u32)>,
}

impl Relations {
    pub fn is_empty(&self) -> bool {
        *self == Self::default()
    }

    /// Traslada los índices a otra numeración y olvida lo que ya no existe.
    pub fn follow(&mut self, forward: &[u32]) {
        let to = |u: u32| forward.get(u as usize).copied().filter(|&v| v != u32::MAX);
        let pair = |&(a, b): &(u32, u32)| {
            let (a, b) = (to(a)?, to(b)?);
            Some((a.min(b), a.max(b)))
        };
        self.links.retain_mut(|x| {
            let (Some(a), Some(b)) = (to(x.source), to(x.target)) else {
                return false;
            };
            (x.source, x.target) = (a, b);
            x.common = x.common.iter().filter_map(|&u| to(u)).collect();
            true
        });
        self.duplicates.retain_mut(|x| {
            let Some((a, b)) = pair(&(x.a, x.b)) else {
                return false;
            };
            (x.a, x.b) = (a, b);
            true
        });
        for v in [&mut self.discarded, &mut self.distinct] {
            *v = v.iter().filter_map(pair).collect();
        }
    }
}
