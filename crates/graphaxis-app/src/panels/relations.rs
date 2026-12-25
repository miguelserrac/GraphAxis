//! Enlaces probables, nodos parecidos y posibles duplicados.

use super::drawer::{builder, text, title, Tab, ROW};
use crate::{
    app::{App, Cmd},
    dialogs::{footer, title as dialog_title, Dialog, Next},
    help::{self, Topic},
    icons::Icon,
    names,
    panels::status::thousands,
    theme::{self, Tokens},
    widgets::{self, card, combo, field, section, segmented, slider, Btn, Kind},
};
use egui::{vec2, Align, Layout, Painter, Rect, RichText, ScrollArea, Sense, Shape, Stroke, Ui};
use egui_extras::Column;
use graphaxis_algo::{
    duplicates::DuplicateParams,
    report::{fmt_num, metric_name},
    similarity::{self, Evaluation, Metric, Similar, Vicinity},
};
use graphaxis_core::{
    view::{column, Lang},
    BitSet, ColumnData, Graph, Value,
};
use graphaxis_mcp::{Job, SharedGraphState};
use std::collections::BTreeSet;

/// Sugerencias que se dibujan como máximo; la tabla las lista todas.
const MAX_DRAWN: usize = 1000;

/// Parámetros y resultados que solo interesan a la interfaz.
pub struct RelationForms {
    pub metric: Metric,
    pub dir: Vicinity,
    pub limit: usize,
    /// Porcentaje de aristas ocultas en la evaluación.
    pub hidden: f64,
    pub duplicates: DuplicateParams,
    /// Nodo consultado, medida usada y sus parecidos.
    pub similar: Option<(u32, Metric, Vec<Similar>)>,
    /// La lista de parecidos es nueva y hay que llevarla a la vista.
    pub reveal: bool,
    /// Filas marcadas en la tabla de sugerencias.
    pub picked: BTreeSet<usize>,
    /// Sugerencia resaltada en el lienzo.
    pub shown: Option<(u32, u32)>,
}

impl Default for RelationForms {
    fn default() -> Self {
        Self {
            metric: Metric::default(),
            dir: Vicinity::default(),
            limit: 100,
            hidden: 10.0,
            duplicates: DuplicateParams::default(),
            similar: None,
            reveal: false,
            picked: BTreeSet::new(),
            shown: None,
        }
    }
}

impl RelationForms {
    /// Olvida lo que apunta a nodos o filas del grafo anterior.
    pub fn forget(&mut self) {
        self.similar = None;
        self.picked.clear();
        self.shown = None;
    }
}

/// Dos nodos lado a lado antes de fusionarlos. Se guardan los identificadores:
/// los datos pueden cambiar con el diálogo abierto.
pub struct MergeDraft {
    pub a: String,
    pub b: String,
    /// Se conserva el identificador del segundo.
    keep_b: bool,
    /// Campos en los que se ha elegido el valor del segundo.
    from_b: BTreeSet<String>,
    /// La primera vez se propone el valor que no está vacío.
    ready: bool,
    error: Option<String>,
}

impl MergeDraft {
    pub fn new(a: &str, b: &str) -> Self {
        Self {
            a: a.into(),
            b: b.into(),
            keep_b: false,
            from_b: BTreeSet::new(),
            ready: false,
            error: None,
        }
    }
}

fn metrics(l: Lang, all: bool) -> Vec<(Metric, String)> {
    Metric::ALL
        .into_iter()
        .filter(|m| all || *m != Metric::PreferentialAttachment)
        .map(|m| (m, metric_name(m.key(), l).to_owned()))
        .collect()
}

fn note(ui: &mut Ui, text: &str) {
    let c = Tokens::of(ui).muted;
    ui.label(RichText::new(text).size(11.0).color(c));
}

/// Un enlace sugerido no es un dato: se recuerda allí donde aparece.
pub fn disclaimer(l: Lang) -> &'static str {
    l.t(
        "Un enlace sugerido no es un hecho comprobado: solo indica que la red se parece a otras partes donde sí existe.",
        "A suggested link is not a verified fact: it only means the network looks like other parts where the link does exist.",
    )
}

