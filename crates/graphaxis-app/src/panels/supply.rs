//! Cadena de suministro: papel de las columnas, orígenes y destinos, flujo y
//! escenarios geográficos.

use super::left::column_items;
use crate::{
    app::{App, Cmd},
    help::{self, Topic},
    icons::Icon,
    names,
    panels::status::thousands,
    theme::{self, Tokens},
    widgets::{self, card, combo, field, kv, kv_color, section, segmented, slider, Btn, Kind},
};
use egui::{pos2, vec2, Align, DragValue, Layout, Rect, RichText, Stroke, Ui};
use graphaxis_algo::report::fmt_num;
use graphaxis_core::{
    detect::{amounts, Measure},
    view::Lang,
    ColumnData, Graph, Msg, Table,
};
use graphaxis_geo::{
    distance::circle,
    project,
    zones::{self, Country},
    GeoColumns, LatLon, WORLD,
};
use graphaxis_mcp::{
    supply::{FlowSummary, Skipped},
    Job, SharedGraphState,
};
use std::{collections::BTreeMap, sync::Arc};

/// Grupos de nodos que se ofrecen como máximo.
const MAX_GROUPS: usize = 400;

/// Elección de orígenes o destinos por el valor de una columna.
#[derive(Default)]
pub struct GroupForm {
    /// Fila abierta: orígenes (`true`) o destinos.
    open: Option<bool>,
    column: Option<String>,
    key: Option<(u64, String)>,
    groups: Vec<(String, Vec<u32>)>,
}

pub struct ZoneForm {
    pub by_radius: bool,
    country: Option<Country>,
    pub center: Option<LatLon>,
    pub km: f64,
    key: Option<(u64, GeoColumns)>,
    countries: Arc<BTreeMap<Country, Vec<u32>>>,
    near_key: Option<(u64, GeoColumns, [u64; 3])>,
    near: Vec<u32>,
}

impl Default for ZoneForm {
    fn default() -> Self {
        Self {
            by_radius: false,
            country: None,
            center: None,
            km: 500.0,
            key: None,
            countries: Arc::default(),
            near_key: None,
            near: Vec::new(),
        }
    }
}

impl ZoneForm {
    pub fn forget(&mut self) {
        *self = Self {
            by_radius: self.by_radius,
            km: self.km,
            ..Default::default()
        };
    }

    fn sync(&mut self, s: &SharedGraphState, g: &Graph) {
        let c = s.geo_columns();
        let key = Some((s.graph_revision, c.clone()));
        if self.key != key {
            self.countries = Arc::new(zones::countries(g, &c));
            self.key = key;
        }
        let Some(p) = self.center.filter(|_| self.by_radius) else {
            return;
        };
        let shape = [p.lat, p.lon, self.km].map(f64::to_bits);
        let key = Some((s.graph_revision, c, shape));
        if self.near_key != key {
            self.near = zones::within(g, &key.as_ref().unwrap().1, p, self.km);
            self.near_key = key;
        }
    }
}

pub fn measure_name(m: Measure, l: Lang) -> &'static str {
    match m {
        Measure::Hops => l.t("Saltos", "Hops"),
        Measure::Weight => l.t("Peso", "Weight"),
        Measure::Cost => l.t("Coste", "Cost"),
        Measure::Time => l.t("Tiempo", "Time"),
        Measure::Distance => l.t("Distancia", "Distance"),
    }
}

/// Aviso de lo que se ha quedado fuera por falta de datos.
fn skipped_text(x: Skipped, l: Lang) -> String {
    let mut parts = Vec::new();
    if x.edges > 0 {
        parts.push(names::edges(x.edges, l));
    }
    if x.nodes > 0 {
        parts.push(names::nodes(x.nodes, l));
    }
    format!(
        "{}: {}",
        l.t("Sin datos, no participan", "Without data, not used"),
        parts.join(", ")
    )
}

fn note(ui: &mut Ui, text: &str) {
    let t = Tokens::of(ui);
    ui.label(RichText::new(text).size(11.0).color(t.muted));
}

