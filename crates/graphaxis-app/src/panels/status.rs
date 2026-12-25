//! Barra de estado.

use crate::{
    app::App,
    icons::Icon,
    names,
    theme::{self, Tokens},
    widgets::{self, Btn},
};
use egui::{Align, Layout, RichText, Ui};
use graphaxis_algo::connectivity::weak_components;
use graphaxis_mcp::SharedGraphState;

/// Recuentos de la vista activa, válidos para una versión del estado.
#[derive(Clone, Copy, Default)]
pub struct Counts {
    version: u64,
    revision: u64,
    pub nodes: usize,
    pub edges: usize,
    pub components: usize,
}

/// Miles separados con espacio fino, válido en ambos idiomas.
pub fn thousands(n: usize) -> String {
    let s = n.to_string();
    let mut o = String::new();
    for (i, c) in s.chars().enumerate() {
        if i > 0 && (s.len() - i).is_multiple_of(3) {
            o.push('\u{202F}');
        }
        o.push(c);
    }
    o
}

impl App {
    pub fn counts(&self, s: &SharedGraphState) -> Counts {
        let id = egui::Id::unique("graphaxis-counts");
        let old: Counts = self.ctx.data(|d| d.get_temp(id)).unwrap_or_default();
        if old.version == s.version && old.revision == s.graph_revision {
            return old;
        }
        let Some(g) = &s.graph else {
            return Counts::default();
        };
        let v = s.masks.view(&g.topo);
        // Durante la reproducción basta con refrescar los componentes al parar.
        let playing = s.timeline.as_ref().is_some_and(|t| t.playing) && v.m() > 50_000;
        let c = Counts {
            version: if playing { u64::MAX } else { s.version },
            revision: s.graph_revision,
            nodes: v.nodes.count(),
            edges: v.edges.count(),
            components: if playing {
                old.components
            } else {
                weak_components(&v).count()
            },
        };
        self.ctx.data_mut(|d| d.insert_temp(id, c));
        c
    }

    pub fn status_bar(&mut self, ui: &mut Ui, s: &SharedGraphState) {
        let t = Tokens::of(ui);
        let l = self.lang();
        let text = |ui: &mut Ui, k: &str, v: String| {
            ui.spacing_mut().item_spacing.x = 5.0;
            ui.label(RichText::new(k).size(11.0).color(t.muted));
            ui.label(RichText::new(v).font(theme::mono(11.0)).color(t.text2));
            ui.add_space(9.0);
        };
        ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
            if let Some(g) = &s.graph {
                let c = self.counts(s);
                text(
                    ui,
                    l.t("Nodos", "Nodes"),
                    format!("{} / {}", thousands(c.nodes), thousands(g.node_count())),
                );
                text(
                    ui,
                    l.t("Aristas", "Edges"),
                    format!("{} / {}", thousands(c.edges), thousands(g.edge_count())),
                );
                text(
                    ui,
                    l.t("Componentes", "Components"),
                    thousands(c.components),
                );
                text(ui, l.t("Semilla", "Seed"), s.seed.to_string());
            } else {
                text(ui, l.t("Listo", "Ready"), String::new());
            }
            if let Some(r) = self.running.first() {
                let name = name_of(r.key, l);
                ui.label(RichText::new(name).size(11.0).color(t.accent_text));
                ui.allocate_ui(egui::vec2(90.0, 4.0), |ui| {
                    widgets::progress(ui, r.task.progress())
                });
            }
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                let hint = l.t("Mostrar u ocultar el inspector", "Toggle inspector");
                let on = self.settings.inspector_open;
                if toggle(ui, Icon::Panel, on, hint) {
                    self.settings.inspector_open = !on;
                }
                let hint = l.t("Mostrar u ocultar la tabla", "Toggle table");
                let on = self.settings.drawer_open;
                if toggle(ui, Icon::Table, on, hint) {
                    self.settings.drawer_open = !on;
                }
                ui.add_space(8.0);
                let mb = self.memory.1 as f64 / 1_048_576.0;
                // Con la disposición inversa el valor precede a la etiqueta.
                let mut item = |v: String, k: &str| {
                    ui.spacing_mut().item_spacing.x = 5.0;
                    ui.label(RichText::new(v).font(theme::mono(11.0)).color(t.text2));
                    if !k.is_empty() {
                        ui.label(RichText::new(k).size(11.0).color(t.muted));
                    }
                    ui.add_space(9.0);
                };
                item(format!("{mb:.0} MB"), "RAM");
                item(self.backend.clone(), "GPU");
                item(format!("{:.0}", 1000.0 / self.frame_ms.max(0.1)), "FPS");
            });
        });
    }
}

fn toggle(ui: &mut Ui, icon: Icon, on: bool, hint: &str) -> bool {
    Btn::icon(icon)
        .active(on)
        .height(19.0)
        .hint(hint)
        .show(ui)
        .clicked()
}

/// Nombre visible a partir de la clave de un trabajo en curso.
pub fn name_of(key: &str, l: graphaxis_core::view::Lang) -> String {
    use graphaxis_algo::community::Method;
    use graphaxis_mcp::Job;
    let all = [
        Job::Degree,
        Job::PageRank {
            damping: 0.0,
            tolerance: 0.0,
        },
        Job::Hits,
        Job::Betweenness { pivots: 0 },
        Job::Harmonic { pivots: 0 },
        Job::KCore,
        Job::Clustering,
        Job::Communities {
            method: Method::Leiden,
            resolution: 1.0,
        },
        Job::Components,
        Job::Critical,
        Job::Path {
            source: 0,
            target: 0,
            by: Default::default(),
            k: 1,
        },
        Job::MaxFlow,
        Job::MinCost {
            by: Default::default(),
        },
        Job::Regional {
            zone: Default::default(),
            by: Default::default(),
        },
        Job::Cycles(Default::default()),
        Job::PassThrough(Default::default()),
        Job::Brokers(Default::default()),
        Job::Outliers { threshold: 0.0 },
        Job::Impact,
        Job::Percolation(Default::default()),
        Job::Eigenvector,
        Job::Katz { alpha: None },
        Job::Topological,
        Job::CriticalPath,
        Job::Forest { maximum: false },
        Job::Forest { maximum: true },
    ];
    all.iter()
        .map(|j| (j.key(), names::job(j, l)))
        .find(|(k, _)| *k == key)
        .map_or_else(|| key.to_owned(), |(_, n)| n.to_owned())
}

#[cfg(test)]
mod tests {
    #[test]
    fn groups_thousands() {
        assert_eq!(super::thousands(7), "7");
        assert_eq!(super::thousands(1_234_567), "1\u{202F}234\u{202F}567");
    }
}
