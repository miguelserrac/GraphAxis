//! Ajustes del mapa y nodos que alguien tiene que situar.

use super::{
    drawer::{builder, text, title, Tab},
    left::column_items,
};
use crate::{
    app::{App, Cmd},
    help::{self, Topic},
    icons::Icon,
    names,
    panels::status::thousands,
    theme::Tokens,
    widgets::{self, card, combo, field, kv, section, Btn, Kind},
};
use egui::{RichText, TextEdit, Ui};
use egui_extras::Column;
use graphaxis_core::Graph;
use graphaxis_geo::{
    precision,
    resolve::{Pending, Problem, Spot},
    GeoColumns, Places, Precision, Resolution,
};
use graphaxis_mcp::SharedGraphState;
use std::collections::HashMap;

const ROW: f32 = 26.0;

/// Lugares por revisar y lo que se está escribiendo en cada fila.
#[derive(Default)]
pub struct PlaceForms {
    key: Option<(u64, GeoColumns)>,
    found: Resolution,
    typed: HashMap<u32, String>,
}

impl PlaceForms {
    fn sync(&mut self, s: &SharedGraphState) {
        let key = Some((s.graph_revision, s.geo_columns()));
        if self.key != key {
            self.found = s.find_places(None);
            let pending = &self.found.pending;
            self.typed
                .retain(|u, _| pending.binary_search_by_key(u, |p| p.node).is_ok());
            self.key = key;
        }
    }

    pub fn forget(&mut self) {
        *self = Self::default();
    }
}

/// Ciudades o países que se llaman como lo escrito.
fn search(t: &str) -> Vec<Spot> {
    let p = Places::get();
    let cities = p.city(t, None).into_iter().map(|i| Spot::city(p, i));
    let countries = p.country(t).iter().map(|&i| Spot::country(p, i));
    cities.chain(countries).collect()
}

impl App {
    /// Ajustes del modo mapa, en lugar de los del layout.
    pub fn map_settings(&mut self, ui: &mut Ui, s: &mut SharedGraphState) {
        let l = self.lang();
        let t = Tokens::of(ui);
        let Some(g) = s.graph.clone() else { return };
        section(ui, l.t("Coordenadas", "Coordinates"));
        let used = s.geo_columns();
        let mut next = used.clone();
        let none = l.t("Ninguna", "None");
        for (name, id, c) in [
            (l.t("Latitud", "Latitude"), "geo-lat", &mut next.lat),
            (l.t("Longitud", "Longitude"), "geo-lon", &mut next.lon),
            (l.t("Ciudad", "City"), "geo-city", &mut next.city),
            (l.t("País", "Country"), "geo-country", &mut next.country),
        ] {
            field(ui, name, |ui| {
                let items = column_items(&g.nodes, l, false, none);
                let w = ui.available_width();
                combo(ui, id, c, &items, w);
            });
        }
        if next != used {
            // Un texto vacío recuerda que se eligió «Ninguna».
            let some = |c: &Option<String>, old: &Option<String>, was: &Option<String>| {
                if c == old {
                    was.clone()
                } else {
                    Some(c.clone().unwrap_or_default())
                }
            };
            s.geo = GeoColumns {
                lat: some(&next.lat, &used.lat, &s.geo.lat),
                lon: some(&next.lon, &used.lon, &s.geo.lon),
                city: some(&next.city, &used.city, &s.geo.city),
                country: some(&next.country, &used.country, &s.geo.country),
            };
            s.dirty = true;
            s.touch();
        }
        let mut count = [0usize; 4];
        let missing = self.map.as_ref().map_or(0, |m| m.missing.len());
        for u in 0..g.node_count() as u32 {
            if self.place_of(u).is_some() {
                count[precision(&g, u) as usize] += 1;
            }
        }
        card(ui, |ui| {
            ui.spacing_mut().item_spacing.y = 2.0;
            let label = |p: Precision| {
                let what = match p {
                    Precision::Exact => l.t("Exacta", "Exact"),
                    Precision::City => l.t("Centro de la ciudad", "City centre"),
                    Precision::Country => l.t("Solo el país", "Country only"),
                    Precision::Manual => l.t("Situados a mano", "Placed by hand"),
                };
                what.to_owned()
            };
            for (i, p) in Precision::ALL.into_iter().enumerate() {
                if count[i] > 0 {
                    kv(ui, &label(p), &thousands(count[i]));
                }
            }
            kv(ui, l.t("Sin ubicación", "No location"), &thousands(missing));
        });
        ui.label(
            RichText::new(l.t(
                "Solo se sitúa lo que tiene un único lugar posible. Lo dudoso queda en una lista para que elijas.",
                "Only names with a single possible place are located. Anything doubtful is listed for you to choose.",
            ))
            .size(11.0)
            .color(t.muted),
        );
        if help::row(ui, Topic::Places, l, 24.0, |ui| {
            Btn::new(l.t("Buscar por ciudad y país", "Find by city and country"))
                .with(Icon::Search)
                .kind(Kind::Primary)
                .full()
                .show(ui)
                .clicked()
        }) {
            self.exec(s, Cmd::Resolve);
        }
        if missing > 0
            && Btn::new(l.t("Revisar los que faltan", "Review the missing ones"))
                .with(Icon::Table)
                .full()
                .show(ui)
                .clicked()
        {
            self.open_table(Tab::Places);
        }
        if help::row(ui, Topic::Distance, l, 24.0, |ui| {
            Btn::new(l.t("Calcular distancias (km)", "Calculate distances (km)"))
            .with(Icon::Edge)
            .full()
            .hint(l.t(
                "Añade a cada arista su longitud en línea recta sobre la Tierra. Sirve como coste en caminos y flujo.",
                "Adds each edge's straight-line length over the Earth. It can be used as a cost in paths and flow.",
            ))
            .show(ui)
            .clicked()
        }) {
            self.exec(s, Cmd::Distances);
        }
    }

