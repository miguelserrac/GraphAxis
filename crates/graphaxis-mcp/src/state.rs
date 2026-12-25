//! Estado del grafo compartido entre la interfaz y el servidor MCP.

use crate::{
    history::History,
    jobs::Job,
    supply::{FlowSummary, Scenario},
};
use crossbeam_channel::Sender;
use graphaxis_algo::{
    community::{CommunityInfo, Method},
    resilience::{Curve, Impact},
    similarity::Evaluation,
};
use graphaxis_core::{
    compare::{self, Comparison},
    detect::{GeoColumns, Roles},
    filter,
    io::Mapping,
    project::Source,
    view::{
        metric, CameraBookmark, FilterState, Finding, Lang, LayoutKind, Palette, Relations, Stale,
        VisualStyle,
    },
    BitSet, Graph, Masks,
};
use graphaxis_layout::{ForceParams, PositionFrames, Timeline};
use parking_lot::RwLock;
use std::{collections::HashMap, path::PathBuf, sync::Arc};

pub type Shared = Arc<RwLock<SharedGraphState>>;

/// Orden para la interfaz tras modificar el estado compartido.
#[derive(Clone, Debug)]
pub enum VisualCommand {
    /// El grafo se ha sustituido: hay que recrear layout y escena.
    GraphReplaced,
    /// Cambiaron estilo, filtros, máscaras, foco o métricas.
    Refresh,
    /// Encuadra los nodos indicados con animación.
    FlyTo(Vec<u32>),
    /// Encuadra todo el grafo visible.
    FitAll,
    /// Aplica el layout activo del estado.
    ApplyLayout,
    /// Aviso discreto sobre el lienzo y si lo que cuenta se puede deshacer.
    Notice(String, bool),
    /// El proyecto se ha guardado en este archivo.
    Saved(PathBuf),
    /// Exporta lo que se ve a un SVG y contesta al terminar.
    ExportSvg(PathBuf, Sender<Result<(), String>>),
}

/// Entrada de la pestaña «Registro MCP».
#[derive(Clone, Debug)]
pub struct LogEntry {
    /// Segundos epoch.
    pub at: i64,
    pub tool: String,
    pub summary: String,
    pub ok: bool,
    pub millis: u64,
    /// Modificó lo que se ve en pantalla.
    pub visual: bool,
}

/// Fiabilidad de una métrica calculada.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct MetricNote {
    pub exact: bool,
    pub pivots: usize,
    /// Falso si el método iterativo agotó sus iteraciones.
    pub converged: bool,
}

impl Default for MetricNote {
    fn default() -> Self {
        Self {
            exact: true,
            pivots: 0,
            converged: true,
        }
    }
}

#[derive(Clone, Debug)]
pub struct CommunitySummary {
    pub method: Method,
    pub resolution: f64,
    pub modularity: f64,
    pub info: Vec<CommunityInfo>,
}

/// Subgrafo resaltado; el resto se atenúa.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Focus {
    pub nodes: Vec<u32>,
    pub edges: Vec<u32>,
}

impl Focus {
    pub fn is_empty(&self) -> bool {
        self.nodes.is_empty() && self.edges.is_empty()
    }
}

/// Comparación activa con otro grafo, que hace de referencia.
#[derive(Clone)]
pub struct Compared {
    pub name: String,
    pub other: Arc<Graph>,
    pub result: Arc<Comparison>,
}

const MAX_LOG: usize = 500;

