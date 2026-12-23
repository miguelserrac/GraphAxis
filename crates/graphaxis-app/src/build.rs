//! Diálogos para crear y ampliar grafos: proyecto nuevo, generadores, entrada
//! por texto, combinación de archivos, columnas y recuperación.

use crate::{
    app::{App, Cmd},
    dialogs::{footer, title, Dialog, Next},
    icons::Icon,
    names,
    panels::status::thousands,
    theme::{self, Tokens},
    widgets::{self, card, combo, field, kv, section, segmented, Btn, Kind},
};
use egui::{vec2, Align, DragValue, Layout, RichText, ScrollArea, Sense, Stroke, TextEdit, Ui};
use graphaxis_core::{
    combine::{self, Policy, Summary},
    datetime,
    edit::{Edit, On},
    generate::{self, Spec},
    io::Mapping,
    project::Source,
    quick::{self, Entry, Line},
    templates::{self, Template},
    view::Lang,
    ColumnType, Graph,
};
use graphaxis_mcp::{recovery, SharedGraphState};
use std::sync::Arc;

/// Punto de partida de un proyecto.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Start {
    Empty,
    Template,
    Generator,
}

pub struct NewDraft {
    name: String,
    directed: bool,
    start: Start,
    template: Template,
    spec: Spec,
    error: Option<String>,
}

impl NewDraft {
    pub fn new(l: Lang, seed: u64) -> Self {
        Self {
            name: l.t("Proyecto sin título", "Untitled project").into(),
            directed: true,
            start: Start::Empty,
            template: Template::MoneyFlow,
            spec: Spec::new(generate::Kind::BarabasiAlbert, seed),
            error: None,
        }
    }
}

#[derive(Default)]
pub struct QuickDraft {
    text: String,
    /// Texto al que corresponden las líneas interpretadas.
    parsed: Option<String>,
    lines: Vec<Line>,
    focused: bool,
}

impl QuickDraft {
    pub fn with(text: String) -> Self {
        Self {
            text,
            ..Default::default()
        }
    }

    fn refresh(&mut self) {
        if self.parsed.as_ref() != Some(&self.text) {
            self.lines = quick::parse(&self.text);
            self.parsed = Some(self.text.clone());
        }
    }
}

/// Columna nueva o existente en edición.
pub struct ColumnDraft {
    pub on: On,
    /// Nombre actual si ya existe.
    pub from: Option<String>,
    pub name: String,
    pub ty: ColumnType,
    pub lossy: bool,
    pub error: Option<String>,
}

#[derive(Default)]
pub struct EdgeDraft {
    pub source: String,
    pub target: String,
    pub weight: String,
    pub error: Option<String>,
}

/// Archivo leído a la espera de decidir cómo se combina.
pub struct CombineDraft {
    pub graph: Arc<Graph>,
    pub name: String,
    policy: Policy,
    /// Lote ya calculado para una revisión y una política.
    ready: Option<(u64, Policy, Edit, Summary)>,
    error: Option<String>,
}

impl CombineDraft {
    pub fn new(graph: Graph, name: String) -> Self {
        Self {
            graph: Arc::new(graph),
            name,
            policy: Policy::Keep,
            ready: None,
            error: None,
        }
    }
}