    /// Sitúa lo que no admite dudas y muestra lo que queda.
    pub fn resolve_places(&mut self, s: &mut SharedGraphState) {
        let l = self.lang();
        match s.resolve_places(None) {
            Ok(r) => {
                self.refresh(s);
                let (n, left) = (r.found.len(), r.pending.len());
                let t = format!(
                    "{}: {} · {}: {}",
                    l.t("Situados", "Placed"),
                    thousands(n),
                    l.t("por revisar", "to review"),
                    thousands(left)
                );
                if n > 0 {
                    self.notify_undo(t);
                } else {
                    self.notify(t);
                }
                if left > 0 {
                    self.open_table(Tab::Places);
                }
            }
            Err(e) => self.error(e.text(l)),
        }
    }

    pub fn place_table(&mut self, ui: &mut Ui, s: &mut SharedGraphState, g: &Graph) {
        let l = self.lang();
        self.forms.places.sync(s);
        let forms = &mut self.forms.places;
        if forms.found.pending.is_empty() {
            let text = if forms.found.found.is_empty() {
                l.t(
                    "Todos los nodos tienen ubicación",
                    "Every node has a location",
                )
            } else {
                l.t(
                    "Pulsa «Buscar por ciudad y país» en los ajustes del mapa",
                    "Press “Find by city and country” in the map settings",
                )
            };
            widgets::empty(ui, text);
            return;
        }
        let t = Tokens::of(ui);
        let (mut open, mut run) = (None, None);
        let h = ui.available_height();
        let (pending, typed) = (&forms.found.pending, &mut forms.typed);
        builder(ui, "places", h)
            .column(Column::initial(180.0).clip(true))
            .column(Column::initial(170.0).clip(true))
            .column(Column::initial(150.0).clip(true))
            .column(Column::remainder().at_least(300.0).clip(true))
            .header(24.0, |mut h| {
                for x in [
                    l.t("Nodo", "Node"),
                    l.t("Lugar en los datos", "Place in the data"),
                    l.t("Qué ocurre", "Problem"),
                    l.t("Lugar correcto", "Right place"),
                ] {
                    h.col(|ui| title(ui, x));
                }
            })
            .body(|body| {
                body.rows(ROW, pending.len(), |mut row| {
                    let x: &Pending = &pending[row.index()];
                    row.set_selected(s.selection.contains(&x.node));
                    row.col(|ui| text(ui, g.label(x.node), false, false, false));
                    row.col(|ui| text(ui, &x.text, false, x.text.is_empty(), false));
                    row.col(|ui| {
                        let what = match x.problem {
                            Problem::Ambiguous => format!(
                                "{} {}",
                                x.options.len(),
                                l.t("lugares posibles", "possible places")
                            ),
                            Problem::Unknown => l.t("No se encuentra", "Not found").to_owned(),
                            Problem::Empty => l.t("Sin datos", "No data").to_owned(),
                        };
                        text(ui, &what, false, true, false);
                    });
                    row.col(|ui| {
                        ui.spacing_mut().item_spacing.x = 5.0;
                        let q = typed.entry(x.node).or_default();
                        let r = ui.add(
                            TextEdit::singleline(q)
                                .hint_text(l.t("Buscar otro lugar", "Search another place"))
                                .desired_width(130.0),
                        );
                        let options = if q.trim().is_empty() {
                            x.options.clone()
                        } else {
                            search(q)
                        };
                        let mut pick: Option<usize> = None;
                        if options.is_empty() {
                            if !q.trim().is_empty() {
                                ui.label(
                                    RichText::new(
                                        l.t("Ningún lugar se llama así", "No place has that name"),
                                    )
                                    .size(11.0)
                                    .color(t.muted),
                                );
                            }
                        } else {
                            let mut items = vec![(None, l.t("Elegir…", "Choose…").to_owned())];
                            items.extend(options.iter().enumerate().map(|(i, o)| {
                                let kind = match o.precision {
                                    Precision::Country => l.t(" (país)", " (country)"),
                                    _ => "",
                                };
                                (Some(i), format!("{}{kind}", o.name(l)))
                            }));
                            let w = ui.available_width().min(260.0);
                            combo(ui, &format!("place{}", x.node), &mut pick, &items, w);
                            let enter =
                                r.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
                            if enter && options.len() == 1 {
                                pick = Some(0);
                            }
                        }
                        if let Some(o) = pick.and_then(|i| options.get(i)) {
                            run = Some(Cmd::Locate(vec![(x.node, o.at, o.precision)]));
                        }
                    });
                    if row.response().clicked() {
                        open = Some(x.node);
                    }
                });
            });
        if let Some(c) = run {
            self.later(c);
        } else if let Some(u) = open {
            s.focus = Default::default();
            self.select(s, Some(u), false);
        }
    }

    /// Resuelve de golpe los nombres repetidos con el lugar más poblado.
    pub fn place_buttons(&mut self, ui: &mut Ui, s: &SharedGraphState) {
        let l = self.lang();
        self.forms.places.sync(s);
        let spots: Vec<_> = self
            .forms
            .places
            .found
            .pending
            .iter()
            .filter(|p| p.problem == Problem::Ambiguous)
            .filter_map(|p| p.options.first().map(|o| (p.node, o.at, o.precision)))
            .collect();
        if spots.is_empty() {
            return;
        }
        let text = format!(
            "{} ({})",
            l.t(
                "Usar siempre el más poblado",
                "Always use the most populated"
            ),
            thousands(spots.len())
        );
        let hint = format!(
            "{} {}",
            l.t(
                "Es una suposición: revisa el resultado. Afecta a",
                "This is a guess: check the result. It affects"
            ),
            names::nodes(spots.len(), l)
        );
        if Btn::new(&text)
            .with(Icon::Check)
            .kind(Kind::Ghost)
            .height(24.0)
            .hint(&hint)
            .show(ui)
            .clicked()
        {
            self.later(Cmd::Locate(spots));
        }
    }
}
