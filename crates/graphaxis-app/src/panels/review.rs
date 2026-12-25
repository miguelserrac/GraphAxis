//! Trabajo de auditoría: revisión de hallazgos, notas y vistas guardadas.

use crate::{
    app::{finding_title, App, Cmd},
    export::Shot,
    icons::Icon,
    names,
    panels::status::thousands,
    theme::{self, Tokens},
    widgets::{self, combo, section, Btn, Kind},
};
use egui::{Align, Color32, CursorIcon, Frame, Layout, Margin, RichText, Sense, TextEdit, Ui};
use graphaxis_algo::report::{details_text, finding_name, fmt_num, ReportView};
use graphaxis_core::{
    edit::On,
    view::{column, AttrOp, Finding, Lang, ReviewStatus, ViewState},
    ColumnData, Graph,
};
use graphaxis_mcp::{review, SharedGraphState};

/// Hallazgos listados en el inspector; la tabla inferior los muestra todos.
const MAX_FINDINGS: usize = 40;

/// A qué pertenece la nota que se está escribiendo.
#[derive(Clone, PartialEq)]
pub enum Target {
    Node(String),
    Edge(u32, u64),
    Finding(Box<Finding>),
}

#[derive(Default)]
pub struct ReviewForm {
    /// Hallazgo abierto en el inspector.
    pub open: Option<Finding>,
    /// Nota sin guardar todavía.
    draft: Option<(Target, String)>,
    /// El campo de la nota sin guardar sigue en pantalla.
    shown: bool,
}

pub fn status_color(k: ReviewStatus, t: &Tokens) -> Color32 {
    match k {
        ReviewStatus::Pending => t.muted,
        ReviewStatus::Reviewed => t.text2,
        ReviewStatus::Confirmed => t.alert_text(),
        ReviewStatus::Dismissed => t.muted,
    }
}

/// Condición de un filtro en una línea.
fn condition(op: &AttrOp) -> String {
    match op {
        AttrOp::Range { min, max } => format!("{} – {}", fmt_num(*min), fmt_num(*max)),
        AttrOp::Contains { text } => format!("«{text}»"),
        AttrOp::OneOf { values } if values.len() > 6 => {
            format!("{}… (+{})", values[..6].join(", "), values.len() - 6)
        }
        AttrOp::OneOf { values } => values.join(", "),
    }
}

/// Lo que muestra una vista, para leerlo sin abrirla.
fn describe(v: &ViewState, l: Lang) -> Vec<(String, String)> {
    let mut o = Vec::new();
    let mut add = |k: &str, v: String| o.push((k.to_owned(), v));
    let mode = if v.map {
        l.t("Mapa", "Map")
    } else {
        l.t("Grafo", "Graph")
    };
    add(l.t("Modo", "Mode"), mode.into());
    let name = |c: &Option<String>| match c {
        Some(c) => names::column(c, l),
        None => l.t("Ninguno", "None").into(),
    };
    add(l.t("Color", "Colour"), name(&v.style.color_by));
    add(l.t("Tamaño", "Size"), name(&v.style.size_by));
    if v.style.width_by.is_some() {
        add(l.t("Grosor", "Width"), name(&v.style.width_by));
    }
    let range = |r: [f64; 2]| format!("{} – {}", fmt_num(r[0]), fmt_num(r[1]));
    let filter = l.t("Filtro", "Filter");
    let f = &v.filters;
    if let Some(r) = f.degree {
        add(&format!("{filter}: {}", l.t("grado", "degree")), range(r));
    }
    if let Some(r) = f.weight {
        add(&format!("{filter}: {}", l.t("peso", "weight")), range(r));
    }
    if !f.communities.is_empty() {
        let n = f.communities.len().to_string();
        add(
            &format!("{filter}: {}", l.t("comunidades", "communities")),
            n,
        );
    }
    for a in &f.attributes {
        add(
            &format!("{filter}: {}", names::column(&a.column, l)),
            condition(&a.op),
        );
    }
    if let Some(v) = &v.isolated {
        add(l.t("Aislado", "Isolated"), names::nodes(v.len(), l));
    }
    o
}

