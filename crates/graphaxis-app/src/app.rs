//! Estado de la aplicación, tareas en segundo plano y bucle de fotogramas.

use crate::{
    build::CombineDraft,
    compare::Ghosts,
    dialogs::{Dialog, ImportDraft},
    edit::{Autosave, Recalc, Role},
    export::Format,
    interact::{Editing, Tool},
    names,
    palette::PaletteState,
    panels::{drawer::TableState, left::LeftTab, status::thousands},
    scene::{self, Coloring, Legend},
    settings::Settings,
    theme::{Accent, Tokens},
};
use egui::{Context, Key, KeyboardShortcut, Modifiers, ViewportCommand};
use graphaxis_algo::{
    anomaly::{BrokerParams, CycleParams, PassThroughParams},
    centrality::DEFAULT_PIVOTS,
    community::Method,
    paths::{ego_network, Direction, Path as GraphPath},
    report::fmt_num,
    resilience::CurveParams,
    AlgoError, Task,
};
use graphaxis_core::{
    demos::Demo,
    edit::On,
    io::{self, Imported, Mapping, RawTable},
    project::{load_source, Loaded, Project, Source},
    sheet::Field,
    view::{metric, AttrFilter, CameraBookmark, Finding, FindingKind, Lang, LayoutKind, Palette},
    BitSet, ColumnData, Graph, Value,
};
use graphaxis_layout::{
    force::{initial_positions, ForceKind},
    structural, LayoutEngine,
};
use graphaxis_mcp::{
    jobs::{self, Structure},
    recovery, Hub, Job, JobInput, JobOutput, McpConfig, McpServer, Shared, SharedGraphState,
    VisualCommand,
};
use graphaxis_render::{camera, Camera, GraphRenderer, Scene, SpatialGrid};
use std::{
    collections::HashMap,
    path::{Path, PathBuf},
    sync::Arc,
    time::{Duration, Instant},
};

/// Orden ejecutable desde menús, atajos o la paleta.
#[derive(Clone, Debug)]
pub enum Cmd {
    New,
    Import,
    /// Combina otro archivo con el grafo actual.
    Combine,
    Compare,
    CloseCompare,
    Open,
    OpenPath(PathBuf),
    Save,
    SaveAs,
    Export,
    ExportAs(Format),
    Demo(Demo),
    /// Número de pasos.
    Undo(usize),
    Redo(usize),
    Fit,
    TogglePhysics,
    Escape,
    ResetView,
    ToggleTheme,
    SetLang(Lang),
    Settings,
    Mcp,
    Palette,
    Layout(LayoutKind),
    Run(Job),
    /// Aísla la red de vecinos de la selección a la distancia indicada.
    Ego(u32),
    ShowAll,
    Simulate,
    RestoreDrops,
    Bookmark,
    ToggleInspector,
    ToggleDrawer,
    /// Selecciona un nodo y vuela hasta él.
    Go(u32),
    SetSource,
    SetTarget,
    // Edición del grafo.
    Tool(Tool),
    Quick,
    Generate,
    /// Crea un proyecto con la selección.
    Extract,
    Edit,
    Delete,
    Duplicate,
    Copy,
    /// Pega en un punto del lienzo.
    Paste([f32; 2]),
    SelectAll,
    NodeAt([f32; 2]),
    NewEdge,
    /// Pide el nodo con el que conectar o fusionar.
    Connect(u32),
    MergeWith(u32),
    Merge(u32, Vec<u32>),
    Reverse,
    Directed(bool),
    TogglePin,
    DropEdge(u32),
    AddRow,
    Set(On, Vec<u32>, Field, Value),
    PasteCells(On, Vec<u32>, Vec<Field>, String),
    /// Crea una columna o edita la indicada.
    Column(On, Option<String>),
    RemoveColumn(On, String),
    Role(Role, Option<String>),
    /// Repite los análisis desactualizados o los retira.
    Recalculate,
    DropStale,
    Recoveries,
    Recover(recovery::Copy),
}

/// Para qué se lee un archivo de datos.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Dest {
    /// Sustituye al proyecto actual.
    Project,
    /// Se añade al actual.
    Combine,
    /// Sirve de referencia para compararlo con el actual.
    Compare,
}

/// Qué hacer con el archivo elegido en un diálogo del sistema.
pub enum Pick {
    Import,
    Combine,
    Compare,
    NodeTable,
    Open,
    SaveAs,
    Export(Format),
}

