//! Cajón inferior: tablas virtuales de nodos, aristas, hallazgos y registro MCP.

use crate::{
    app::{finding_title, App, Cmd},
    compare::{fields_text, item_name, plural, tint},
    edit::Role,
    editors::expected,
    export::Format,
    icons::Icon,
    interact::select_all,
    names,
    panels::{
        inspector::{cell, role_name, shortest},
        status::thousands,
    },
    theme::{self, Tokens},
    widgets::{self, combo, menu_item, tabs, Btn, Kind},
};
use egui::{
    vec2, Align, Align2, Frame, Id, Key as Press, Layout, Margin, Modifiers, RichText, ScrollArea,
    Sense, Stroke, StrokeKind, TextEdit, Ui,
};
use egui_extras::{Column, TableBuilder};
use graphaxis_algo::report::{details_text, finding_name, fmt_num};
use graphaxis_core::{
    compare::{Change, Item},
    edit::On,
    sheet::Field,
    view::Lang,
    ColumnData, ColumnType, Graph, Value,
};
use graphaxis_mcp::SharedGraphState;
use std::sync::Arc;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Tab {
    #[default]
    Nodes,
    Edges,
    Findings,
    /// Enlaces sugeridos.
    Links,
    /// Posibles duplicados.
    Duplicates,
    /// Nodos sin ubicación.
    Places,
    /// Comparación con otro grafo.
    Changes,
    Log,
}

/// Criterio de ordenación: identificador, extremos, peso o columna.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
enum Sort {
    #[default]
    None,
    Id,
    Target,
    Weight,
    Column(String),
}

#[derive(Default)]
pub struct TableState {
    pub tab: Tab,
    query: String,
    sort: [(Sort, bool); 2],
    active_only: bool,
    rows: Vec<u32>,
    key: Option<Key>,
    /// Nodo que debe hacerse visible en la tabla.
    pub reveal: Option<u32>,
    /// Conserva las filas mostradas tras editar, para que la celda en curso no
    /// salte de sitio.
    pub keep_order: bool,
    /// Celda elegida.
    active: Option<(u32, Field)>,
    /// La celda elegida pasa a edición en cuanto se dibuje.
    pending_edit: bool,
    editing: Option<Draft>,
    /// Tipo de cambio que se lista en una comparación.
    change: Option<Change>,
}

/// Celda que se está escribiendo.
struct Draft {
    row: u32,
    field: Field,
    text: String,
    error: Option<String>,
    opened: bool,
    /// Fila siguiente, a la que pasa `Tab` al acabar la actual.
    below: Option<u32>,
}

/// Qué hacer al terminar de dibujar la tabla.
enum Act {
    Pick(u32, bool),
    Edit(u32, Field),
    ReadOnly,
    Run(Cmd),
}

/// Todo aquello de lo que depende la lista de filas.
#[derive(PartialEq)]
struct Key {
    tab: Tab,
    query: String,
    sort: (Sort, bool),
    column: usize,
    version: u64,
}

impl TableState {
    fn refresh(&mut self, s: &SharedGraphState, g: &Graph) {
        let edges = self.tab == Tab::Edges;
        let sort = self.sort[usize::from(edges)].clone();
        let table = if edges { &g.edges } else { &g.nodes };
        let data = match &sort.0 {
            Sort::Column(c) => table.data(c),
            _ => None,
        };
        let key = Key {
            tab: self.tab,
            query: self.query.clone(),
            column: data.map_or(0, |c| Arc::as_ptr(c) as usize),
            // Las máscaras solo influyen cuando se ocultan las filas inactivas.
            version: if self.active_only {
                s.version
            } else {
                s.graph_revision
            },
            sort: sort.clone(),
        };
        if self.key.as_ref() == Some(&key) {
            return;
        }
        let n = if edges {
            g.edge_count()
        } else {
            g.node_count()
        };
        // Tras editar una celda se mantiene el orden hasta el próximo cambio.
        let same_view = self
            .key
            .as_ref()
            .is_some_and(|k| (k.tab, &k.query, &k.sort) == (key.tab, &key.query, &key.sort));
        self.key = Some(key);
        if std::mem::take(&mut self.keep_order) && same_view {
            self.rows.retain(|&r| (r as usize) < n);
            let shown = graphaxis_core::BitSet::from_indices(n, self.rows.iter().copied());
            // Lo recién creado se añade al final.
            let fresh = (0..n as u32)
                .rev()
                .take(20_000)
                .take_while(|&r| !shown.get(r));
            let mut fresh: Vec<u32> = fresh.collect();
            fresh.reverse();
            self.rows.append(&mut fresh);
            return;
        }
        let q = self.query.trim().to_lowercase();
        let has = |x: &str| x.to_lowercase().contains(&q);
        let texts: Vec<&ColumnData> = table
            .attributes()
            .map(|c| &*c.data)
            .filter(|c| matches!(c, ColumnData::Text(_)))
            .collect();
        let end = |e: u32, target: bool| {
            let v = if target {
                &g.topo.edge_targets
            } else {
                &g.topo.edge_sources
            };
            v[e as usize]
        };
        self.rows = (0..n as u32)
            .filter(|&i| {
                let active = if edges {
                    s.masks.is_edge_active(i)
                        && s.masks.is_node_active(end(i, false))
                        && s.masks.is_node_active(end(i, true))
                } else {
                    s.masks.is_node_active(i)
                };
                if self.active_only && !active {
                    return false;
                }
                if q.is_empty() {
                    return true;
                }
                let own = if edges {
                    has(g.label(end(i, false))) || has(g.label(end(i, true)))
                } else {
                    has(g.id(i)) || has(g.label(i))
                };
                own || texts.iter().any(|c| !c.is_null(i) && has(&c.text(i)))
            })
            .collect();
        let asc = sort.1;
        let dir = |o: std::cmp::Ordering| if asc { o } else { o.reverse() };
        match (&sort.0, data) {
            (Sort::None, _) => {}
            (Sort::Id, _) if edges => self
                .rows
                .sort_by(|&a, &b| dir(g.label(end(a, false)).cmp(g.label(end(b, false))))),
            (Sort::Id, _) => self.rows.sort_by(|&a, &b| dir(g.id(a).cmp(g.id(b)))),
            (Sort::Target, _) => self
                .rows
                .sort_by(|&a, &b| dir(g.label(end(a, true)).cmp(g.label(end(b, true))))),
            (Sort::Weight, _) => {
                let w = &g.topo.edge_weights;
                self.rows
                    .sort_by(|&a, &b| dir(w[a as usize].total_cmp(&w[b as usize])));
            }
            (Sort::Column(_), Some(c)) => {
                // Los valores ausentes van al final en ambos sentidos.
                self.rows.sort_by(|&a, &b| {
                    c.is_null(a).cmp(&c.is_null(b)).then_with(|| {
                        dir(match (c.num(a), c.num(b)) {
                            (Some(x), Some(y)) => x.total_cmp(&y),
                            _ => c.text(a).cmp(&c.text(b)),
                        })
                    })
                });
            }
            (Sort::Column(_), None) => {}
        }
    }