impl App {
    /// Guarda la nota que se estuviera escribiendo.
    pub fn commit_note(&mut self, s: &mut SharedGraphState) {
        let Some((target, text)) = self.forms.review.draft.take() else {
            return;
        };
        let (on, row) = match &target {
            Target::Finding(f) => {
                if let Some(i) = s.findings.iter().position(|x| review::same(x, f)) {
                    if s.findings[i].note != text.trim() {
                        s.note_finding(i, &text);
                    }
                }
                return;
            }
            Target::Edge(e, load) if *load == s.load_revision => (On::Edges, Some(*e)),
            Target::Edge(..) => return,
            Target::Node(id) => {
                let g = s.graph.as_ref();
                (On::Nodes, g.and_then(|g| g.ids.find(id)))
            }
        };
        let (Some(g), Some(row)) = (&s.graph, row) else {
            return;
        };
        if note_of(g, on, row) == text.trim() {
            return;
        }
        match s.annotate(on, &[row], &text) {
            Ok(_) => self.refresh(s),
            Err(e) => self.error(e.text(self.lang())),
        }
    }

    /// Guarda la nota pendiente si su campo ha dejado de verse.
    pub fn settle_note(&mut self, s: &mut SharedGraphState) {
        let shown = std::mem::take(&mut self.forms.review.shown);
        if !shown && self.forms.review.draft.is_some() {
            self.commit_note(s);
        }
    }

    /// Campo de nota. Se guarda al salir de él.
    fn note_field(&mut self, ui: &mut Ui, s: &mut SharedGraphState, target: Target, saved: &str) {
        let l = self.lang();
        let r = &mut self.forms.review;
        let mine = r.draft.as_ref().is_some_and(|d| d.0 == target);
        let mut text = match &r.draft {
            Some((_, d)) if mine => d.clone(),
            _ => saved.to_owned(),
        };
        let field = ui.add(
            TextEdit::multiline(&mut text)
                .hint_text(l.t("Escribe una nota…", "Write a note…"))
                .desired_rows(2)
                .desired_width(ui.available_width()),
        );
        if field.changed() {
            if !mine {
                self.commit_note(s);
            }
            self.forms.review.draft = Some((target, text));
            self.forms.review.shown = true;
        } else if mine {
            self.forms.review.shown = true;
        }
        if field.lost_focus() && self.forms.review.draft.is_some() {
            self.commit_note(s);
        }
    }

    /// Nota de un nodo o una arista en el inspector.
    pub fn note_section(
        &mut self,
        ui: &mut Ui,
        s: &mut SharedGraphState,
        g: &Graph,
        on: On,
        row: u32,
    ) {
        let table = if on == On::Edges { &g.edges } else { &g.nodes };
        if table
            .data(column::NOTE)
            .is_some_and(|c| !matches!(**c, ColumnData::Text(_)))
        {
            return;
        }
        section(ui, self.t("Nota", "Note"));
        let target = match on {
            On::Nodes => Target::Node(g.id(row).to_owned()),
            On::Edges => Target::Edge(row, s.load_revision),
        };
        self.note_field(ui, s, target, &note_of(g, on, row));
    }

    /// Estado del hallazgo `i`; devuelve el elegido si cambia.
    pub fn status_combo(&self, ui: &mut Ui, f: &Finding, i: usize, w: f32) -> Option<ReviewStatus> {
        let l = self.lang();
        let items = ReviewStatus::ALL.map(|k| (k, k.name(l).to_owned()));
        let mut k = f.status;
        combo(ui, &format!("status-{i}"), &mut k, &items, w).then_some(k)
    }

