//! Panel izquierdo: datos, layout, algoritmos y auditoría.

use crate::{
    app::{App, Cmd},
    canvas::color,
    icons::Icon,
    names,
    panels::status::thousands,
    theme::{self, Tokens},
    widgets::{
        self, card, combo, field, kv, range_slider, section, segmented, slider, swatch, tabs, Btn,
        Kind,
    },
};
use egui::{vec2, Align, DragValue, Frame, Layout, Margin, RichText, ScrollArea, TextEdit, Ui};
use graphaxis_algo::{
    anomaly::CycleRank,
    community::Method,
    report::{fmt_num, strategy_color, strategy_name},
    resilience::Strategy,
};
use graphaxis_core::{
    view::{category_color, metric, AttrFilter, AttrOp, Lang, LayoutKind, Palette},
    ColumnData, Graph, Table,
};
use graphaxis_layout::ForceParams;
use graphaxis_mcp::{Job, SharedGraphState};
use std::collections::BTreeMap;

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum LeftTab {
    Data,
    Layout,
    Algorithms,
    Relations,
    Audit,
}

/// Columnas ofrecidas para mapeo visual.
pub fn column_items(
    t: &Table,
    l: Lang,
    numeric: bool,
    none: &str,
) -> Vec<(Option<String>, String)> {
    let mut v = vec![(None, none.to_owned())];
    v.extend(
        t.columns()
            .iter()
            .filter(|c| !numeric || (c.data.is_numeric() && !metric::is_categorical(&c.name)))
            .map(|c| (Some(c.name.to_string()), names::column(&c.name, l))),
    );
    v
}