    /// Tipo de elementos de la pestaña, si es una tabla de datos.
    fn on(&self) -> Option<On> {
        match self.tab {
            Tab::Nodes => Some(On::Nodes),
            Tab::Edges => Some(On::Edges),
            _ => None,
        }
    }

    /// Deja de editar o de tener una celda elegida; `false` si no había nada.
    pub fn cancel(&mut self) -> bool {
        self.editing.take().is_some() | self.active.take().is_some()
    }

    /// Edita el identificador de un nodo recién creado.
    pub fn begin_new(&mut self, u: u32) {
        self.tab = Tab::Nodes;
        self.query.clear();
        self.keep_order = true;
        self.active = Some((u, Field::Id));
        self.reveal = Some(u);
        self.pending_edit = true;
    }

    fn begin(&mut self, g: &Graph, on: On, row: u32, field: Field) {
        self.active = Some((row, field.clone()));
        let at = self.rows.iter().position(|&r| r == row);
        let below = at.and_then(|i| self.rows.get(i + 1).copied());
        self.editing = Some(Draft {
            text: value(g, on, row, &field).text(),
            row,
            field,
            error: None,
            opened: false,
            below,
        });
    }

    /// Texto de la celda elegida.
    pub fn copy(&self, s: &SharedGraphState, l: Lang) -> Option<String> {
        let (on, g) = (self.on()?, s.graph.as_ref()?);
        let (row, f) = self.active.as_ref()?;
        Some(match f {
            Field::Metric(c) => {
                let t = if on == On::Edges { &g.edges } else { &g.nodes };
                cell(t.data(c)?, *row, l)
            }
            _ => value(g, on, *row, f).text(),
        })
    }

    /// Orden que pega un rango a partir de la celda elegida.
    pub fn paste(&self, s: &SharedGraphState, text: &str) -> Option<Cmd> {
        let (on, g) = (self.on()?, s.graph.as_ref()?);
        let (row, f) = self.active.as_ref()?;
        let at = self.rows.iter().position(|r| r == row)?;
        let all = fields(g, on);
        let from = all.iter().position(|x| x == f)?;
        // Las métricas son de solo lectura: el rango pasa por encima.
        let cols = all[from..]
            .iter()
            .filter(|f| f.editable())
            .cloned()
            .collect();
        Some(Cmd::PasteCells(
            on,
            self.rows[at..].to_vec(),
            cols,
            text.to_owned(),
        ))
    }

    fn click(&mut self, col: Sort, text: bool) {
        let s = &mut self.sort[usize::from(self.tab == Tab::Edges)];
        // Primer clic: los textos de la A a la Z y los números de mayor a menor.
        *s = if s.0 == col { (col, !s.1) } else { (col, text) };
    }
}

pub const ROW: f32 = 22.0;

/// Columnas de una tabla en el orden en que se muestran.
fn fields(g: &Graph, on: On) -> Vec<Field> {
    let (mut v, t) = match on {
        On::Nodes => (vec![Field::Id], &g.nodes),
        On::Edges => (vec![Field::Source, Field::Target, Field::Weight], &g.edges),
    };
    let label = g.label_col.as_deref().filter(|_| on == On::Nodes);
    v.extend(label.map(|c| Field::Attribute(c.to_owned())));
    // Las métricas van delante: es lo que se acaba de calcular.
    v.extend(t.metrics().map(|c| Field::Metric(c.name.to_string())));
    // Una columna «weight» importada repite el peso, que ya tiene la suya.
    let twin = (on == On::Edges).then_some("weight");
    let hidden = |c: &str| Some(c) == label || Some(c) == twin;
    let rest = t.attributes().filter(|c| !hidden(&c.name));
    v.extend(rest.map(|c| Field::Attribute(c.name.to_string())));
    v
}

/// Contenido editable de una celda.
fn value(g: &Graph, on: On, row: u32, f: &Field) -> Value {
    let i = row as usize;
    let t = if on == On::Edges { &g.edges } else { &g.nodes };
    match f {
        Field::Id => Value::Text(g.id(row).to_owned()),
        Field::Source => Value::Text(g.id(g.topo.edge_sources[i]).to_owned()),
        Field::Target => Value::Text(g.id(g.topo.edge_targets[i]).to_owned()),
        Field::Weight => Value::Float(shortest(g.topo.edge_weights[i])),
        Field::Attribute(c) | Field::Metric(c) => t.data(c).map_or(Value::Null, |d| d.value(row)),
    }
}