/// Columnas de cantidades, con la opción de no usar ninguna.
fn amount_items(table: &Table, l: Lang, none: &str) -> Vec<(Option<String>, String)> {
    let mut v = column_items(table, l, true, none);
    v.retain(|(c, _)| {
        c.as_ref()
            .is_none_or(|c| table.data(c).is_some_and(|d| amounts(d)))
    });
    v
}

impl App {
    pub fn supply_section(&mut self, ui: &mut Ui, s: &mut SharedGraphState) {
        let l = self.lang();
        let Some(g) = s.graph.clone() else { return };
        section(ui, l.t("Caminos y flujo", "Paths and flow"));
        self.role_card(ui, s, &g);
        ui.add_space(2.0);
        self.end_row(ui, s, &g, true);
        self.end_row(ui, s, &g, false);
        let roles = s.supply_roles();
        let auto = s.terminals.0.is_empty() && s.terminals.1.is_empty();
        if auto && s.can_flow() {
            note(
                ui,
                l.t(
                    "Sin elegir nodos, el flujo va de todos los que tienen oferta a todos los que tienen demanda.",
                    "With no nodes chosen, flow goes from every node with supply to every node with demand.",
                ),
            );
        } else if roles.supply.is_some() || roles.demand.is_some() {
            let mut on = !roles.unlimited;
            let r = widgets::check(
                ui,
                &mut on,
                l.t("Respetar oferta y demanda", "Respect supply and demand"),
            );
            if r.on_hover_text(l.t(
                "Cada origen envía como mucho su oferta y cada destino recibe como mucho su demanda",
                "Each source sends at most its supply and each target receives at most its demand",
            ))
            .changed()
            {
                let mut x = s.roles.clone();
                x.unlimited = !on;
                s.set_roles(x);
            }
        }
        self.measure_field(ui, s);
        let by = roles.measure;
        let ends = match (s.terminals.0.as_slice(), s.terminals.1.as_slice()) {
            ([a], [b]) => Some((*a, *b)),
            _ => None,
        };
        ui.horizontal(|ui| {
            let t = Tokens::of(ui);
            ui.label(
                RichText::new(l.t("Caminos alternativos", "Alternative paths")).color(t.text2),
            );
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                ui.add(DragValue::new(&mut self.forms.k).range(1..=20));
            });
        });
        let (source, target) = ends.unwrap_or((0, 0));
        let job = Job::Path {
            source,
            target,
            by,
            k: self.forms.k,
        };
        let why = l.t(
            "El camino necesita un solo origen y un solo destino",
            "A path needs exactly one source and one target",
        );
        let text = l.t("Camino más corto", "Shortest path");
        self.big_button_if(ui, s, ends.is_some(), job, text, why);
        let on = s.can_flow();
        let why = l.t(
            "Elige orígenes y destinos, o las columnas de oferta y demanda",
            "Choose sources and targets, or the supply and demand columns",
        );
        let text = l.t("Flujo máximo y corte", "Max flow and cut");
        self.big_button_if(ui, s, on, Job::MaxFlow, text, why);
        let text = l.t("Flujo de coste mínimo", "Minimum-cost flow");
        self.big_button_if(ui, s, on, Job::MinCost { by }, text, why);
        if let Some(f) = s.flow.clone() {
            self.flow_card(ui, s, &g, &f);
        }
        self.path_list(ui, s);
    }

    /// Qué columna hace de coste, tiempo, distancia, capacidad, oferta y demanda.
    fn role_card(&mut self, ui: &mut Ui, s: &mut SharedGraphState, g: &Graph) {
        let l = self.lang();
        let used = s.supply_roles();
        let mut next = used.clone();
        let none = l.t("Ninguna", "None");
        let edges = amount_items(&g.edges, l, none);
        let capacity = amount_items(&g.edges, l, l.t("Peso", "Weight"));
        let nodes = amount_items(&g.nodes, l, none);
        card(ui, |ui| {
            ui.spacing_mut().item_spacing.y = 4.0;
            for (name, id, c, items) in [
                (l.t("Coste", "Cost"), "r-cost", &mut next.cost, &edges),
                (l.t("Tiempo", "Time"), "r-time", &mut next.time, &edges),
                (
                    l.t("Distancia", "Distance"),
                    "r-km",
                    &mut next.distance,
                    &edges,
                ),
                (
                    l.t("Capacidad", "Capacity"),
                    "r-cap",
                    &mut next.capacity,
                    &capacity,
                ),
                (l.t("Oferta", "Supply"), "r-sup", &mut next.supply, &nodes),
                (l.t("Demanda", "Demand"), "r-dem", &mut next.demand, &nodes),
            ] {
                field(ui, name, |ui| {
                    let w = ui.available_width();
                    combo(ui, id, c, items, w);
                });
            }
        });
        if next != used {
            // Un texto vacío recuerda que se eligió «Ninguna».
            let mut x = s.roles.clone();
            let was = used.clone().columns_mut().map(|c| c.1.clone());
            for (i, (_, c)) in next.columns_mut().into_iter().enumerate() {
                if *c != was[i] {
                    *x.columns_mut()[i].1 = Some(c.clone().unwrap_or_default());
                }
            }
            s.set_roles(x);
            s.dirty = true;
        }
    }

    /// Medida que se minimiza; solo ofrece las que tienen columna.
    fn measure_field(&mut self, ui: &mut Ui, s: &mut SharedGraphState) {
        let l = self.lang();
        let roles = s.supply_roles();
        let items: Vec<(Measure, String)> = Measure::ALL
            .into_iter()
            .filter(|&m| matches!(m, Measure::Hops | Measure::Weight) || roles.column(m).is_some())
            .map(|m| (m, measure_name(m, l).to_owned()))
            .collect();
        let mut m = roles.measure;
        if !items.iter().any(|x| x.0 == m) {
            m = Measure::Hops;
        }
        field(ui, l.t("Minimizar", "Minimise"), |ui| {
            let w = ui.available_width();
            combo(ui, "measure", &mut m, &items, w);
        });
        if m != roles.measure {
            let mut x = s.roles.clone();
            x.measure = m;
            s.set_roles(x);
            s.dirty = true;
        }
    }

    fn end_row(&mut self, ui: &mut Ui, s: &mut SharedGraphState, g: &Graph, first: bool) {
        let l = self.lang();
        let t = Tokens::of(ui);
        let list = if first {
            &s.terminals.0
        } else {
            &s.terminals.1
        };
        let auto = s.terminals.0.is_empty() && s.terminals.1.is_empty() && s.can_flow();
        let name = match list.as_slice() {
            [] if auto && first => l.t("Todos con oferta", "All with supply").to_owned(),
            [] if auto => l.t("Todos con demanda", "All with demand").to_owned(),
            [] => l.t("Elegir…", "Choose…").to_owned(),
            [u] => g.label(*u).to_owned(),
            v => names::nodes(v.len(), l),
        };
        let chosen = !list.is_empty();
        let label = if first {
            l.t("Origen", "Source")
        } else {
            l.t("Destino", "Target")
        };
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 4.0;
            let (r, _) = ui.allocate_exact_size(vec2(50.0, 24.0), egui::Sense::hover());
            ui.painter().text(
                r.left_center(),
                egui::Align2::LEFT_CENTER,
                label,
                egui::FontId::proportional(12.5),
                t.text2,
            );
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if chosen
                    && Btn::icon(Icon::Close)
                        .hint(l.t("Quitar", "Clear"))
                        .show(ui)
                        .clicked()
                {
                    s.set_ends(first, Vec::new());
                }
                let open = self.forms.group.open == Some(first);
                if Btn::icon(Icon::Filter)
                    .kind(Kind::Normal)
                    .active(open)
                    .hint(l.t(
                        "Elegir por categoría o país",
                        "Choose by category or country",
                    ))
                    .show(ui)
                    .clicked()
                {
                    self.forms.group.open = (!open).then_some(first);
                }
                ui.add_enabled_ui(!s.selection.is_empty(), |ui| {
                    if Btn::icon(Icon::Target)
                        .kind(Kind::Normal)
                        .hint(l.t("Usar la selección", "Use the selection"))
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
        if self.forms.group.open == Some(first) {
            self.group_row(ui, s, g, first);
        }
    }

    fn group_row(&mut self, ui: &mut Ui, s: &mut SharedGraphState, g: &Graph, first: bool) {
        let l = self.lang();
        let mut items: Vec<_> = column_items(&g.nodes, l, false, l.t("Columna…", "Column…"));
        items.retain(|(c, _)| {
            c.as_ref().is_none_or(|c| {
                g.nodes
                    .data(c)
                    .is_some_and(|d| matches!(**d, ColumnData::Text(_) | ColumnData::Bool(_)))
            })
        });
        let f = &mut self.forms.group;
        f.column = f.column.take().filter(|c| g.nodes.data(c).is_some());
        let geo = s.geo_columns();
        if f.column.is_none() {
            let category = "category";
            f.column = items
                .iter()
                .filter_map(|x| x.0.clone())
                .find(|c| c == category)
                .or_else(|| geo.country.clone());
        }
        let mut pick: Option<usize> = None;
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 4.0;
            let w = (ui.available_width() - 4.0) / 2.0;
            combo(ui, "group-col", &mut f.column, &items, w);
            let key = f.column.clone().map(|c| (s.graph_revision, c));
            if f.key != key {
                f.groups = match &f.column {
                    Some(c) => groups(g, c, &geo, l),
                    None => Vec::new(),
                };
                f.key = key;
            }
            let mut values = vec![(None, l.t("Valor…", "Value…").to_owned())];
            values.extend(
                f.groups
                    .iter()
                    .enumerate()
                    .map(|(i, x)| (Some(i), format!("{} ({})", x.0, thousands(x.1.len())))),
            );
            combo(ui, "group-val", &mut pick, &values, w);
        });
        if let Some(v) = pick.map(|i| f.groups[i].1.clone()) {
            f.open = None;
            s.set_ends(first, v);
        }
    }

    fn flow_card(&mut self, ui: &mut Ui, s: &mut SharedGraphState, g: &Graph, f: &FlowSummary) {
        let l = self.lang();
        let t = Tokens::of(ui);
        let mut show = None;
        card(ui, |ui| {
            ui.spacing_mut().item_spacing.y = 3.0;
            let title = match f.by {
                Some(_) => l.t("Flujo de coste mínimo", "Minimum-cost flow"),
                None => l.t("Flujo máximo", "Maximum flow"),
            };
            kv(ui, title, &fmt_num(f.value));
            if let (Some(c), Some(by)) = (f.cost, f.by) {
                let name = format!(
                    "{} ({})",
                    l.t("Total", "Total"),
                    measure_name(by, l).to_lowercase()
                );
                kv(ui, &name, &fmt_num(c));
                if f.value > 0.0 {
                    kv(ui, l.t("Por unidad", "Per unit"), &fmt_num(c / f.value));
                }
            }
            kv(
                ui,
                l.t("Orígenes → destinos", "Sources → targets"),
                &format!("{} → {}", thousands(f.sources), thousands(f.sinks)),
            );
            if let Some(d) = f.demand {
                let missing = (d - f.value).max(0.0);
                let c = if missing > d * 1e-9 {
                    t.alert_text()
                } else {
                    t.text
                };
                let name = l.t("Demanda sin atender", "Unmet demand");
                kv_color(ui, name, &fmt_num(missing), c);
            }
            kv(
                ui,
                l.t("Aristas saturadas", "Saturated edges"),
                &thousands(f.saturated),
            );
            kv(
                ui,
                l.t("Aristas del corte mínimo", "Min-cut edges"),
                &thousands(f.cut),
            );
            if f.skipped.any() {
                note(ui, &skipped_text(f.skipped, l));
            }
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 4.0;
                for (text, column) in [
                    (l.t("Flujo", "Flow"), graphaxis_core::view::metric::FLOW),
                    (
                        l.t("Saturadas", "Saturated"),
                        graphaxis_core::view::metric::SATURATED,
                    ),
                ] {
                    if g.edges.data(column).is_some()
                        && Btn::new(text)
                            .hint(l.t("Resaltar en el lienzo", "Highlight on the canvas"))
                            .show(ui)
                            .clicked()
                    {
                        show = Some(column);
                    }
                }
                if !f.short.is_empty()
                    && Btn::new(l.t("Sin atender", "Unmet"))
                        .hint(l.t(
                            "Destinos que reciben menos de lo que piden",
                            "Targets that receive less than they ask for",
                        ))
                        .show(ui)
                        .clicked()
                {
                    show = Some("");
                }
            });
        });
        match show {
            Some("") => self.focus(s, f.short.iter().map(|x| x.0).collect(), Vec::new()),
            Some(c) => {
                let Some(d) = g.edges.data(c) else { return };
                let on = |e: &u32| d.num(*e).is_some_and(|x| x != 0.0);
                let edges: Vec<u32> = (0..g.edge_count() as u32).filter(on).collect();
                self.focus(s, ends_of(g, &edges), edges);
            }
            None => {}
        }
    }

    fn path_list(&mut self, ui: &mut Ui, s: &mut SharedGraphState) {
        let l = self.lang();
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

    /// Caída de un país entero o de un radio alrededor de un punto.
    pub fn zone_section(&mut self, ui: &mut Ui, s: &mut SharedGraphState) {
        let l = self.lang();
        let Some(g) = s.graph.clone() else { return };
        help::section(
            ui,
            l.t("Escenario geográfico", "Geographic scenario"),
            Topic::Regional,
            l,
        );
        self.forms.zone.sync(s, &g);
        let selected = s.selection.first().and_then(|&u| self.location(s, &g, u));
        let mut f = std::mem::take(&mut self.forms.zone);
        let mut run = None;
        card(ui, |ui| {
            segmented(
                ui,
                &mut f.by_radius,
                &[
                    (false, l.t("País", "Country")),
                    (true, l.t("Radio en km", "Radius in km")),
                ],
            );
            if f.by_radius {
                field(ui, l.t("Centro", "Centre"), |ui| {
                    let text = match f.center {
                        Some(p) => format!("{:.2}, {:.2}", p.lat, p.lon),
                        None => l.t("Usar selección", "Use selection").to_owned(),
                    };
                    ui.add_enabled_ui(selected.is_some(), |ui| {
                        if Btn::new(&text)
                            .with(Icon::Target)
                            .full()
                            .hint(l.t(
                                "Tomar la posición del nodo seleccionado",
                                "Take the position of the selected node",
                            ))
                            .show(ui)
                            .clicked()
                        {
                            f.center = selected;
                        }
                    });
                });
                field(ui, l.t("Radio (km)", "Radius (km)"), |ui| {
                    slider(ui, &mut f.km, 1.0..=5000.0, true)
                });
                if f.center.is_none() {
                    note(
                        ui,
                        l.t(
                            "Selecciona un nodo situado, o pulsa con el botón derecho en el mapa.",
                            "Select a located node, or right-click on the map.",
                        ),
                    );
                }
            } else if f.countries.is_empty() {
                note(
                    ui,
                    l.t(
                        "Los nodos no tienen una columna de país. Elígela en los ajustes del mapa.",
                        "Nodes have no country column. Choose one in the map settings.",
                    ),
                );
            } else {
                let mut items = vec![(None, l.t("Elegir…", "Choose…").to_owned())];
                let mut list: Vec<_> = f
                    .countries
                    .iter()
                    .map(|(c, v)| (c.name(l), c, v.len()))
                    .collect();
                list.sort_by(|a, b| a.0.cmp(&b.0));
                items.extend(
                    list.into_iter()
                        .map(|(n, c, k)| (Some(c.clone()), format!("{n} ({k})"))),
                );
                field(ui, l.t("País", "Country"), |ui| {
                    let w = ui.available_width();
                    combo(ui, "zone-country", &mut f.country, &items, w);
                });
            }
            let (zone, nodes) = match (f.by_radius, f.center, &f.country) {
                (true, Some(p), _) => {
                    let km = f.km.round();
                    (
                        Msg::new(
                            format!("{km} km alrededor de {:.2}, {:.2}", p.lat, p.lon),
                            format!("{km} km around {:.2}, {:.2}", p.lat, p.lon),
                        ),
                        f.near.clone(),
                    )
                }
                (false, _, Some(c)) => (
                    Msg::new(c.name(Lang::Es), c.name(Lang::En)),
                    f.countries.get(c).cloned().unwrap_or_default(),
                ),
                _ => (Msg::new("", ""), Vec::new()),
            };
            self.measure_field(ui, s);
            ui.add_enabled_ui(!nodes.is_empty(), |ui| {
                let text = if nodes.is_empty() {
                    l.t("Simular caída de la zona", "Simulate losing the zone")
                        .to_owned()
                } else {
                    format!(
                        "{} {}",
                        l.t("Simular caída de", "Simulate losing"),
                        names::nodes(nodes.len(), l)
                    )
                };
                if Btn::new(&text).kind(Kind::Danger).full().show(ui).clicked() {
                    run = Some(Cmd::DropZone(zone, nodes));
                }
            });
        });
        self.forms.zone = f;
        self.progress_row(
            ui,
            "regional",
            l.t("Midiendo el suministro", "Measuring supply"),
        );
        if let Some(c) = run {
            self.exec(s, c);
        }
    }

    fn location(&self, s: &SharedGraphState, g: &Graph, u: u32) -> Option<LatLon> {
        let c = s.geo_columns();
        let (lat, lon) = (
            g.nodes.data(c.lat.as_ref()?)?,
            g.nodes.data(c.lon.as_ref()?)?,
        );
        let num = graphaxis_core::detect::number;
        LatLon::new(num(lat, u)?, num(lon, u)?)
    }

    pub fn drop_zone(&mut self, s: &mut SharedGraphState, zone: Msg, nodes: Vec<u32>) {
        s.checkpoint("Simular caída de una zona", "Simulate losing a zone");
        s.set_dropped(&nodes, &[]);
        s.scenario = None;
        self.settings.inspector_open = true;
        let roles = s.supply_roles();
        let by = match roles.measure {
            m if roles.column(m).is_some() || m == Measure::Weight => m,
            _ => Measure::Hops,
        };
        self.run(s, Job::Regional { zone, by });
    }

    /// Resumen del escenario en el inspector.
    pub fn scenario_card(&mut self, ui: &mut Ui, s: &mut SharedGraphState, g: &Graph) {
        let Some(x) = s.scenario.clone() else { return };
        let l = self.lang();
        let t = Tokens::of(ui);
        let r = &x.result;
        help::section(
            ui,
            l.t("Escenario geográfico", "Geographic scenario"),
            Topic::Regional,
            l,
        );
        let mut go = None;
        let mut all = false;
        card(ui, |ui| {
            ui.spacing_mut().item_spacing.y = 3.0;
            ui.label(RichText::new(x.zone.get(l)).font(theme::strong(13.0)));
            let split = r.impact.new_components;
            kv(
                ui,
                l.t("Componentes aisladas", "Isolated components"),
                &format!("{split} ({})", names::nodes(r.impact.blast_radius.len(), l)),
            );
            if !x.supply {
                note(
                    ui,
                    l.t(
                        "Sin orígenes, destinos ni columnas de oferta y demanda solo se mide la conexión.",
                        "Without sources, targets or supply and demand columns only connectivity is measured.",
                    ),
                );
                return;
            }
            let arrow = |a: f64, b: f64| format!("{} → {}", fmt_num(a), fmt_num(b));
            kv(
                ui,
                l.t("Demanda atendida", "Demand served"),
                &arrow(r.served_before, r.served_after),
            );
            let bad = |x: f64| if x > 0.0 { t.alert_text() } else { t.text };
            kv_color(
                ui,
                l.t("Deja de atenderse", "No longer served"),
                &fmt_num(r.lost()),
                bad(r.lost()),
            );
            kv(
                ui,
                l.t("· en la zona", "· inside the zone"),
                &fmt_num(r.lost_inside),
            );
            kv(ui, l.t("· fuera", "· outside"), &fmt_num(r.lost_outside()));
            if let (Some(a), Some(b), Some(u)) = (r.cost_before, r.cost_after, r.unit_costs()) {
                let name = measure_name(x.by, l);
                kv(ui, &format!("{name} total"), &arrow(a, b));
                let per = format!("{name} {}", l.t("por unidad", "per unit"));
                kv(ui, &per, &arrow(u.0, u.1));
            }
            if x.skipped.any() {
                note(ui, &skipped_text(x.skipped, l));
            }
            for &(u, lost) in r.starved.iter().take(6) {
                let name = g.label(u).to_owned();
                let row = ui
                    .horizontal(|ui| {
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            ui.label(
                                RichText::new(format!("−{}", fmt_num(lost)))
                                    .font(theme::mono(11.0))
                                    .color(t.alert_text()),
                            );
                            ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
                                ui.add(
                                    egui::Label::new(RichText::new(name).color(t.text2)).truncate(),
                                );
                            });
                        });
                    })
                    .response
                    .interact(egui::Sense::click())
                    .on_hover_cursor(egui::CursorIcon::PointingHand);
                if row.clicked() {
                    go = Some(u);
                }
            }
            if !r.starved.is_empty() {
                let text = format!(
                    "{} ({})",
                    l.t("Ver desabastecidos", "Show undersupplied"),
                    thousands(r.starved.len())
                );
                all = Btn::new(&text).show(ui).clicked();
            }
        });
        if let Some(u) = go {
            self.later(Cmd::Go(u));
        } else if all {
            self.focus(s, r.starved.iter().map(|x| x.0).collect(), Vec::new());
        }
    }

    /// Límite del radio elegido, sobre el mapa.
    pub fn paint_zone(&self, p: &egui::Painter, rect: Rect, t: &Tokens) {
        let f = &self.forms.zone;
        let Some(c) = f.center.filter(|_| f.by_radius && self.on_map()) else {
            return;
        };
        let at = |x: &LatLon| project(*x);
        let ring: Vec<[f32; 2]> = circle(c, f.km, 96).iter().map(at).collect();
        let px = |w: [f32; 2]| {
            let q = self.camera.to_screen(w);
            pos2(rect.center().x + q[0], rect.center().y + q[1])
        };
        for w in ring.windows(2) {
            // Al cruzar el antimeridiano el contorno salta de un borde al otro.
            if (w[0][0] - w[1][0]).abs() < WORLD as f32 / 2.0 {
                p.line_segment([px(w[0]), px(w[1])], Stroke::new(1.4, t.alert_text()));
            }
        }
        p.circle_filled(px(project(c)), 3.0, t.alert_text());
    }
}