pub struct SharedGraphState {
    pub graph: Option<Graph>,
    /// Cambia al sustituir el grafo; invalida trabajos en curso.
    pub graph_revision: u64,
    /// Cambia con cualquier modificación visible.
    pub version: u64,
    pub name: String,
    pub source: Source,
    pub mapping: Mapping,
    pub seed: u64,
    pub lang: Lang,
    pub masks: Masks,
    pub filters: FilterState,
    pub style: VisualStyle,
    pub layout: LayoutKind,
    pub force: ForceParams,
    pub selection: Vec<u32>,
    pub selected_edge: Option<u32>,
    pub focus: Focus,
    pub isolated: Option<Arc<Vec<u32>>>,
    /// Columnas geográficas elegidas; las que falten se detectan.
    pub geo: GeoColumns,
    /// El lienzo muestra el mapa en lugar del grafo.
    pub map_mode: bool,
    /// Origen y destino para caminos y flujo.
    pub terminals: (Vec<u32>, Vec<u32>),
    /// Papel de las columnas en caminos y flujo; las que falten se detectan.
    pub roles: Roles,
    pub flow: Option<FlowSummary>,
    pub scenario: Option<Scenario>,
    pub timeline: Option<Timeline>,
    pub findings: Vec<Finding>,
    pub communities: Option<CommunitySummary>,
    pub impact: Option<Impact>,
    pub curves: Vec<Curve>,
    pub notes: HashMap<String, MetricNote>,
    pub relations: Relations,
    /// Qué medidas recuperan aristas ocultas, según la última evaluación.
    pub evaluation: Option<Evaluation>,
    pub compare: Option<Compared>,
    pub frames: Option<Arc<PositionFrames>>,
    pub log: Vec<LogEntry>,
    pub dirty: bool,
    /// Encuadres guardados con nombre.
    pub bookmarks: Vec<CameraBookmark>,
    /// Preferencia del usuario: guardar los datos dentro del proyecto.
    pub embed_data: bool,
    /// Archivo del proyecto abierto, si ya se guardó alguna vez.
    pub path: Option<PathBuf>,
    /// Cambia solo al abrir o crear otro proyecto, no al editarlo.
    pub load_revision: u64,
    /// Nodos que la física no desplaza.
    pub pinned: BitSet,
    /// Resultados calculados antes de la última edición de los datos.
    pub stale: Stale,
    pub history: History,
    /// Posiciones tras una edición, hasta que la interfaz las recoge.
    pub pending: Option<Arc<Vec<[f32; 2]>>>,
    /// Nodos recolocados pendientes de enviar al motor de layout.
    pub moves: Vec<(u32, [f32; 2])>,
    /// Último trabajo de cada tipo, para repetirlo con los mismos parámetros.
    pub last_jobs: HashMap<&'static str, Job>,
    pub(crate) analysis_epoch: u64,
    pub(crate) epochs: u64,
}

impl Default for SharedGraphState {
    fn default() -> Self {
        Self {
            graph: None,
            graph_revision: 0,
            version: 0,
            name: String::new(),
            source: Source::Embedded,
            mapping: Mapping::default(),
            seed: 42,
            lang: Lang::Es,
            masks: Masks::default(),
            filters: FilterState::default(),
            style: VisualStyle {
                palette: Palette::Mono,
                ..Default::default()
            },
            layout: LayoutKind::ForceAtlas2,
            force: ForceParams::default(),
            selection: Vec::new(),
            selected_edge: None,
            focus: Focus::default(),
            isolated: None,
            geo: GeoColumns::default(),
            map_mode: false,
            terminals: (Vec::new(), Vec::new()),
            roles: Roles::default(),
            flow: None,
            scenario: None,
            timeline: None,
            findings: Vec::new(),
            communities: None,
            impact: None,
            curves: Vec::new(),
            notes: HashMap::new(),
            relations: Relations::default(),
            evaluation: None,
            compare: None,
            frames: None,
            log: Vec::new(),
            dirty: false,
            embed_data: true,
            bookmarks: Vec::new(),
            path: None,
            load_revision: 0,
            pinned: BitSet::default(),
            stale: Stale::default(),
            history: History::default(),
            pending: None,
            moves: Vec::new(),
            last_jobs: HashMap::new(),
            analysis_epoch: 0,
            epochs: 0,
        }
    }
}

impl SharedGraphState {
    pub fn new_shared() -> Shared {
        Arc::new(RwLock::new(Self::default()))
    }

    /// Marca el contenido como modificado y fuerza el redibujado.
    pub fn touch(&mut self) {
        self.version += 1;
        self.dirty = true;
    }

    /// Sustituye el grafo y reinicia todo el estado derivado.
    pub fn load(&mut self, graph: Graph, source: Source, mapping: Mapping) {
        self.name = graph.name.clone();
        self.masks = Masks::all(graph.node_count(), graph.edge_count());
        self.timeline = graph.timestamps().and_then(Timeline::new);
        self.style.color_by = graph.category_col.clone();
        self.style.size_by = Some(metric::DEGREE.into());
        // Con muchas aristas, la opacidad inicial baja para que se vea la densidad.
        self.style.edge_opacity =
            (0.45 * (3000.0 / graph.edge_count().max(1) as f32).sqrt()).clamp(0.05, 0.45);
        // La física ajustada para otro grafo no sirve para este.
        self.force = ForceParams {
            kind: self.force.kind,
            ..Default::default()
        };
        if graph.node_count() < 100 {
            // Con los valores generales, los nodos de un grafo pequeño se pisan.
            self.force.prevent_overlap = true;
            self.force.scaling = 200.0;
        }
        self.source = source;
        self.mapping = mapping;
        self.filters = FilterState::default();
        self.selection.clear();
        self.selected_edge = None;
        self.focus = Focus::default();
        self.isolated = None;
        self.geo = GeoColumns::default();
        self.map_mode = false;
        self.terminals = (Vec::new(), Vec::new());
        self.roles = Roles::default();
        self.flow = None;
        self.scenario = None;
        self.findings.clear();
        self.communities = None;
        self.impact = None;
        self.curves.clear();
        self.notes.clear();
        self.relations = Relations::default();
        self.evaluation = None;
        self.compare = None;
        self.frames = None;
        self.history.clear();
        self.stale = Stale::default();
        self.last_jobs.clear();
        self.pending = None;
        self.moves.clear();
        self.bookmarks.clear();
        self.path = None;
        self.pinned = BitSet::new(graph.node_count());
        self.analysis_changed();
        let degrees = graphaxis_algo::centrality::degrees(&self.masks.view(&graph.topo));
        self.graph = Some(graph);
        if let Some(g) = &mut self.graph {
            // El grado se calcula siempre: es el tamaño por defecto.
            if g.nodes.data(metric::DEGREE).is_none() {
                g.nodes.set_metric_int(metric::DEGREE, degrees.total);
            }
        }
        self.graph_revision += 1;
        self.load_revision += 1;
        self.touch();
        self.dirty = false;
    }

