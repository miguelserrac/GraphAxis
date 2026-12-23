//! Cajón inferior: tablas virtuales de nodos, aristas, hallazgos y registro MCP.

use crate::{
    app::{finding_title, App, Cmd},
    icons::Icon,
    names,
    panels::{inspector::cell, status::thousands},
    theme::{self, Tokens},
    widgets::{self, tabs, Btn, Kind},
};
use egui::{
    vec2, Align, Align2, Frame, Layout, Margin, RichText, ScrollArea, Sense, Stroke, TextEdit, Ui,
};
use egui_extras::{Column, TableBuilder};
use graphaxis_algo::report::{details_text, finding_name, fmt_num};
use graphaxis_core::{ColumnData, Graph};
use graphaxis_mcp::SharedGraphState;
use std::sync::Arc;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Tab {
    #[default]
    Nodes,
    Edges,
    Findings,
    Log,
}

/// Criterio de ordenación: identificador, extremos, peso o columna.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
enum Sort {
    #[default]
    None,
    Id,
    Label,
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
        self.key = Some(key);
        let q = self.query.trim().to_lowercase();
        let has = |x: &str| x.to_lowercase().contains(&q);
        let texts: Vec<&ColumnData> = table
            .attributes()
            .map(|c| &*c.data)
            .filter(|c| matches!(c, ColumnData::Text(_)))
            .collect();
        let n = if edges {
            g.edge_count()
        } else {
            g.node_count()
        };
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
            (Sort::Label, _) => self.rows.sort_by(|&a, &b| dir(g.label(a).cmp(g.label(b)))),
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

    fn click(&mut self, col: Sort) {
        let s = &mut self.sort[usize::from(self.tab == Tab::Edges)];
        // Primer clic: mayor a menor, que es lo útil en métricas.
        let text = matches!(col, Sort::Id | Sort::Label | Sort::Target);
        *s = if s.0 == col { (col, !s.1) } else { (col, text) };
    }
}