impl App {
    pub fn relations_tab(&mut self, ui: &mut Ui, s: &mut SharedGraphState) {
        let l = self.lang();
        self.stale_card(ui, s);
        let directed = s.graph.as_ref().is_some_and(|g| g.topo.directed);
        section(ui, l.t("Enlaces probables", "Likely links"));
        note(ui, disclaimer(l));
        card(ui, |ui| {
            // A todo el ancho: los nombres no caben junto a un rótulo.
            let topic = Topic::of_similarity(self.forms.links.metric);
            help::row(ui, topic, l, 24.0, |ui| {
                let w = ui.available_width();
                combo(
                    ui,
                    "link-metric",
                    &mut self.forms.links.metric,
                    &metrics(l, true),
                    w,
                );
            });
            if directed {
                self.vicinity(ui);
            }
            field(ui, l.t("Sugerencias", "Suggestions"), |ui| {
                slider(ui, &mut self.forms.links.limit, 10..=5000, true)
            });
            let f = &self.forms.links;
            let job = Job::Links {
                metric: f.metric,
                dir: f.dir,
                limit: f.limit,
            };
            self.big_button(
                ui,
                s,
                job,
                l.t("Buscar enlaces probables", "Find likely links"),
            );
            self.link_summary(ui, s);
        });

        section(
            ui,
            l.t("¿Qué medida acierta más?", "Which measure works best?"),
        );
        card(ui, |ui| {
            field(ui, l.t("Aristas ocultas %", "Hidden edges %"), |ui| {
                slider(ui, &mut self.forms.links.hidden, 1.0..=50.0, false)
            })
            .on_hover_text(l.t(
                "Se ocultan con la semilla del proyecto y se intenta recuperarlas",
                "They are hidden using the project seed, then recovery is attempted",
            ));
            let job = Job::Evaluate {
                dir: self.forms.links.dir,
                fraction: self.forms.links.hidden.round() / 100.0,
            };
            self.big_button(ui, s, job, l.t("Evaluar las medidas", "Evaluate measures"));
            if let Some(e) = s.evaluation.clone() {
                self.evaluation(ui, &e);
            }
        });

        let title = l.t("Nodos parecidos", "Similar nodes");
        help::section(ui, title, Topic::Similar, l);
        let one = s.selection.len() == 1;
        if !one {
            note(
                ui,
                l.t(
                    "Selecciona un nodo para ver cuáles comparten más vecinos con él.",
                    "Select a node to see which ones share the most neighbours with it.",
                ),
            );
        }
        ui.add_enabled_ui(one, |ui| {
            if Btn::new(l.t("Nodos parecidos a este", "Nodes similar to this"))
                .full()
                .show(ui)
                .clicked()
            {
                if let Some(&u) = s.selection.first() {
                    self.exec(s, Cmd::Similar(u));
                }
            }
        });

        section(ui, l.t("Posibles duplicados", "Possible duplicates"));
        note(
            ui,
            l.t(
                "Compara nombres sin mayúsculas, tildes, puntuación ni forma societaria, y los vecinos que comparten. Nunca se fusiona nada por sí solo.",
                "Compares names ignoring case, accents, punctuation and legal form, plus shared neighbours. Nothing is ever merged automatically.",
            ),
        );
        card(ui, |ui| {
            field(ui, l.t("Parecido mínimo", "Min similarity"), |ui| {
                slider(
                    ui,
                    &mut self.forms.links.duplicates.min_name,
                    0.5..=1.0,
                    false,
                )
            });
            let job = Job::Duplicates(self.forms.links.duplicates);
            self.big_button(ui, s, job, l.t("Buscar duplicados", "Find duplicates"));
            let n = s.relations.duplicates.len();
            if n > 0 {
                let t = format!(
                    "{} ({})",
                    l.t("Revisar parejas", "Review pairs"),
                    thousands(n)
                );
                if Btn::new(&t).with(Icon::Table).full().show(ui).clicked() {
                    self.open_table(Tab::Duplicates);
                }
            }
            self.forgotten(ui, s.relations.distinct.len(), Cmd::ForgetDistinct, false);
        });
    }

    fn vicinity(&mut self, ui: &mut Ui) {
        let l = self.lang();
        ui.label(
            RichText::new(l.t("Vecinos que cuentan", "Neighbours that count"))
                .color(Tokens::of(ui).text2),
        );
        segmented(
            ui,
            &mut self.forms.links.dir,
            &[
                (Vicinity::Out, l.t("Salientes", "Outgoing")),
                (Vicinity::In, l.t("Entrantes", "Incoming")),
                (Vicinity::Both, l.t("Ambos", "Both")),
            ],
        );
    }

    pub fn open_table(&mut self, tab: Tab) {
        self.settings.drawer_open = true;
        self.table.tab = tab;
    }