/// Extremos de una lista de aristas, sin repetir.
pub fn ends_of(g: &Graph, edges: &[u32]) -> Vec<u32> {
    let ends = edges.iter().flat_map(|&e| {
        let e = e as usize;
        [g.topo.edge_sources[e], g.topo.edge_targets[e]]
    });
    graphaxis_core::BitSet::from_indices(g.node_count(), ends)
        .iter()
        .collect()
}

/// Nodos por valor de una columna, de más a menos. Los países se reconocen
/// aunque estén escritos de varias maneras.
fn groups(g: &Graph, column: &str, geo: &GeoColumns, l: Lang) -> Vec<(String, Vec<u32>)> {
    let mut v: Vec<(String, Vec<u32>)> = if geo.country.as_deref() == Some(column) {
        let all = zones::countries(g, geo).into_iter();
        all.map(|(c, v)| (c.name(l), v)).collect()
    } else {
        let Some(d) = g.nodes.data(column) else {
            return Vec::new();
        };
        let mut m: BTreeMap<String, Vec<u32>> = BTreeMap::new();
        for u in (0..g.node_count() as u32).filter(|&u| !d.is_null(u)) {
            m.entry(d.text(u)).or_default().push(u);
        }
        m.into_iter().collect()
    };
    v.sort_by(|a, b| b.1.len().cmp(&a.1.len()).then_with(|| a.0.cmp(&b.0)));
    v.truncate(MAX_GROUPS);
    v
}