/// Comprueba lo escrito antes de aceptarlo.
fn problem(g: &Graph, on: On, row: u32, f: &Field, text: &str, l: Lang) -> Option<String> {
    let x = text.trim();
    let t = if on == On::Edges { &g.edges } else { &g.nodes };
    match f {
        Field::Id if x.is_empty() => {
            Some(l.t("Escribe un identificador", "Type an identifier").into())
        }
        Field::Id => g.ids.find(x).is_some_and(|v| v != row).then(|| {
            l.t(
                "Ese identificador ya existe",
                "That identifier already exists",
            )
            .into()
        }),
        Field::Source | Field::Target => g.ids.find(x).is_none().then(|| {
            l.t(
                "No existe ningún nodo con ese identificador",
                "No node has that identifier",
            )
            .into()
        }),
        Field::Weight => graphaxis_core::cell::parse_number(x)
            .is_none()
            .then(|| expected(ColumnType::Float, l).into()),
        Field::Attribute(c) => {
            let ty = t.data(c)?.column_type();
            ty.parse(text).is_none().then(|| expected(ty, l).into())
        }
        Field::Metric(_) => None,
    }
}

impl App {
    pub fn drawer(&mut self, ui: &mut Ui, s: &mut SharedGraphState) {
        let l = self.lang();
        let t = Tokens::of(ui);
        let n = |x: usize| {
            if x == 0 {
                String::new()
            } else {
                format!(" ({})", thousands(x))
            }
        };
        if s.compare.is_none() && self.table.tab == Tab::Changes {
            self.table.tab = Tab::Nodes;
        }
        let mut items = vec![
            (Tab::Nodes, l.t("Nodos", "Nodes").to_owned()),
            (Tab::Edges, l.t("Aristas", "Edges").to_owned()),
            (
                Tab::Findings,
                format!("{}{}", l.t("Hallazgos", "Findings"), n(s.findings.len())),
            ),
            (
                Tab::Log,
                format!("{}{}", l.t("Registro MCP", "MCP log"), n(s.log.len())),
            ),
        ];
        let (links, pairs) = (s.relations.links.len(), s.relations.duplicates.len());
        let lost = self.map.as_ref().map_or(0, |m| m.missing.len());
        let extra = [
            (Tab::Links, l.t("Sugerencias", "Suggestions"), links),
            (Tab::Duplicates, l.t("Duplicados", "Duplicates"), pairs),
            (Tab::Places, l.t("Ubicaciones", "Locations"), lost),
        ];
        let mut at = 3;
        for (tab, name, k) in extra {
            if k > 0 || self.table.tab == tab {
                items.insert(at, (tab, format!("{name}{}", n(k))));
                at += 1;
            }
        }
        if let Some(c) = &s.compare {
            let text = format!(
                "{}{}",
                l.t("Comparación", "Comparison"),
                n(c.result.items.len())
            );
            items.insert(at, (Tab::Changes, text));
        }
        Frame::new()
            .inner_margin(Margin::symmetric(8, 0))
            .show(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.set_height(31.0);
                    ui.spacing_mut().item_spacing.x = 4.0;
                    let full = ui.available_width();
                    egui::ScrollArea::horizontal()
                        .max_width(full - 40.0)
                        .scroll_bar_visibility(egui::scroll_area::ScrollBarVisibility::AlwaysHidden)
                        .show(ui, |ui| tabs(ui, &mut self.table.tab, &items));
                    // Con poco sitio se prescinde primero de lo accesorio.
                    let room = ui.available_width();
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if Btn::icon(Icon::Down)
                            .hint(l.t("Ocultar tabla", "Hide table"))
                            .show(ui)
                            .clicked()
                        {
                            self.settings.drawer_open = false;
                        }
                        if matches!(self.table.tab, Tab::Nodes | Tab::Edges) {
                            let wide = room > 545.0;
                            if room > 330.0 {
                                ui.add(
                                    TextEdit::singleline(&mut self.table.query)
                                        .hint_text(if wide {
                                            l.t("Buscar en la tabla", "Search table")
                                        } else {
                                            l.t("Buscar", "Search")
                                        })
                                        .desired_width(if wide { 180.0 } else { 96.0 }),
                                );
                            }
                            if room > 445.0 {
                                widgets::check(
                                    ui,
                                    &mut self.table.active_only,
                                    l.t("Solo activos", "Active only"),
                                );
                            }
                            if wide {
                                ui.label(
                                    RichText::new(thousands(self.table.rows.len()))
                                        .font(theme::mono(11.0))
                                        .color(t.text2),
                                );
                            }
                            if s.graph.is_some() && room > 210.0 {
                                self.row_buttons(ui, s);
                            }
                        } else if self.table.tab == Tab::Links && room > 330.0 {
                            self.link_buttons(ui, s);
                        } else if self.table.tab == Tab::Places && room > 330.0 && s.graph.is_some()
                        {
                            self.place_buttons(ui, s);
                        } else if self.table.tab == Tab::Changes && room > 330.0 {
                            self.change_buttons(ui);
                        } else if self.table.tab == Tab::Log
                            && !s.log.is_empty()
                            && Btn::new(l.t("Vaciar", "Clear"))
                                .kind(Kind::Ghost)
                                .show(ui)
                                .clicked()
                        {
                            s.log.clear();
                        }
                    });
                });
            });
        ui.painter().hline(
            ui.max_rect().x_range(),
            ui.cursor().top() - 4.0,
            Stroke::new(1.0, t.border),
        );
        ui.add_space(-3.0);
        let Some(g) = s.graph.clone() else {
            if self.table.tab == Tab::Log {
                self.log_table(ui, s);
            } else {
                widgets::empty(ui, l.t("Sin datos cargados", "No data loaded"));
            }
            return;
        };
        match self.table.tab {
            Tab::Nodes => self.data_table(ui, s, &g, On::Nodes),
            Tab::Edges => self.data_table(ui, s, &g, On::Edges),
            Tab::Findings => self.finding_table(ui, s, &g),
            Tab::Links => self.link_table(ui, s, &g),
            Tab::Duplicates => self.duplicate_table(ui, s, &g),
            Tab::Places => self.place_table(ui, s, &g),
            Tab::Changes => self.change_table(ui, s, &g),
            Tab::Log => self.log_table(ui, s),
        }
    }

    fn change_buttons(&mut self, ui: &mut Ui) {
        let l = self.lang();
        if Btn::new(l.t("Cerrar", "Close"))
            .with(Icon::Close)
            .kind(Kind::Ghost)
            .height(24.0)
            .hint(l.t("Terminar la comparación", "End the comparison"))
            .show(ui)
            .clicked()
        {
            self.later(Cmd::CloseCompare);
        }
        if Btn::new("CSV")
            .with(Icon::Export)
            .kind(Kind::Ghost)
            .height(24.0)
            .hint(l.t("Exportar los cambios", "Export the changes"))
            .show(ui)
            .clicked()
        {
            self.later(Cmd::ExportAs(Format::ChangesCsv));
        }
        let mut items = vec![(None, l.t("Todo", "All").to_owned())];
        items.extend(Change::ALL.map(|c| (Some(c), plural(c, l).to_owned())));
        combo(ui, "change", &mut self.table.change, &items, 130.0);
    }

    fn change_table(&mut self, ui: &mut Ui, s: &mut SharedGraphState, g: &Graph) {
        let l = self.lang();
        let t = Tokens::of(ui);
        let Some(c) = s.compare.clone() else { return };
        let want = self.table.change;
        let rows: Vec<&Item> = c
            .result
            .items
            .iter()
            .filter(|i| want.is_none_or(|w| i.change == w))
            .collect();
        // Los campos que solo tiene un lado explican cambios en todas las filas.
        if !c.result.columns.is_empty() {
            let list = |here: bool| {
                let it = c.result.columns.iter().filter(|x| x.2 == here);
                let v: Vec<String> = it.map(|x| names::column(&x.1, l)).collect();
                v.join(", ")
            };
            let (new, gone) = (list(true), list(false));
            let mut text = String::new();
            if !new.is_empty() {
                text = format!("{}: {new}", l.t("Campos añadidos", "Added fields"));
            }
            if !gone.is_empty() {
                let sep = if text.is_empty() { "" } else { " · " };
                text += &format!(
                    "{sep}{}: {gone}",
                    l.t("Campos eliminados", "Removed fields")
                );
            }
            ui.horizontal(|ui| {
                ui.add_space(10.0);
                ui.add(egui::Label::new(RichText::new(text).size(11.5).color(t.text2)).truncate());
            });
        }
        if rows.is_empty() {
            let text = if c.result.items.is_empty() {
                l.t(
                    "Los nodos y las aristas son iguales",
                    "Nodes and edges are the same",
                )
            } else {
                l.t("No hay cambios de este tipo", "No changes of this kind")
            };
            widgets::empty(ui, text);
            return;
        }
        let mut open = None;
        let h = ui.available_height();
        builder(ui, "changes", h)
            .column(Column::initial(120.0).clip(true))
            .column(Column::initial(70.0).clip(true))
            .column(Column::initial(280.0).clip(true))
            .column(Column::remainder().clip(true))
            .header(24.0, |mut h| {
                for x in [
                    l.t("Cambio", "Change"),
                    l.t("Tipo", "Type"),
                    l.t("Elemento", "Item"),
                    l.t("Detalle", "Details"),
                ] {
                    h.col(|ui| title(ui, x));
                }
            })
            .body(|body| {
                body.rows(ROW, rows.len(), |mut row| {
                    let i = rows[row.index()];
                    row.col(|ui| {
                        widgets::swatch(ui, tint(i.change, &t));
                        ui.label(RichText::new(i.change.name(l)).size(12.0));
                    });
                    let kind = match i.on {
                        On::Nodes => l.t("Nodo", "Node"),
                        On::Edges => l.t("Arista", "Edge"),
                    };
                    row.col(|ui| text(ui, kind, false, true, false));
                    row.col(|ui| text(ui, &item_name(g, &c.other, i), false, false, false));
                    row.col(|ui| text(ui, &fields_text(&i.fields, l), true, false, false));
                    if row.response().clicked() {
                        open = Some(i.clone());
                    }
                });
            });
        if let Some(i) = open {
            self.show_change(s, &i);
        }
    }

    /// Añadir filas y campos desde la cabecera del cajón.
    fn row_buttons(&mut self, ui: &mut Ui, s: &mut SharedGraphState) {
        let l = self.lang();
        let Some(on) = self.table.on() else { return };
        let (row, cmd) = match on {
            On::Nodes => (l.t("Nodo", "Node"), Cmd::AddRow),
            On::Edges => (l.t("Arista", "Edge"), Cmd::NewEdge),
        };
        for (text, hint, cmd) in [
            (
                l.t("Campo", "Field"),
                l.t("Añadir campo", "Add field"),
                Cmd::Column(on, None),
            ),
            (row, l.t("Añadir fila", "Add row"), cmd),
        ] {
            if Btn::new(text)
                .with(Icon::New)
                .kind(Kind::Ghost)
                .height(24.0)
                .hint(hint)
                .show(ui)
                .clicked()
            {
                self.exec(s, cmd);
            }
        }
    }

    fn header(&mut self, ui: &mut Ui, g: &Graph, on: On, f: &Field) {
        let l = self.lang();
        let t = Tokens::of(ui);
        let table = if on == On::Edges { &g.edges } else { &g.nodes };
        let column = |c: &str| {
            let name = names::column(c, l);
            match role_name(g, on, c, l) {
                Some(r) if r != name => format!("{name} · {r}"),
                _ => name,
            }
        };
        let (name, col, right) = match f {
            Field::Id => ("ID".to_owned(), Sort::Id, false),
            Field::Source => (l.t("Origen", "Source").into(), Sort::Id, false),
            Field::Target => (l.t("Destino", "Target").into(), Sort::Target, false),
            Field::Weight => (l.t("Peso", "Weight").into(), Sort::Weight, true),
            Field::Attribute(c) | Field::Metric(c) => (
                column(c),
                Sort::Column(c.clone()),
                table.data(c).is_some_and(|d| d.is_numeric()),
            ),
        };
        let (cur, asc) = self.table.sort[usize::from(on == On::Edges)].clone();
        let sorted = cur == col;
        let (r, resp) = ui.allocate_exact_size(vec2(ui.available_width(), 22.0), Sense::click());
        let c = if sorted || resp.hovered() {
            t.text
        } else {
            t.text2
        };
        let g2 = widgets::elide(ui, &name, theme::strong(11.0), c, r.width() - 14.0);
        let x = if right {
            r.right() - g2.size().x - if sorted { 13.0 } else { 0.0 }
        } else {
            r.left()
        };
        let w = g2.size().x;
        ui.painter()
            .galley(egui::pos2(x, r.center().y - g2.size().y / 2.0), g2, c);
        if sorted {
            let i = egui::Rect::from_center_size(
                egui::pos2(x + w + 8.0, r.center().y),
                vec2(10.0, 10.0),
            );
            crate::icons::paint(
                ui.painter(),
                i,
                if asc { Icon::Up } else { Icon::Down },
                t.accent_text,
            );
        }
        let hint = match f {
            Field::Metric(_) => l.t(
                "Métrica calculada (solo lectura)",
                "Computed metric (read-only)",
            ),
            _ => l.t(
                "Clic derecho para gestionar los campos",
                "Right-click to manage fields",
            ),
        };
        resp.context_menu(|ui| self.header_menu(ui, g, on, f));
        if resp.on_hover_text(format!("{name}\n{hint}")).clicked() {
            self.table.click(col, !right);
        }
    }

    fn header_menu(&mut self, ui: &mut Ui, g: &Graph, on: On, f: &Field) {
        let l = self.lang();
        ui.set_width(220.0);
        ui.spacing_mut().item_spacing.y = 1.0;
        let mut run = None;
        let mut item = |ui: &mut Ui, icon, text: &str, danger: bool, cmd: Cmd| {
            if menu_item(ui, icon, text, "", danger) {
                run = Some(cmd);
            }
        };
        if let Field::Attribute(c) = f {
            let text = l.t("Cambiar nombre o tipo…", "Change name or type…");
            item(
                ui,
                Icon::Edit,
                text,
                false,
                Cmd::Column(on, Some(c.clone())),
            );
            let table = if on == On::Edges { &g.edges } else { &g.nodes };
            let ty = table.data(c).map(|d| d.column_type());
            for (role, now, fits, es, en) in [
                (
                    Role::Label,
                    &g.label_col,
                    on == On::Nodes && ty == Some(ColumnType::Text),
                    "Usar como etiqueta",
                    "Use as label",
                ),
                (
                    Role::Category,
                    &g.category_col,
                    on == On::Nodes,
                    "Usar como categoría",
                    "Use as category",
                ),
                (
                    Role::Date,
                    &g.timestamp_col,
                    on == On::Edges && ty == Some(ColumnType::Timestamp),
                    "Usar como fecha",
                    "Use as timestamp",
                ),
            ] {
                if !fits {
                    continue;
                }
                let is = now.as_ref() == Some(c);
                let icon = if is { Icon::Check } else { Icon::Label };
                let next = (!is).then(|| c.clone());
                item(ui, icon, l.t(es, en), false, Cmd::Role(role, next));
            }
        }
        let text = l.t("Añadir campo…", "Add field…");
        item(ui, Icon::New, text, false, Cmd::Column(on, None));
        if let Field::Attribute(c) = f {
            ui.separator();
            let text = l.t("Borrar campo", "Delete field");
            item(
                ui,
                Icon::Trash,
                text,
                true,
                Cmd::RemoveColumn(on, c.clone()),
            );
        }
        if let Some(c) = run {
            self.later(c);
            ui.close();
        }
    }

    /// Tabla editable de nodos o de aristas.
    fn data_table(&mut self, ui: &mut Ui, s: &mut SharedGraphState, g: &Graph, on: On) {
        let l = self.lang();
        let edges = on == On::Edges;
        self.table.refresh(s, g);
        let cols = fields(g, on);
        // Una edición externa puede haber retirado la fila o la columna.
        let n = if edges {
            g.edge_count()
        } else {
            g.node_count()
        };
        let lost = |r: u32, f: &Field| r as usize >= n || !cols.contains(f);
        if self.table.active.as_ref().is_some_and(|(r, f)| lost(*r, f)) {
            self.table.cancel();
        }
        if std::mem::take(&mut self.table.pending_edit) {
            if let Some((r, f)) = self.table.active.clone() {
                self.table.begin(g, on, r, f);
            }
        }
        self.table_keys(ui, g, on, &cols);
        let table = if edges { &g.edges } else { &g.nodes };
        let selected = graphaxis_core::BitSet::from_indices(
            n,
            if edges {
                s.selected_edge.into_iter().collect::<Vec<_>>()
            } else {
                s.selection.clone()
            },
        );
        let reveal = self.table.reveal.take().filter(|_| !edges);
        let reveal = reveal.and_then(|u| self.table.rows.iter().position(|&r| r == u));
        let mut act = None;
        let mut draft = self.table.editing.take();
        let rows = std::mem::take(&mut self.table.rows);
        let active = self.table.active.clone();
        ScrollArea::horizontal()
            .id_salt(if edges { "edges-x" } else { "nodes-x" })
            .auto_shrink(false)
            .show(ui, |ui| {
                let h = ui.available_height();
                let mut b = builder(ui, if edges { "edges" } else { "nodes" }, h);
                for (i, f) in cols.iter().enumerate() {
                    let w = match (f, i) {
                        (Field::Source | Field::Target, _) => 150.0,
                        (Field::Id, _) => 130.0,
                        (Field::Attribute(c), 1) if g.label_col.as_ref() == Some(c) => 170.0,
                        _ => 112.0,
                    };
                    b = b.column(Column::initial(w).at_least(46.0).clip(true));
                }
                if let Some(r) = reveal {
                    b = b.scroll_to_row(r, None);
                }
                b.header(24.0, |mut h| {
                    for f in &cols {
                        h.col(|ui| self.header(ui, g, on, f));
                    }
                })
                .body(|body| {
                    body.rows(ROW, rows.len(), |mut row| {
                        let r = rows[row.index()];
                        let i = r as usize;
                        row.set_selected(selected.get(r));
                        let dim = if edges {
                            !s.masks.is_edge_active(r)
                        } else {
                            !s.masks.is_node_active(r)
                        };
                        for f in &cols {
                            let here = active.as_ref().is_some_and(|(x, y)| *x == r && y == f);
                            let (_, resp) = row.col(|ui| {
                                if here {
                                    if let Some(d) = draft.take() {
                                        draft = self.cell_editor(ui, g, on, &cols, d);
                                        return;
                                    }
                                    let t = Tokens::of(ui);
                                    ui.painter().rect_stroke(
                                        ui.max_rect().expand2(vec2(3.0, 0.0)),
                                        2.0,
                                        Stroke::new(1.0, t.accent),
                                        StrokeKind::Inside,
                                    );
                                }
                                match f {
                                    Field::Id => id_cell(ui, g, r, dim, l, &mut act),
                                    Field::Source | Field::Target => {
                                        let v = if *f == Field::Source {
                                            &g.topo.edge_sources
                                        } else {
                                            &g.topo.edge_targets
                                        };
                                        text(ui, g.label(v[i]), false, dim, false);
                                    }
                                    Field::Weight => {
                                        let w = fmt_num(g.topo.edge_weights[i].into());
                                        text(ui, &w, true, dim, true);
                                    }
                                    Field::Attribute(c) | Field::Metric(c) => {
                                        if let Some(d) = table.data(c) {
                                            let num = d.is_numeric();
                                            text(ui, &cell(d, r, l), num, dim, num);
                                        }
                                    }
                                }
                            });
                            if draft.is_some() && here {
                                continue;
                            }
                            if resp.double_clicked() {
                                act = Some(if f.editable() {
                                    Act::Edit(r, f.clone())
                                } else {
                                    Act::ReadOnly
                                });
                            } else if resp.clicked() && act.is_none() {
                                self.table.active = Some((r, f.clone()));
                                let add =
                                    resp.ctx.input(|i| i.modifiers.shift || i.modifiers.command);
                                act = Some(Act::Pick(r, add));
                            } else if resp.secondary_clicked() {
                                self.table.active = Some((r, f.clone()));
                                if !selected.get(r) {
                                    act = Some(Act::Pick(r, false));
                                }
                            }
                        }
                        let editable = active.clone().filter(|(x, f)| *x == r && f.editable());
                        row.response().context_menu(|ui| {
                            row_menu(ui, on, r, editable, g, l, &mut act);
                        });
                    });
                });
            });
        self.table.rows = rows;
        // El borrador se conserva aunque su fila no esté a la vista.
        if self.table.editing.is_none() {
            self.table.editing = draft;
        }
        match act {
            Some(Act::Pick(r, _)) if edges => {
                self.pick_edge(s, r);
                self.fly_edge(s, r);
            }
            Some(Act::Pick(r, add)) => {
                self.select(s, Some(r), add);
                // La fila ya está a la vista: no debe saltar.
                self.table.reveal = None;
            }
            Some(Act::Edit(r, f)) => self.table.begin(g, on, r, f),
            Some(Act::ReadOnly) => self.notify(l.t(
                "Las métricas calculadas son de solo lectura",
                "Computed metrics are read-only",
            )),
            Some(Act::Run(c)) => self.later(c),
            None => {}
        }
    }

    /// Teclas sobre la celda elegida cuando no se está escribiendo.
    fn table_keys(&mut self, ui: &Ui, g: &Graph, on: On, cols: &[Field]) {
        let Some((row, f)) = self.table.active.clone() else {
            return;
        };
        if self.table.editing.is_some() || self.dialog.is_some() || ui.ctx().text_edit_focused() {
            return;
        }
        let go = |k| ui.input_mut(|i| i.consume_key(Modifiers::NONE, k));
        if (go(Press::Enter) || go(Press::F2)) && f.editable() {
            self.table.begin(g, on, row, f);
            return;
        }
        let at = self.table.rows.iter().position(|&r| r == row);
        let col = cols.iter().position(|c| *c == f);
        let (Some(at), Some(col)) = (at, col) else {
            return;
        };
        let next = if go(Press::ArrowDown) {
            (at + 1, col)
        } else if go(Press::ArrowUp) {
            (at.wrapping_sub(1), col)
        } else if go(Press::ArrowRight) || go(Press::Tab) {
            (at, col + 1)
        } else if go(Press::ArrowLeft) {
            (at, col.wrapping_sub(1))
        } else {
            return;
        };
        if let (Some(&r), Some(c)) = (self.table.rows.get(next.0), cols.get(next.1)) {
            self.table.active = Some((r, c.clone()));
        }
    }

    /// Campo de texto sobre la celda. `Intro` confirma, `Esc` cancela y `Tab`
    /// confirma y pasa a la siguiente celda editable.
    fn cell_editor(
        &mut self,
        ui: &mut Ui,
        g: &Graph,
        on: On,
        cols: &[Field],
        mut d: Draft,
    ) -> Option<Draft> {
        let l = self.lang();
        let t = Tokens::of(ui);
        let id = Id::unique("graphaxis-cell-editor");
        let tab = ui.memory(|m| m.has_focus(id))
            && ui.input_mut(|i| i.consume_key(Modifiers::NONE, Press::Tab));
        let color = if d.error.is_some() {
            t.alert_text()
        } else {
            t.text
        };
        let area = ui.max_rect();
        let r = ui.put(
            area,
            TextEdit::singleline(&mut d.text)
                .id(id)
                .font(egui::FontId::proportional(12.0))
                .text_color(color)
                .align(Align2::LEFT_CENTER)
                .margin(Margin::symmetric(3, 2)),
        );
        if !d.opened {
            d.opened = true;
            r.request_focus();
            r.scroll_to_me(None);
            select_all(ui, id, &d.text);
            return Some(d);
        }
        if r.changed() {
            d.error = problem(g, on, d.row, &d.field, &d.text, l);
        }
        if let Some(e) = &d.error {
            crate::editors::error_tip(ui, &r, e);
        }
        if !(r.lost_focus() || tab) {
            return Some(d);
        }
        if ui.input(|i| i.key_pressed(Press::Escape)) {
            return None;
        }
        d.error = problem(g, on, d.row, &d.field, &d.text, l);
        if d.error.is_some() {
            // Con el teclado se puede corregir; si se ha ido a otro sitio, se descarta.
            if tab || ui.input(|i| i.key_pressed(Press::Enter)) {
                r.request_focus();
                return Some(d);
            }
            return None;
        }
        let v = match &d.field {
            Field::Attribute(c) => {
                let table = if on == On::Edges { &g.edges } else { &g.nodes };
                table.data(c).and_then(|c| c.column_type().parse(&d.text))
            }
            _ => Some(Value::Text(d.text.trim().to_owned())),
        };
        let old = value(g, on, d.row, &d.field);
        if let Some(v) = v.filter(|v| v.text() != old.text()) {
            self.table.keep_order = true;
            self.later(Cmd::Set(on, vec![d.row], d.field.clone(), v));
        }
        if tab {
            let at = cols.iter().position(|c| *c == d.field).unwrap_or(0);
            let row = d.below;
            let next = cols[at + 1..].iter().find(|c| c.editable());
            // Al final de la fila se sigue por la siguiente.
            let to = match (next, row, cols.iter().find(|c| c.editable())) {
                (Some(f), _, _) => Some((d.row, f.clone())),
                (None, Some(r), Some(f)) => Some((r, f.clone())),
                _ => None,
            };
            if to.is_some() {
                self.table.active = to;
                self.table.pending_edit = true;
            }
        }
        None
    }

    fn finding_table(&mut self, ui: &mut Ui, s: &mut SharedGraphState, g: &Graph) {
        let l = self.lang();
        let t = Tokens::of(ui);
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
        let (mut open, mut pin, mut status) = (None, None, None);
        let h = ui.available_height();
        builder(ui, "findings", h)
            .column(Column::exact(34.0))
            .column(Column::initial(150.0).clip(true))
            .column(Column::initial(200.0).clip(true))
            .column(Column::exact(122.0))
            .column(Column::initial(200.0).clip(true))
            .column(Column::remainder().clip(true))
            .header(24.0, |mut h| {
                for x in [
                    "",
                    l.t("Tipo", "Type"),
                    l.t("Elementos", "Items"),
                    l.t("Estado", "Status"),
                    l.t("Detalle", "Details"),
                    l.t("Nota", "Note"),
                ] {
                    h.col(|ui| title(ui, x));
                }
            })
            .body(|body| {
                body.rows(ROW, s.findings.len(), |mut row| {
                    let i = row.index();
                    let f = &s.findings[i];
                    row.col(|ui| {
                        let hint = if f.pinned {
                            l.t("Desfijar", "Unpin")
                        } else {
                            l.t("Fijar", "Pin")
                        };
                        if Btn::icon(Icon::Pin)
                            .active(f.pinned)
                            .height(18.0)
                            .hint(hint)
                            .show(ui)
                            .clicked()
                        {
                            pin = Some(i);
                        }
                    });
                    row.col(|ui| {
                        ui.label(
                            RichText::new(finding_name(f.kind, l))
                                .size(12.0)
                                .color(t.warn_text()),
                        );
                    });
                    row.col(|ui| text(ui, &finding_title(g, f, l), false, false, false));
                    row.col(|ui| {
                        if let Some(k) = self.status_combo(ui, f, i, 114.0) {
                            status = Some((i, k));
                        }
                    });
                    row.col(|ui| text(ui, &details_text(f, l), true, false, false));
                    row.col(|ui| text(ui, &f.note.replace('\n', " "), false, false, false));
                    if row.response().clicked() {
                        open = Some(i);
                    }
                });
            });
        if let Some((i, k)) = status {
            s.review_finding(i, k);
        } else if let Some(i) = pin {
            self.pin(s, i);
        } else if let Some(i) = open {
            self.settings.inspector_open = true;
            self.show_finding(s, i);
        }
    }

    fn log_table(&mut self, ui: &mut Ui, s: &SharedGraphState) {
        let l = self.lang();
        let t = Tokens::of(ui);
        if s.log.is_empty() {
            widgets::empty(
                ui,
                l.t(
                    "Ningún cliente MCP ha realizado acciones todavía",
                    "No MCP client has made any calls yet",
                ),
            );
            return;
        }
        let h = ui.available_height();
        builder(ui, "log", h)
            .column(Column::initial(150.0))
            .column(Column::initial(180.0).clip(true))
            .column(Column::initial(70.0))
            .column(Column::remainder().clip(true))
            .header(24.0, |mut h| {
                for x in [
                    l.t("Hora (UTC)", "Time (UTC)"),
                    l.t("Herramienta", "Tool"),
                    "ms",
                    l.t("Resultado", "Result"),
                ] {
                    h.col(|ui| title(ui, x));
                }
            })
            .body(|body| {
                body.rows(ROW, s.log.len(), |mut row| {
                    // Lo más reciente, arriba.
                    let e = &s.log[s.log.len() - 1 - row.index()];
                    row.col(|ui| {
                        text(
                            ui,
                            &graphaxis_core::datetime::format_iso(e.at),
                            true,
                            true,
                            false,
                        )
                    });
                    row.col(|ui| text(ui, &e.tool, true, false, false));
                    row.col(|ui| text(ui, &e.millis.to_string(), true, true, false));
                    row.col(|ui| {
                        let (icon, c) = if e.ok {
                            (Icon::Check, t.accent_text)
                        } else {
                            (Icon::Close, t.alert_text())
                        };
                        let (r, _) = ui.allocate_exact_size(vec2(12.0, 12.0), Sense::hover());
                        crate::icons::paint(ui.painter(), r, icon, c);
                        text(ui, &e.summary, false, false, false);
                    });
                });
            });
    }
}