    /// Recuerda cuántos pares se han rechazado y permite recuperarlos.
    fn forgotten(&mut self, ui: &mut Ui, n: usize, cmd: Cmd, links: bool) {
        if n == 0 {
            return;
        }
        let l = self.lang();
        let what = if links {
            l.t("Olvidar descartadas", "Forget discarded")
        } else {
            l.t("Olvidar parejas distintas", "Forget distinct pairs")
        };
        let hint = l.t(
            "Podrán volver a aparecer en la próxima búsqueda",
            "They may appear again in the next search",
        );
        if Btn::new(&format!("{what} ({})", thousands(n)))
            .kind(Kind::Ghost)
            .full()
            .hint(hint)
            .show(ui)
            .clicked()
        {
            self.later(cmd);
        }
    }

    fn link_summary(&mut self, ui: &mut Ui, s: &SharedGraphState) {
        let l = self.lang();
        let n = s.relations.links.len();
        if n > 0 {
            let t = format!(
                "{} ({})",
                l.t("Revisar sugerencias", "Review suggestions"),
                thousands(n)
            );
            if Btn::new(&t).with(Icon::Table).full().show(ui).clicked() {
                self.open_table(Tab::Links);
            }
        }
        self.forgotten(ui, s.relations.discarded.len(), Cmd::ForgetDiscarded, true);
    }

    fn evaluation(&mut self, ui: &mut Ui, e: &Evaluation) {
        let l = self.lang();
        let t = Tokens::of(ui);
        ui.spacing_mut().item_spacing.y = 3.0;
        let (best, c) = match e.best {
            Some(m) => (
                format!(
                    "{}: {}",
                    l.t("Recomendada", "Recommended"),
                    metric_name(m.key(), l)
                ),
                t.text,
            ),
            None => (
                l.t(
                    "Ninguna medida supera al azar en esta red: sus sugerencias no son fiables.",
                    "No measure beats chance on this network: its suggestions are not reliable.",
                )
                .to_owned(),
                t.warn_text(),
            ),
        };
        ui.add(egui::Label::new(RichText::new(best).font(theme::strong(12.0)).color(c)).wrap());
        // En el panel caben dos cortes; el resto se lee al pasar el ratón.
        let ks: Vec<usize> = match e.scores.first().map(|s| s.precision.as_slice()) {
            Some([one]) => vec![one.0],
            Some([first, .., last]) => vec![first.0, last.0],
            _ => Vec::new(),
        };
        egui::Grid::new("evaluation")
            .num_columns(2 + ks.len())
            .spacing(vec2(8.0, 3.0))
            .show(ui, |ui| {
                let head = |ui: &mut Ui, x: &str, hint: &str| {
                    ui.label(RichText::new(x).font(theme::strong(10.5)).color(t.text2))
                        .on_hover_text(hint);
                };
                head(ui, l.t("Medida", "Measure"), "");
                head(
                    ui,
                    "AUC",
                    l.t(
                        "Probabilidad de puntuar mejor una arista real oculta que un par al azar. 0,5 equivale al azar",
                        "Chance of scoring a real hidden edge above a random pair. 0.5 equals chance",
                    ),
                );
                for k in &ks {
                    head(
                        ui,
                        &format!("P@{k}"),
                        l.t(
                            "Parte de las primeras sugerencias que eran aristas ocultas",
                            "Share of the top suggestions that were hidden edges",
                        ),
                    );
                }
                ui.end_row();
                for x in &e.scores {
                    let on = Some(x.metric) == e.best;
                    let c = if x.beats_chance { t.text } else { t.muted };
                    let font = if on {
                        theme::strong(11.0)
                    } else {
                        egui::FontId::proportional(11.0)
                    };
                    let short = metric_name(x.metric.key(), l);
                    let r = ui.add(
                        egui::Label::new(RichText::new(short).font(font).color(c))
                            .sense(Sense::click()),
                    );
                    let all: Vec<String> = x
                        .precision
                        .iter()
                        .map(|(k, p)| format!("P@{k}: {:.0} %", p * 100.0))
                        .collect();
                    let hint = format!(
                        "{}\n{}",
                        l.t("Pulsa para usar esta medida", "Click to use this measure"),
                        all.join(" · ")
                    );
                    if r.on_hover_text(hint).clicked()
                    {
                        self.forms.links.metric = x.metric;
                    }
                    ui.label(
                        RichText::new(format!("{:.2}", x.auc))
                            .font(theme::mono(11.0))
                            .color(c),
                    );
                    for (_, p) in x.precision.iter().filter(|p| ks.contains(&p.0)) {
                        ui.label(
                            RichText::new(format!("{:.0} %", p * 100.0))
                                .font(theme::mono(11.0))
                                .color(c),
                        );
                    }
                    ui.end_row();
                }
            });
        note(
            ui,
            &format!(
                "{} {} · {} {} %",
                thousands(e.hidden),
                l.t("pares ocultos", "hidden pairs"),
                l.t("acierto al azar:", "chance precision:"),
                fmt_num(e.chance * 100.0)
            ),
        );
    }