/// Parámetros de un generador; `true` si algo cambia.
fn spec_form(ui: &mut Ui, spec: &mut Spec, directed: bool, l: Lang) -> Result<(), String> {
    let items: Vec<_> = generate::Kind::ALL
        .iter()
        .map(|&k| (k, k.name(l).to_owned()))
        .collect();
    let mut kind = spec.kind;
    field(ui, l.t("Tipo de grafo", "Graph type"), |ui| {
        let w = ui.available_width();
        combo(ui, "gen-kind", &mut kind, &items, w)
    });
    if kind != spec.kind {
        *spec = Spec::new(kind, spec.seed);
    }
    for (p, v) in kind.params().iter().zip(&mut spec.values) {
        field(ui, l.t(p.es, p.en), |ui| {
            let d = DragValue::new(v).range(p.min..=p.max);
            if p.ratio {
                ui.add(d.speed(0.005).max_decimals(4))
            } else {
                ui.add(d.speed((p.max / 4000.0).clamp(0.1, 5.0)).max_decimals(0))
            }
        });
    }
    if matches!(kind, k if k.params().iter().any(|p| p.ratio))
        || kind == generate::Kind::BarabasiAlbert
    {
        field(ui, l.t("Semilla", "Seed"), |ui| {
            ui.add(DragValue::new(&mut spec.seed));
            if Btn::icon(Icon::Refresh)
                .hint(l.t("Otra semilla", "Another seed"))
                .show(ui)
                .clicked()
            {
                spec.seed = spec
                    .seed
                    .wrapping_mul(6_364_136_223_846_793_005)
                    .wrapping_add(1)
                    >> 40;
            }
        });
    }
    let t = Tokens::of(ui);
    let check = spec.check(directed).map_err(|e| e.text(l));
    let (text, color) = match &check {
        Ok(()) => {
            let (n, m) = spec.size(directed);
            (
                format!(
                    "{} · ≈ {}",
                    names::nodes(n, l),
                    names::edges(m.round() as usize, l)
                ),
                t.text2,
            )
        }
        Err(e) => (e.clone(), t.alert_text()),
    };
    ui.label(RichText::new(text).size(11.5).color(color));
    check
}

/// Tarjeta seleccionable con título y descripción.
fn choice(ui: &mut Ui, on: bool, name: &str, about: &str, size: egui::Vec2) -> bool {
    let t = Tokens::of(ui);
    let (r, resp) = ui.allocate_exact_size(size, Sense::click());
    resp.widget_info(|| egui::WidgetInfo::selected(egui::Role::RadioButton, true, on, name));
    let (fill, line) = match (on, resp.hovered()) {
        (true, _) => (t.selection, t.accent),
        (_, true) => (t.hover, t.muted),
        _ => (t.card, t.border),
    };
    let p = ui.painter();
    p.rect(
        r,
        theme::RADIUS,
        fill,
        Stroke::new(1.0, line),
        egui::StrokeKind::Inside,
    );
    p.text(
        r.min + vec2(11.0, 9.0),
        egui::Align2::LEFT_TOP,
        name,
        theme::strong(12.5),
        t.text,
    );
    let g = p.layout(
        about.to_owned(),
        egui::FontId::proportional(11.0),
        t.text2,
        size.x - 22.0,
    );
    p.with_clip_rect(r.shrink(2.0))
        .galley(r.min + vec2(11.0, 27.0), g, t.text2);
    resp.on_hover_text(about).clicked()
}

