//! Inspector derecho: selección, impacto, curvas y hallazgos.

use crate::{
    app::{finding_title, App, Cmd},
    canvas::color,
    chart,
    icons::Icon,
    names,
    panels::status::thousands,
    theme::{self, Tokens},
    widgets::{self, card, kv, kv_color, section, swatch, Btn, Kind},
};
use egui::{Align, CursorIcon, Frame, Layout, Margin, RichText, ScrollArea, Sense, Ui};
use graphaxis_algo::report::{details_text, finding_name, fmt_num, strategy_color, strategy_name};
use graphaxis_core::{view::Lang, ColumnData, ColumnKind, Graph, Table};
use graphaxis_mcp::SharedGraphState;

/// Hallazgos listados en el inspector; la tabla inferior los muestra todos.
const MAX_FINDINGS: usize = 40;

pub fn cell(c: &ColumnData, row: u32, l: Lang) -> String {
    match c {
        _ if c.is_null(row) => "—".into(),
        ColumnData::Float64(v) => fmt_num(v[row as usize]),
        ColumnData::Bool(b) => if b.get(row) { l.t("sí", "yes") } else { "no" }.into(),
        ColumnData::Timestamp(v) => {
            // La medianoche exacta indica una fecha sin hora.
            let t = graphaxis_core::datetime::format_iso(v[row as usize]);
            match t.strip_suffix("T00:00:00Z") {
                Some(date) => date.to_owned(),
                None => t[..t.len() - 4].replace('T', " "),
            }
        }
        _ => c.text(row),
    }
}

impl App {
    pub fn inspector(&mut self, ui: &mut Ui, s: &mut SharedGraphState) {
        let l = self.lang();
        ScrollArea::vertical()
            .id_salt("inspector")
            .auto_shrink(false)
            .show(ui, |ui| {
                Frame::new()
                    .inner_margin(Margin {
                        left: 12,
                        right: 12,
                        top: 4,
                        bottom: 16,
                    })
                    .show(ui, |ui| {
                        let Some(g) = s.graph.clone() else {
                            widgets::empty(ui, l.t("Sin selección", "No selection"));
                            return;
                        };
                        match (s.selection.as_slice(), s.selected_edge) {
                            (_, Some(e)) => self.edge_details(ui, s, &g, e),
                            (&[u], _) => self.node_details(ui, s, &g, u),
                            ([], _) => {
                                section(ui, l.t("Selección", "Selection"));
                                widgets::empty(
                                    ui,
                                    l.t(
                                        "Haz clic en un nodo para inspeccionarlo",
                                        "Click a node to inspect it",
                                    ),
                                );
                            }
                            (n, _) => {
                                let n = n.len();
                                self.many_details(ui, s, n);
                            }
                        }
                        self.impact(ui, s, &g);
                        self.curves(ui, s);
                        self.findings(ui, s, &g);
                    });
            });
    }

    fn node_details(&mut self, ui: &mut Ui, s: &mut SharedGraphState, g: &Graph, u: u32) {
        let l = self.lang();
        let t = Tokens::of(ui);
        section(ui, l.t("Nodo", "Node"));
        ui.add(egui::Label::new(RichText::new(g.label(u)).font(theme::strong(15.0))).wrap());
        if g.label(u) != g.id(u) {
            ui.add(
                egui::Label::new(
                    RichText::new(g.id(u))
                        .font(theme::mono(11.0))
                        .color(t.text2),
                )
                .truncate(),
            );
        }
        ui.horizontal(|ui| {
            for d in [1, 2] {
                if Btn::new(&format!("{} r={d}", l.t("Aislar", "Isolate")))
                    .hint(l.t(
                        "Mostrar solo su red de vecinos",
                        "Show only its ego-network",
                    ))
                    .show(ui)
                    .clicked()
                {
                    self.exec(s, Cmd::Ego(d));
                }
            }
            if s.isolated.is_some()
                && Btn::new(l.t("Ver todo", "Show all"))
                    .kind(Kind::Ghost)
                    .show(ui)
                    .clicked()
            {
                self.exec(s, Cmd::ShowAll);
            }
        });
        ui.horizontal(|ui| {
            for (first, text) in [
                (true, l.t("Origen", "Source")),
                (false, l.t("Destino", "Target")),
            ] {
                let on = if first { s.terminals.0 } else { s.terminals.1 } == Some(u);
                let hint = if first {
                    l.t("Fijar como origen", "Set as source")
                } else {
                    l.t("Fijar como destino", "Set as target")
                };
                if Btn::new(text)
                    .with(Icon::Target)
                    .active(on)
                    .hint(hint)
                    .show(ui)
                    .clicked()
                {
                    self.exec(
                        s,
                        if first {
                            Cmd::SetSource
                        } else {
                            Cmd::SetTarget
                        },
                    );
                }
            }
        });
        self.simulate_button(
            ui,
            s,
            l.t("Simular caída de este nodo", "Simulate removing this node"),
        );
        // El resultado de la simulación aparece junto al botón que la lanza.
        self.impact(ui, s, g);
        properties(
            ui,
            &g.nodes,
            u,
            ColumnKind::Metric,
            l.t("Métricas", "Metrics"),
            l,
        );
        properties(
            ui,
            &g.nodes,
            u,
            ColumnKind::Attribute,
            l.t("Propiedades", "Properties"),
            l,
        );
        self.neighbours(ui, s, g, u);
    }