    // --- Nodos parecidos -----------------------------------------------------

    pub fn find_similar(&mut self, s: &mut SharedGraphState, u: u32) {
        let l = self.lang();
        let Some(g) = &s.graph else { return };
        let f = &self.forms.links;
        // La conexión preferencial no mide parecido entre nodos.
        let m = match f.metric {
            Metric::PreferentialAttachment => Metric::default(),
            m => m,
        };
        match similarity::similar(&s.masks.view(&g.topo), u, m, f.dir, 50) {
            Ok(list) => {
                if list.is_empty() {
                    self.notify(l.t(
                        "Ningún nodo comparte vecinos con este",
                        "No node shares neighbours with this one",
                    ));
                }
                self.forms.links.similar = Some((u, m, list));
                self.forms.links.reveal = true;
                self.settings.inspector_open = true;
            }
            Err(e) => self.error(e.text(l)),
        }
    }

    /// Lista de parecidos en el inspector, si se han pedido para este nodo.
    pub fn similar_list(&mut self, ui: &mut Ui, s: &mut SharedGraphState, g: &Graph, u: u32) {
        let l = self.lang();
        let t = Tokens::of(ui);
        let Some((_, m, list)) = self.forms.links.similar.clone().filter(|x| x.0 == u) else {
            return;
        };
        if std::mem::take(&mut self.forms.links.reveal) {
            ui.scroll_to_cursor(Some(Align::TOP));
        }
        section(
            ui,
            &format!(
                "{} · {}",
                l.t("Nodos parecidos", "Similar nodes"),
                metric_name(m.key(), l)
            ),
        );
        if list.is_empty() {
            note(
                ui,
                l.t(
                    "Ningún nodo comparte vecinos con este.",
                    "No node shares neighbours with this one.",
                ),
            );
        }
        let mut open = None;
        for x in list.iter().take(12) {
            if (x.node as usize) >= g.node_count() {
                continue;
            }
            let common: Vec<&str> = x.common.iter().take(12).map(|&w| g.label(w)).collect();
            let hint = format!(
                "{}: {}{}",
                l.t("Comparten", "They share"),
                common.join(", "),
                if x.common.len() > 12 { "…" } else { "" }
            );
            let r = ui
                .horizontal(|ui| {
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        ui.label(
                            RichText::new(fmt_num(x.score))
                                .font(theme::mono(11.0))
                                .color(t.text2),
                        );
                        ui.label(
                            RichText::new(format!("{} ·", x.common.len()))
                                .font(theme::mono(11.0))
                                .color(t.text2),
                        );
                        ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
                            let name = if x.linked {
                                format!("{} ({})", g.label(x.node), l.t("conectado", "linked"))
                            } else {
                                g.label(x.node).to_owned()
                            };
                            ui.add(egui::Label::new(name).truncate());
                        });
                    });
                })
                .response
                .interact(Sense::click())
                .on_hover_cursor(egui::CursorIcon::PointingHand)
                .on_hover_text(hint);
            if r.clicked() {
                open = Some((x.node, x.common.clone()));
            }
        }
        if let Some((v, common)) = open {
            self.show_pair(s, u, v, common);
            s.selection = vec![u];
        }
    }

    /// Resalta dos nodos y lo que comparten.
    pub fn show_pair(&mut self, s: &mut SharedGraphState, a: u32, b: u32, common: Vec<u32>) {
        let Some(g) = &s.graph else { return };
        let mut edges = Vec::new();
        for &w in &common {
            for (x, e) in g.topo.raw_out(w).chain(g.topo.raw_in(w)) {
                if (x == a || x == b) && s.masks.is_edge_visible(&g.topo, e) {
                    edges.push(e);
                }
            }
        }
        edges.sort_unstable();
        edges.dedup();
        let mut nodes = common;
        nodes.extend([a, b]);
        self.focus(s, nodes, edges);
        self.forms.links.shown = Some((a, b));
    }

    // --- Lienzo ----------------------------------------------------------------

    /// Sugerencias pendientes, en trazo discontinuo: aún no son aristas.
    pub fn paint_suggestions(&self, p: &Painter, s: &SharedGraphState, rect: Rect, t: &Tokens) {
        let links = &s.relations.links;
        if links.is_empty() {
            return;
        }
        let shown = self.forms.links.shown;
        let focusing = !s.focus.is_empty();
        for x in links.iter().take(MAX_DRAWN) {
            let on = shown == Some((x.source, x.target)) && focusing;
            if (focusing && !on)
                || !s.masks.is_node_visible(x.source)
                || !s.masks.is_node_visible(x.target)
            {
                continue;
            }
            let line = if on {
                Stroke::new(2.2, t.accent)
            } else {
                Stroke::new(1.2, t.text2.gamma_multiply(0.75))
            };
            for path in self.link_paths(rect, x.source, x.target) {
                p.extend(Shape::dashed_line(&path, line, 6.0, 4.5));
            }
        }
    }

    /// Trazado en pantalla de un enlace que no está en la escena.
    pub fn link_paths(&self, rect: Rect, a: u32, b: u32) -> Vec<Vec<egui::Pos2>> {
        if self.on_map() {
            return self.arc_paths(rect, a, b);
        }
        let (pa, pb) = (self.screen(rect, a), self.screen(rect, b));
        let r = |u: u32| self.node_px(u) + 1.5;
        let d = pb - pa;
        let len = d.length();
        if len <= r(a) + r(b) || !rect.expand(24.0).intersects(Rect::from_two_pos(pa, pb)) {
            return Vec::new();
        }
        let k = d / len;
        vec![vec![pa + k * r(a), pb - k * r(b)]]
    }

    // --- Tablas ------------------------------------------------------------------

    pub fn link_buttons(&mut self, ui: &mut Ui, s: &SharedGraphState) {
        let l = self.lang();
        let n = s.relations.links.len();
        self.forms.links.picked.retain(|&i| i < n);
        if n == 0 {
            return;
        }
        let some = !self.forms.links.picked.is_empty();
        let rows: Vec<usize> = if some {
            self.forms.links.picked.iter().copied().collect()
        } else {
            (0..n).collect()
        };
        let (accept, discard) = if some {
            (
                format!("{} ({})", l.t("Aceptar", "Accept"), rows.len()),
                format!("{} ({})", l.t("Descartar", "Discard"), rows.len()),
            )
        } else {
            (
                l.t("Aceptar todas", "Accept all").to_owned(),
                l.t("Descartar todas", "Discard all").to_owned(),
            )
        };
        for (text, icon, cmd) in [
            (&discard, Icon::Close, Cmd::DiscardLinks(rows.clone())),
            (&accept, Icon::Check, Cmd::AcceptLinks(rows)),
        ] {
            if Btn::new(text)
                .with(icon)
                .kind(Kind::Ghost)
                .height(24.0)
                .show(ui)
                .clicked()
            {
                self.later(cmd);
            }
        }
    }

    pub fn link_table(&mut self, ui: &mut Ui, s: &mut SharedGraphState, g: &Graph) {
        let l = self.lang();
        if s.relations.links.is_empty() {
            widgets::empty(
                ui,
                l.t(
                    "Busca enlaces probables en la pestaña Relaciones",
                    "Find likely links in the Relations tab",
                ),
            );
            return;
        }
        ui.horizontal(|ui| {
            ui.add_space(10.0);
            let t = RichText::new(disclaimer(l))
                .size(11.0)
                .color(Tokens::of(ui).text2);
            ui.add(egui::Label::new(t).truncate());
        });
        let (mut open, mut run) = (None, None);
        let h = ui.available_height();
        builder(ui, "links", h)
            .column(Column::exact(26.0))
            .column(Column::exact(58.0))
            .column(Column::initial(150.0).clip(true))
            .column(Column::initial(150.0).clip(true))
            .column(Column::initial(76.0).clip(true))
            .column(Column::initial(120.0).clip(true))
            .column(Column::remainder().clip(true))
            .header(24.0, |mut h| {
                for x in [
                    "",
                    "",
                    l.t("Origen", "Source"),
                    l.t("Destino", "Target"),
                    l.t("Puntuación", "Score"),
                    l.t("Medida", "Measure"),
                    l.t("Vecinos comunes", "Common neighbours"),
                ] {
                    h.col(|ui| title(ui, x));
                }
            })
            .body(|body| {
                body.rows(ROW, s.relations.links.len(), |mut row| {
                    let i = row.index();
                    let x = &s.relations.links[i];
                    row.set_selected(
                        self.forms.links.shown == Some((x.source, x.target)) && !s.focus.is_empty(),
                    );
                    row.col(|ui| {
                        let mut on = self.forms.links.picked.contains(&i);
                        if widgets::check(ui, &mut on, "").changed() {
                            if on {
                                self.forms.links.picked.insert(i);
                            } else {
                                self.forms.links.picked.remove(&i);
                            }
                        }
                    });
                    row.col(|ui| {
                        ui.spacing_mut().item_spacing.x = 2.0;
                        for (icon, hint, cmd) in [
                            (
                                Icon::Check,
                                l.t(
                                    "Aceptar: crea la arista, marcada como sugerida",
                                    "Accept: creates the edge, marked as suggested",
                                ),
                                Cmd::AcceptLinks(vec![i]),
                            ),
                            (
                                Icon::Close,
                                l.t(
                                    "Descartar: no se volverá a proponer",
                                    "Discard: it will not be suggested again",
                                ),
                                Cmd::DiscardLinks(vec![i]),
                            ),
                        ] {
                            if Btn::icon(icon).height(18.0).hint(hint).show(ui).clicked() {
                                run = Some(cmd);
                            }
                        }
                    });
                    row.col(|ui| text(ui, g.label(x.source), false, false, false));
                    row.col(|ui| text(ui, g.label(x.target), false, false, false));
                    row.col(|ui| text(ui, &fmt_num(x.score), true, false, true));
                    row.col(|ui| text(ui, metric_name(&x.metric, l), false, true, false));
                    row.col(|ui| {
                        let v: Vec<&str> = x.common.iter().take(12).map(|&w| g.label(w)).collect();
                        let more = if x.common.len() > 12 { "…" } else { "" };
                        let t = format!("{} · {}{more}", x.common.len(), v.join(", "));
                        text(ui, &t, false, false, false);
                    });
                    if row.response().clicked() {
                        open = Some(i);
                    }
                });
            });
        if let Some(c) = run {
            self.later(c);
        } else if let Some(i) = open {
            let x = s.relations.links[i].clone();
            self.show_pair(s, x.source, x.target, x.common);
        }
    }

    pub fn duplicate_table(&mut self, ui: &mut Ui, s: &mut SharedGraphState, g: &Graph) {
        let l = self.lang();
        if s.relations.duplicates.is_empty() {
            widgets::empty(
                ui,
                l.t(
                    "Busca duplicados en la pestaña Relaciones",
                    "Find duplicates in the Relations tab",
                ),
            );
            return;
        }
        let (mut open, mut run) = (None, None);
        let h = ui.available_height();
        builder(ui, "duplicates", h)
            .column(Column::exact(190.0))
            .column(Column::initial(165.0).clip(true))
            .column(Column::initial(165.0).clip(true))
            .column(Column::initial(76.0).clip(true))
            .column(Column::initial(76.0).clip(true))
            .column(Column::remainder().clip(true))
            .header(24.0, |mut h| {
                for x in [
                    "",
                    l.t("Un nodo", "One node"),
                    l.t("Otro nodo", "Other node"),
                    l.t("Puntuación", "Score"),
                    l.t("Nombre", "Name"),
                    l.t("Vecinos comunes", "Common neighbours"),
                ] {
                    h.col(|ui| title(ui, x));
                }
            })
            .body(|body| {
                body.rows(ROW, s.relations.duplicates.len(), |mut row| {
                    let i = row.index();
                    let x = &s.relations.duplicates[i];
                    row.col(|ui| {
                        ui.spacing_mut().item_spacing.x = 3.0;
                        if Btn::new(l.t("Comparar", "Compare"))
                            .height(18.0)
                            .show(ui)
                            .clicked()
                        {
                            run = Some(Cmd::CompareNodes(x.a, x.b));
                        }
                        if Btn::new(l.t("Son distintos", "Different"))
                            .height(18.0)
                            .kind(Kind::Ghost)
                            .show(ui)
                            .clicked()
                        {
                            run = Some(Cmd::KeepDistinct(x.a, x.b));
                        }
                    });
                    row.col(|ui| text(ui, g.label(x.a), false, false, false));
                    row.col(|ui| text(ui, g.label(x.b), false, false, false));
                    let pct = |x: f64| format!("{:.0} %", x * 100.0);
                    row.col(|ui| text(ui, &pct(x.score), true, false, true));
                    row.col(|ui| text(ui, &pct(x.name), true, true, true));
                    row.col(|ui| {
                        let t = format!("{} · {}", x.common, pct(x.neighbors));
                        text(ui, &t, true, true, false);
                    });
                    if row.response().clicked() {
                        open = Some((x.a, x.b));
                    }
                });
            });
        if let Some(c) = run {
            self.later(c);
        } else if let Some((a, b)) = open {
            let common = similarity::common_neighbors(&s.masks.view(&g.topo), a, b, Vicinity::Both);
            self.show_pair(s, a, b, common);
        }
    }

    // --- Órdenes -------------------------------------------------------------------

    pub fn exec_relation(&mut self, s: &mut SharedGraphState, c: Cmd) {
        let l = self.lang();
        match c {
            Cmd::Similar(u) => {
                self.select(s, Some(u), false);
                self.find_similar(s, u);
            }
            Cmd::AcceptLinks(rows) => match s.accept_links(&rows) {
                Ok(a) => {
                    self.refresh(s);
                    self.forms.links.picked.clear();
                    let n = a.created().1.len();
                    self.notify_undo(format!(
                        "{} {}",
                        names::edges(n, l),
                        if n == 1 {
                            l.t("marcada como sugerida", "marked as suggested")
                        } else {
                            l.t("marcadas como sugeridas", "marked as suggested")
                        }
                    ));
                }
                Err(e) => self.error(e.text(l)),
            },
            Cmd::DiscardLinks(rows) => {
                s.discard_links(&rows);
                self.forms.links.picked.clear();
            }
            Cmd::ForgetDiscarded => s.forget_discarded(),
            Cmd::ForgetDistinct => s.forget_distinct(),
            Cmd::KeepDistinct(a, b) => s.keep_distinct(a, b),
            Cmd::CompareNodes(a, b) => {
                if let Some(g) = &s.graph {
                    let d = MergeDraft::new(g.id(a), g.id(b));
                    self.dialog = Some(Dialog::Merge(d));
                }
            }
            _ => {}
        }
    }

    /// Dos nodos lado a lado: se elige qué valor queda en cada campo.
    pub fn merge_dialog(
        &mut self,
        ui: &mut Ui,
        s: &mut SharedGraphState,
        mut d: MergeDraft,
    ) -> Next {
        let l = self.lang();
        let t = Tokens::of(ui);
        let Some(g) = s.graph.clone() else {
            return Next::Close;
        };
        let (Some(a), Some(b)) = (g.ids.find(&d.a), g.ids.find(&d.b)) else {
            return Next::Close;
        };
        dialog_title(ui, l.t("Comparar y fusionar", "Compare and merge"));
        note(
            ui,
            l.t(
                "Elige qué valor se conserva en cada campo. El nodo resultante reúne las aristas de los dos y la fusión se puede deshacer.",
                "Choose which value to keep in each field. The resulting node gathers the edges of both, and the merge can be undone.",
            ),
        );
        let fields: Vec<(String, Value, Value)> = g
            .nodes
            .attributes()
            .map(|c| (c.name.to_string(), c.data.value(a), c.data.value(b)))
            .collect();
        if !d.ready {
            d.ready = true;
            for (n, x, y) in &fields {
                if x.is_null() && !y.is_null() {
                    d.from_b.insert(n.clone());
                }
            }
        }
        ui.add_space(4.0);
        let (w, view) = (ui.available_width(), s.masks.view(&g.topo));
        let common = similarity::common_neighbors(&view, a, b, Vicinity::Both);
        let half = (w - KEY - 24.0) / 2.0;
        ScrollArea::vertical().max_height(360.0).show(ui, |ui| {
            row(ui, half, "", |ui, second| {
                let n = RichText::new(g.label(if second { b } else { a }));
                ui.add(egui::Label::new(n.font(theme::strong(13.5))).truncate());
            });
            row(
                ui,
                half,
                l.t("Identificador", "Identifier"),
                |ui, second| {
                    if option(ui, d.keep_b == second, g.id(if second { b } else { a })) {
                        d.keep_b = second;
                    }
                },
            );
            for (n, x, y) in &fields {
                row(ui, half, &names::column(n, l), |ui, second| {
                    let v = if second { y } else { x };
                    if x.text() == y.text() {
                        let same = if v.is_null() { "—".into() } else { v.text() };
                        ui.add(egui::Label::new(RichText::new(same).color(t.muted)).truncate());
                    } else if option(ui, d.from_b.contains(n) == second, &v.text()) {
                        if second {
                            d.from_b.insert(n.clone());
                        } else {
                            d.from_b.remove(n);
                        }
                    }
                });
            }
            row(ui, half, l.t("Conexiones", "Connections"), |ui, second| {
                let u = if second { b } else { a };
                ui.label(names::edges(g.topo.degree(u) as usize, l));
            });
        });
        let shared: Vec<&str> = common.iter().take(10).map(|&w| g.label(w)).collect();
        let more = if common.len() > 10 { "…" } else { "" };
        let shared = if shared.is_empty() {
            l.t("No comparten vecinos.", "They share no neighbours.")
                .to_owned()
        } else {
            format!(
                "{} ({}): {}{more}",
                l.t("Vecinos comunes", "Common neighbours"),
                common.len(),
                shared.join(", ")
            )
        };
        ui.label(RichText::new(shared).size(11.5).color(t.text2));
        if let Some(e) = &d.error {
            ui.label(RichText::new(e).color(t.alert_text()));
        }
        let known = s
            .relations
            .duplicates
            .iter()
            .any(|x| (x.a, x.b) == (a.min(b), a.max(b)));
        if known
            && Btn::new(l.t("Son entidades distintas", "They are different entities"))
                .kind(Kind::Ghost)
                .show(ui)
                .clicked()
        {
            self.later(Cmd::KeepDistinct(a, b));
            return Next::Close;
        }
        match footer(
            ui,
            l.t("Cancelar", "Cancel"),
            l.t("Fusionar", "Merge"),
            a != b,
        ) {
            (true, _) => Next::Close,
            (_, true) => {
                let (into, other) = if d.keep_b { (b, a) } else { (a, b) };
                let values: Vec<(String, Value)> = fields
                    .into_iter()
                    .map(|(n, x, y)| {
                        let v = if d.from_b.contains(&n) { y } else { x };
                        (n, v)
                    })
                    .collect();
                match s.merge_with(into, &[other], &values) {
                    Ok(m) => {
                        self.refresh(s);
                        let u = m.nodes.forward()[into as usize];
                        self.select(s, Some(u), false);
                        self.notify_undo(l.t("Nodos fusionados", "Nodes merged"));
                        Next::Close
                    }
                    Err(e) => {
                        d.error = Some(e.text(l));
                        Next::Keep(Dialog::Merge(d))
                    }
                }
            }
            _ => Next::Keep(Dialog::Merge(d)),
        }
    }
}