pub fn builder<'a>(ui: &'a mut Ui, id: &str, height: f32) -> TableBuilder<'a> {
    ui.style_mut().interaction.selectable_labels = false;
    TableBuilder::new(ui)
        .id_salt(id)
        .striped(false)
        .resizable(true)
        .sense(Sense::click())
        .auto_shrink(false)
        .min_scrolled_height(0.0)
        .max_scroll_height(height)
        .cell_layout(Layout::left_to_right(Align::Center))
}

/// Identificador con un acceso directo para ir al nodo.
fn id_cell(ui: &mut Ui, g: &Graph, u: u32, dim: bool, l: Lang, act: &mut Option<Act>) {
    let cell = ui.max_rect();
    if !ui.rect_contains_pointer(cell) {
        text(ui, g.id(u), true, dim, false);
        return;
    }
    let icon = egui::Rect::from_center_size(
        egui::pos2(cell.right() - 9.0, cell.center().y),
        vec2(18.0, 18.0),
    );
    let t = Tokens::of(ui);
    let r = ui.interact(icon, ui.scope_id().with(("go", u)), Sense::click());
    let c = if r.hovered() { t.text } else { t.text2 };
    crate::icons::paint(ui.painter(), icon.shrink(2.5), Icon::Target, c);
    if r.on_hover_text(l.t("Ir al nodo", "Go to node")).clicked() {
        *act = Some(Act::Run(Cmd::Go(u)));
    }
    ui.set_max_width(ui.available_width() - 20.0);
    text(ui, g.id(u), true, dim, false);
}