const ROW: f32 = 22.0;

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
        let items = [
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
        Frame::new()
            .inner_margin(Margin::symmetric(8, 0))
            .show(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.set_height(31.0);
                    ui.spacing_mut().item_spacing.x = 4.0;
                    tabs(ui, &mut self.table.tab, &items);
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if Btn::icon(Icon::Down)
                            .hint(l.t("Ocultar tabla", "Hide table"))
                            .show(ui)
                            .clicked()
                        {
                            self.settings.drawer_open = false;
                        }
                        if matches!(self.table.tab, Tab::Nodes | Tab::Edges) {
                            ui.add(
                                TextEdit::singleline(&mut self.table.query)
                                    .hint_text(l.t("Buscar en la tabla", "Search table"))
                                    .desired_width(180.0),
                            );
                            widgets::check(
                                ui,
                                &mut self.table.active_only,
                                l.t("Solo activos", "Active only"),
                            );
                            ui.label(
                                RichText::new(thousands(self.table.rows.len()))
                                    .font(theme::mono(11.0))
                                    .color(t.text2),
                            );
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
            Tab::Nodes => self.node_table(ui, s, &g),
            Tab::Edges => self.edge_table(ui, s, &g),
            Tab::Findings => self.finding_table(ui, s, &g),
            Tab::Log => self.log_table(ui, s),
        }
    }

    fn header(&mut self, ui: &mut Ui, text: &str, col: Sort, right: bool) {
        let t = Tokens::of(ui);
        let (cur, asc) = self.table.sort[usize::from(self.table.tab == Tab::Edges)].clone();
        let on = cur == col;
        let (r, resp) = ui.allocate_exact_size(vec2(ui.available_width(), 22.0), Sense::click());
        let c = if on || resp.hovered() {
            t.text
        } else {
            t.text2
        };
        let g = widgets::elide(ui, text, theme::strong(11.0), c, r.width() - 14.0);
        let x = if right {
            r.right() - g.size().x - if on { 13.0 } else { 0.0 }
        } else {
            r.left()
        };
        let w = g.size().x;
        ui.painter()
            .galley(egui::pos2(x, r.center().y - g.size().y / 2.0), g, c);
        if on {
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
        if resp.on_hover_text(text).clicked() {
            self.table.click(col);
        }
    }

    fn node_table(&mut self, ui: &mut Ui, s: &mut SharedGraphState, g: &Graph) {
        let l = self.lang();
        self.table.refresh(s, g);
        let labels = g.label_col.is_some();
        // Las métricas van delante: es lo que se acaba de calcular.
        let cols: Vec<_> = g
            .nodes
            .metrics()
            .chain(g.nodes.attributes())
            .filter(|c| Some(&*c.name) != g.label_col.as_deref())
            .cloned()
            .collect();
        let selected =
            graphaxis_core::BitSet::from_indices(g.node_count(), s.selection.iter().copied());
        let reveal = self
            .table
            .reveal
            .take()
            .and_then(|u| self.table.rows.iter().position(|&r| r == u));
        let (mut pick, mut go) = (None, None);
        let rows = std::mem::take(&mut self.table.rows);
        ScrollArea::horizontal()
            .id_salt("nodes-x")
            .auto_shrink(false)
            .show(ui, |ui| {
                let h = ui.available_height();
                let mut b = builder(ui, "nodes", h)
                    .column(Column::initial(120.0).at_least(50.0).clip(true));
                if labels {
                    b = b.column(Column::initial(170.0).at_least(50.0).clip(true));
                }
                b = b.columns(Column::initial(112.0).at_least(46.0).clip(true), cols.len());
                if let Some(r) = reveal {
                    b = b.scroll_to_row(r, None);
                }
                b.header(24.0, |mut h| {
                    h.col(|ui| self.header(ui, "ID", Sort::Id, false));
                    if labels {
                        h.col(|ui| self.header(ui, l.t("Etiqueta", "Label"), Sort::Label, false));
                    }
                    for c in &cols {
                        let num = c.data.is_numeric();
                        h.col(|ui| {
                            self.header(
                                ui,
                                &names::column(&c.name, l),
                                Sort::Column(c.name.to_string()),
                                num,
                            )
                        });
                    }
                })
                .body(|body| {
                    body.rows(ROW, rows.len(), |mut row| {
                        let u = rows[row.index()];
                        row.set_selected(selected.get(u));
                        let dim = !s.masks.is_node_active(u);
                        row.col(|ui| text(ui, g.id(u), true, dim, false));
                        if labels {
                            row.col(|ui| text(ui, g.label(u), false, dim, false));
                        }
                        for c in &cols {
                            let num = c.data.is_numeric();
                            row.col(|ui| text(ui, &cell(&c.data, u, l), num, dim, num));
                        }
                        let r = row.response();
                        if r.double_clicked() {
                            go = Some(u);
                        } else if r.clicked() {
                            pick = Some((
                                u,
                                r.ctx.input(|i| i.modifiers.shift || i.modifiers.command),
                            ));
                        }
                    });
                });
            });
        self.table.rows = rows;
        if let Some(u) = go {
            self.exec(s, Cmd::Go(u));
        } else if let Some((u, add)) = pick {
            self.select(s, Some(u), add);
        }
        // La fila ya está a la vista: no debe saltar.
        if go.is_some() || pick.is_some() {
            self.table.reveal = None;
        }
    }

    fn edge_table(&mut self, ui: &mut Ui, s: &mut SharedGraphState, g: &Graph) {
        let l = self.lang();
        self.table.refresh(s, g);
        let cols: Vec<_> = g
            .edges
            .metrics()
            .chain(g.edges.attributes())
            .cloned()
            .collect();
        let mut pick = None;
        let rows = std::mem::take(&mut self.table.rows);
        ScrollArea::horizontal()
            .id_salt("edges-x")
            .auto_shrink(false)
            .show(ui, |ui| {
                let h = ui.available_height();
                builder(ui, "edges", h)
                    .columns(Column::initial(150.0).at_least(50.0).clip(true), 2)
                    .columns(
                        Column::initial(112.0).at_least(46.0).clip(true),
                        cols.len() + 1,
                    )
                    .header(24.0, |mut h| {
                        h.col(|ui| self.header(ui, l.t("Origen", "Source"), Sort::Id, false));
                        h.col(|ui| self.header(ui, l.t("Destino", "Target"), Sort::Target, false));
                        h.col(|ui| self.header(ui, l.t("Peso", "Weight"), Sort::Weight, true));
                        for c in &cols {
                            let num = c.data.is_numeric();
                            h.col(|ui| {
                                self.header(
                                    ui,
                                    &names::column(&c.name, l),
                                    Sort::Column(c.name.to_string()),
                                    num,
                                )
                            });
                        }
                    })
                    .body(|body| {
                        body.rows(ROW, rows.len(), |mut row| {
                            let e = rows[row.index()];
                            let i = e as usize;
                            row.set_selected(s.selected_edge == Some(e));
                            let dim = !s.masks.is_edge_active(e);
                            row.col(|ui| {
                                text(ui, g.label(g.topo.edge_sources[i]), false, dim, false)
                            });
                            row.col(|ui| {
                                text(ui, g.label(g.topo.edge_targets[i]), false, dim, false)
                            });
                            row.col(|ui| {
                                text(ui, &fmt_num(g.topo.edge_weights[i].into()), true, dim, true)
                            });
                            for c in &cols {
                                let num = c.data.is_numeric();
                                row.col(|ui| text(ui, &cell(&c.data, e, l), num, dim, num));
                            }
                            if row.response().clicked() {
                                pick = Some(e);
                            }
                        });
                    });
            });
        self.table.rows = rows;
        if let Some(e) = pick {
            self.select_edge(s, e);
        }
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
        let (mut open, mut pin) = (None, None);
        let h = ui.available_height();
        builder(ui, "findings", h)
            .column(Column::exact(34.0))
            .column(Column::initial(150.0).clip(true))
            .column(Column::initial(300.0).clip(true))
            .column(Column::remainder().clip(true))
            .header(24.0, |mut h| {
                for x in [
                    "",
                    l.t("Tipo", "Type"),
                    l.t("Elementos", "Items"),
                    l.t("Detalle", "Details"),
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
                    row.col(|ui| text(ui, &details_text(f, l), true, false, false));
                    if row.response().clicked() {
                        open = Some(i);
                    }
                });
            });
        if let Some(i) = pin {
            self.pin(s, i);
        } else if let Some(i) = open {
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

fn builder<'a>(ui: &'a mut Ui, id: &str, height: f32) -> TableBuilder<'a> {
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

fn title(ui: &mut Ui, x: &str) {
    let c = Tokens::of(ui).text2;
    ui.label(RichText::new(x).font(theme::strong(11.0)).color(c));
}

/// Celda recortada; las numéricas se alinean a la derecha.
fn text(ui: &mut Ui, x: &str, mono: bool, dim: bool, right: bool) {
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