/// Ancho de los nombres de campo al comparar dos nodos.
const KEY: f32 = 140.0;

/// Fila con el nombre del campo y el valor de cada nodo.
fn row(ui: &mut Ui, half: f32, key: &str, mut add: impl FnMut(&mut Ui, bool)) {
    let c = Tokens::of(ui).text2;
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 12.0;
        let mut cell = |width: f32, add: &mut dyn FnMut(&mut Ui)| {
            let line = Layout::left_to_right(Align::Center);
            ui.allocate_ui_with_layout(vec2(width, 24.0), line, |ui| {
                ui.set_min_width(width);
                add(ui);
            });
        };
        cell(KEY, &mut |ui| {
            ui.add(egui::Label::new(RichText::new(key).color(c)).truncate());
        });
        cell(half, &mut |ui| add(ui, false));
        cell(half, &mut |ui| add(ui, true));
    });
}

/// Valor elegible de un campo; devuelve si se ha pulsado.
fn option(ui: &mut Ui, on: bool, value: &str) -> bool {
    ui.horizontal(|ui| {
        let r = widgets::radio(ui, on, "");
        let shown = if value.is_empty() { "—" } else { value };
        let label = ui.add(egui::Label::new(shown).truncate().sense(Sense::click()));
        r.clicked() || label.clicked()
    })
    .inner
}

/// Aristas aceptadas a partir de una sugerencia.
pub fn suggested_edges(g: &Graph) -> BitSet {
    match g.edges.data(column::LINK_ORIGIN).map(|c| &**c) {
        Some(ColumnData::Text(t)) => BitSet::from_fn(g.edge_count(), |e| {
            t.get(e as u32).is_some_and(column::is_suggested)
        }),
        _ => BitSet::new(g.edge_count()),
    }
}

/// Aviso de una arista que nació como sugerencia, con la medida que la propuso.
pub fn origin_name(g: &Graph, e: u32, l: Lang) -> Option<String> {
    let c = g.edges.data(column::LINK_ORIGIN)?;
    let v = c.text(e);
    (!c.is_null(e) && column::is_suggested(&v)).then(|| {
        let m = v.split(['(', ')']).nth(1).unwrap_or_default();
        format!(
            "{} · {}",
            l.t(
                "Enlace sugerido, sin comprobar",
                "Suggested link, not verified"
            ),
            metric_name(m, l)
        )
    })
}