impl App {
    pub fn left_panel(&mut self, ui: &mut Ui, s: &mut SharedGraphState) {
        let l = self.lang();
        let t = Tokens::of(ui);
        let items = [
            (LeftTab::Data, l.t("Datos", "Data").to_owned()),
            (
                LeftTab::Layout,
                if s.map_mode {
                    l.t("Mapa", "Map").to_owned()
                } else {
                    "Layout".to_owned()
                },
            ),
            (
                LeftTab::Algorithms,
                l.t("Algoritmos", "Algorithms").to_owned(),
            ),
            (
                LeftTab::Relations,
                l.t("Relaciones", "Relations").to_owned(),
            ),
            (LeftTab::Audit, l.t("Auditoría", "Audit").to_owned()),
        ];
        Frame::new()
            .inner_margin(Margin::symmetric(5, 0))
            .show(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 0.0;
                    tabs(ui, &mut self.left_tab, &items);
                });
            });
        let y = ui.cursor().top() - 7.0;
        ui.painter()
            .hline(ui.max_rect().x_range(), y, egui::Stroke::new(1.0, t.border));
        ui.add_space(-7.0);
        ScrollArea::vertical()
            .id_salt(self.left_tab as u8)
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
                        if s.graph.is_none() {
                            widgets::empty(ui, l.t("Sin datos cargados", "No data loaded"));
                            if Btn::new(l.t("Importar datos", "Import data"))
                                .with(Icon::Import)
                                .kind(Kind::Primary)
                                .full()
                                .show(ui)
                                .clicked()
                            {
                                self.exec(s, Cmd::Import);
                            }
                            return;
                        }
                        match self.left_tab {
                            LeftTab::Data => self.data_tab(ui, s),
                            LeftTab::Layout => self.layout_tab(ui, s),
                            LeftTab::Algorithms => self.algorithms_tab(ui, s),
                            LeftTab::Relations => self.relations_tab(ui, s),
                            LeftTab::Audit => self.audit_tab(ui, s),
                        }
                    });
            });
    }

    fn data_tab(&mut self, ui: &mut Ui, s: &mut SharedGraphState) {
        let l = self.lang();
        let Some(g) = s.graph.clone() else { return };
        section(ui, l.t("Conjunto de datos", "Dataset"));
        card(ui, |ui| {
            ui.spacing_mut().item_spacing.y = 2.0;
            kv(ui, l.t("Nodos", "Nodes"), &thousands(g.node_count()));
            kv(ui, l.t("Aristas", "Edges"), &thousands(g.edge_count()));
            let kind = if g.topo.directed {
                l.t("Dirigido", "Directed")
            } else {
                l.t("No dirigido", "Undirected")
            };
            kv(ui, l.t("Tipo", "Type"), kind);
            kv(ui, l.t("Densidad", "Density"), &fmt_num(g.topo.density()));
            // Se calcula aparte: recorrer un grafo grande tarda varios fotogramas.
            let hash = g.known_hash().map(|h| h[..12].to_owned());
            if hash.is_none() && self.hashing != s.graph_revision {
                self.hashing = s.graph_revision;
                let g = g.clone();
                self.spawn("hash", move || {
                    g.hash();
                    None
                });
            }
            kv(ui, "SHA-256", hash.as_deref().unwrap_or("…"));
            kv(
                ui,
                l.t("Campos", "Fields"),
                &format!(
                    "{} + {}",
                    g.nodes.attributes().count(),
                    g.edges.attributes().count()
                ),
            );
        });
        if Btn::new(l.t("Importar otros datos", "Import other data"))
            .with(Icon::Import)
            .full()
            .show(ui)
            .clicked()
        {
            self.exec(s, Cmd::Import);
        }
        if Btn::new(l.t("Añadir datos de un archivo", "Add data from a file"))
            .with(Icon::Merge)
            .full()
            .hint(l.t(
                "Combina otro archivo con este proyecto por identificador",
                "Merge another file into this project by identifier",
            ))
            .show(ui)
            .clicked()
        {
            self.exec(s, Cmd::Combine);
        }
        if Btn::new(l.t("Comparar con otro archivo", "Compare with another file"))
            .with(Icon::Compare)
            .active(s.compare.is_some())
            .full()
            .hint(l.t(
                "Muestra qué se ha añadido, eliminado o modificado respecto a otro proyecto o archivo",
                "Shows what was added, removed or modified versus another project or file",
            ))
            .show(ui)
            .clicked()
        {
            self.exec(s, Cmd::Compare);
        }

        section(ui, l.t("Apariencia", "Appearance"));
        let w = |ui: &Ui| ui.available_width();
        let mut style = s.style.clone();
        let mut changed = false;
        field(ui, l.t("Color por", "Color by"), |ui| {
            let items = column_items(&g.nodes, l, false, l.t("Uniforme", "Uniform"));
            changed |= combo(ui, "color", &mut style.color_by, &items, w(ui));
        });
        field(ui, l.t("Tamaño por", "Size by"), |ui| {
            let items = column_items(&g.nodes, l, true, l.t("Uniforme", "Uniform"));
            changed |= combo(ui, "size", &mut style.size_by, &items, w(ui));
        });
        field(ui, l.t("Grosor por", "Width by"), |ui| {
            let items = column_items(&g.edges, l, true, l.t("Peso", "Weight"));
            changed |= combo(ui, "width", &mut style.width_by, &items, w(ui));
        });
        field(ui, l.t("Paleta", "Palette"), |ui| {
            let items: Vec<_> = Palette::ALL
                .iter()
                .map(|&p| (p, names::palette(p, l).to_owned()))
                .collect();
            changed |= combo(ui, "palette", &mut style.palette, &items, w(ui));
        });
        field(ui, l.t("Escala de nodos", "Node scale"), |ui| {
            changed |= slider(ui, &mut style.node_scale, 0.3..=3.0, false).changed();
        });
        field(ui, l.t("Opacidad aristas", "Edge opacity"), |ui| {
            changed |= slider(ui, &mut style.edge_opacity, 0.0..=1.0, false).changed();
        });
        ui.horizontal(|ui| {
            changed |= widgets::check(
                ui,
                &mut style.show_arrows,
                l.t("Mostrar flechas", "Show arrows"),
            )
            .changed();
            changed |=
                widgets::check(ui, &mut style.show_labels, l.t("Etiquetas", "Labels")).changed();
        });
        if changed {
            self.gesture(s, "Cambiar el aspecto", "Change appearance");
            s.style = style;
            s.touch();
        }
        self.filters(ui, s, &g);
    }

    fn filters(&mut self, ui: &mut Ui, s: &mut SharedGraphState, g: &Graph) {
        let l = self.lang();
        let t = Tokens::of(ui);
        ui.add_space(6.0);
        ui.horizontal(|ui| {
            widgets::heading(ui, l.t("Filtros", "Filters"));
            if !s.filters.is_empty() {
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if Btn::new(l.t("Limpiar", "Clear"))
                        .kind(Kind::Ghost)
                        .height(20.0)
                        .show(ui)
                        .clicked()
                    {
                        s.checkpoint("Limpiar filtros", "Clear filters");
                        s.filters = Default::default();
                        s.apply_filters();
                    }
                });
            }
        });
        let mut f = s.filters.clone();
        let mut changed = false;
        let max_degree = (0..g.node_count() as u32)
            .map(|u| g.topo.degree(u))
            .max()
            .unwrap_or(0);
        ui.label(RichText::new(l.t("Grado", "Degree")).color(t.text2));
        let full = [0.0, f64::from(max_degree)];
        let mut v = f.degree.unwrap_or(full);
        if range_slider(ui, "degree", &mut v, full[0], full[1], true) {
            f.degree = (v != full).then_some(v);
            changed = true;
        }
        let w = g
            .topo
            .edge_weights
            .iter()
            .fold([f64::MAX, f64::MIN], |a, &w| {
                [a[0].min(w.into()), a[1].max(w.into())]
            });
        if w[1] > w[0] {
            ui.label(RichText::new(l.t("Peso de arista", "Edge weight")).color(t.text2));
            let mut v = f.weight.unwrap_or(w);
            if range_slider(ui, "weight", &mut v, w[0], w[1], false) {
                f.weight = (v != w).then_some(v);
                changed = true;
            }
        }
        if let Some(c) = &s.communities {
            ui.label(
                RichText::new(l.t("Comunidades visibles", "Visible communities")).color(t.text2),
            );
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing = vec2(4.0, 4.0);
                for i in c.info.iter().take(24) {
                    let on = f.communities.contains(&i.id);
                    let (r, resp) = ui.allocate_exact_size(vec2(34.0, 20.0), egui::Sense::click());
                    let c = color(category_color(i.id as usize));
                    let (fill, line) = if on {
                        (t.selection, t.accent)
                    } else {
                        (t.card, t.border)
                    };
                    ui.painter().rect(
                        r,
                        theme::RADIUS,
                        fill,
                        egui::Stroke::new(1.0, line),
                        egui::StrokeKind::Inside,
                    );
                    ui.painter()
                        .circle_filled(r.left_center() + vec2(9.0, 0.0), 3.5, c);
                    ui.painter().text(
                        r.left_center() + vec2(16.0, 0.0),
                        egui::Align2::LEFT_CENTER,
                        i.id,
                        theme::mono(10.0),
                        t.text,
                    );
                    let hint = names::nodes(i.size, l);
                    if resp.on_hover_text(hint).clicked() {
                        if on {
                            f.communities.retain(|&x| x != i.id);
                        } else {
                            f.communities.push(i.id);
                        }
                        changed = true;
                    }
                }
            });
        }
        let mut remove = None;
        for (i, a) in f.attributes.iter_mut().enumerate() {
            card(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.label(names::column(&a.column, l));
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if Btn::icon(Icon::Close)
                            .height(18.0)
                            .hint(l.t("Quitar filtro", "Remove filter"))
                            .show(ui)
                            .clicked()
                        {
                            remove = Some(i);
                        }
                    });
                });
                let table = if a.on_edges { &g.edges } else { &g.nodes };
                if let Some(c) = table.data(&a.column) {
                    changed |= attribute_editor(ui, i, a, c, l);
                }
            });
        }
        if let Some(i) = remove {
            f.attributes.remove(i);
            changed = true;
        }
        let mut items: Vec<(Option<(bool, String)>, String)> = vec![(
            None,
            l.t("Añadir filtro por atributo…", "Add attribute filter…")
                .into(),
        )];
        for (on_edges, table) in [(false, &g.nodes), (true, &g.edges)] {
            for c in table.columns() {
                let kind = if on_edges {
                    l.t("arista", "edge")
                } else {
                    l.t("nodo", "node")
                };
                items.push((
                    Some((on_edges, c.name.to_string())),
                    format!("{} · {kind}", names::column(&c.name, l)),
                ));
            }
        }
        let mut pick = None;
        let w = ui.available_width();
        if combo(ui, "add-filter", &mut pick, &items, w) {
            if let Some((on_edges, column)) = pick {
                let table = if on_edges { &g.edges } else { &g.nodes };
                if let Some(c) = table.data(&column) {
                    let op = match (&**c, c.range()) {
                        (ColumnData::Text(_) | ColumnData::Bool(_), _) | (_, None) => {
                            let values = distinct(c);
                            if values.len() <= 12 {
                                AttrOp::OneOf { values }
                            } else {
                                AttrOp::Contains {
                                    text: String::new(),
                                }
                            }
                        }
                        (_, Some((min, max))) => AttrOp::Range { min, max },
                    };
                    f.attributes.push(AttrFilter {
                        on_edges,
                        column,
                        op,
                    });
                    changed = true;
                }
            }
        }
        if changed {
            self.gesture(s, "Cambiar filtros", "Change filters");
            s.filters = f;
            s.apply_filters();
        }
    }

    fn layout_tab(&mut self, ui: &mut Ui, s: &mut SharedGraphState) {
        let l = self.lang();
        let t = Tokens::of(ui);
        if self.on_map() {
            self.map_settings(ui, s);
            self.saved_views(ui, s);
            return;
        }
        section(ui, l.t("Motor", "Engine"));
        for k in LayoutKind::ALL {
            let on = s.layout == k;
            if Btn::new(names::layout(k, l))
                .active(on)
                .full()
                .show(ui)
                .clicked()
            {
                self.exec(s, Cmd::Layout(k));
            }
        }
        let running = self.engine.as_ref().is_some_and(|e| e.status.running());
        if s.layout == LayoutKind::Radial {
            field(ui, l.t("Anillos por", "Rings by"), |ui| {
                if let Some(g) = &s.graph {
                    let items: Vec<(String, String)> = column_items(&g.nodes, l, true, "")
                        .into_iter()
                        .filter_map(|(k, n)| Some((k?, n)))
                        .collect();
                    let w = ui.available_width();
                    combo(ui, "ring", &mut self.forms.radial_metric, &items, w);
                }
            });
            ui.label(
                RichText::new(l.t(
                    "Con un nodo seleccionado, los anillos son distancias a ese nodo.",
                    "With a node selected, rings are distances to that node.",
                ))
                .size(11.0)
                .color(t.muted),
            );
        }
        if s.layout.is_physics() {
            section(ui, l.t("Física", "Physics"));
            let mut p = s.force;
            let mut c = false;
            let fa2 = s.layout == LayoutKind::ForceAtlas2;
            field(ui, l.t("Repulsión", "Repulsion"), |ui| {
                c |= slider(ui, &mut p.scaling, 0.5..=200.0, true).changed()
            });
            field(ui, l.t("Gravedad", "Gravity"), |ui| {
                c |= slider(ui, &mut p.gravity, 0.0..=10.0, false).changed()
            });
            field(ui, l.t("Precisión θ", "Accuracy θ"), |ui| {
                c |= slider(ui, &mut p.theta, 0.0..=1.5, false).changed()
            });
            field(ui, l.t("Influencia peso", "Weight influence"), |ui| {
                c |= slider(ui, &mut p.weight_influence, 0.0..=2.0, false).changed();
            });
            field(ui, l.t("Atracción grupo", "Group pull"), |ui| {
                c |= slider(ui, &mut p.community_pull, 0.0..=2.0, false).changed();
            });
            if p.community_pull > 0.0 && s.communities.is_none() {
                ui.label(
                    RichText::new(l.t(
                        "Detecta comunidades para usar esta atracción.",
                        "Detect communities to use this pull.",
                    ))
                    .size(11.0)
                    .color(t.warn_text()),
                );
            }
            ui.add_enabled_ui(fa2, |ui| {
                c |= widgets::check(
                    ui,
                    &mut p.strong_gravity,
                    l.t("Gravedad fuerte", "Strong gravity"),
                )
                .changed();
                c |=
                    widgets::check(ui, &mut p.lin_log, l.t("Modo LinLog", "LinLog mode")).changed();
            });
            c |= widgets::check(
                ui,
                &mut p.prevent_overlap,
                l.t("Evitar solapamiento", "Prevent overlap"),
            )
            .changed();
            if c {
                s.force = p;
                s.dirty = true;
                if let Some(e) = &self.engine {
                    e.set_params(p);
                    // Un cambio de parámetros reactiva la simulación convergida.
                    if !running {
                        e.set_running(true);
                    }
                }
            }
            ui.horizontal(|ui| {
                let (icon, text) = if running {
                    (Icon::Pause, l.t("Pausar", "Pause"))
                } else {
                    (Icon::Play, l.t("Ejecutar", "Run"))
                };
                if Btn::new(text)
                    .with(icon)
                    .kind(Kind::Primary)
                    .show(ui)
                    .clicked()
                {
                    self.exec(s, Cmd::TogglePhysics);
                }
                if Btn::new(l.t("Valores iniciales", "Defaults"))
                    .show(ui)
                    .clicked()
                {
                    let kind = s.force.kind;
                    s.force = ForceParams {
                        kind,
                        ..Default::default()
                    };
                    s.dirty = true;
                    if let Some(e) = &self.engine {
                        e.set_params(s.force);
                        e.set_running(true);
                    }
                }
            });
            if let Some(e) = &self.engine {
                let state = if running {
                    format!(
                        "{} · {} · {:.1} ms",
                        l.t("Simulando", "Simulating"),
                        e.status.ticks(),
                        f64::from(e.status.tick_micros()) / 1000.0
                    )
                } else if e.status.converged() {
                    format!("{} · {}", l.t("Convergido", "Converged"), e.status.ticks())
                } else {
                    l.t("En pausa", "Paused").to_owned()
                };
                ui.label(RichText::new(state).font(theme::mono(11.0)).color(t.text2));
            }
        }
        section(ui, l.t("Semilla", "Seed"));
        ui.horizontal(|ui| {
            let r = ui.add(DragValue::new(&mut s.seed).speed(1.0));
            if r.changed() {
                s.dirty = true;
            }
            if Btn::new(l.t("Redistribuir", "Redistribute"))
                .hint(l.t(
                    "Reinicia las posiciones con esta semilla",
                    "Restart positions with this seed",
                ))
                .show(ui)
                .clicked()
            {
                self.reseed(s);
            }
        });
        self.saved_views(ui, s);
    }

    fn saved_views(&mut self, ui: &mut Ui, s: &mut SharedGraphState) {
        let l = self.lang();
        section(ui, l.t("Vistas guardadas", "Saved views"));
        ui.horizontal(|ui| {
            let w = ui.available_width() - 36.0;
            ui.add(
                TextEdit::singleline(&mut self.forms.bookmark)
                    .hint_text(l.t("Nombre", "Name"))
                    .desired_width(w - 8.0),
            );
            if Btn::icon(Icon::Bookmark)
                .kind(Kind::Normal)
                .hint(l.t("Guardar la vista actual", "Save current view"))
                .show(ui)
                .clicked()
            {
                self.exec(s, Cmd::Bookmark);
            }
        });
        let mut remove = None;
        for (i, b) in s.bookmarks.iter().enumerate() {
            ui.horizontal(|ui| {
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if Btn::icon(Icon::Trash)
                        .hint(l.t("Eliminar", "Delete"))
                        .show(ui)
                        .clicked()
                    {
                        remove = Some(i);
                    }
                    if Btn::new(&b.name).full().show(ui).clicked() {
                        self.camera.fly_to(b.center, b.zoom);
                        self.auto_fit = false;
                    }
                });
            });
        }
        if let Some(i) = remove {
            s.bookmarks.remove(i);
            s.dirty = true;
        }
    }

    /// Fila de algoritmo: ejecutar, tiempo o progreso con cancelación.
    fn job_row(&mut self, ui: &mut Ui, s: &mut SharedGraphState, job: Job, hint: &str) {
        let l = self.lang();
        let t = Tokens::of(ui);
        let key = job.key();
        let name = match job {
            Job::Forest { maximum: false } => l.t("Árbol mínimo", "Minimum tree"),
            Job::Forest { maximum: true } => l.t("Árbol máximo", "Maximum tree"),
            _ => names::job(&job, l),
        };
        if self.progress_row(ui, key, name) {
            return;
        }
        ui.horizontal(|ui| {
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if Btn::icon(Icon::Play)
                    .kind(Kind::Normal)
                    .hint(l.t("Ejecutar", "Run"))
                    .show(ui)
                    .clicked()
                {
                    self.run(s, job);
                }
                if let Some(ms) = self.done.get(key) {
                    let loose = s.notes.get(key).is_some_and(|n| !n.converged);
                    if loose {
                        ui.label(RichText::new("≈").color(t.warn_text()))
                            .on_hover_text(l.t(
                                "No convergió: los valores son orientativos",
                                "Did not converge: values are indicative",
                            ));
                    }
                    ui.label(
                        RichText::new(millis(*ms))
                            .font(theme::mono(10.5))
                            .color(t.accent_text),
                    );
                    done_mark(ui, t.accent_text);
                }
                ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
                    ui.add(egui::Label::new(name).truncate())
                        .on_hover_text(hint);
                });
            });
        });
    }

    /// Progreso del trabajo `key`; `false` si no está en marcha.
    pub fn progress_row(&mut self, ui: &mut Ui, key: &str, name: &str) -> bool {
        let l = self.lang();
        let t = Tokens::of(ui);
        let Some(r) = self.running.iter().find(|r| r.key == key) else {
            return false;
        };
        ui.horizontal(|ui| {
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if Btn::icon(Icon::Close)
                    .kind(Kind::Normal)
                    .hint(l.t("Cancelar", "Cancel"))
                    .show(ui)
                    .clicked()
                {
                    r.task.cancel();
                }
                let pct = format!("{:.0} %", r.task.progress() * 100.0);
                ui.label(RichText::new(pct).font(theme::mono(10.5)).color(t.text2))
                    .on_hover_text(millis(r.start.elapsed().as_secs_f64() * 1000.0));
                ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
                    ui.add(egui::Label::new(name).truncate());
                });
            });
        });
        widgets::progress(ui, r.task.progress());
        true
    }

    /// Aviso de resultados anteriores al último cambio de datos.
    pub fn stale_card(&mut self, ui: &mut Ui, s: &mut SharedGraphState) {
        if s.stale.is_empty() {
            return;
        }
        let l = self.lang();
        let t = Tokens::of(ui);
        ui.add_space(6.0);
        card(ui, |ui| {
            ui.spacing_mut().item_spacing.y = 4.0;
            ui.label(
                RichText::new(l.t("Resultados desactualizados", "Outdated results"))
                    .font(theme::strong(12.5))
                    .color(t.warn_text()),
            );
            let mut names: Vec<String> = s
                .stale
                .metrics
                .iter()
                .map(|m| names::column(m, l))
                .collect();
            names.extend(
                s.stale
                    .findings
                    .iter()
                    .map(|k| graphaxis_algo::report::finding_name(*k, l).to_owned()),
            );
            if s.stale.links {
                names.push(l.t("Enlaces probables", "Likely links").into());
            }
            if s.stale.duplicates {
                names.push(l.t("Posibles duplicados", "Possible duplicates").into());
            }
            if s.stale.curves {
                names.push(l.t("Resiliencia", "Resilience").into());
            }
            let all = names.join(", ");
            let short = match names.len() {
                0..=4 => all.clone(),
                n => format!("{}… (+{})", names[..4].join(", "), n - 4),
            };
            ui.add(egui::Label::new(RichText::new(short).size(11.0).color(t.text2)).wrap())
                .on_hover_text(all);
            if self.recalculating() {
                ui.label(
                    RichText::new(l.t("Recalculando…", "Recalculating…"))
                        .size(11.0)
                        .color(t.text2),
                );
                return;
            }
            ui.horizontal(|ui| {
                let hint = l.t(
                    "Repite los análisis con los datos actuales",
                    "Repeat the analyses with the current data",
                );
                if Btn::new(l.t("Recalcular", "Recalculate"))
                    .with(Icon::Refresh)
                    .hint(hint)
                    .show(ui)
                    .clicked()
                {
                    self.later(Cmd::Recalculate);
                }
                let hint = l.t("Elimina estos resultados", "Remove these results");
                if Btn::new(l.t("Quitar", "Remove"))
                    .kind(Kind::Ghost)
                    .hint(hint)
                    .show(ui)
                    .clicked()
                {
                    self.later(Cmd::DropStale);
                }
            });
        });
    }

    fn algorithms_tab(&mut self, ui: &mut Ui, s: &mut SharedGraphState) {
        let l = self.lang();
        let t = Tokens::of(ui);
        self.stale_card(ui, s);
        section(ui, l.t("Centralidad", "Centrality"));
        let pivots = self.forms.pivots;
        let jobs = [
            (
                Job::PageRank {
                    damping: self.forms.damping,
                    tolerance: 1e-10,
                },
                l.t(
                    "Importancia por enlaces recibidos",
                    "Importance by incoming links",
                ),
            ),
            (Job::Hits, l.t("Hubs y autoridades", "Hubs and authorities")),
            (
                Job::Betweenness { pivots },
                l.t(
                    "Presencia en caminos mínimos; muestreada en grafos grandes",
                    "Presence on shortest paths; sampled on large graphs",
                ),
            ),
            (
                Job::Harmonic { pivots },
                l.t(
                    "Cercanía al resto de la red; muestreada en grafos grandes",
                    "Closeness to the rest of the network; sampled on large graphs",
                ),
            ),
            (
                Job::Eigenvector,
                l.t(
                    "Importancia por estar junto a nodos importantes",
                    "Importance from being next to important nodes",
                ),
            ),
            (
                Job::Katz {
                    alpha: self.forms.alpha(),
                },
                l.t(
                    "Como el autovector, contando también los caminos largos",
                    "Like eigenvector, also counting longer walks",
                ),
            ),
            (
                Job::Degree,
                l.t("Conexiones y suma de pesos", "Connections and weight sum"),
            ),
            (
                Job::KCore,
                l.t(
                    "Núcleo más denso al que pertenece",
                    "Densest core it belongs to",
                ),
            ),
            (
                Job::Clustering,
                l.t("Conexión entre vecinos", "Connection among neighbours"),
            ),
            (
                Job::Components,
                l.t(
                    "Componentes débiles y fuertes",
                    "Weak and strong components",
                ),
            ),
        ];
        card(ui, |ui| {
            ui.spacing_mut().item_spacing.y = 3.0;
            for (j, hint) in jobs {
                self.job_row(ui, s, j, hint);
            }
        });
        ui.collapsing(l.t("Parámetros", "Parameters"), |ui| {
            field(ui, l.t("Amortiguación", "Damping"), |ui| {
                slider(ui, &mut self.forms.damping, 0.0..=0.99, false)
            });
            field(ui, l.t("Pivotes", "Pivots"), |ui| {
                slider(ui, &mut self.forms.pivots, 16..=4096, true)
            })
            .on_hover_text(l.t(
                "Nodos muestreados por encima de 5000 nodos",
                "Nodes sampled above 5000 nodes",
            ));
            field(ui, l.t("Atenuación α", "Attenuation α"), |ui| {
                let auto = l.t("automática", "automatic");
                ui.add(
                    DragValue::new(&mut self.forms.katz)
                        .range(0.0..=10.0)
                        .speed(0.002)
                        .custom_formatter(
                            |x, _| {
                                if x > 0.0 {
                                    fmt_num(x)
                                } else {
                                    auto.to_owned()
                                }
                            },
                        ),
                )
            })
            .on_hover_text(l.t(
                "Solo para Katz. Con 0 se elige un valor que converge",
                "Katz only. With 0, a converging value is chosen",
            ));
        });

        section(ui, l.t("Estructura", "Structure"));
        let jobs = [
            (
                Job::Topological,
                l.t(
                    "Ordena los nodos para que cada arista vaya hacia delante",
                    "Sorts nodes so that every edge points forward",
                ),
            ),
            (
                Job::CriticalPath,
                l.t(
                    "Camino con la mayor suma de pesos, sin ciclos",
                    "Path with the largest weight sum, without cycles",
                ),
            ),
            (
                Job::Forest { maximum: false },
                l.t(
                    "Árbol de expansión: conecta todo con el menor peso total",
                    "Spanning tree: connects everything with the least total weight",
                ),
            ),
            (
                Job::Forest { maximum: true },
                l.t(
                    "Árbol de expansión: conecta todo con el mayor peso total",
                    "Spanning tree: connects everything with the most total weight",
                ),
            ),
        ];
        card(ui, |ui| {
            ui.spacing_mut().item_spacing.y = 3.0;
            for (j, hint) in jobs {
                self.job_row(ui, s, j, hint);
            }
        });

        section(ui, l.t("Comunidades", "Communities"));
        segmented(
            ui,
            &mut self.forms.method,
            &[(Method::Leiden, "Leiden"), (Method::Louvain, "Louvain")],
        );
        field(ui, l.t("Resolución γ", "Resolution γ"), |ui| {
            slider(ui, &mut self.forms.resolution, 0.05..=10.0, true)
        });
        let job = Job::Communities {
            method: self.forms.method,
            resolution: self.forms.resolution,
        };
        self.big_button(
            ui,
            s,
            job,
            l.t("Detectar comunidades", "Detect communities"),
        );
        if let Some(c) = s.communities.clone() {
            ui.horizontal(|ui| {
                ui.label(RichText::new(format!("Q = {:.4}", c.modularity)).font(theme::mono(11.5)));
                ui.label(
                    RichText::new(format!("{} {}", c.info.len(), l.t("grupos", "groups")))
                        .color(t.text2),
                );
            });
            let mut open = None;
            for i in c.info.iter().take(8) {
                let row = ui
                    .horizontal(|ui| {
                        swatch(ui, color(category_color(i.id as usize)));
                        ui.label(RichText::new(format!("{:>3}", i.id)).font(theme::mono(11.0)));
                        let name = s.graph.as_ref().map_or("", |g| g.label(i.representative));
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            ui.label(
                                RichText::new(thousands(i.size))
                                    .font(theme::mono(11.0))
                                    .color(t.text2),
                            );
                            ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
                                ui.add(
                                    egui::Label::new(RichText::new(name).color(t.text2)).truncate(),
                                );
                            });
                        });
                    })
                    .response;
                let r = row
                    .interact(egui::Sense::click())
                    .on_hover_cursor(egui::CursorIcon::PointingHand);
                if r.on_hover_text(l.t("Aislar esta comunidad", "Isolate this community"))
                    .clicked()
                {
                    open = Some(i.id);
                }
            }
            if let (Some(id), Some(c)) = (open, s.community_labels()) {
                let n = (0..c.len() as u32)
                    .filter(|&u| c[u as usize] == id)
                    .collect();
                self.isolate(s, Some(n));
            }
        }

        section(ui, l.t("Origen y destino", "Source and target"));
        self.terminals(ui, s);
        ui.horizontal(|ui| {
            widgets::check(
                ui,
                &mut self.forms.weighted,
                l.t("Usar pesos", "Use weights"),
            );
            ui.add_space(6.0);
            ui.label(RichText::new(l.t("Alternativas", "Alternatives")).color(t.text2));
            ui.add(DragValue::new(&mut self.forms.k).range(1..=20));
        });
        let ends = s.terminals.0.zip(s.terminals.1);
        ui.add_enabled_ui(ends.is_some(), |ui| {
            let (source, target) = ends.unwrap_or((0, 0));
            let job = Job::Path {
                source,
                target,
                weighted: self.forms.weighted,
                k: self.forms.k,
            };
            self.big_button(ui, s, job, l.t("Camino más corto", "Shortest path"));
            self.big_button(
                ui,
                s,
                Job::MaxFlow {
                    source,
                    sink: target,
                },
                l.t("Flujo máximo y corte", "Max flow and cut"),
            );
        });
        if let Some((f, cut)) = self.flow {
            kv(ui, l.t("Flujo máximo", "Maximum flow"), &fmt_num(f));
            kv(
                ui,
                l.t("Aristas del corte mínimo", "Min-cut edges"),
                &cut.to_string(),
            );
        }
        let mut open = None;
        for (i, p) in self.paths.iter().enumerate() {
            let text = format!(
                "{} {} · {} {}",
                p.edges.len(),
                l.t("saltos", "hops"),
                l.t("coste", "cost"),
                fmt_num(p.cost)
            );
            if Btn::new(&text)
                .full()
                .hint(l.t("Mostrar este camino", "Show this path"))
                .show(ui)
                .clicked()
            {
                open = Some(i);
            }
        }
        if let Some(i) = open {
            self.show_path(s, i);
        }
    }

    /// Botón principal que se sustituye por el progreso mientras calcula.
    pub fn big_button(&mut self, ui: &mut Ui, s: &mut SharedGraphState, job: Job, text: &str) {
        let key = job.key();
        if self.progress_row(ui, key, text) {
            return;
        }
        let done = self.done.get(key).map(|ms| millis(*ms));
        // Una sola acción destacada por pestaña.
        let main = matches!(
            job,
            Job::Communities { .. } | Job::Cycles(_) | Job::Links { .. }
        );
        let kind = if main { Kind::Primary } else { Kind::Normal };
        let mut b = Btn::new(text).kind(kind).full();
        if let Some(d) = &done {
            b = b.with(Icon::Check).hint(d);
        }
        if b.show(ui).clicked() {
            self.run(s, job);
        }
    }

    fn terminals(&mut self, ui: &mut Ui, s: &mut SharedGraphState) {
        let l = self.lang();
        let t = Tokens::of(ui);
        let sel = s.selection.first().copied();
        for (first, label) in [
            (true, l.t("Origen", "Source")),
            (false, l.t("Destino", "Target")),
        ] {
            let cur = if first { s.terminals.0 } else { s.terminals.1 };
            ui.horizontal(|ui| {
                let (r, _) = ui.allocate_exact_size(vec2(50.0, 24.0), egui::Sense::hover());
                ui.painter().text(
                    r.left_center(),
                    egui::Align2::LEFT_CENTER,
                    label,
                    egui::FontId::proportional(12.5),
                    t.text2,
                );
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    ui.add_enabled_ui(sel.is_some(), |ui| {
                        if Btn::icon(Icon::Target)
                            .kind(Kind::Normal)
                            .hint(l.t("Usar el nodo seleccionado", "Use the selected node"))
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
                    });
                    let name = match (cur, &s.graph) {
                        (Some(u), Some(g)) => g.label(u).to_owned(),
                        _ => l.t("Elegir…", "Choose…").to_owned(),
                    };
                    if Btn::new(&name)
                        .full()
                        .hint(l.t("Buscar un nodo", "Search a node"))
                        .show(ui)
                        .clicked()
                    {
                        self.palette.pick_terminal(first);
                    }
                });
            });
        }
    }

    fn audit_tab(&mut self, ui: &mut Ui, s: &mut SharedGraphState) {
        let l = self.lang();
        let t = Tokens::of(ui);
        self.stale_card(ui, s);
        section(ui, l.t("Ciclos sospechosos", "Suspicious cycles"));
        card(ui, |ui| {
            field(ui, l.t("Longitud máx.", "Max length"), |ui| {
                slider(ui, &mut self.forms.cycles.max_len, 2..=12, false)
            });
            field(ui, l.t("Peso mínimo", "Min weight"), |ui| {
                ui.add(
                    DragValue::new(&mut self.forms.cycles.min_weight)
                        .range(0.0..=f64::MAX)
                        .speed(1.0),
                )
            });
            segmented(
                ui,
                &mut self.forms.cycles.rank,
                &[
                    (CycleRank::TotalFlow, l.t("Por volumen", "By volume")),
                    (CycleRank::Bottleneck, l.t("Por cuello", "By bottleneck")),
                ],
            );
            let j = Job::Cycles(self.forms.cycles);
            self.big_button(ui, s, j, l.t("Buscar ciclos", "Find cycles"));
        });
        section(
            ui,
            l.t("Nodos de paso (smurfing)", "Pass-through (smurfing)"),
        );
        card(ui, |ui| {
            field(ui, l.t("Percentil grado", "Degree pctl."), |ui| {
                slider(ui, &mut self.forms.pass.percentile, 0.0..=99.0, false)
            });
            field(ui, l.t("Retención máx.", "Max retention"), |ui| {
                slider(ui, &mut self.forms.pass.epsilon, 0.0..=1.0, false)
            });
            let j = Job::PassThrough(self.forms.pass);
            self.big_button(
                ui,
                s,
                j,
                l.t("Buscar nodos de paso", "Find pass-through nodes"),
            );
        });
        section(ui, l.t("Intermediarios y atípicos", "Brokers and outliers"));
        card(ui, |ui| {
            field(ui, l.t("Participación mín.", "Min participation"), |ui| {
                slider(
                    ui,
                    &mut self.forms.brokers.min_participation,
                    0.0..=1.0,
                    false,
                )
            });
            let j = Job::Brokers(self.forms.brokers);
            self.big_button(ui, s, j, l.t("Buscar intermediarios", "Find brokers"));
            field(ui, l.t("Umbral Z", "Z threshold"), |ui| {
                slider(ui, &mut self.forms.z, 1.0..=20.0, false)
            });
            let j = Job::Outliers {
                threshold: self.forms.z,
            };
            self.big_button(ui, s, j, l.t("Buscar valores atípicos", "Find outliers"));
        });
        section(ui, l.t("Puntos críticos", "Critical points"));
        self.big_button(
            ui,
            s,
            Job::Critical,
            l.t("Articulaciones y puentes", "Cut vertices and bridges"),
        );

        section(ui, l.t("Simulación de caídas", "What-if removals"));
        let dropped: Vec<u32> = s.masks.dropped_nodes.iter().collect();
        if dropped.is_empty() {
            ui.label(
                RichText::new(l.t(
                    "Selecciona nodos en el lienzo y simula su caída.",
                    "Select nodes on the canvas and simulate their removal.",
                ))
                .size(11.5)
                .color(t.muted),
            );
        }
        let mut restore = None;
        for &u in dropped.iter().take(12) {
            ui.horizontal(|ui| {
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if Btn::icon(Icon::Undo)
                        .hint(l.t("Restaurar", "Restore"))
                        .height(20.0)
                        .show(ui)
                        .clicked()
                    {
                        restore = Some(u);
                    }
                    ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
                        let name = s.graph.as_ref().map_or("", |g| g.label(u));
                        ui.add(
                            egui::Label::new(RichText::new(name).color(t.alert_text())).truncate(),
                        );
                    });
                });
            });
        }
        if dropped.len() > 12 {
            ui.label(RichText::new(format!("+{}", dropped.len() - 12)).color(t.muted));
        }
        if let Some(u) = restore {
            self.toggle_drop(s, &[u]);
        }
        ui.add_enabled_ui(!s.selection.is_empty(), |ui| {
            if Btn::new(l.t(
                "Simular caída de la selección",
                "Simulate removing selection",
            ))
            .kind(Kind::Danger)
            .full()
            .show(ui)
            .clicked()
            {
                self.exec(s, Cmd::Simulate);
            }
        });
        if s.has_drops()
            && Btn::new(l.t("Restaurar todo", "Restore all"))
                .with(Icon::Undo)
                .full()
                .show(ui)
                .clicked()
        {
            self.exec(s, Cmd::RestoreDrops);
        }

        section(ui, l.t("Curva de percolación", "Percolation curve"));
        card(ui, |ui| {
            for k in Strategy::ALL {
                let mut on = self.forms.curve.strategies.contains(&k);
                ui.horizontal(|ui| {
                    swatch(ui, color(strategy_color(k)));
                    if widgets::check(ui, &mut on, strategy_name(k, l)).changed() {
                        self.forms.curve.strategies = Strategy::ALL
                            .into_iter()
                            .filter(|x| {
                                if *x == k {
                                    on
                                } else {
                                    self.forms.curve.strategies.contains(x)
                                }
                            })
                            .collect();
                    }
                });
            }
            field(ui, l.t("Fracción máx.", "Max fraction"), |ui| {
                slider(ui, &mut self.forms.curve.max_fraction, 0.05..=1.0, false)
            });
            field(ui, l.t("Semillas", "Seeds"), |ui| {
                slider(ui, &mut self.forms.curve.random_runs, 1..=100, true)
            })
            .on_hover_text(l.t(
                "Repeticiones promediadas del fallo aleatorio",
                "Averaged repetitions of random failure",
            ));
            ui.add_enabled_ui(!self.forms.curve.strategies.is_empty(), |ui| {
                let j = Job::Percolation(self.forms.curve.clone());
                self.big_button(ui, s, j, l.t("Calcular curva", "Compute curve"));
            });
        });
    }
}