impl App {
    pub fn new_dialog(&mut self, ui: &mut Ui, s: &mut SharedGraphState, mut d: NewDraft) -> Next {
        let l = self.lang();
        let t = Tokens::of(ui);
        title(ui, l.t("Proyecto nuevo", "New project"));
        field(ui, l.t("Nombre", "Name"), |ui| {
            let w = ui.available_width();
            ui.add(TextEdit::singleline(&mut d.name).desired_width(w))
        });
        field(ui, l.t("Aristas", "Edges"), |ui| {
            let items = [
                (true, l.t("Dirigidas", "Directed")),
                (false, l.t("No dirigidas", "Undirected")),
            ];
            segmented(ui, &mut d.directed, &items)
        });
        section(ui, l.t("Punto de partida", "Starting point"));
        let items = [
            (Start::Empty, l.t("Vacío", "Empty")),
            (Start::Template, l.t("Plantilla", "Template")),
            (Start::Generator, l.t("Generador", "Generator")),
        ];
        segmented(ui, &mut d.start, &items);
        ui.add_space(4.0);
        let mut ok = true;
        match d.start {
            Start::Empty => {
                ui.label(
                    RichText::new(l.t(
                        "Un lienzo en blanco. Podrás añadir campos en cualquier momento.",
                        "A blank canvas. You can add fields at any time.",
                    ))
                    .color(t.text2),
                );
            }
            Start::Template => {
                let gap = 8.0;
                let size = vec2((ui.available_width() - gap) / 2.0, 76.0);
                for row in Template::ALL.chunks(2) {
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = gap;
                        for &x in row {
                            let (n, e) = x.summary(l);
                            let about = format!(
                                "{}: {}\n{}: {}",
                                l.t("Nodos", "Nodes"),
                                n.join(", "),
                                l.t("Aristas", "Edges"),
                                e.join(", ")
                            );
                            if choice(ui, d.template == x, x.name(l), &about, size) {
                                d.template = x;
                                d.directed = x.directed();
                            }
                        }
                    });
                }
            }
            Start::Generator => ok = spec_form(ui, &mut d.spec, d.directed, l).is_ok(),
        }
        if let Some(e) = &d.error {
            ui.label(RichText::new(e).color(t.alert_text()));
        }
        ok &= !d.name.trim().is_empty();
        match footer(ui, l.t("Cancelar", "Cancel"), l.t("Crear", "Create"), ok) {
            (true, _) => return Next::Close,
            (_, true) => {
                let name = d.name.trim();
                let made = match d.start {
                    Start::Empty => templates::empty(name, d.directed),
                    Start::Template => d.template.graph(name, d.directed, l),
                    Start::Generator => d
                        .spec
                        .build(d.directed)
                        .and_then(|x| x.graph(name, d.directed)),
                };
                match made {
                    Ok(g) => {
                        self.create_project(s, g);
                        return Next::Close;
                    }
                    Err(e) => d.error = Some(e.text(l)),
                }
            }
            _ => {}
        }
        Next::Keep(Dialog::New(Box::new(d)))
    }

    /// Abre un grafo creado en la aplicación, sin archivo de origen.
    pub fn create_project(&mut self, s: &mut SharedGraphState, g: Graph) {
        let content = g.node_count() > 0;
        s.seed = self.settings.seed;
        s.load(g, Source::Embedded, Mapping::default());
        // Los grafos hechos a mano son pequeños: conviene separarlos bastante.
        s.force.prevent_overlap = true;
        s.force.scaling = if s.graph.as_ref().is_some_and(|g| g.node_count() > 300) {
            40.0
        } else {
            200.0
        };
        self.attach(s);
        // Un proyecto en blanco no tiene nada que perder al cerrarse.
        s.dirty = content;
        self.camera = graphaxis_render::Camera::default();
        if content {
            self.fit(s);
            self.camera.jump();
        }
    }

    pub fn generate_dialog(
        &mut self,
        ui: &mut Ui,
        s: &mut SharedGraphState,
        mut spec: Spec,
    ) -> Next {
        let l = self.lang();
        let Some(g) = &s.graph else {
            return Next::Close;
        };
        let directed = g.topo.directed;
        title(ui, l.t("Generar un grafo", "Generate a graph"));
        let t = Tokens::of(ui);
        ui.label(
            RichText::new(l.t(
                "Se añade al proyecto actual, junto a lo que ya hay.",
                "It is added to the current project, next to what is already there.",
            ))
            .color(t.text2),
        );
        ui.add_space(4.0);
        let ok = spec_form(ui, &mut spec, directed, l).is_ok();
        match footer(ui, l.t("Cancelar", "Cancel"), l.t("Añadir", "Add"), ok) {
            (true, _) => return Next::Close,
            (_, true) => {
                match spec.build(directed) {
                    Ok(x) => {
                        let at = self.free_spot(x.radius());
                        let label = ("Generar grafo", "Generate graph");
                        let made = self.change(s, label.0, label.1, |e| x.add_to(e, at));
                        if let Some((nodes, _)) = made {
                            s.selection = nodes.clone();
                            s.selected_edge = None;
                            s.version += 1;
                            self.fly(s, &nodes);
                        }
                    }
                    Err(e) => self.error(e.text(l)),
                }
                return Next::Close;
            }
            _ => {}
        }
        Next::Keep(Dialog::Generate(spec))
    }

    pub fn quick_dialog(
        &mut self,
        ui: &mut Ui,
        s: &mut SharedGraphState,
        mut d: QuickDraft,
    ) -> Next {
        let l = self.lang();
        let t = Tokens::of(ui);
        title(ui, l.t("Entrada rápida", "Quick entry"));
        ui.label(
            RichText::new(l.t(
                "Una relación por línea. Los nodos que no existan se crean.",
                "One relation per line. Nodes that do not exist are created.",
            ))
            .color(t.text2),
        );
        d.refresh();
        let bad = d.lines.iter().filter(|x| x.entry.is_err()).count();
        ui.columns(2, |c| {
            let ui = &mut c[0];
            ScrollArea::vertical()
                .id_salt("quick-text")
                .max_height(300.0)
                .show(ui, |ui| {
                    let r = ui.add(
                        TextEdit::multiline(&mut d.text)
                            .font(theme::mono(12.0))
                            .desired_rows(21)
                            .desired_width(f32::INFINITY)
                            .hint_text("A -> B\nB -- C\nA -> C : 12.5\nA, D, 3"),
                    );
                    if !d.focused {
                        d.focused = true;
                        r.request_focus();
                    }
                });
            let ui = &mut c[1];
            ScrollArea::vertical()
                .id_salt("quick-preview")
                .max_height(300.0)
                .auto_shrink(false)
                .show_rows(ui, 19.0, d.lines.len(), |ui, range| {
                    ui.spacing_mut().item_spacing.y = 0.0;
                    for x in &d.lines[range] {
                        let (icon, color, text) = match &x.entry {
                            Ok(Entry::Node(id)) => (Icon::Node, t.text2, id.clone()),
                            Ok(Entry::Edge {
                                source,
                                target,
                                weight,
                            }) => {
                                let w = weight.map_or(String::new(), |w| format!("  ({w})"));
                                let arrow = match &s.graph {
                                    Some(g) if !g.topo.directed => "–",
                                    _ => "→",
                                };
                                (
                                    Icon::Check,
                                    t.text2,
                                    format!("{source} {arrow} {target}{w}"),
                                )
                            }
                            Err(m) => (
                                Icon::Warning,
                                t.alert_text(),
                                format!("{} {}: {}", l.t("Línea", "Line"), x.number, m.get(l)),
                            ),
                        };
                        let (r, resp) = ui
                            .allocate_exact_size(vec2(ui.available_width(), 19.0), Sense::hover());
                        let i = egui::Rect::from_center_size(
                            r.left_center() + vec2(8.0, 0.0),
                            vec2(12.0, 12.0),
                        );
                        crate::icons::paint(ui.painter(), i, icon, color);
                        let font = egui::FontId::proportional(12.0);
                        let c = if x.entry.is_err() { color } else { t.text };
                        let g = widgets::elide(ui, &text, font, c, r.width() - 22.0);
                        ui.painter()
                            .galley(r.left_center() + vec2(20.0, -g.size().y / 2.0), g, c);
                        resp.on_hover_text(text);
                    }
                });
        });
        let good = d.lines.len() - bad;
        let mut status = format!(
            "{} {}",
            thousands(good),
            l.t("líneas válidas", "valid lines")
        );
        if bad > 0 {
            status += &format!(" · {bad} {}", l.t("con errores", "with errors"));
        }
        let color = if bad > 0 { t.alert_text() } else { t.text2 };
        ui.label(RichText::new(status).color(color));
        let ok = good > 0 && bad == 0;
        match footer(
            ui,
            l.t("Cancelar", "Cancel"),
            l.t("Añadir al grafo", "Add to graph"),
            ok,
        ) {
            (true, _) => return Next::Close,
            (_, true) => {
                if s.graph.is_none() {
                    let name = l.t("Proyecto sin título", "Untitled project");
                    match templates::empty(name, true) {
                        Ok(g) => self.create_project(s, g),
                        Err(e) => self.error(e.text(l)),
                    }
                }
                let first = s.graph.as_ref().is_some_and(|g| g.node_count() == 0);
                let label = ("Entrada rápida", "Quick entry");
                let made = self.change(s, label.0, label.1, |e| quick::add_to(e, &d.lines));
                if let Some((nodes, a)) = made {
                    // Al solo añadir, los índices del lote son los definitivos.
                    if first {
                        // Sin un dibujo previo, conviene que la física lo ordene.
                        let k = s.layout;
                        self.apply_layout(s, k);
                    } else if !nodes.is_empty() {
                        s.selection = nodes.clone();
                        s.selected_edge = None;
                        s.version += 1;
                        self.fly(s, &nodes);
                    }
                    self.notify_undo(format!(
                        "{}: {}",
                        l.t("Añadido", "Added"),
                        names::both(nodes.len(), a.created().1.len(), l)
                    ));
                }
                return Next::Close;
            }
            _ => {}
        }
        Next::Keep(Dialog::Quick(d))
    }

    pub fn column_dialog(
        &mut self,
        ui: &mut Ui,
        s: &mut SharedGraphState,
        mut d: ColumnDraft,
    ) -> Next {
        let l = self.lang();
        let t = Tokens::of(ui);
        title(
            ui,
            match (&d.from, d.on) {
                (Some(_), _) => l.t("Editar campo", "Edit field"),
                (None, On::Nodes) => l.t("Campo nuevo de los nodos", "New node field"),
                (None, On::Edges) => l.t("Campo nuevo de las aristas", "New edge field"),
            },
        );
        let mut enter = false;
        field(ui, l.t("Nombre", "Name"), |ui| {
            let w = ui.available_width();
            let id = egui::Id::unique("column-name");
            let fresh = egui::text_edit::TextEditState::load(ui.ctx(), id).is_none();
            let r = ui.add(TextEdit::singleline(&mut d.name).id(id).desired_width(w));
            if fresh {
                r.request_focus();
            }
            enter = r.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
        });
        field(ui, l.t("Tipo", "Type"), |ui| {
            let items: Vec<_> = ColumnType::ALL
                .iter()
                .map(|&x| (x, x.name(l).to_owned()))
                .collect();
            let w = ui.available_width();
            if combo(ui, "column-type", &mut d.ty, &items, w) {
                d.error = None;
            }
        });
        if let Some(e) = &d.error {
            ui.label(RichText::new(e).color(t.alert_text()));
            if d.from.is_some() {
                widgets::check(
                    ui,
                    &mut d.lossy,
                    l.t(
                        "Vaciar los valores que no se puedan convertir",
                        "Clear the values that cannot be converted",
                    ),
                );
            }
        }
        let ok = !d.name.trim().is_empty();
        let text = if d.from.is_some() {
            l.t("Aplicar", "Apply")
        } else {
            l.t("Añadir", "Add")
        };
        let (cancel, accept) = footer(ui, l.t("Cancelar", "Cancel"), text, ok);
        if cancel {
            return Next::Close;
        }
        if accept || (enter && ok) {
            let label = if d.from.is_some() {
                ("Editar campo", "Edit field")
            } else {
                ("Añadir campo", "Add field")
            };
            let r = s.apply_edit(label.0, label.1, |e| match &d.from {
                None => e.add_column(d.on, &d.name, d.ty),
                Some(from) => {
                    e.rename_column(d.on, from, &d.name)?;
                    if e.column_type(d.on, d.name.trim()) != Some(d.ty) {
                        e.retype_column(d.on, d.name.trim(), d.ty, d.lossy)?;
                    }
                    Ok(())
                }
            });
            match r {
                Ok(_) => {
                    self.refresh(s);
                    return Next::Close;
                }
                Err(e) => d.error = Some(e.text(l)),
            }
        }
        Next::Keep(Dialog::Column(d))
    }

    pub fn edge_dialog(&mut self, ui: &mut Ui, s: &mut SharedGraphState, mut d: EdgeDraft) -> Next {
        let l = self.lang();
        let t = Tokens::of(ui);
        title(ui, l.t("Arista nueva", "New edge"));
        for (label, v) in [
            (l.t("Origen", "Source"), &mut d.source),
            (l.t("Destino", "Target"), &mut d.target),
        ] {
            field(ui, label, |ui| {
                let w = ui.available_width();
                ui.add(
                    TextEdit::singleline(v)
                        .hint_text(l.t("Identificador o etiqueta", "Identifier or label"))
                        .desired_width(w),
                )
            });
        }
        field(ui, l.t("Peso", "Weight"), |ui| {
            let w = ui.available_width();
            ui.add(
                TextEdit::singleline(&mut d.weight)
                    .hint_text("1")
                    .desired_width(w),
            )
        });
        ui.label(
            RichText::new(l.t(
                "Si un extremo no existe, se crea.",
                "Ends that do not exist are created.",
            ))
            .size(11.0)
            .color(t.muted),
        );
        if let Some(e) = &d.error {
            ui.label(RichText::new(e).color(t.alert_text()));
        }
        let ok = !d.source.trim().is_empty() && !d.target.trim().is_empty();
        match footer(ui, l.t("Cancelar", "Cancel"), l.t("Añadir", "Add"), ok) {
            (true, _) => return Next::Close,
            (_, true) => {
                let Some(g) = s.graph.clone() else {
                    return Next::Close;
                };
                let w = match d.weight.trim() {
                    "" => Some(1.0),
                    x => graphaxis_core::cell::parse_number(x),
                };
                let Some(w) = w else {
                    d.error = Some(
                        l.t("El peso no es un número", "The weight is not a number")
                            .into(),
                    );
                    return Next::Keep(Dialog::Edge(d));
                };
                let made = s.apply_edit("Añadir arista", "Add edge", |e| {
                    let mut end = |k: &str| match g.resolve(k) {
                        Some(u) => Ok(u),
                        None => e.node(k),
                    };
                    let (a, b) = (end(d.source.trim())?, end(d.target.trim())?);
                    e.add_edge(a, b, w)
                });
                match made {
                    Ok((_, a)) => {
                        self.refresh(s);
                        if let Some(&e) = a.created().1.first() {
                            self.pick_edge(s, e);
                        }
                        return Next::Close;
                    }
                    Err(e) => d.error = Some(e.text(l)),
                }
            }
            _ => {}
        }
        Next::Keep(Dialog::Edge(d))
    }

    pub fn combine_dialog(
        &mut self,
        ui: &mut Ui,
        s: &mut SharedGraphState,
        mut d: Box<CombineDraft>,
    ) -> Next {
        let l = self.lang();
        let t = Tokens::of(ui);
        title(
            ui,
            l.t("Añadir datos al proyecto", "Add data to the project"),
        );
        ui.add(
            egui::Label::new(
                RichText::new(&d.name)
                    .font(theme::mono(11.0))
                    .color(t.text2),
            )
            .truncate(),
        );
        ui.add_space(4.0);
        ui.label(l.t(
            "Los nodos se emparejan por identificador y las aristas por sus extremos. Cuando algo ya existe:",
            "Nodes are matched by identifier and edges by their ends. When something already exists:",
        ));
        for (p, name, about) in [
            (
                Policy::Keep,
                l.t("Conservar lo existente", "Keep what exists"),
                l.t("Solo rellena huecos", "Only fills gaps"),
            ),
            (
                Policy::Update,
                l.t("Actualizar", "Update"),
                l.t(
                    "Los datos nuevos sustituyen a los actuales",
                    "New data replaces the current data",
                ),
            ),
            (
                Policy::Sum,
                l.t("Sumar pesos", "Add up weights"),
                l.t(
                    "Conserva los atributos y suma los pesos de las aristas repetidas",
                    "Keeps attributes and adds up the weights of repeated edges",
                ),
            ),
        ] {
            if widgets::radio(ui, d.policy == p, name)
                .on_hover_text(about)
                .clicked()
            {
                d.policy = p;
            }
        }
        let Some(g) = &s.graph else {
            return Next::Close;
        };
        // Se recalcula si cambian la política o el propio grafo.
        if d.ready
            .as_ref()
            .is_none_or(|r| r.0 != s.graph_revision || r.1 != d.policy)
        {
            let mut e = Edit::new(g);
            match combine::combine(&mut e, &d.graph, d.policy) {
                Ok(x) => {
                    d.ready = Some((s.graph_revision, d.policy, e, x));
                    d.error = None;
                }
                Err(e) => {
                    d.ready = None;
                    d.error = Some(e.text(l));
                }
            }
        }
        if let Some((_, _, _, x)) = &d.ready {
            section(ui, l.t("Resumen", "Summary"));
            card(ui, |ui| {
                ui.spacing_mut().item_spacing.y = 2.0;
                let pair = |a: usize, b: usize| {
                    format!(
                        "{} {} · {} {}",
                        l.t("Por añadir:", "To add:"),
                        thousands(a),
                        l.t("ya existen:", "existing:"),
                        thousands(b)
                    )
                };
                kv(ui, l.t("Nodos", "Nodes"), &pair(x.new_nodes, x.same_nodes));
                kv(
                    ui,
                    l.t("Aristas", "Edges"),
                    &pair(x.new_edges, x.same_edges),
                );
                kv(
                    ui,
                    l.t("Campos nuevos", "New fields"),
                    &x.new_columns.to_string(),
                );
                kv(
                    ui,
                    l.t("Valores que cambian", "Values that change"),
                    &thousands(x.changed),
                );
                if x.skipped > 0 {
                    widgets::kv_color(
                        ui,
                        l.t("Valores incompatibles", "Incompatible values"),
                        &thousands(x.skipped),
                        t.warn_text(),
                    );
                }
            });
        }
        if let Some(e) = &d.error {
            ui.label(RichText::new(e).color(t.alert_text()));
        }
        match footer(
            ui,
            l.t("Cancelar", "Cancel"),
            l.t("Combinar", "Combine"),
            d.ready.is_some(),
        ) {
            (true, _) => return Next::Close,
            (_, true) => {
                if let Some((_, _, e, x)) = d.ready.take() {
                    let empty = s.graph.as_ref().is_some_and(|g| g.node_count() == 0);
                    match s.commit(
                        graphaxis_core::Msg::new("Combinar datos", "Combine data"),
                        e,
                    ) {
                        Ok(_) => {
                            self.refresh(s);
                            if empty && d.graph.positions.is_none() {
                                let k = s.layout;
                                self.apply_layout(s, k);
                            }
                            self.auto_fit = true;
                            self.fit(s);
                            self.notify_undo(format!(
                                "{}: {}",
                                l.t("Añadido", "Added"),
                                names::both(x.new_nodes, x.new_edges, l)
                            ));
                        }
                        Err(e) => self.error(e.text(l)),
                    }
                }
                return Next::Close;
            }
            _ => {}
        }
        Next::Keep(Dialog::Combine(d))
    }

    pub fn recover_dialog(
        &mut self,
        ui: &mut Ui,
        s: &mut SharedGraphState,
        mut copies: Vec<recovery::Copy>,
    ) -> Next {
        let l = self.lang();
        let t = Tokens::of(ui);
        title(ui, l.t("Trabajo sin guardar", "Unsaved work"));
        ui.label(
            RichText::new(l.t(
                "Estas copias se guardaron automáticamente antes de que el proyecto se cerrara o se sustituyera.",
                "These copies were saved automatically before the project was closed or replaced.",
            ))
            .color(t.text2),
        );
        ui.add_space(4.0);
        let (mut open, mut drop) = (None, None);
        ScrollArea::vertical().max_height(320.0).show(ui, |ui| {
            for (i, c) in copies.iter().enumerate() {
                card(ui, |ui| {
                    ui.horizontal(|ui| {
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            let text = l.t("Recuperar", "Recover");
                            if Btn::new(text).kind(Kind::Primary).show(ui).clicked() {
                                open = Some(i);
                            }
                            let hint = l.t("Eliminar esta copia", "Delete this copy");
                            if Btn::icon(Icon::Trash).hint(hint).show(ui).clicked() {
                                drop = Some(i);
                            }
                            ui.with_layout(Layout::top_down(Align::Min), |ui| {
                                ui.spacing_mut().item_spacing.y = 1.0;
                                ui.add(
                                    egui::Label::new(
                                        RichText::new(&c.info.name).font(theme::strong(12.5)),
                                    )
                                    .truncate(),
                                );
                                let when = datetime::format_iso(c.info.saved_at);
                                let when = when[..16].replace('T', " ");
                                let mut text = format!(
                                    "{when} UTC · {} · {}",
                                    names::nodes(c.info.nodes, l),
                                    names::edges(c.info.edges, l)
                                );
                                if c.info.discarded {
                                    text += l.t(
                                        " · sustituido por un cliente MCP",
                                        " · replaced by an MCP client",
                                    );
                                }
                                ui.add(
                                    egui::Label::new(RichText::new(text).size(11.0).color(t.text2))
                                        .truncate(),
                                );
                            });
                        });
                    });
                });
            }
        });
        if let Some(i) = drop {
            copies.remove(i).remove();
        }
        if let Some(i) = open {
            self.exec(s, Cmd::Recover(copies[i].clone()));
            return Next::Close;
        }
        ui.add_space(6.0);
        let close = ui
            .allocate_ui_with_layout(
                vec2(ui.available_width(), 28.0),
                Layout::right_to_left(Align::Center),
                |ui| {
                    Btn::new(l.t("Ahora no", "Not now"))
                        .height(28.0)
                        .show(ui)
                        .clicked()
                },
            )
            .inner;
        if close || copies.is_empty() {
            return Next::Close;
        }
        Next::Keep(Dialog::Recover(copies))
    }
}