    /// Abre un grafo creado en la aplicación, sin archivo de origen.
    pub fn create(&mut self, graph: Graph) {
        let n = graph.node_count();
        self.load(graph, Source::Embedded, Mapping::default());
        self.force.prevent_overlap = true;
        self.force.scaling = if n > 300 { 40.0 } else { 200.0 };
    }

    /// Reevalúa los filtros sobre las máscaras.
    pub fn apply_filters(&mut self) {
        if let Some(g) = &self.graph {
            filter::apply(g, &self.filters, &mut self.masks);
        }
        self.touch();
    }

    pub fn apply_timeline(&mut self) {
        if let Some(t) = &mut self.timeline {
            t.apply(&mut self.masks.time_edges);
        }
        self.version += 1;
    }

    pub fn set_isolated(&mut self, nodes: Option<Arc<Vec<u32>>>) {
        match &nodes {
            Some(n) => {
                self.masks.isolated_nodes =
                    BitSet::from_indices(self.masks.filter_nodes.len(), n.iter().copied());
            }
            None => self.masks.isolated_nodes.fill(),
        }
        self.isolated = nodes;
        self.touch();
    }

    pub fn set_dropped(&mut self, nodes: &[u32], edges: &[u32]) {
        let old = self.masks.dropped_nodes.clone();
        self.masks.dropped_nodes =
            BitSet::from_indices(self.masks.filter_nodes.len(), nodes.iter().copied());
        self.masks.dropped_edges =
            BitSet::from_indices(self.masks.filter_edges.len(), edges.iter().copied());
        if self.masks.dropped_nodes != old {
            self.scenario = None;
        }
        if nodes.is_empty() && edges.is_empty() {
            self.impact = None;
        }
        self.touch();
    }

    /// Compara con `other`; el resultado se mantiene al día al editar.
    pub fn set_compare(&mut self, name: String, other: Arc<Graph>) {
        if let Some(g) = &self.graph {
            self.compare = Some(Compared {
                name,
                result: Arc::new(compare::compare(g, &other)),
                other,
            });
            self.version += 1;
        }
    }

    pub fn clear_compare(&mut self) {
        self.compare = None;
        self.version += 1;
    }

    /// Columnas geográficas en uso: las elegidas y, si faltan, las detectadas.
    pub fn geo_columns(&self) -> GeoColumns {
        let g = self.graph.as_ref();
        g.map_or_else(Default::default, |g| self.geo.or_detected(&g.nodes))
    }

    pub fn has_drops(&self) -> bool {
        self.masks.dropped_nodes.any() || self.masks.dropped_edges.any()
    }

    /// Limpia resaltados, aislamiento y caídas.
    pub fn reset_view(&mut self) {
        self.focus = Focus::default();
        self.selection.clear();
        self.selected_edge = None;
        self.set_isolated(None);
        self.set_dropped(&[], &[]);
    }

    /// Etiquetas de comunidad calculadas, si existen.
    pub fn community_labels(&self) -> Option<Vec<i64>> {
        match &**self.graph.as_ref()?.nodes.data(metric::COMMUNITY)? {
            graphaxis_core::ColumnData::Int64(v) => Some(v.clone()),
            _ => None,
        }
    }

    /// Sustituye los hallazgos de los tipos indicados conservando los fijados.
    pub fn replace_findings(
        &mut self,
        kinds: &[graphaxis_core::view::FindingKind],
        new: Vec<Finding>,
    ) {
        self.findings
            .retain(|f| f.pinned || !kinds.contains(&f.kind));
        for f in new {
            let known = self
                .findings
                .iter()
                .any(|x| x.kind == f.kind && x.nodes == f.nodes && x.edges == f.edges);
            if !known {
                self.findings.push(f);
            }
        }
    }

    pub fn push_log(&mut self, e: LogEntry) {
        if self.log.len() >= MAX_LOG {
            self.log.drain(..MAX_LOG / 5);
        }
        self.log.push(e);
    }
}

/// Segundos epoch actuales.
pub fn now() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_secs() as i64)
}