pub enum Event {
    Picked(Pick, PathBuf),
    /// Tablas leídas, a falta de asignar columnas.
    Tables(Box<ImportDraft>),
    NodeTable(PathBuf, RawTable),
    GraphReady(Box<Graph>, Source, Mapping),
    ProjectReady(Box<Loaded>, PathBuf),
    /// Grafo para combinar o comparar con el actual y su nombre.
    OtherReady(Box<Graph>, String, Dest),
    Recovered(Box<Loaded>, recovery::Copy),
    Autosaved(Option<graphaxis_core::Error>),
    Saved(PathBuf, u64),
    Exported(PathBuf),
    LayoutReady(u64, Vec<[f32; 2]>),
    Job(&'static str, Job, Result<Box<JobOutput>, AlgoError>),
    /// Operación fallida; la clave libera el trabajo asociado.
    Failed(&'static str, String),
}

pub struct Running {
    pub key: &'static str,
    pub task: Arc<Task>,
    pub start: Instant,
}

pub struct Notice {
    pub text: String,
    pub at: Instant,
    pub mcp: bool,
    /// Ofrece deshacer el cambio del que informa.
    pub undo: bool,
    pub error: bool,
}

/// Acción aplazada hasta resolver los cambios sin guardar.
#[derive(Clone, Debug)]
pub enum Pending {
    Cmd(Cmd),
    Quit,
}

/// Parámetros editables de los algoritmos.
pub struct Forms {
    pub damping: f64,
    pub pivots: usize,
    /// Atenuación de Katz; 0 la elige sola.
    pub katz: f64,
    pub method: Method,
    pub resolution: f64,
    pub weighted: bool,
    pub k: usize,
    pub cycles: CycleParams,
    pub pass: PassThroughParams,
    pub brokers: BrokerParams,
    pub z: f64,
    pub curve: CurveParams,
    pub radial_metric: String,
    pub bookmark: String,
}

impl Forms {
    pub fn alpha(&self) -> Option<f64> {
        (self.katz > 0.0).then_some(self.katz)
    }
}

impl Default for Forms {
    fn default() -> Self {
        Self {
            damping: 0.85,
            pivots: DEFAULT_PIVOTS,
            katz: 0.0,
            method: Method::Leiden,
            resolution: 1.0,
            weighted: false,
            k: 1,
            cycles: CycleParams::default(),
            pass: PassThroughParams::default(),
            brokers: BrokerParams::default(),
            z: 3.5,
            curve: CurveParams::default(),
            radial_metric: metric::DEGREE.into(),
            bookmark: String::new(),
        }
    }
}

/// Revisión, columnas, paleta con su tema y escala de los que depende el mapeo.
type MapKey = (
    u64,
    usize,
    Option<String>,
    Option<String>,
    (Palette, bool),
    u32,
    // Comparación activa y el idioma de su leyenda.
    (usize, Lang),
);

/// Mapeo visual derivado de columnas; se recalcula solo si cambian.
struct Mapped {
    key: MapKey,
    coloring: Coloring,
}

/// Nodos y aristas caídos y extremos del flujo del último impacto pedido.
type ImpactKey = (Vec<u32>, Vec<u32>, (Option<u32>, Option<u32>));

pub struct App {
    pub ctx: Context,
    pub shared: Shared,
    pub hub: Hub,
    commands: crossbeam_channel::Receiver<VisualCommand>,
    pub settings: Settings,
    saved_settings: Settings,
    pub mcp: McpConfig,
    pub server: Option<McpServer>,
    pub server_error: Option<String>,

    pub engine: Option<LayoutEngine>,
    revision: u64,
    load_revision: u64,
    pub positions: Arc<Vec<[f32; 2]>>,
    spare: Arc<Vec<[f32; 2]>>,
    pub position_version: u64,
    seen_frame: usize,
    pub scene: Arc<Scene>,
    scene_key: (u64, bool, [u8; 3]),
    mapped: Option<Mapped>,
    pub radii: Arc<Vec<f32>>,
    pub ranking: Vec<u32>,
    pub bends: Vec<i8>,
    pub ghosts: Ghosts,
    pub camera: Camera,
    /// La cámara sigue al layout hasta que el usuario la mueve.
    pub auto_fit: bool,
    pub canvas: [f32; 2],
    pub grid: SpatialGrid,
    grid_version: (u64, u64),
    pub hover: Option<u32>,
    active: (BitSet, BitSet),
    community_ptr: usize,
    impact_key: ImpactKey,

    events: crossbeam_channel::Receiver<Event>,
    pub tx: crossbeam_channel::Sender<Event>,
    pub running: Vec<Running>,
    /// Duración del último cálculo correcto de cada algoritmo.
    pub done: HashMap<&'static str, f64>,
    pub paths: Vec<GraphPath>,
    pub flow: Option<(f64, usize)>,
    pub notices: Vec<Notice>,
    pub forms: Forms,
    pub editing: Editing,
    /// Órdenes aplazadas al final del fotograma.
    pub queue: Vec<Cmd>,
    /// Cursor sobre el lienzo, en coordenadas del grafo.
    pub pointer: Option<[f32; 2]>,
    pub paste_at: Option<[f32; 2]>,
    pub recalc: Recalc,
    /// Revisión cuyo SHA-256 ya se está calculando.
    pub hashing: u64,
    pub autosave: Autosave,
    /// Valores usados en columnas de texto con pocos distintos.
    pub options: HashMap<usize, Arc<Vec<String>>>,

    pub dialog: Option<Dialog>,
    pub palette: PaletteState,
    pub left_tab: LeftTab,
    pub table: TableState,
    pub new_filter: Option<AttrFilter>,
    /// Hay un gesto de edición en curso ya guardado en el historial.
    gesture: bool,
    pub frame_ms: f32,
    pub memory: (Instant, usize),
    pub gpu: egui_wgpu::RenderState,
    pub backend: String,
    /// Ya se ha comprobado que la ventana inicial cabe en la pantalla.
    placed: bool,
    /// Último título enviado a la ventana; enviarlo obliga a repintar.
    window_title: String,
    pub icon: egui::TextureHandle,
    quitting: bool,
}

/// Duración visible de un aviso.
const NOTICE: Duration = Duration::from_secs(6);

impl App {
    pub fn new(cc: &eframe::CreationContext<'_>, open: Option<PathBuf>) -> Result<Self, String> {
        let ctx = cc.egui_ctx.clone();
        let settings = Settings::load();
        crate::theme::install(&ctx, settings.accent);
        let gpu = cc
            .wgpu_render_state
            .clone()
            .ok_or("No hay un adaptador gráfico compatible / No compatible graphics adapter")?;
        gpu.renderer
            .write()
            .callback_resources
            .insert(GraphRenderer::new(&gpu.device, gpu.target_format));
        let info = gpu.adapter.get_info();
        let backend = match info.backend {
            wgpu::Backend::Dx12 => "DX12",
            wgpu::Backend::Vulkan => "Vulkan",
            wgpu::Backend::Metal => "Metal",
            wgpu::Backend::Gl => "OpenGL",
            _ => "wgpu",
        };
        let (tx, events) = crossbeam_channel::unbounded();
        let (vtx, commands) = crossbeam_channel::unbounded();
        let shared = SharedGraphState::new_shared();
        {
            let mut s = shared.write();
            s.lang = settings.lang;
            s.embed_data = settings.embed_data;
            s.seed = settings.seed;
        }
        let repaint = ctx.clone();
        let hub = Hub {
            state: shared.clone(),
            commands: vtx,
            repaint: Arc::new(move || repaint.request_repaint()),
            allow_write: false,
        };
        let png = include_bytes!("../../../assets/icon.png");
        let icon = crate::load_png(png).unwrap_or_default();
        let size = [icon.width as usize, icon.height as usize];
        let image = if icon.rgba.is_empty() {
            egui::ColorImage::filled([1, 1], egui::Color32::TRANSPARENT)
        } else {
            // Dentro de la aplicación el icono es neutro; el verde queda para la
            // ventana, el instalador y la documentación.
            let gray: Vec<u8> = icon
                .rgba
                .as_chunks::<4>()
                .0
                .iter()
                .flat_map(|&[r, g, b, a]| {
                    let y = (u32::from(r) * 54 + u32::from(g) * 183 + u32::from(b) * 19) >> 8;
                    let y = y.min(255) as u8;
                    [y, y, y, a]
                })
                .collect();
            egui::ColorImage::from_rgba_unmultiplied(size, &gray)
        };
        let icon = ctx.load_texture("icon", image, egui::TextureOptions::LINEAR);
        let mut app = Self {
            shared,
            hub,
            commands,
            saved_settings: settings.clone(),
            settings,
            mcp: McpConfig::load(),
            server: None,
            server_error: None,
            engine: None,
            revision: 0,
            load_revision: 0,
            positions: Arc::default(),
            spare: Arc::default(),
            position_version: 0,
            seen_frame: usize::MAX,
            scene: Arc::default(),
            scene_key: (u64::MAX, true, [0; 3]),
            mapped: None,
            radii: Arc::default(),
            ranking: Vec::new(),
            bends: Vec::new(),
            ghosts: Ghosts::default(),
            camera: Camera::default(),
            auto_fit: true,
            canvas: [800.0, 600.0],
            grid: SpatialGrid::default(),
            grid_version: (u64::MAX, u64::MAX),
            hover: None,
            active: Default::default(),
            community_ptr: 0,
            impact_key: Default::default(),
            events,
            tx,
            running: Vec::new(),
            done: HashMap::new(),
            paths: Vec::new(),
            flow: None,
            notices: Vec::new(),
            forms: Forms::default(),
            editing: Editing::default(),
            queue: Vec::new(),
            pointer: None,
            paste_at: None,
            recalc: Recalc::default(),
            hashing: u64::MAX,
            autosave: Autosave::new(),
            options: HashMap::new(),
            dialog: None,
            palette: PaletteState::default(),
            left_tab: LeftTab::Data,
            table: TableState::default(),
            new_filter: None,
            gesture: false,
            frame_ms: 16.7,
            memory: (Instant::now(), 0),
            gpu,
            backend: backend.into(),
            window_title: String::new(),
            placed: false,
            icon,
            quitting: false,
            ctx,
        };
        app.apply_theme();
        app.ctx.set_zoom_factor(app.settings.scale);
        app.restart_server();
        // Solo se ofrecen al arrancar las copias de cierres inesperados.
        let copies = recovery::list();
        if copies.iter().any(|c| !c.info.discarded) {
            app.dialog = Some(Dialog::Recover(copies));
        }
        if let Some(p) = open {
            app.open_path(&p, Dest::Project);
        }
        Ok(app)
    }

    pub fn apply_theme(&self) {
        self.ctx.set_theme(if self.settings.dark {
            egui::Theme::Dark
        } else {
            egui::Theme::Light
        });
    }

    /// Acento vigente del lienzo, igual al de los controles.
    pub fn accent(&self) -> [u8; 3] {
        let a = Tokens::current(&self.ctx, self.settings.dark).accent;
        [a.r(), a.g(), a.b()]
    }

    pub fn set_accent(&mut self, a: Accent) {
        if a != self.settings.accent {
            self.settings.accent = a;
            crate::theme::set_accent(&self.ctx, a);
        }
    }

    /// Aplica la configuración MCP actual, deteniendo antes el servidor previo.
    pub fn restart_server(&mut self) {
        self.server = None;
        self.server_error = None;
        if self.mcp.enabled {
            match McpServer::start(&self.mcp, self.hub.clone()) {
                Ok(s) => self.server = Some(s),
                Err(e) => self.server_error = Some(e),
            }
        }
    }

    pub fn lang(&self) -> Lang {
        self.settings.lang
    }

    pub fn t<'a>(&self, es: &'a str, en: &'a str) -> &'a str {
        self.settings.lang.t(es, en)
    }

    pub fn notify(&mut self, text: impl Into<String>) {
        self.push_notice(text.into(), false, false);
    }

    /// Aviso de un cambio en los datos, con botón para deshacerlo.
    pub fn notify_undo(&mut self, text: impl Into<String>) {
        self.push_notice(text.into(), false, false);
        if let Some(n) = self.notices.last_mut() {
            n.undo = true;
        }
    }

    pub fn error(&mut self, text: impl Into<String>) {
        self.push_notice(text.into(), false, true);
    }

    fn push_notice(&mut self, text: String, mcp: bool, error: bool) {
        self.notices.retain(|n| n.text != text);
        self.notices.push(Notice {
            text,
            at: Instant::now(),
            mcp,
            undo: false,
            error,
        });
        if self.notices.len() > 3 {
            self.notices.remove(0);
        }
    }

    /// Guarda un punto de deshacer una sola vez por gesto del ratón.
    pub fn gesture(&mut self, s: &mut SharedGraphState, es: &str, en: &str) {
        if !self.gesture {
            s.checkpoint(es, en);
            self.gesture = true;
        }
    }

    // --- Trabajo en segundo plano -----------------------------------------

    /// Ejecuta `f` en otro hilo y entrega su evento a la interfaz.
    pub fn spawn(&self, key: &'static str, f: impl FnOnce() -> Option<Event> + Send + 'static) {
        let (tx, ctx) = (self.tx.clone(), self.ctx.clone());
        std::thread::spawn(move || {
            let r = std::panic::catch_unwind(std::panic::AssertUnwindSafe(f));
            let e = r.unwrap_or_else(|_| {
                Some(Event::Failed(key, "Error interno / Internal error".into()))
            });
            if let Some(e) = e {
                // Si la ventana ya se cerró no queda nadie a quien informar.
                let _ = tx.send(e);
            }
            ctx.request_repaint();
        });
    }

    pub fn is_running(&self, key: &str) -> bool {
        self.running.iter().any(|r| r.key == key)
    }

    /// Lanza un algoritmo con progreso y cancelación.
    pub fn run(&mut self, s: &SharedGraphState, job: Job) {
        let key = job.key();
        if self.is_running(key) {
            return;
        }
        let Some(input) = JobInput::capture(s) else {
            self.error(self.t(
                "Abre o importa un grafo primero",
                "Open or import a graph first",
            ));
            return;
        };
        let task = Arc::new(Task::default());
        self.running.push(Running {
            key,
            task: task.clone(),
            start: Instant::now(),
        });
        self.spawn(key, move || {
            let r = jobs::execute(&job, &input, &task).map(Box::new);
            Some(Event::Job(key, job, r))
        });
    }

    fn finish_job(
        &mut self,
        s: &mut SharedGraphState,
        key: &'static str,
        job: Job,
        r: Result<Box<JobOutput>, AlgoError>,
    ) {
        self.running.retain(|r| r.key != key);
        let quiet = self.recalc.quiet.remove(key);
        let l = self.lang();
        let out = match r {
            Ok(o) => o,
            Err(AlgoError::Cancelled) => {
                self.recalc.queue.clear();
                self.notify(l.t("Cálculo cancelado", "Calculation cancelled"));
                return;
            }
            Err(e) => {
                self.error(e.text(l));
                return;
            }
        };
        if !jobs::apply(s, &job, &out) {
            return;
        }
        self.done.insert(key, out.millis);
        if out.notes.iter().any(|n| !n.1.converged) {
            self.error(format!(
                "{}: {}",
                names::job(&job, l),
                l.t(
                    "no ha convergido; los valores son orientativos",
                    "did not converge; values are indicative"
                )
            ));
        }
        // Un recálculo no cambia el aspecto ni la selección.
        if quiet {
            return;
        }
        let name = names::job(&job, l);
        let size_by = |s: &mut SharedGraphState, c: &str| {
            s.checkpoint("Tamaño por métrica", "Size by metric");
            s.style.size_by = Some(c.into());
            s.touch();
        };
        match &job {
            Job::Degree => size_by(s, metric::DEGREE),
            Job::PageRank { .. } => size_by(s, metric::PAGERANK),
            Job::Hits => size_by(s, metric::AUTHORITY),
            Job::Betweenness { .. } => size_by(s, metric::BETWEENNESS),
            Job::Harmonic { .. } => size_by(s, metric::HARMONIC),
            Job::KCore => size_by(s, metric::KCORE),
            Job::Clustering => size_by(s, metric::CLUSTERING),
            Job::Communities { .. } => {
                s.checkpoint("Color por comunidad", "Color by community");
                s.style.color_by = Some(metric::COMMUNITY.into());
                s.touch();
                if let Some(c) = &out.communities {
                    self.notify(format!(
                        "{} {} · Q = {:.3}",
                        c.info.len(),
                        l.t("comunidades", "communities"),
                        c.modularity
                    ));
                }
            }
            Job::Components => {
                let t = format!("{} {}", out.total, l.t("componentes", "components"));
                self.notify(t);
            }
            Job::Path { .. } => {
                self.paths = out.paths.unwrap_or_default();
                if self.paths.is_empty() {
                    self.notify(l.t(
                        "No existe ningún camino entre los nodos",
                        "There is no path between the nodes",
                    ));
                } else {
                    self.show_path(s, 0);
                }
            }
            Job::MaxFlow { source, sink } => {
                if let Some(f) = &out.flow {
                    self.flow = Some((f.value, f.min_cut.len()));
                    let edges: Vec<u32> = (0..f.edge_flow.len() as u32)
                        .filter(|&e| f.edge_flow[e as usize] != 0.0)
                        .collect();
                    if edges.is_empty() {
                        self.notify(l.t(
                            "Flujo máximo 0: el destino no es alcanzable",
                            "Maximum flow 0: the target is unreachable",
                        ));
                    } else {
                        self.focus(s, vec![*source, *sink], edges);
                        self.notify(format!("{name}: {}", fmt_num(f.value)));
                    }
                }
            }
            Job::Critical
            | Job::Cycles(_)
            | Job::PassThrough(_)
            | Job::Brokers(_)
            | Job::Outliers { .. } => {
                self.settings.inspector_open = true;
                let mut t = format!("{name}: {}", out.total);
                if out.truncated {
                    t.push_str(l.t(" (búsqueda limitada)", " (search limited)"));
                }
                self.notify(t);
            }
            Job::Percolation(_) => self.settings.inspector_open = true,
            Job::Eigenvector => size_by(s, metric::EIGENVECTOR),
            Job::Katz { .. } => size_by(s, metric::KATZ),
            Job::Topological | Job::CriticalPath | Job::Forest { .. } => {
                if let Some(x) = out.structure {
                    self.show_structure(s, name, x);
                }
            }
            Job::Impact => {}
        }
    }

    fn show_structure(&mut self, s: &mut SharedGraphState, name: &str, x: Structure) {
        let l = self.lang();
        match x {
            Structure::Sorted(order) => {
                s.checkpoint("Color por orden", "Color by order");
                s.style.color_by = Some(metric::TOPO_ORDER.into());
                s.touch();
                self.notify(format!("{name}: {}", names::nodes(order.len(), l)));
            }
            Structure::Critical(p) if p.edges.is_empty() => {
                self.notify(l.t("No hay ninguna ruta", "There is no path"));
            }
            Structure::Critical(p) => {
                self.notify(format!(
                    "{name}: {} · {}",
                    fmt_num(p.length),
                    names::nodes(p.nodes.len(), l)
                ));
                self.focus(s, p.nodes, p.edges);
            }
            Structure::Forest(f) => {
                let trees = if f.trees == 1 {
                    l.t("árbol", "tree")
                } else {
                    l.t("árboles", "trees")
                };
                self.notify(format!(
                    "{name}: {} · {} · {} {trees}",
                    fmt_num(f.total),
                    names::edges(f.edges.len(), l),
                    thousands(f.trees)
                ));
                if let (Some(g), false) = (&s.graph, f.edges.is_empty()) {
                    let ends = f.edges.iter().flat_map(|&e| {
                        let e = e as usize;
                        [g.topo.edge_sources[e], g.topo.edge_targets[e]]
                    });
                    let nodes = BitSet::from_indices(g.node_count(), ends);
                    self.focus(s, nodes.iter().collect(), f.edges);
                }
            }
            Structure::Blocked(c) => {
                self.settings.inspector_open = true;
                let (Some(g), Some(first)) = (&s.graph, c.first()) else {
                    return;
                };
                let mut path: Vec<&str> = first.nodes.iter().take(6).map(|&u| g.label(u)).collect();
                if first.nodes.len() > 6 {
                    path.push("…");
                }
                path.push(g.label(first.nodes[0]));
                self.error(format!(
                    "{name}: {} ({})",
                    if c.len() == 1 {
                        l.t("lo impide un ciclo", "blocked by one cycle").to_owned()
                    } else {
                        let (a, b) = (l.t("lo impiden", "blocked by"), l.t("ciclos", "cycles"));
                        format!("{a} {} {b}", thousands(c.len()))
                    },
                    path.join(" → ")
                ));
                self.focus(s, first.nodes.clone(), first.edges.clone());
            }
        }
    }

    // --- Vista -------------------------------------------------------------

    pub fn select(&mut self, s: &mut SharedGraphState, u: Option<u32>, add: bool) {
        s.selected_edge = None;
        match u {
            Some(u) if add => {
                if let Some(i) = s.selection.iter().position(|&x| x == u) {
                    s.selection.remove(i);
                } else {
                    s.selection.push(u);
                }
            }
            Some(u) => s.selection = vec![u],
            None if !add => s.selection.clear(),
            None => {}
        }
        // Elegir un nodo ajeno al subgrafo resaltado cierra el resaltado.
        if u.is_some_and(|u| !s.focus.is_empty() && !s.focus.nodes.contains(&u)) {
            s.focus = Default::default();
        }
        // Seleccionar no modifica el proyecto.
        s.version += 1;
        self.table.reveal = u;
    }

    pub fn fly(&mut self, s: &SharedGraphState, nodes: &[u32]) {
        self.auto_fit = false;
        let p = nodes
            .iter()
            .filter_map(|&u| self.positions.get(u as usize).copied());
        if let Some(b) = camera::bounds(p) {
            let max = if nodes.len() == 1 { 2.4 } else { 4.0 };
            self.frame_bounds(s, b, 0.86, max);
        }
    }

    pub fn fit(&mut self, s: &SharedGraphState) {
        let p = self
            .positions
            .iter()
            .enumerate()
            .filter(|(u, _)| s.masks.is_node_visible(*u as u32))
            .map(|(_, p)| *p);
        // Unos pocos nodos no deben llenar la pantalla.
        let max = if self.positions.len() < 8 { 2.0 } else { 4.0 };
        if let Some(b) = camera::bounds(p) {
            self.frame_bounds(s, b, 1.0, max);
        }
    }

    /// Maximiza la ventana si no cabe entera con su marco y la barra de tareas.
    /// Devuelve `false` mientras el sistema no informe del tamaño de la pantalla.
    fn place_window(&self) -> bool {
        let (screen, inner) = self
            .ctx
            .input(|i| (i.viewport().monitor_size, i.viewport().inner_rect));
        let (Some(screen), Some(inner)) = (screen, inner) else {
            return false;
        };
        if inner.width() > screen.x || inner.height() + 80.0 > screen.y {
            self.ctx.send_viewport_cmd(ViewportCommand::Maximized(true));
        }
        true
    }

    /// Encuadra un rectángulo dejando libre la franja de los controles flotantes.
    fn frame_bounds(
        &mut self,
        s: &SharedGraphState,
        (a, b): ([f32; 2], [f32; 2]),
        fill: f32,
        max: f32,
    ) {
        let bottom = if s.timeline.is_some() { 108.0 } else { 52.0 };
        let top = 44.0;
        let height = (self.canvas[1] - bottom - top).max(80.0);
        self.camera
            .frame(a, b, [self.canvas[0] * fill, height * fill], max);
        let (mut c, z) = self.camera.target();
        c[1] += (bottom - top) * 0.5 / z;
        self.camera.fly_to(c, z);
    }

    /// Resalta un subgrafo, atenúa el resto y lleva la cámara hasta él.
    pub fn focus(&mut self, s: &mut SharedGraphState, mut nodes: Vec<u32>, edges: Vec<u32>) {
        if let Some(g) = &s.graph {
            for &e in &edges {
                nodes.push(g.topo.edge_sources[e as usize]);
                nodes.push(g.topo.edge_targets[e as usize]);
            }
        }
        nodes.sort_unstable();
        nodes.dedup();
        s.checkpoint("Resaltar subgrafo", "Highlight subgraph");
        s.selection.clear();
        s.selected_edge = None;
        s.focus.nodes.clone_from(&nodes);
        s.focus.edges = edges;
        s.version += 1;
        self.fly(s, &nodes);
    }

    pub fn show_finding(&mut self, s: &mut SharedGraphState, i: usize) {
        if let Some(f) = s.findings.get(i).cloned() {
            self.focus(s, f.nodes, f.edges);
        }
    }

    pub fn show_path(&mut self, s: &mut SharedGraphState, i: usize) {
        if let Some(p) = self.paths.get(i).cloned() {
            self.focus(s, p.nodes, p.edges);
        }
    }

    pub fn isolate(&mut self, s: &mut SharedGraphState, nodes: Option<Vec<u32>>) {
        s.checkpoint("Aislar nodos", "Isolate nodes");
        s.set_isolated(nodes.clone().map(Arc::new));
        match nodes {
            Some(n) => self.fly(s, &n),
            None => self.fit(s),
        }
    }

    fn ego(&mut self, s: &mut SharedGraphState, depth: u32) {
        let Some(&u) = s.selection.first() else {
            self.error(self.t("Selecciona un nodo primero", "Select a node first"));
            return;
        };
        let Some(g) = &s.graph else { return };
        let mut m = s.masks.clone();
        m.isolated_nodes.fill();
        let e = ego_network(&m.view(&g.topo), u, depth, Direction::Both, usize::MAX);
        self.isolate(s, Some(e.nodes));
    }

    /// Añade o quita nodos de la simulación de caídas.
    pub fn toggle_drop(&mut self, s: &mut SharedGraphState, nodes: &[u32]) {
        if nodes.is_empty() {
            self.error(self.t("Selecciona al menos un nodo", "Select at least one node"));
            return;
        }
        s.checkpoint("Simular caída", "Simulate removal");
        let mut set = s.masks.dropped_nodes.clone();
        let all = nodes.iter().all(|&u| set.get(u));
        for &u in nodes {
            set.set(u, !all);
        }
        let (n, e): (Vec<u32>, Vec<u32>) =
            (set.iter().collect(), s.masks.dropped_edges.iter().collect());
        s.set_dropped(&n, &e);
        self.settings.inspector_open = true;
    }

    pub fn apply_layout(&mut self, s: &mut SharedGraphState, kind: LayoutKind) {
        s.layout = kind;
        s.dirty = true;
        let (Some(g), Some(engine)) = (&s.graph, &self.engine) else {
            return;
        };
        self.auto_fit = true;
        if kind.is_physics() {
            s.force.kind = if kind == LayoutKind::ForceAtlas2 {
                ForceKind::ForceAtlas2
            } else {
                ForceKind::FruchtermanReingold
            };
            engine.set_params(s.force);
            engine.set_running(true);
            return;
        }
        engine.set_running(false);
        let (g, masks, prev) = (g.clone(), s.masks.clone(), engine.frames.snapshot());
        let labels = s.community_labels();
        let center = s.selection.first().copied();
        let ring = self.forms.radial_metric.clone();
        let rev = s.graph_revision;
        self.spawn("layout", move || {
            // El layout abarca lo filtrado, con independencia de aislamientos y caídas.
            let v = graphaxis_core::GraphView::new(&g.topo, masks.filter_nodes, masks.filter_edges);
            let pos = match (kind, center) {
                (LayoutKind::Circular, _) => {
                    structural::circular_by_community(&v, labels.as_deref(), &prev)
                }
                (LayoutKind::Radial, Some(u)) => structural::radial_bfs(&v, u, &prev),
                (LayoutKind::Radial, None) => {
                    let x: Vec<f64> = match g.nodes.data(&ring) {
                        Some(c) => (0..v.n() as u32)
                            .map(|u| c.num(u).unwrap_or(f64::NAN))
                            .collect(),
                        None => (0..v.n() as u32)
                            .map(|u| f64::from(g.topo.degree(u)))
                            .collect(),
                    };
                    structural::radial_metric(&v, &x, &prev)
                }
                _ => structural::hierarchical(&v, &prev),
            };
            Some(Event::LayoutReady(rev, pos))
        });
    }

    /// Vuelve a repartir los nodos con la semilla activa.
    pub fn reseed(&mut self, s: &mut SharedGraphState) {
        let Some(engine) = &self.engine else { return };
        s.dirty = true;
        if s.layout.is_physics() {
            engine.move_to(
                initial_positions(engine.frames.len(), s.seed),
                Duration::from_millis(1),
            );
            engine.set_running(true);
            self.auto_fit = true;
        }
    }

    // --- Datos y proyectos ---------------------------------------------------

    pub fn load_graph(
        &mut self,
        s: &mut SharedGraphState,
        g: Graph,
        source: Source,
        mapping: Mapping,
    ) {
        s.seed = self.settings.seed;
        s.load(g, source, mapping);
        self.attach(s);
    }

    /// Conecta layout, cámara y escena con el grafo recién cargado.
    pub fn attach(&mut self, s: &mut SharedGraphState) {
        self.revision = s.graph_revision;
        self.load_revision = s.load_revision;
        s.pending = None;
        for r in &self.running {
            r.task.cancel();
        }
        self.done.clear();
        self.paths.clear();
        self.flow = None;
        self.hover = None;
        self.mapped = None;
        self.active = Default::default();
        self.community_ptr = 0;
        self.impact_key = Default::default();
        let tab = self.table.tab;
        self.table = TableState::default();
        self.table.tab = tab;
        self.editing.forget();
        self.options.clear();
        self.recalc = Recalc::default();
        // Los avisos del proyecto anterior dejan de tener sentido.
        self.notices.retain(|n| n.at.elapsed().as_millis() < 500);
        self.new_filter = None;
        self.forms.radial_metric = metric::DEGREE.into();
        self.engine = None;
        self.seen_frame = usize::MAX;
        let Some(g) = &s.graph else { return };
        self.bends = scene::bends(g);
        let (pos, given) = match &g.positions {
            Some(p) => (p.to_vec(), true),
            None => (initial_positions(g.node_count(), s.seed), false),
        };
        let ctx = self.ctx.clone();
        let e = LayoutEngine::new(g.topo.clone(), &pos, s.force, move || ctx.request_repaint());
        e.set_pinned(s.pinned.clone());
        s.frames = Some(e.frames.clone());
        self.positions = Arc::new(pos);
        self.position_version += 1;
        self.engine = Some(e);
        self.auto_fit = true;
        self.fit(s);
        self.camera.jump();
        if !given {
            let kind = s.layout;
            let dirty = s.dirty;
            self.apply_layout(s, kind);
            s.dirty = dirty;
        }
    }

    /// Lee un archivo de datos o un proyecto.
    pub fn open_path(&mut self, p: &Path, dest: Dest) {
        let l = self.lang();
        let aside = dest != Dest::Project;
        let path = p.to_owned();
        let is_project = p
            .extension()
            .is_some_and(|e| e.eq_ignore_ascii_case("graphaxis"));
        self.spawn("open", move || {
            if is_project {
                return Some(match Project::load(&path) {
                    Ok(p) if aside => {
                        let mut g = p.graph;
                        g.positions = p.positions.map(Arc::new).or(g.positions);
                        Event::OtherReady(Box::new(g), p.project.name, dest)
                    }
                    Ok(p) => Event::ProjectReady(Box::new(p), path),
                    Err(e) => Event::Failed("open", e.text(l)),
                });
            }
            let source = Source::File {
                edges: path.clone(),
                nodes: None,
                query: None,
            };
            Some(match io::open(&path) {
                Ok(Imported::Graph(g)) if aside => {
                    let name = path.file_name().unwrap_or_default();
                    Event::OtherReady(g, name.to_string_lossy().into_owned(), dest)
                }
                Ok(Imported::Graph(g)) => Event::GraphReady(g, source, Mapping::default()),
                Ok(Imported::Tables { edges, nodes }) => Event::Tables(Box::new(
                    ImportDraft::new(path, edges, nodes).into_dest(dest),
                )),
                Ok(Imported::Database { tables }) => Event::Tables(Box::new(
                    ImportDraft::database(path, tables).into_dest(dest),
                )),
                Err(e) => Event::Failed("open", e.text(l)),
            })
        });
    }

    fn load_project(&mut self, s: &mut SharedGraphState, l: Loaded, path: PathBuf) {
        let hash_matches = l.hash_matches;
        s.open(l);
        self.attach(s);
        self.settings.remember(&path);
        s.path = Some(path);
        if hash_matches {
            let t = format!(
                "{} {}",
                self.t("Proyecto abierto:", "Project opened:"),
                s.name
            );
            self.notify(t);
        } else {
            self.error(self.t(
                "Los datos de origen han cambiado desde que se guardó el proyecto",
                "The source data has changed since the project was saved",
            ));
        }
    }

    fn save_to(&mut self, s: &mut SharedGraphState, path: PathBuf) {
        if s.graph.is_none() {
            return;
        }
        if let Some(n) = path.file_stem() {
            s.name = n.to_string_lossy().into_owned();
        }
        let Some(job) = s.save_job(s.embed_data) else {
            return;
        };
        let (l, version) = (self.lang(), s.version);
        self.spawn("save", move || {
            Some(match job.write(&path) {
                Ok(()) => Event::Saved(path, version),
                Err(e) => Event::Failed("save", e.text(l)),
            })
        });
    }

    /// Abre un diálogo de archivo del sistema sin bloquear la interfaz.
    pub fn pick(&self, what: Pick, name: &str) {
        let l = self.lang();
        let file = name.to_owned();
        self.spawn("pick", move || {
            let d = rfd::FileDialog::new();
            let project = l.t("Proyecto GraphAxis", "GraphAxis project");
            let path = match &what {
                Pick::Combine | Pick::Compare => {
                    let all = [io::IMPORT_EXTENSIONS, &["graphaxis"]].concat();
                    d.add_filter(l.t("Proyecto o datos", "Project or data"), &all)
                        .pick_file()
                }
                Pick::Import | Pick::NodeTable => d
                    .add_filter(l.t("Datos de grafo", "Graph data"), io::IMPORT_EXTENSIONS)
                    .pick_file(),
                Pick::Open => d.add_filter(project, &["graphaxis"]).pick_file(),
                Pick::SaveAs => d
                    .add_filter(project, &["graphaxis"])
                    .set_file_name(format!("{file}.graphaxis"))
                    .save_file()
                    .map(|p| p.with_extension("graphaxis")),
                Pick::Export(f) => d
                    .add_filter(f.name(l), &[f.extension()])
                    .set_file_name(format!("{file}{}.{}", f.suffix(l), f.extension()))
                    .save_file()
                    .map(|p| p.with_extension(f.extension())),
            };
            path.map(|p| Event::Picked(what, p))
        });
    }

    fn on_event(&mut self, s: &mut SharedGraphState, e: Event) {
        let l = self.lang();
        match e {
            Event::Picked(Pick::Import | Pick::Open, p) => self.open_path(&p, Dest::Project),
            Event::Picked(Pick::Combine, p) => self.open_path(&p, Dest::Combine),
            Event::Picked(Pick::Compare, p) => self.open_path(&p, Dest::Compare),
            Event::Picked(Pick::NodeTable, p) => self.spawn("open", move || {
                Some(match io::read_table(&p) {
                    Ok(t) => Event::NodeTable(p, t),
                    Err(e) => Event::Failed("open", e.text(l)),
                })
            }),
            Event::Picked(Pick::SaveAs, p) => self.save_to(s, p),
            Event::Picked(Pick::Export(f), p) => self.export(s, f, p),
            Event::Tables(d) => self.dialog = Some(Dialog::Import(d)),
            Event::NodeTable(p, t) => {
                if let Some(Dialog::Import(d)) = &mut self.dialog {
                    d.set_nodes(p, t);
                }
            }
            Event::GraphReady(g, source, mapping) => {
                if matches!(self.dialog, Some(Dialog::Import(_))) {
                    self.dialog = None;
                }
                self.load_graph(s, *g, source, mapping);
            }
            Event::ProjectReady(p, path) => self.load_project(s, *p, path),
            Event::OtherReady(g, name, Dest::Compare) => {
                if s.graph.is_some() {
                    self.start_compare(s, *g, name);
                }
            }
            Event::OtherReady(g, name, _) => {
                if s.graph.is_some() {
                    self.dialog = Some(Dialog::Combine(Box::new(CombineDraft::new(*g, name))));
                }
            }
            Event::Recovered(p, copy) => {
                s.open(*p);
                self.attach(s);
                self.on_recovered(s, copy);
            }
            Event::Autosaved(e) => self.on_autosaved(s, e),
            Event::Saved(p, version) => {
                // Lo modificado mientras se guardaba sigue pendiente.
                if s.version == version {
                    s.dirty = false;
                }
                self.settings.remember(&p);
                let t = format!("{} {}", l.t("Guardado en", "Saved to"), p.display());
                s.path = Some(p);
                self.notify(t);
                if let Some(Dialog::Unsaved(after, true)) = self.dialog.take() {
                    self.resume(s, after);
                }
            }
            Event::Exported(p) => {
                self.notify(format!(
                    "{} {}",
                    l.t("Exportado a", "Exported to"),
                    p.display()
                ));
            }
            Event::LayoutReady(rev, pos) => {
                if let Some(e) = self.engine.as_ref().filter(|_| rev == s.graph_revision) {
                    e.move_to(pos, Duration::from_millis(650));
                    self.auto_fit = true;
                }
            }
            Event::Job(key, job, r) => self.finish_job(s, key, job, r),
            Event::Failed(key, msg) => {
                self.running.retain(|r| r.key != key);
                self.recalc.quiet.remove(key);
                if let Some(Dialog::Import(d)) = &mut self.dialog {
                    d.busy = false;
                    d.error = Some(msg);
                } else {
                    self.error(msg);
                }
            }
        }
    }

    /// Continúa la acción aplazada por cambios sin guardar.
    pub fn resume(&mut self, s: &mut SharedGraphState, p: Pending) {
        match p {
            // El trabajo sigue pendiente hasta que algo lo sustituya: el diálogo
            // de archivo aún se puede cancelar.
            Pending::Cmd(c) => self.exec_now(s, c),
            Pending::Quit => {
                s.dirty = false;
                self.quitting = true;
                self.ctx.send_viewport_cmd(ViewportCommand::Close);
            }
        }
    }

    pub fn save(&mut self, s: &mut SharedGraphState) {
        match s.path.clone() {
            Some(p) => self.save_to(s, p),
            None => self.pick(Pick::SaveAs, &file_name(&s.name)),
        }
    }

    pub fn exec(&mut self, s: &mut SharedGraphState, c: Cmd) {
        self.ctx.request_repaint();
        // Sustituir el grafo descarta el trabajo: se pide confirmación.
        let replaces = matches!(
            c,
            Cmd::New
                | Cmd::Import
                | Cmd::Open
                | Cmd::OpenPath(_)
                | Cmd::Demo(_)
                | Cmd::Extract
                | Cmd::Recover(_)
        );
        if s.dirty && replaces {
            self.dialog = Some(Dialog::Unsaved(Pending::Cmd(c), false));
            return;
        }
        self.exec_now(s, c);
    }

    fn exec_now(&mut self, s: &mut SharedGraphState, c: Cmd) {
        let has_graph = s.graph.is_some();
        match c {
            Cmd::Import => self.pick(Pick::Import, ""),
            Cmd::Open => self.pick(Pick::Open, ""),
            Cmd::OpenPath(p) => self.open_path(&p, Dest::Project),
            Cmd::Demo(d) => {
                let source = Source::Demo {
                    demo: d.key().into(),
                };
                self.spawn("open", move || {
                    Some(Event::GraphReady(
                        Box::new(d.build()),
                        source,
                        Mapping::default(),
                    ))
                });
            }
            Cmd::Undo(n) => {
                if !s.history.can_undo() {
                    self.notify(self.t("Nada que deshacer", "Nothing to undo"));
                }
                (0..n).for_each(|_| drop(s.undo()));
                // Lo que ofrecían deshacer ya no es el último paso.
                self.notices.retain(|n| !n.undo);
                self.refresh(s);
            }
            Cmd::Redo(n) => {
                if !s.history.can_redo() {
                    self.notify(self.t("Nada que rehacer", "Nothing to redo"));
                }
                (0..n).for_each(|_| drop(s.redo()));
                self.refresh(s);
            }
            Cmd::ToggleTheme => {
                self.settings.dark = !self.settings.dark;
                self.apply_theme();
            }
            Cmd::SetLang(l) => {
                self.settings.lang = l;
                s.lang = l;
            }
            Cmd::Settings => self.dialog = Some(Dialog::Settings),
            Cmd::Mcp => self.dialog = Some(Dialog::mcp(&self.mcp)),
            Cmd::Palette => self.palette.toggle(),
            Cmd::ToggleInspector => self.settings.inspector_open ^= true,
            Cmd::ToggleDrawer => self.settings.drawer_open ^= true,
            Cmd::New
            | Cmd::Quick
            | Cmd::Recoveries
            | Cmd::Recover(_)
            | Cmd::Paste(_)
            | Cmd::Tool(_) => self.exec_edit(s, c),
            // El resto necesita un grafo abierto.
            _ if !has_graph => self.error(self.t(
                "Abre o importa un grafo primero",
                "Open or import a graph first",
            )),
            Cmd::Save => self.save(s),
            Cmd::Combine => self.pick(Pick::Combine, ""),
            Cmd::Compare => self.pick(Pick::Compare, ""),
            Cmd::CloseCompare => s.clear_compare(),
            Cmd::SaveAs => self.pick(Pick::SaveAs, &file_name(&s.name)),
            Cmd::Export => self.dialog = Some(Dialog::Export(Format::Png, 2)),
            Cmd::ExportAs(f) => self.pick(Pick::Export(f), &file_name(&s.name)),
            Cmd::Fit => {
                self.auto_fit = true;
                self.fit(s);
            }
            Cmd::TogglePhysics => {
                if let Some(e) = &self.engine {
                    if e.status.running() {
                        e.set_running(false);
                    } else if s.layout.is_physics() {
                        e.set_params(s.force);
                        e.set_running(true);
                    } else {
                        self.apply_layout(s, LayoutKind::ForceAtlas2);
                    }
                }
            }
            Cmd::Escape if self.editing.cancel() || self.table.cancel() => {}
            Cmd::Escape => {
                if !s.focus.is_empty() || !s.selection.is_empty() || s.selected_edge.is_some() {
                    if !s.focus.is_empty() {
                        s.checkpoint("Quitar el resaltado", "Clear highlight");
                    }
                    s.focus = Default::default();
                    s.selection.clear();
                    s.selected_edge = None;
                    s.version += 1;
                }
            }
            Cmd::ResetView => {
                s.checkpoint("Restablecer la vista", "Reset view");
                s.reset_view();
                self.auto_fit = true;
                self.fit(s);
            }
            Cmd::Layout(k) => self.apply_layout(s, k),
            Cmd::Run(j) => self.run(s, j),
            Cmd::Ego(d) => self.ego(s, d),
            Cmd::ShowAll => self.isolate(s, None),
            Cmd::Simulate => {
                let n = s.selection.clone();
                self.toggle_drop(s, &n);
            }
            Cmd::RestoreDrops => {
                s.checkpoint("Restaurar caídas", "Restore removals");
                s.set_dropped(&[], &[]);
            }
            Cmd::Bookmark => {
                let name = match self.forms.bookmark.trim() {
                    "" => format!("{} {}", self.t("Vista", "View"), s.bookmarks.len() + 1),
                    t => t.to_owned(),
                };
                s.bookmarks.push(CameraBookmark {
                    name,
                    center: self.camera.center,
                    zoom: self.camera.zoom,
                });
                self.forms.bookmark.clear();
                s.dirty = true;
            }
            Cmd::Go(u) => {
                s.focus = Default::default();
                self.select(s, Some(u), false);
                self.settings.inspector_open = true;
                self.fly(s, &[u]);
            }
            Cmd::SetSource => s.terminals.0 = s.selection.first().copied().or(s.terminals.0),
            Cmd::SetTarget => s.terminals.1 = s.selection.first().copied().or(s.terminals.1),
            c => self.exec_edit(s, c),
        }
    }

    fn shortcuts(&mut self, s: &mut SharedGraphState) {
        let ctx = self.ctx.clone();
        let c = Modifiers::COMMAND;
        let table = [
            (c | Modifiers::SHIFT, Key::S, Cmd::SaveAs),
            (c | Modifiers::SHIFT, Key::Z, Cmd::Redo(1)),
            (c, Key::N, Cmd::New),
            (c, Key::S, Cmd::Save),
            (c, Key::O, Cmd::Open),
            (c, Key::I, Cmd::Import),
            (c, Key::E, Cmd::Export),
            (c, Key::K, Cmd::Palette),
        ];
        let modal = self.dialog.is_some();
        for (m, k, cmd) in table {
            if ctx.input_mut(|i| i.consume_shortcut(&KeyboardShortcut::new(m, k))) && !modal {
                self.exec(s, cmd);
            }
        }
        // Mientras se escribe, estas teclas pertenecen al campo de texto.
        // Con un menú abierto, `Esc` solo cierra el menú.
        let busy = modal || self.palette.open || egui::Popup::is_any_open(&ctx);
        if busy || ctx.text_edit_focused() {
            return;
        }
        let plain = [
            (c, Key::Z, Cmd::Undo(1)),
            (c, Key::Y, Cmd::Redo(1)),
            (c, Key::A, Cmd::SelectAll),
            (c, Key::D, Cmd::Duplicate),
            (Modifiers::NONE, Key::V, Cmd::Tool(Tool::Select)),
            (Modifiers::NONE, Key::N, Cmd::Tool(Tool::Node)),
            (Modifiers::NONE, Key::E, Cmd::Tool(Tool::Edge)),
            (Modifiers::NONE, Key::T, Cmd::Quick),
            (Modifiers::NONE, Key::Delete, Cmd::Delete),
            (Modifiers::NONE, Key::Backspace, Cmd::Delete),
            (Modifiers::NONE, Key::Space, Cmd::TogglePhysics),
            (Modifiers::NONE, Key::F, Cmd::Fit),
            (Modifiers::NONE, Key::Escape, Cmd::Escape),
        ];
        for (m, k, cmd) in plain {
            if ctx.input_mut(|i| i.consume_shortcut(&KeyboardShortcut::new(m, k)))
                && (s.graph.is_some() || matches!(cmd, Cmd::Quick))
            {
                self.exec(s, cmd);
            }
        }
        let clipboard: Vec<egui::Event> = ctx.input(|i| {
            let mine = |e: &&egui::Event| {
                matches!(
                    e,
                    egui::Event::Copy | egui::Event::Cut | egui::Event::Paste(_)
                )
            };
            i.events.iter().filter(mine).cloned().collect()
        });
        for e in clipboard {
            match e {
                egui::Event::Paste(t) => self.on_paste(s, t),
                egui::Event::Copy => self.on_copy(s, false),
                egui::Event::Cut => self.on_copy(s, true),
                _ => {}
            }
        }
    }

    // --- Fotograma -----------------------------------------------------------

    fn tick(&mut self, s: &mut SharedGraphState) {
        let ctx = self.ctx.clone();
        let dt = ctx.input(|i| i.unstable_dt);
        if dt < 0.25 {
            self.frame_ms += (dt * 1000.0 - self.frame_ms) * 0.08;
        }
        if !ctx.input(|i| i.pointer.any_down()) {
            self.gesture = false;
        }
        while let Ok(c) = self.commands.try_recv() {
            match c {
                VisualCommand::GraphReplaced | VisualCommand::Refresh => {}
                VisualCommand::FlyTo(n) => {
                    self.sync_graph(s);
                    self.fly(s, &n);
                }
                VisualCommand::FitAll => {
                    self.sync_graph(s);
                    self.auto_fit = true;
                    self.fit(s);
                }
                VisualCommand::ApplyLayout => {
                    self.sync_graph(s);
                    let k = s.layout;
                    self.apply_layout(s, k);
                }
                VisualCommand::Notice(t, undo) => {
                    self.push_notice(t, true, false);
                    if let Some(n) = self.notices.last_mut() {
                        n.undo = undo;
                    }
                }
                VisualCommand::Saved(p) => self.settings.remember(&p),
                VisualCommand::ExportSvg(path, reply) => {
                    self.refresh(s);
                    let write = self.svg(s);
                    self.spawn("export", move || {
                        let done = std::fs::write(path, write()).map_err(|e| e.to_string());
                        // Si el cliente ya no espera, no hay a quién contestar.
                        let _ = reply.send(done);
                        None
                    });
                }
            }
        }
        while let Ok(e) = self.events.try_recv() {
            self.on_event(s, e);
        }
        self.sync_graph(s);
        self.shortcuts(s);
        let dropped = ctx.input(|i| i.raw.dropped_files.first().map(|f| f.path().to_owned()));
        if let Some(p) = dropped {
            self.exec(s, Cmd::OpenPath(p));
        }

        if let Some(t) = &mut s.timeline {
            if t.advance(f64::from(dt.min(0.1))) {
                ctx.request_repaint();
                s.apply_timeline();
            }
        }
        self.next_recalc(s);
        self.autosave(s);
        self.read_positions();
        self.sync_derived(s);
        if self.auto_fit && self.position_moving() {
            self.fit(s);
        }
        if self.camera.animate(dt) {
            ctx.request_repaint();
        }
        self.notices.retain(|n| n.at.elapsed() < NOTICE);
        if !self.running.is_empty() || !self.notices.is_empty() {
            ctx.request_repaint_after(Duration::from_millis(120));
        }
        if self.memory.0.elapsed() > Duration::from_secs(1) || self.memory.1 == 0 {
            let used = memory_stats::memory_stats().map_or(0, |m| m.physical_mem);
            self.memory = (Instant::now(), used);
        }
        if self.settings != self.saved_settings {
            if let Err(e) = self.settings.save() {
                let t = format!(
                    "{}: {e}",
                    self.t(
                        "No se pudieron guardar los ajustes",
                        "Could not save settings"
                    )
                );
                self.error(t);
            }
            self.saved_settings = self.settings.clone();
        }
        if !self.placed {
            self.placed = self.place_window();
        }
        let title = self.title(s);
        if self.window_title != title {
            ctx.send_viewport_cmd(ViewportCommand::Title(title.clone()));
            self.window_title = title;
        }
        if ctx.input(|i| i.viewport().close_requested()) && s.dirty && !self.quitting {
            ctx.send_viewport_cmd(ViewportCommand::CancelClose);
            self.dialog = Some(Dialog::Unsaved(Pending::Quit, false));
        }
    }

    pub fn title(&self, s: &SharedGraphState) -> String {
        if s.graph.is_none() {
            return "GraphAxis".into();
        }
        format!("{}{} — GraphAxis", s.name, if s.dirty { "*" } else { "" })
    }

    /// Pone al día layout, posiciones y escena tras cambiar los datos a mitad
    /// de un fotograma.
    pub fn refresh(&mut self, s: &mut SharedGraphState) {
        self.sync_graph(s);
        self.sync_derived(s);
    }

    fn sync_graph(&mut self, s: &mut SharedGraphState) {
        if s.load_revision != self.load_revision {
            self.attach(s);
        } else if s.graph_revision != self.revision {
            self.resync(s);
        }
        if !s.moves.is_empty() {
            let moves = std::mem::take(&mut s.moves);
            if let Some(e) = &self.engine {
                e.place(moves);
            }
        }
    }

    /// Traslada una edición al layout y a las cachés sin mover nada de sitio.
    fn resync(&mut self, s: &mut SharedGraphState) {
        self.revision = s.graph_revision;
        for r in &self.running {
            r.task.cancel();
        }
        self.paths.clear();
        self.flow = None;
        self.hover = None;
        self.mapped = None;
        self.editing.forget();
        self.options.clear();
        self.community_ptr = 0;
        self.impact_key = Default::default();
        let Some(g) = &s.graph else { return };
        if let Some(p) = s.pending.take() {
            self.bends = scene::bends(g);
            self.active = Default::default();
            // Fuerza el reenvío de los radios al motor nuevo.
            self.radii = Arc::default();
            if let Some(e) = &mut self.engine {
                e.set_topology(g.topo.clone(), &p, s.force, s.pinned.clone());
                s.frames = Some(e.frames.clone());
            }
            self.positions = p;
            self.position_version += 1;
            self.seen_frame = usize::MAX;
        }
    }

    pub fn position_moving(&self) -> bool {
        self.engine
            .as_ref()
            .is_some_and(|e| e.status.running() || e.status.animating())
    }

    fn read_positions(&mut self) {
        let Some(e) = &self.engine else { return };
        let g = e.frames.generation();
        if g == self.seen_frame {
            return;
        }
        // Reutiliza el buffer anterior cuando el renderer ya lo ha soltado.
        match Arc::get_mut(&mut self.spare) {
            Some(v) => e.frames.read_into(v),
            None => self.spare = Arc::new(e.frames.snapshot()),
        }
        std::mem::swap(&mut self.positions, &mut self.spare);
        self.position_version += 1;
        self.seen_frame = g;
        // El último fotograma de una animación también debe quedar encuadrado.
        if self.auto_fit {
            self.ctx.request_repaint();
        }
    }

    /// Propaga a layout, simulación y escena los cambios del estado.
    fn sync_derived(&mut self, s: &mut SharedGraphState) {
        let key = (s.version, self.settings.dark, self.accent());
        if self.scene_key == key {
            return;
        }
        self.scene_key = key;
        let Some(g) = s.graph.clone() else {
            self.scene = Arc::default();
            return;
        };
        if let Some(e) = &self.engine {
            if self.active.0 != s.masks.filter_nodes || self.active.1 != s.masks.filter_edges {
                self.active = (s.masks.filter_nodes.clone(), s.masks.filter_edges.clone());
                e.set_active(self.active.0.clone(), self.active.1.clone());
            }
            let col = g.nodes.data(metric::COMMUNITY);
            let ptr = col.map_or(0, |c| Arc::as_ptr(c) as usize);
            if ptr != self.community_ptr {
                self.community_ptr = ptr;
                if let Some(ColumnData::Int64(c)) = col.map(|c| &**c) {
                    e.set_communities(c.clone());
                }
            }
        }
        // Las caídas recalculan el impacto en segundo plano.
        if s.has_drops() {
            let k = (
                s.masks.dropped_nodes.iter().collect(),
                s.masks.dropped_edges.iter().collect(),
                s.terminals,
            );
            if k != self.impact_key && !self.is_running("impact") {
                self.impact_key = k;
                self.run(s, Job::Impact);
            }
        } else {
            self.impact_key = Default::default();
        }
        let ptr = |c: &Option<String>| {
            c.as_ref()
                .and_then(|c| g.nodes.data(c))
                .map_or(0, |c| Arc::as_ptr(c) as usize)
        };
        let k = (
            s.graph_revision,
            ptr(&s.style.color_by) ^ ptr(&s.style.size_by).rotate_left(17),
            s.style.color_by.clone(),
            s.style.size_by.clone(),
            (s.style.palette, self.settings.dark),
            s.style.node_scale.to_bits(),
            (
                s.compare
                    .as_ref()
                    .map_or(0, |c| Arc::as_ptr(&c.result) as usize),
                self.lang(),
            ),
        );
        self.ghosts.sync(&g, s.compare.as_ref());
        if self.mapped.as_ref().is_none_or(|m| m.key != k) {
            let r = scene::radii(&g, s.style.size_by.as_deref(), s.style.node_scale);
            self.ranking = scene::ranking(&g, &r);
            if *self.radii != r {
                self.radii = Arc::new(r.clone());
                if let Some(e) = &self.engine {
                    e.set_radii(r);
                }
            }
            self.mapped = Some(Mapped {
                coloring: match &s.compare {
                    Some(c) => {
                        Coloring::changes(c, g.node_count(), self.lang(), self.settings.dark)
                    }
                    None => Coloring::new(
                        &g,
                        s.style.color_by.as_deref(),
                        s.style.palette,
                        self.settings.dark,
                    ),
                },
                key: k,
            });
        }
        if let Some(m) = &self.mapped {
            let version = self.scene.version + 1;
            self.scene = Arc::new(scene::build(
                s,
                &g,
                &m.coloring,
                &self.radii,
                &self.bends,
                version,
                scene::Look {
                    dark: self.settings.dark,
                    accent: self.accent(),
                },
            ));
        }
    }

    pub fn legend(&self) -> &Legend {
        self.mapped
            .as_ref()
            .map_or(&Legend::None, |m| &m.coloring.legend)
    }

    pub fn node_colors(&self) -> Option<Vec<u32>> {
        self.mapped.as_ref().map(|m| m.coloring.packed())
    }

    /// Mantiene la rejilla de selección al día; solo se usa con el cursor encima.
    pub fn refresh_grid(&mut self) {
        let k = (self.position_version, self.scene.version);
        if self.grid_version != k {
            self.grid_version = k;
            let scene = self.scene.clone();
            self.grid.rebuild(
                &self.positions,
                &self.radii,
                scene.nodes.iter().map(|n| n.id),
            );
        }
    }

    pub fn pin(&mut self, s: &mut SharedGraphState, i: usize) {
        if let Some(f) = s.findings.get_mut(i) {
            f.pinned = !f.pinned;
            s.dirty = true;
            s.analysis_changed();
        }
    }

    /// Construye el grafo del borrador de importación en segundo plano.
    pub fn build_import(&self, d: &ImportDraft) {
        let l = self.lang();
        let (edges, nodes, mapping, source) = (
            d.edges.clone(),
            d.nodes.clone(),
            d.mapping.clone(),
            d.source(),
        );
        let name = d.name();
        let dest = d.dest;
        self.spawn("open", move || {
            let r = match &edges {
                Some(e) => io::build_graph(&name, e, nodes.as_deref(), &mapping),
                None => load_source(&source, &mapping, &name),
            };
            Some(match r {
                Ok(g) if dest != Dest::Project => Event::OtherReady(Box::new(g), name, dest),
                Ok(g) => Event::GraphReady(Box::new(g), source, mapping),
                Err(e) => Event::Failed("open", e.text(l)),
            })
        });
    }
}

/// Nombre de archivo válido en Windows a partir del nombre del proyecto.
pub fn file_name(name: &str) -> String {
    let s: String = name
        .chars()
        .map(|c| {
            if c.is_control() || "<>:\"/\\|?*".contains(c) {
                '-'
            } else {
                c
            }
        })
        .collect();
    let s = s.trim().trim_end_matches('.');
    if s.is_empty() {
        "graphaxis".into()
    } else {
        s.into()
    }
}

/// Resumen breve de un hallazgo para listas.
pub fn finding_title(g: &Graph, f: &Finding, l: Lang) -> String {
    let label = |i: usize| f.nodes.get(i).map_or("", |&u| g.label(u));
    match f.kind {
        FindingKind::Cycle => {
            let head: Vec<&str> = f.nodes.iter().take(3).map(|&u| g.label(u)).collect();
            let more = if f.nodes.len() > 3 { " → …" } else { "" };
            format!("{}{more} ({})", head.join(" → "), f.nodes.len())
        }
        FindingKind::EdgeOutlier | FindingKind::Bridge => match f.edges.first() {
            Some(&e) => format!(
                "{} – {}",
                g.label(g.topo.edge_sources[e as usize]),
                g.label(g.topo.edge_targets[e as usize])
            ),
            None => label(0).into(),
        },
        FindingKind::MinCut => names::edges(f.edges.len(), l),
        _ => label(0).into(),
    }
}

impl eframe::App for App {
    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        let shared = self.shared.clone();
        // Un único bloqueo por fotograma: las herramientas MCP ven estados completos.
        let mut guard = shared.write();
        let s = &mut *guard;
        self.tick(s);
        self.layout_panels(ui, s);
        self.run_queue(s);
        self.show_dialogs(s);
        self.show_palette(s);
        // Lo cambiado por los paneles llega a la escena en el fotograma siguiente.
        if s.version != self.scene_key.0 {
            ui.ctx().request_repaint();
        }
    }

    fn clear_color(&self, _: &egui::Visuals) -> [f32; 4] {
        Tokens::current(&self.ctx, self.settings.dark)
            .canvas
            .to_normalized_gamma_f32()
    }

    fn on_exit(&mut self) {
        for r in &self.running {
            r.task.cancel();
        }
        self.server = None;
        let dirty = self.shared.read().dirty;
        self.close_autosave(dirty);
    }
}