fn row_menu(
    ui: &mut Ui,
    on: On,
    r: u32,
    cell: Option<(u32, Field)>,
    g: &Graph,
    l: Lang,
    act: &mut Option<Act>,
) {
    ui.set_width(220.0);
    ui.spacing_mut().item_spacing.y = 1.0;
    let mut run = None;
    if on == On::Nodes {
        if menu_item(ui, Icon::Target, l.t("Ir al nodo", "Go to node"), "", false) {
            run = Some(Act::Run(Cmd::Go(r)));
        }
    } else if (r as usize) < g.edge_count() {
        for (v, text) in [
            (&g.topo.edge_sources, l.t("Ir al origen", "Go to source")),
            (&g.topo.edge_targets, l.t("Ir al destino", "Go to target")),
        ] {
            if menu_item(ui, Icon::Target, text, "", false) {
                run = Some(Act::Run(Cmd::Go(v[r as usize])));
            }
        }
    }
    if let Some((r, f)) = cell {
        let key = l.t("Intro", "Enter");
        if menu_item(ui, Icon::Edit, l.t("Editar celda", "Edit cell"), key, false) {
            run = Some(Act::Edit(r, f));
        }
    }
    let (add, cmd) = match on {
        On::Nodes => (l.t("Añadir nodo", "Add node"), Cmd::AddRow),
        On::Edges => (l.t("Añadir arista…", "Add edge…"), Cmd::NewEdge),
    };
    for (icon, text, key, cmd) in [
        (
            Icon::Copy,
            l.t("Duplicar", "Duplicate"),
            "Ctrl+D",
            Cmd::Duplicate,
        ),
        (Icon::New, add, "", cmd),
    ] {
        if menu_item(ui, icon, text, key, false) {
            run = Some(Act::Run(cmd));
        }
    }
    ui.separator();
    let text = l.t("Borrar datos", "Delete data");
    if menu_item(ui, Icon::Trash, text, l.t("Supr", "Del"), true) {
        run = Some(Act::Run(Cmd::Delete));
    }
    if run.is_some() {
        *act = run;
        ui.close();
    }
}

pub fn title(ui: &mut Ui, x: &str) {
    let c = Tokens::of(ui).text2;
    ui.label(RichText::new(x).font(theme::strong(11.0)).color(c));
}

/// Celda recortada; las numéricas se alinean a la derecha.
pub fn text(ui: &mut Ui, x: &str, mono: bool, dim: bool, right: bool) {
    let t = Tokens::of(ui);
    let r = ui.available_rect_before_wrap();
    let font = if mono {
        theme::mono(11.5)
    } else {
        egui::FontId::proportional(12.0)
    };
    let c = if dim { t.muted } else { t.text };
    let g = widgets::elide(ui, x, font, c, r.width());
    let a = if right {
        Align2::RIGHT_CENTER
    } else {
        Align2::LEFT_CENTER
    };
    let at = a.align_size_within_rect(g.size(), r).min;
    ui.painter().galley(at, g, c);
}