fn done_mark(ui: &mut Ui, c: egui::Color32) {
    let (r, _) = ui.allocate_exact_size(vec2(12.0, 12.0), egui::Sense::hover());
    crate::icons::paint(ui.painter(), r, Icon::Check, c);
}

/// Duración legible.
pub fn millis(ms: f64) -> String {
    if ms < 1.0 {
        "<1 ms".into()
    } else if ms < 1000.0 {
        format!("{ms:.0} ms")
    } else {
        format!("{:.1} s", ms / 1000.0)
    }
}

/// Hasta 13 valores distintos de una columna: basta para elegir el control.
fn distinct(c: &ColumnData) -> Vec<String> {
    let mut seen = BTreeMap::new();
    for i in 0..c.len() as u32 {
        if !c.is_null(i) {
            seen.entry(c.text(i)).or_insert(());
            if seen.len() > 12 {
                break;
            }
        }
    }
    seen.into_keys().collect()
}

fn attribute_editor(ui: &mut Ui, i: usize, a: &mut AttrFilter, c: &ColumnData, l: Lang) -> bool {
    match &mut a.op {
        AttrOp::Range { min, max } => {
            let Some((lo, hi)) = c.range() else {
                return false;
            };
            let mut v = [*min, *max];
            if matches!(c, ColumnData::Timestamp(_)) {
                let d = graphaxis_core::datetime::format_date;
                ui.label(
                    RichText::new(format!("{} – {}", d(v[0] as i64), d(v[1] as i64))).size(11.0),
                );
            }
            let int = matches!(c, ColumnData::Int64(_));
            let r = range_slider(ui, &format!("attr{i}"), &mut v, lo, hi, int);
            (*min, *max) = (v[0], v[1]);
            r
        }
        AttrOp::Contains { text } => ui
            .add(
                TextEdit::singleline(text)
                    .hint_text(l.t("Contiene…", "Contains…"))
                    .desired_width(f32::INFINITY),
            )
            .changed(),
        AttrOp::OneOf { values } => {
            let mut changed = false;
            for v in distinct(c) {
                let mut on = values.contains(&v);
                if widgets::check(ui, &mut on, &v).changed() {
                    if on {
                        values.push(v);
                    } else {
                        values.retain(|x| *x != v);
                    }
                    changed = true;
                }
            }
            changed
        }
    }
}
