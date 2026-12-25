//! Órdenes, eventos y parámetros que comparten los paneles.

use super::*;
use graphaxis_geo::{LatLon, MapMesh, Precision};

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
    /// Recupera una vista guardada.
    View(usize),
    ToggleInspector,
    ToggleDrawer,
    /// Selecciona un nodo y vuela hasta él.
    Go(u32),
    SetSource,
    SetTarget,
    /// Cambia entre el grafo y el mapa.
    Map(bool),
    /// Busca las coordenadas de los nodos por su ciudad y su país.
    Resolve,
    /// Escribe unas coordenadas elegidas a mano.
    Locate(Vec<(u32, LatLon, Precision)>),
    /// Mide la longitud de cada arista.
    Distances,
    /// Simula la caída de todos los nodos de una zona.
    DropZone(graphaxis_core::Msg, Vec<u32>),
    /// Prepara un escenario alrededor de este punto.
    ZoneAt(LatLon),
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
    /// Nodos que comparten vecinos con el indicado.
    Similar(u32),
    /// Filas de la tabla de sugerencias.
    AcceptLinks(Vec<usize>),
    DiscardLinks(Vec<usize>),
    ForgetDiscarded,
    /// Muestra dos nodos lado a lado para fusionarlos.
    CompareNodes(u32, u32),
    KeepDistinct(u32, u32),
    ForgetDistinct,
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
    NodeTable(PathBuf, RawTable, Vec<String>, Option<String>),
    /// Hoja de un libro: si es de nodos, su nombre y su contenido.
    Sheet(bool, String, RawTable),
    GraphReady(Box<Graph>, Source, Mapping),
    ProjectReady(Box<Loaded>, PathBuf),
    /// Grafo para combinar o comparar con el actual y su nombre.
    OtherReady(Box<Graph>, String, Dest),
    Recovered(Box<Loaded>, recovery::Copy),
    Autosaved(Option<graphaxis_core::Error>),
    Saved(PathBuf, u64),
    Exported(PathBuf),
    LayoutReady(u64, Vec<[f32; 2]>),
    /// Mapa base detallado.
    MapReady(Arc<MapMesh>),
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
    pub zone: ZoneForm,
    pub group: GroupForm,
    pub k: usize,
    pub cycles: CycleParams,
    pub pass: PassThroughParams,
    pub brokers: BrokerParams,
    pub z: f64,
    pub curve: CurveParams,
    pub radial_metric: String,
    pub bookmark: String,
    pub links: RelationForms,
    pub places: PlaceForms,
    pub review: ReviewForm,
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
            zone: ZoneForm::default(),
            group: GroupForm::default(),
            k: 1,
            cycles: CycleParams::default(),
            pass: PassThroughParams::default(),
            brokers: BrokerParams::default(),
            z: 3.5,
            curve: CurveParams::default(),
            radial_metric: metric::DEGREE.into(),
            bookmark: String::new(),
            links: RelationForms::default(),
            places: PlaceForms::default(),
            review: ReviewForm::default(),
        }
    }
}
