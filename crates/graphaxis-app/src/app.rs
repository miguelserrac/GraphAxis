//! Estado de la aplicación, tareas en segundo plano y bucle de fotogramas.

use crate::{
    build::CombineDraft,
    compare::Ghosts,
    dialogs::{Dialog, ImportDraft},
    edit::{Autosave, Recalc, Role},
    export::Format,
    interact::{Editing, Tool},
    map::MapState,
    names,
    palette::PaletteState,
    panels::{
        drawer::{Tab, TableState},
        left::LeftTab,
        places::PlaceForms,
        relations::RelationForms,
        review::ReviewForm,
        status::thousands,
        supply::{GroupForm, ZoneForm},
    },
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
    report::{fmt_num, metric_name},
    resilience::CurveParams,
    AlgoError, Task,
};
use graphaxis_core::{
    demos::Demo,
    edit::On,
    io::{self, Imported, Mapping, RawTable},
    project::{load_source, Loaded, Project, Source},
    sheet::Field,
    view::{metric, AttrFilter, Finding, FindingKind, Lang, LayoutKind, Palette},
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

mod data;
mod exec;
mod frame;
mod types;
mod view;
mod work;

pub use types::*;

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

/// Versión del estado, tema, acento y, en el mapa, zoom y coordenadas.
type SceneKey = (Option<u64>, bool, [u8; 3], (i32, u64));

/// Mapeo visual derivado de columnas; se recalcula solo si cambian.
struct Mapped {
    key: MapKey,
    coloring: Coloring,
}

/// Nodos y aristas caídos y extremos del flujo del último impacto pedido.
type ImpactKey = (Vec<u32>, Vec<u32>, (Vec<u32>, Vec<u32>), Option<String>);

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
    scene_key: SceneKey,
    mapped: Option<Mapped>,
    pub radii: Arc<Vec<f32>>,
    pub ranking: Vec<u32>,
    pub bends: Vec<i8>,
    pub ghosts: Ghosts,
    /// Solo existe mientras se ve el mapa.
    pub map: Option<Box<MapState>>,
    /// Último encuadre del mapa y versión del grafo que lo tenía.
    pub(crate) map_camera: Option<Camera>,
    pub(crate) map_seen: u64,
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
            scene_key: SceneKey::default(),
            mapped: None,
            radii: Arc::default(),
            ranking: Vec::new(),
            bends: Vec::new(),
            ghosts: Ghosts::default(),
            map: None,
            map_camera: None,
            map_seen: u64::MAX,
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
        if self.scene_key.0 != Some(s.version) {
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