    pub fn findings(&mut self, ui: &mut Ui, s: &mut SharedGraphState, g: &Graph) {
        let l = self.lang();
        let t = Tokens::of(ui);
        section(
            ui,
            &format!(
                "{} ({})",
                l.t("Hallazgos de auditoría", "Audit findings"),
                s.findings.len()
            ),
        );
        if s.findings.is_empty() {
            widgets::empty(
                ui,
                l.t(
                    "Ejecuta un análisis en la pestaña Auditoría",
                    "Run an analysis in the Audit tab",
                ),
            );
            return;
        }
        if s.findings.iter().any(Finding::is_reviewed) {
            let count = |k| s.findings.iter().filter(|f| f.status == k).count();
            let parts: Vec<String> = ReviewStatus::ALL
                .into_iter()
                .filter(|&k| count(k) > 0)
                .map(|k| format!("{}: {}", k.name(l), thousands(count(k))))
                .collect();
            let text = RichText::new(parts.join(" · ")).size(11.0).color(t.text2);
            ui.add(egui::Label::new(text).wrap());
        }
        let (mut open, mut pin, mut status) = (None, None, None);
        // Los fijados aparecen siempre al principio, y el abierto no se pierde.
        let active = self.forms.review.open.clone();
        let is_open = |f: &Finding| active.as_ref().is_some_and(|a| review::same(a, f));
        let mut order: Vec<usize> = (0..s.findings.len()).collect();
        order.sort_by_key(|&i| !s.findings[i].pinned);
        if let Some(k) = order.iter().position(|&i| is_open(&s.findings[i])) {
            if k >= MAX_FINDINGS {
                let i = order.remove(k);
                order.insert(0, i);
            }
        }
        for &i in order.iter().take(MAX_FINDINGS) {
            let f = s.findings[i].clone();
            let expanded = is_open(&f);
            let mut head = 0.0;
            let r = Frame::new()
                .fill(t.card)
                .stroke(egui::Stroke::new(
                    1.0,
                    if expanded { t.muted } else { t.border },
                ))
                .corner_radius(theme::RADIUS)
                .inner_margin(Margin::symmetric(9, 6))
                .show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    ui.spacing_mut().item_spacing.y = 1.0;
                    ui.horizontal(|ui| {
                        ui.label(
                            RichText::new(finding_name(f.kind, l))
                                .size(10.5)
                                .color(t.warn_text()),
                        );
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            let hint = if f.pinned {
                                l.t("Desfijar", "Unpin")
                            } else {
                                l.t("Fijar", "Pin")
                            };
                            if Btn::icon(Icon::Pin)
                                .active(f.pinned)
                                .height(19.0)
                                .hint(hint)
                                .show(ui)
                                .clicked()
                            {
                                pin = Some(i);
                            }
                            if !expanded && !f.status.is_pending() {
                                ui.label(status_text(f.status, &t, l));
                            }
                        });
                    });
                    ui.add(egui::Label::new(finding_title(g, &f, l)).truncate());
                    ui.add(
                        egui::Label::new(
                            RichText::new(details_text(&f, l)).size(10.5).color(t.text2),
                        )
                        .truncate(),
                    );
                    if expanded {
                        head = ui.cursor().top();
                        ui.add_space(5.0);
                        let w = ui.available_width();
                        if let Some(k) = self.status_combo(ui, &f, i, w) {
                            status = Some((i, k));
                        }
                        ui.add_space(4.0);
                        let target = Target::Finding(Box::new(Finding {
                            // La nota sigue siendo suya aunque cambie el resto.
                            note: String::new(),
                            status: ReviewStatus::Pending,
                            pinned: false,
                            ..f.clone()
                        }));
                        self.note_field(ui, s, target, &f.note);
                    } else if !f.note.is_empty() {
                        let text = RichText::new(f.note.replace('\n', " "));
                        ui.add(egui::Label::new(text.size(11.0).italics()).truncate());
                    }
                })
                .response;
            // La zona de clic no cubre el botón de fijar ni los campos abiertos.
            let mut area = r.rect.with_max_x(r.rect.right() - 34.0);
            if expanded {
                area.set_bottom(head);
            }
            let body = ui.interact(
                area,
                ui.scope_id().with(("open-finding", i)),
                Sense::click(),
            );
            if body.on_hover_cursor(CursorIcon::PointingHand).clicked() {
                open = Some(i);
            }
        }
        if s.findings.len() > MAX_FINDINGS
            && Btn::new(l.t("Ver todos en la tabla", "See all in the table"))
                .kind(Kind::Ghost)
                .show(ui)
                .clicked()
        {
            self.settings.drawer_open = true;
            self.table.tab = crate::panels::drawer::Tab::Findings;
        }
        if let Some((i, k)) = status {
            s.review_finding(i, k);
        } else if let Some(i) = pin {
            self.pin(s, i);
        } else if let Some(i) = open {
            self.show_finding(s, i);
        }
    }

    pub fn saved_views(&mut self, ui: &mut Ui, s: &mut SharedGraphState) {
        let l = self.lang();
        let t = Tokens::of(ui);
        section(ui, l.t("Vistas guardadas", "Saved views"));
        ui.horizontal(|ui| {
            let w = ui.available_width() - 36.0;
            ui.add(
                TextEdit::singleline(&mut self.forms.bookmark)
                    .hint_text(l.t("Nombre", "Name"))
                    .desired_width(w - 8.0),
            );
            let hint = l.t(
                "Guardar encuadre, filtros, estilo, aislamiento y modo. Con el nombre de otra vista, la sustituye",
                "Save framing, filters, style, isolation and mode. Using the name of another view replaces it",
            );
            if Btn::icon(Icon::Bookmark)
                .kind(Kind::Normal)
                .hint(hint)
                .show(ui)
                .clicked()
            {
                self.exec(s, Cmd::Bookmark);
            }
        });
        let (mut remove, mut show) = (None, None);
        for i in 0..s.bookmarks.len() {
            let b = &mut s.bookmarks[i];
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 4.0;
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if Btn::icon(Icon::Trash)
                        .hint(l.t("Eliminar", "Delete"))
                        .show(ui)
                        .clicked()
                    {
                        remove = Some(i);
                    }
                    if Btn::icon(Icon::Export)
                        .active(b.in_report)
                        .hint(l.t("Incluir en el informe", "Include in the report"))
                        .show(ui)
                        .clicked()
                    {
                        b.in_report = !b.in_report;
                        s.dirty = true;
                    }
                    let hint = match &b.state {
                        Some(v) => describe(v, l)
                            .iter()
                            .map(|(k, v)| format!("{k}: {v}"))
                            .collect::<Vec<_>>()
                            .join("\n"),
                        None => l
                            .t("Solo encuadre del grafo", "Graph framing only")
                            .to_owned(),
                    };
                    let map = b.state.as_ref().is_some_and(|v| v.map);
                    let mut x = Btn::new(&b.name).full().hint(&hint);
                    if map {
                        x = x.with(Icon::Map);
                    }
                    if x.show(ui).clicked() {
                        show = Some(i);
                    }
                });
            });
        }
        if s.bookmarks.iter().any(|b| b.in_report) {
            let n = s.bookmarks.iter().filter(|b| b.in_report).count();
            let text = format!("{}: {n}", l.t("En el informe", "In the report"));
            ui.label(RichText::new(text).size(11.0).color(t.muted));
        }
        if let Some(i) = remove {
            s.bookmarks.remove(i);
            s.dirty = true;
        } else if let Some(i) = show {
            self.exec(s, Cmd::View(i));
        }
    }

    /// Recupera una vista guardada completa.
    pub fn show_saved(&mut self, s: &mut SharedGraphState, i: usize) {
        let Some((center, zoom)) = s.apply_view(i) else {
            return;
        };
        self.refresh(s);
        self.camera.fly_to(center, zoom);
        self.auto_fit = false;
        let missing = |c: &String| {
            let g = s.graph.as_ref();
            g.is_some_and(|g| g.nodes.data(c).is_none() && g.edges.data(c).is_none())
        };
        let style = &s.style;
        let used = [&style.color_by, &style.size_by, &style.width_by];
        if let Some(c) = used.into_iter().flatten().find(|c| missing(c)) {
            let l = self.lang();
            let name = names::column(c, l);
            self.notify(format!(
                "{} «{name}»",
                l.t(
                    "La vista usa un dato sin calcular:",
                    "The view uses data not computed yet:"
                )
            ));
        }
    }

    /// Prepara las vistas elegidas para el informe, con su imagen si se pide.
    /// Deja la vista actual exactamente como estaba.
    pub fn report_views(
        &mut self,
        s: &mut SharedGraphState,
        images: bool,
    ) -> Vec<(ReportView, Option<Shot>)> {
        let l = self.lang();
        let list: Vec<_> = s
            .bookmarks
            .iter()
            .filter(|b| b.in_report)
            .cloned()
            .collect();
        if list.is_empty() {
            return Vec::new();
        }
        let mut now = graphaxis_core::view::CameraBookmark {
            name: String::new(),
            center: self.camera.center,
            zoom: self.camera.zoom,
            state: Some(Box::new(ViewState {
                filters: s.filters.clone(),
                style: s.style.clone(),
                isolated: None,
                map: s.map_mode,
            })),
            in_report: false,
        };
        let (isolated, map) = (s.isolated.clone(), s.map_mode);
        let (selection, edge) = (std::mem::take(&mut s.selection), s.selected_edge.take());
        let (focus, dirty) = (std::mem::take(&mut s.focus), s.dirty);
        let (camera, auto_fit) = (self.camera, self.auto_fit);
        let mut out = Vec::new();
        for b in &list {
            // Un marcador antiguo se dibuja con el estilo que haya ahora.
            let mut b = b.clone();
            if b.state.is_none() {
                now.state.as_mut().unwrap().map = false;
                b.state.clone_from(&now.state);
            }
            s.show_view(&b);
            self.refresh(s);
            self.camera.fly_to(b.center, b.zoom);
            self.camera.jump();
            self.refresh(s);
            let mut rows = describe(b.state.as_ref().unwrap(), l);
            let m = &s.masks;
            let (n, e) = s.graph.as_ref().map_or((0, 0), |g| {
                let v = m.view(&g.topo);
                (v.nodes.count(), v.edges.count())
            });
            rows.push((l.t("Visible", "Visible").into(), names::both(n, e, l)));
            let shot = images.then(|| self.shot(s, 1.5));
            let name = b.name;
            out.push((
                ReportView {
                    name,
                    rows,
                    png: None,
                },
                shot,
            ));
        }
        now.state.as_mut().unwrap().map = map;
        s.show_view(&now);
        s.set_isolated(isolated);
        (s.selection, s.selected_edge, s.focus, s.dirty) = (selection, edge, focus, dirty);
        self.refresh(s);
        (self.camera, self.auto_fit) = (camera, auto_fit);
        out
    }
}

pub fn status_text(k: ReviewStatus, t: &Tokens, l: Lang) -> RichText {
    let r = RichText::new(k.name(l))
        .size(10.5)
        .color(status_color(k, t));
    if k == ReviewStatus::Dismissed {
        r.strikethrough()
    } else {
        r
    }
}

/// Nota guardada de un elemento.
fn note_of(g: &Graph, on: On, row: u32) -> String {
    let t = if on == On::Edges { &g.edges } else { &g.nodes };
    t.data(column::NOTE).map_or(String::new(), |c| c.text(row))
}