    fn simulate_button(&mut self, ui: &mut Ui, s: &mut SharedGraphState, text: &str) {
        let l = self.lang();
        let dropped =
            !s.selection.is_empty() && s.selection.iter().all(|&u| s.masks.dropped_nodes.get(u));
        if dropped {
            if Btn::new(l.t("Restaurar", "Restore"))
                .with(Icon::Undo)
                .full()
                .show(ui)
                .clicked()
            {
                self.exec(s, Cmd::Simulate);
            }
        } else if Btn::new(text)
            .kind(Kind::Danger)
            .full()
            .height(30.0)
            .show(ui)
            .clicked()
        {
            self.exec(s, Cmd::Simulate);
        }
    }

    fn neighbours(&mut self, ui: &mut Ui, s: &mut SharedGraphState, g: &Graph, u: u32) {
        let l = self.lang();
        let t = Tokens::of(ui);
        let mut n: Vec<(u32, u32, bool)> = g.topo.raw_out(u).map(|(w, e)| (w, e, true)).collect();
        if g.topo.directed {
            n.extend(g.topo.raw_in(u).map(|(w, e)| (w, e, false)));
        }
        n.retain(|x| s.masks.is_edge_active(x.1) && s.masks.is_node_active(x.0));
        let w = |e: u32| g.topo.edge_weights[e as usize];
        n.sort_by(|a, b| w(b.1).total_cmp(&w(a.1)).then(a.1.cmp(&b.1)));
        section(
            ui,
            &format!(
                "{} ({})",
                l.t("Vecinos principales", "Key neighbours"),
                n.len()
            ),
        );
        let mut go = None;
        let mut edge = None;
        for &(v, e, out) in n.iter().take(10) {
            ui.horizontal(|ui| {
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    let weight = RichText::new(fmt_num(w(e).into()))
                        .font(theme::mono(11.0))
                        .color(t.text2);
                    let r = ui.add(egui::Label::new(weight).sense(Sense::click()));
                    if r.on_hover_text(l.t("Ver la arista", "Show edge"))
                        .on_hover_cursor(CursorIcon::PointingHand)
                        .clicked()
                    {
                        edge = Some(e);
                    }
                    ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
                        let arrow = match (g.topo.directed, out) {
                            (false, _) => "–",
                            (_, true) => "→",
                            (_, false) => "←",
                        };
                        ui.label(
                            RichText::new(arrow)
                                .font(theme::mono(11.0))
                                .color(t.accent_text),
                        );
                        let r = ui.add(
                            egui::Label::new(g.label(v))
                                .truncate()
                                .sense(Sense::click()),
                        );
                        if r.on_hover_cursor(CursorIcon::PointingHand).clicked() {
                            go = Some(v);
                        }
                    });
                });
            });
        }
        if let Some(v) = go {
            self.exec(s, Cmd::Go(v));
        }
        if let Some(e) = edge {
            self.select_edge(s, e);
        }
    }

    pub fn select_edge(&mut self, s: &mut SharedGraphState, e: u32) {
        s.selection.clear();
        s.selected_edge = Some(e);
        s.version += 1;
        if let Some(g) = &s.graph {
            let ends = [
                g.topo.edge_sources[e as usize],
                g.topo.edge_targets[e as usize],
            ];
            self.fly(s, &ends);
        }
    }

    fn edge_details(&mut self, ui: &mut Ui, s: &mut SharedGraphState, g: &Graph, e: u32) {
        let l = self.lang();
        let i = e as usize;
        section(ui, l.t("Arista", "Edge"));
        for (k, u) in [
            (l.t("Origen", "Source"), g.topo.edge_sources[i]),
            (l.t("Destino", "Target"), g.topo.edge_targets[i]),
        ] {
            let t = format!("{k}: {}", g.label(u));
            if Btn::new(&t).full().show(ui).clicked() {
                self.exec(s, Cmd::Go(u));
            }
        }
        kv(
            ui,
            l.t("Peso", "Weight"),
            &fmt_num(g.topo.edge_weights[i].into()),
        );
        let dropped = s.masks.dropped_edges.get(e);
        let text = if dropped {
            l.t("Restaurar arista", "Restore edge")
        } else {
            l.t(
                "Simular caída de esta arista",
                "Simulate removing this edge",
            )
        };
        let kind = if dropped { Kind::Normal } else { Kind::Danger };
        if Btn::new(text).kind(kind).full().show(ui).clicked() {
            s.checkpoint("Simular caída de arista", "Simulate edge removal");
            let mut set = s.masks.dropped_edges.clone();
            set.set(e, !dropped);
            let n: Vec<u32> = s.masks.dropped_nodes.iter().collect();
            s.set_dropped(&n, &set.iter().collect::<Vec<_>>());
        }
        properties(
            ui,
            &g.edges,
            e,
            ColumnKind::Metric,
            l.t("Métricas", "Metrics"),
            l,
        );
        properties(
            ui,
            &g.edges,
            e,
            ColumnKind::Attribute,
            l.t("Propiedades", "Properties"),
            l,
        );
    }

    fn many_details(&mut self, ui: &mut Ui, s: &mut SharedGraphState, n: usize) {
        let l = self.lang();
        section(ui, l.t("Selección", "Selection"));
        ui.label(
            RichText::new(format!("{} {}", thousands(n), l.t("nodos", "nodes")))
                .font(theme::strong(15.0)),
        );
        ui.horizontal(|ui| {
            if Btn::new(l.t("Aislar", "Isolate")).show(ui).clicked() {
                let n = s.selection.clone();
                self.isolate(s, Some(n));
            }
            if Btn::new(l.t("Encuadrar", "Frame"))
                .with(Icon::Fit)
                .show(ui)
                .clicked()
            {
                let n = s.selection.clone();
                self.fly(s, &n);
            }
            if s.isolated.is_some()
                && Btn::new(l.t("Ver todo", "Show all"))
                    .kind(Kind::Ghost)
                    .show(ui)
                    .clicked()
            {
                self.exec(s, Cmd::ShowAll);
            }
        });
        self.simulate_button(
            ui,
            s,
            l.t(
                "Simular caída de la selección",
                "Simulate removing selection",
            ),
        );
    }

    fn impact(&mut self, ui: &mut Ui, s: &mut SharedGraphState, g: &Graph) {
        if !s.has_drops() {
            return;
        }
        let l = self.lang();
        let t = Tokens::of(ui);
        section(ui, l.t("Impacto de la simulación", "Simulation impact"));
        if self.progress_row(ui, "impact", l.t("Calculando impacto", "Computing impact")) {
            return;
        }
        let Some(i) = s.impact.clone() else { return };
        let mut blast = false;
        card(ui, |ui| {
            ui.spacing_mut().item_spacing.y = 3.0;
            let d = i.lcc_pct_after - i.lcc_pct_before;
            let c = if d < 0.0 { t.alert_text() } else { t.text };
            ui.horizontal(|ui| {
                ui.label(
                    RichText::new(format!("{d:+.1} %"))
                        .font(theme::strong(20.0))
                        .color(c),
                );
                ui.label(
                    RichText::new(l.t("componente gigante", "giant component")).color(t.text2),
                );
            });
            kv(
                ui,
                l.t("Tamaño", "Size"),
                &format!("{} → {}", thousands(i.lcc_before), thousands(i.lcc_after)),
            );
            kv(
                ui,
                l.t("Eliminados", "Removed"),
                &format!(
                    "{} + {} {}",
                    i.dropped_nodes,
                    i.dropped_edges,
                    l.t("aristas", "edges")
                ),
            );
            kv(
                ui,
                l.t("Componentes", "Components"),
                &format!("{} → {}", i.components_before, i.components_after),
            );
            let n = i.blast_radius.len();
            kv_color(
                ui,
                l.t("Radio de impacto", "Blast radius"),
                &format!("{} {}", thousands(n), l.t("nodos", "nodes")),
                if n > 0 { t.alert_text() } else { t.text },
            );
            if let (Some(a), Some(b)) = (i.flow_before, i.flow_after) {
                kv(
                    ui,
                    l.t("Flujo máximo", "Maximum flow"),
                    &format!("{} → {}", fmt_num(a), fmt_num(b)),
                );
            }
            ui.horizontal(|ui| {
                if n > 0 {
                    blast = Btn::new(l.t("Ver afectados", "Show affected"))
                        .show(ui)
                        .clicked();
                }
                if Btn::new(l.t("Restaurar", "Restore"))
                    .with(Icon::Undo)
                    .show(ui)
                    .clicked()
                {
                    self.exec(s, Cmd::RestoreDrops);
                }
            });
        });
        if blast
            && i.blast_radius
                .iter()
                .all(|&u| (u as usize) < g.node_count())
        {
            self.focus(s, i.blast_radius, Vec::new());
        }
    }

    fn curves(&mut self, ui: &mut Ui, s: &SharedGraphState) {
        if s.curves.is_empty() {
            return;
        }
        let l = self.lang();
        let t = Tokens::of(ui);
        section(ui, l.t("Resiliencia", "Resilience"));
        card(ui, |ui| {
            chart::percolation(ui, &s.curves, l);
            for c in &s.curves {
                ui.horizontal(|ui| {
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        ui.label(
                            RichText::new(format!("R = {:.4}", c.robustness))
                                .font(theme::mono(11.0))
                                .color(t.text2),
                        );
                        ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
                            swatch(ui, color(strategy_color(c.strategy)));
                            let name = RichText::new(strategy_name(c.strategy, l)).size(11.5);
                            ui.add(egui::Label::new(name).truncate());
                        });
                    });
                });
            }
        });
    }

    fn findings(&mut self, ui: &mut Ui, s: &mut SharedGraphState, g: &Graph) {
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
        let (mut open, mut pin) = (None, None);
        // Los fijados aparecen siempre al principio.
        let mut order: Vec<usize> = (0..s.findings.len()).collect();
        order.sort_by_key(|&i| !s.findings[i].pinned);
        for &i in order.iter().take(MAX_FINDINGS) {
            let f = &s.findings[i];
            let r = Frame::new()
                .fill(t.card)
                .stroke(egui::Stroke::new(1.0, t.border))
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
                        });
                    });
                    ui.add(egui::Label::new(finding_title(g, f, l)).truncate());
                    ui.add(
                        egui::Label::new(
                            RichText::new(details_text(f, l)).size(10.5).color(t.text2),
                        )
                        .truncate(),
                    );
                })
                .response;
            // La zona de clic no cubre el botón de fijar.
            let area = r.rect.with_max_x(r.rect.right() - 34.0);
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
        if let Some(i) = pin {
            self.pin(s, i);
        } else if let Some(i) = open {
            self.show_finding(s, i);
        }
    }
}

fn properties(ui: &mut Ui, table: &Table, row: u32, kind: ColumnKind, title: &str, l: Lang) {
    let mut it = table
        .columns()
        .iter()
        .filter(|c| c.kind == kind && !(kind == ColumnKind::Attribute && &*c.name == "label"))
        .peekable();
    if it.peek().is_none() {
        return;
    }
    section(ui, title);
    card(ui, |ui| {
        ui.spacing_mut().item_spacing.y = 1.0;
        for c in it {
            kv(ui, &names::column(&c.name, l), &cell(&c.data, row, l));
        }
    });
}
