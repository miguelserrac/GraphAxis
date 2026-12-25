//! Búsqueda rápida y paleta de comandos (Ctrl+K).

use crate::{
    app::{App, Cmd},
    export::Format,
    icons::{self, Icon},
    interact::Tool,
    names,
    theme::{self, Tokens},
    widgets::elide,
};
use egui::{
    pos2, vec2, Align2, Area, Frame, Id, Key, Margin, Order, Rect, ScrollArea, Sense, Stroke,
    TextEdit,
};
use graphaxis_core::{demos::Demo, edit::On, names::fold, view::Lang, view::LayoutKind, Graph};
use graphaxis_mcp::{Job, SharedGraphState};

#[derive(Default)]
pub struct PaletteState {
    pub open: bool,
    just_opened: bool,
    query: String,
    index: usize,
    /// Consulta y revisión a las que corresponden los nodos encontrados.
    key: (String, u64),
    nodes: Vec<u32>,
    /// Elige origen (`true`) o destino en lugar de navegar.
    terminal: Option<bool>,
}

impl PaletteState {
    pub fn toggle(&mut self) {
        let open = !self.open;
        *self = Self {
            open,
            just_opened: open,
            ..Default::default()
        };
    }

    pub fn pick_terminal(&mut self, source: bool) {
        self.open = false;
        self.toggle();
        self.terminal = Some(source);
    }
}

/// Todas las palabras de la consulta aparecen en el texto.
fn matches(q: &str, text: &str) -> bool {
    let t = fold(text);
    q.split_whitespace().all(|w| t.contains(w))
}

/// Nodos por coincidencia exacta, prefijo y subcadena, en ese orden.
pub fn find_nodes(g: &Graph, q: &str, limit: usize) -> Vec<u32> {
    if q.is_empty() {
        return Vec::new();
    }
    let mut hits: Vec<(u8, std::cmp::Reverse<u32>, u32)> = (0..g.node_count() as u32)
        .filter_map(|u| {
            let rank = |s: &str| {
                let s = fold(s);
                if s == q {
                    Some(0)
                } else if s.starts_with(q) {
                    Some(1)
                } else {
                    s.contains(q).then_some(2)
                }
            };
            let r = rank(g.id(u)).into_iter().chain(rank(g.label(u))).min()?;
            Some((r, std::cmp::Reverse(g.topo.degree(u)), u))
        })
        .collect();
    hits.sort_unstable();
    hits.truncate(limit);
    hits.into_iter().map(|h| h.2).collect()
}

impl App {
    fn commands(&self, s: &SharedGraphState, l: Lang) -> Vec<(String, &'static str, Icon, Cmd)> {
        let f = &self.forms;
        let run = l.t("Ejecutar", "Run");
        let mut v = vec![
            (
                l.t("Proyecto nuevo", "New project").to_owned(),
                "Ctrl+N",
                Icon::New,
                Cmd::New,
            ),
            (
                l.t("Entrada rápida por texto", "Quick text entry")
                    .to_owned(),
                "T",
                Icon::Text,
                Cmd::Quick,
            ),
            (
                l.t("Importar datos", "Import data").to_owned(),
                "Ctrl+I",
                Icon::Import,
                Cmd::Import,
            ),
            (
                l.t("Abrir proyecto", "Open project").to_owned(),
                "Ctrl+O",
                Icon::Open,
                Cmd::Open,
            ),
        ];
        for d in Demo::ALL {
            v.push((
                format!("Demo: {}", names::demo(d, l).0),
                "",
                Icon::Demo,
                Cmd::Demo(d),
            ));
        }
        if s.graph.is_some() {
            let jobs = [
                Job::PageRank {
                    damping: f.damping,
                    tolerance: 1e-10,
                },
                Job::Hits,
                Job::Betweenness { pivots: f.pivots },
                Job::Harmonic { pivots: f.pivots },
                Job::Eigenvector,
                Job::Katz { alpha: f.alpha() },
                Job::Degree,
                Job::KCore,
                Job::Clustering,
                Job::Components,
                Job::Communities {
                    method: f.method,
                    resolution: f.resolution,
                },
                Job::Critical,
                Job::Cycles(f.cycles),
                Job::PassThrough(f.pass),
                Job::Brokers(f.brokers),
                Job::Outliers { threshold: f.z },
                Job::Percolation(f.curve.clone()),
                Job::Topological,
                Job::CriticalPath,
                Job::Forest { maximum: false },
                Job::Forest { maximum: true },
                Job::Links {
                    metric: f.links.metric,
                    dir: f.links.dir,
                    limit: f.links.limit,
                },
                Job::Evaluate {
                    dir: f.links.dir,
                    fraction: f.links.hidden.round() / 100.0,
                },
                Job::Duplicates(f.links.duplicates),
            ];
            v.extend(jobs.into_iter().map(|j| {
                (
                    format!("{run}: {}", names::job(&j, l)),
                    "",
                    Icon::Play,
                    Cmd::Run(j),
                )
            }));
            v.extend(LayoutKind::ALL.map(|k| {
                (
                    format!("Layout: {}", names::layout(k, l)),
                    "",
                    Icon::Node,
                    Cmd::Layout(k),
                )
            }));
            let formats = Format::ALL
                .into_iter()
                .filter(|f| *f != Format::ChangesCsv || s.compare.is_some());
            v.extend(formats.map(|f| {
                (
                    format!("{}: {}", l.t("Exportar", "Export"), f.name(l)),
                    "",
                    Icon::Export,
                    Cmd::ExportAs(f),
                )
            }));
            let directed = s.graph.as_ref().is_some_and(|g| g.topo.directed);
            let rest: Vec<(&str, &'static str, Icon, Cmd)> = vec![
                (
                    l.t("Añadir nodo", "Add node"),
                    "N",
                    Icon::AddNode,
                    Cmd::Tool(Tool::Node),
                ),
                (
                    l.t("Añadir arista", "Add edge"),
                    "E",
                    Icon::Edge,
                    Cmd::Tool(Tool::Edge),
                ),
                (
                    l.t("Añadir arista por nombre", "Add edge by name"),
                    "",
                    Icon::Edge,
                    Cmd::NewEdge,
                ),
                (
                    l.t("Generar un grafo", "Generate a graph"),
                    "",
                    Icon::Generate,
                    Cmd::Generate,
                ),
                (
                    l.t("Añadir datos de otro archivo", "Add data from another file"),
                    "",
                    Icon::Merge,
                    Cmd::Combine,
                ),
                (
                    l.t(
                        "Comparar con otro proyecto o archivo",
                        "Compare with another project or file",
                    ),
                    "",
                    Icon::Compare,
                    Cmd::Compare,
                ),
                (
                    l.t(
                        "Crear proyecto con la selección",
                        "New project from selection",
                    ),
                    "",
                    Icon::New,
                    Cmd::Extract,
                ),
                (
                    l.t("Añadir campo a los nodos", "Add node field"),
                    "",
                    Icon::Table,
                    Cmd::Column(On::Nodes, None),
                ),
                (
                    l.t("Añadir campo a las aristas", "Add edge field"),
                    "",
                    Icon::Table,
                    Cmd::Column(On::Edges, None),
                ),
                (
                    l.t("Editar la selección", "Edit selection"),
                    "",
                    Icon::Edit,
                    Cmd::Edit,
                ),
                (
                    l.t("Seleccionar todo", "Select all"),
                    "Ctrl+A",
                    Icon::Cursor,
                    Cmd::SelectAll,
                ),
                (
                    l.t("Duplicar la selección", "Duplicate selection"),
                    "Ctrl+D",
                    Icon::Copy,
                    Cmd::Duplicate,
                ),
                (
                    l.t("Copiar la selección", "Copy selection"),
                    "Ctrl+C",
                    Icon::Copy,
                    Cmd::Copy,
                ),
                (
                    l.t("Invertir aristas", "Reverse edges"),
                    "",
                    Icon::Swap,
                    Cmd::Reverse,
                ),
                (
                    l.t("Fijar o soltar nodos", "Pin or unpin nodes"),
                    "",
                    Icon::Pin,
                    Cmd::TogglePin,
                ),
                (
                    if directed {
                        l.t("Convertir en no dirigido", "Convert to undirected")
                    } else {
                        l.t("Convertir en dirigido", "Convert to directed")
                    },
                    "",
                    Icon::Swap,
                    Cmd::Directed(!directed),
                ),
                (
                    l.t("Borrar datos de la selección", "Delete selected data"),
                    l.t("Supr", "Del"),
                    Icon::Trash,
                    Cmd::Delete,
                ),
                (
                    l.t(
                        "Recalcular lo desactualizado",
                        "Recalculate outdated results",
                    ),
                    "",
                    Icon::Refresh,
                    Cmd::Recalculate,
                ),
                (
                    l.t("Guardar proyecto", "Save project"),
                    "Ctrl+S",
                    Icon::Save,
                    Cmd::Save,
                ),
                (
                    l.t("Guardar como", "Save as"),
                    "Ctrl+Shift+S",
                    Icon::Save,
                    Cmd::SaveAs,
                ),
                (
                    l.t("Exportar", "Export"),
                    "Ctrl+E",
                    Icon::Export,
                    Cmd::Export,
                ),
                (
                    l.t("Encuadrar todo", "Fit to screen"),
                    "F",
                    Icon::Fit,
                    Cmd::Fit,
                ),
                (
                    if s.map_mode {
                        l.t("Ver como grafo", "Show as graph")
                    } else {
                        l.t("Ver en el mapa", "Show on the map")
                    },
                    "M",
                    Icon::Map,
                    Cmd::Map(!s.map_mode),
                ),
                (
                    l.t(
                        "Buscar ubicaciones por ciudad y país",
                        "Find locations by city and country",
                    ),
                    "",
                    Icon::Search,
                    Cmd::Resolve,
                ),
                (
                    l.t("Calcular distancias en km", "Calculate distances in km"),
                    "",
                    Icon::Edge,
                    Cmd::Distances,
                ),
                (
                    l.t("Pausar o reanudar la física", "Pause or resume physics"),
                    if l == Lang::Es { "Espacio" } else { "Space" },
                    Icon::Play,
                    Cmd::TogglePhysics,
                ),
                (l.t("Deshacer", "Undo"), "Ctrl+Z", Icon::Undo, Cmd::Undo(1)),
                (l.t("Rehacer", "Redo"), "Ctrl+Y", Icon::Redo, Cmd::Redo(1)),
                (
                    l.t("Restablecer la vista", "Reset view"),
                    "",
                    Icon::Fit,
                    Cmd::ResetView,
                ),
                (
                    l.t("Mostrar todo el grafo", "Show whole graph"),
                    "",
                    Icon::Node,
                    Cmd::ShowAll,
                ),
                (
                    l.t(
                        "Simular caída de la selección",
                        "Simulate removing selection",
                    ),
                    "",
                    Icon::Power,
                    Cmd::Simulate,
                ),
                (
                    l.t("Restaurar caídas simuladas", "Restore simulated removals"),
                    "",
                    Icon::Undo,
                    Cmd::RestoreDrops,
                ),
                (
                    l.t("Guardar la vista actual", "Save current view"),
                    "",
                    Icon::Bookmark,
                    Cmd::Bookmark,
                ),
                (
                    l.t("Mostrar u ocultar la tabla", "Toggle table"),
                    "",
                    Icon::Table,
                    Cmd::ToggleDrawer,
                ),
            ];
            v.extend(rest.into_iter().map(|(a, b, c, d)| (a.to_owned(), b, c, d)));
        }
        v.push((
            l.t("Copias de recuperación", "Recovery copies").to_owned(),
            "",
            Icon::History,
            Cmd::Recoveries,
        ));
        v.push((
            l.t("Mostrar u ocultar el inspector", "Toggle inspector")
                .to_owned(),
            "",
            Icon::Panel,
            Cmd::ToggleInspector,
        ));
        v.push((
            l.t("Cambiar tema", "Switch theme").to_owned(),
            "",
            Icon::Sun,
            Cmd::ToggleTheme,
        ));
        v.push((
            l.t("Conexión MCP", "MCP connection").to_owned(),
            "",
            Icon::Command,
            Cmd::Mcp,
        ));
        v.push((
            l.t("Ajustes", "Settings").to_owned(),
            "",
            Icon::Settings,
            Cmd::Settings,
        ));
        v
    }

    pub fn show_palette(&mut self, s: &mut SharedGraphState) {
        if !self.palette.open {
            return;
        }
        let ctx = self.ctx.clone();
        let l = self.lang();
        let t = Tokens::current(&self.ctx, self.settings.dark);
        let q = fold(self.palette.query.trim());
        if self.palette.key != (q.clone(), s.graph_revision) {
            self.palette.nodes = s
                .graph
                .as_ref()
                .map_or_else(Vec::new, |g| find_nodes(g, &q, 60));
            self.palette.key = (q.clone(), s.graph_revision);
        }
        let terminal = self.palette.terminal;
        let mut items: Vec<(String, String, Icon, Cmd)> = Vec::new();
        if let Some(g) = &s.graph {
            for &u in &self.palette.nodes {
                let id = if g.id(u) == g.label(u) {
                    String::new()
                } else {
                    g.id(u).to_owned()
                };
                items.push((g.label(u).to_owned(), id, Icon::Node, Cmd::Go(u)));
            }
        }
        if terminal.is_none() {
            let cmds = self.commands(s, l);
            let hit = cmds
                .into_iter()
                .filter(|c| matches(&q, &c.0))
                .map(|(a, b, c, d)| (a, b.to_owned(), c, d));
            // Las acciones preceden a coincidencias parciales de nodos.
            if q.len() < 3 {
                let mut v: Vec<_> = hit.collect();
                v.append(&mut items);
                items = v;
            } else {
                items.extend(hit);
            }
        }
        let (up, down, enter, esc) = ctx.input_mut(|i| {
            let none = egui::Modifiers::NONE;
            (
                i.consume_key(none, Key::ArrowUp),
                i.consume_key(none, Key::ArrowDown),
                i.consume_key(none, Key::Enter),
                i.consume_key(none, Key::Escape),
            )
        });
        let n = items.len();
        let p = &mut self.palette;
        if n > 0 {
            p.index = p.index.min(n - 1);
            p.index = match (up, down) {
                (true, _) => (p.index + n - 1) % n,
                (_, true) => (p.index + 1) % n,
                _ => p.index,
            };
        }
        let mut run = (enter && n > 0).then_some(p.index);
        let mut close = esc;
        let screen = ctx.content_rect();
        let w = 560.0_f32.min(screen.width() - 40.0);
        let area = Area::new(Id::unique("palette"))
            .order(Order::Foreground)
            .fixed_pos(pos2(screen.center().x - w / 2.0, screen.top() + 52.0));
        let r = area.show(&ctx, |ui| {
            Frame::new()
                .fill(t.panel)
                .stroke(Stroke::new(1.0, t.border))
                .corner_radius(8)
                .shadow(ui.visuals().popup_shadow)
                .inner_margin(Margin::same(8))
                .show(ui, |ui| {
                    ui.set_width(w - 16.0);
                    let hint = match terminal {
                        Some(true) => l.t("Buscar nodo de origen", "Search source node"),
                        Some(false) => l.t("Buscar nodo de destino", "Search target node"),
                        None => l.t(
                            "Buscar un nodo o ejecutar una acción",
                            "Search a node or run an action",
                        ),
                    };
                    let e = ui.add(
                        TextEdit::singleline(&mut p.query)
                            .hint_text(hint)
                            .font(egui::FontId::proportional(14.0))
                            .margin(Margin::symmetric(10, 8))
                            .desired_width(f32::INFINITY),
                    );
                    if p.just_opened {
                        e.request_focus();
                    }
                    if e.changed() {
                        p.index = 0;
                    }
                    ui.spacing_mut().item_spacing.y = 1.0;
                    if n == 0 {
                        let text = if q.is_empty() {
                            l.t("Escribe para buscar", "Type to search")
                        } else {
                            l.t("Sin resultados", "No results")
                        };
                        crate::widgets::empty(ui, text);
                    }
                    ScrollArea::vertical().max_height(380.0).show(ui, |ui| {
                        for (i, (label, note, icon, _)) in items.iter().enumerate() {
                            let (r, resp) = ui.allocate_exact_size(
                                vec2(ui.available_width(), 28.0),
                                Sense::click(),
                            );
                            if resp.hovered() && ui.input(|i| i.pointer.is_moving()) {
                                p.index = i;
                            }
                            let on = p.index == i;
                            if on {
                                ui.painter().rect_filled(r, theme::RADIUS, t.hover);
                                if up || down {
                                    resp.scroll_to_me(None);
                                }
                            }
                            let ic = Rect::from_center_size(
                                pos2(r.left() + 16.0, r.center().y),
                                vec2(14.0, 14.0),
                            );
                            icons::paint(
                                ui.painter(),
                                ic,
                                *icon,
                                if on { t.accent_text } else { t.text2 },
                            );
                            let g = elide(
                                ui,
                                label,
                                egui::FontId::proportional(12.5),
                                t.text,
                                r.width() - 150.0,
                            );
                            ui.painter().galley(
                                pos2(r.left() + 32.0, r.center().y - g.size().y / 2.0),
                                g,
                                t.text,
                            );
                            ui.painter().text(
                                pos2(r.right() - 10.0, r.center().y),
                                Align2::RIGHT_CENTER,
                                note,
                                theme::mono(10.5),
                                t.muted,
                            );
                            if resp.clicked() {
                                run = Some(i);
                            }
                        }
                    });
                });
        });
        if !p.just_opened && r.response.clicked_elsewhere() {
            close = true;
        }
        p.just_opened = false;
        if let Some((_, _, _, cmd)) = run.and_then(|i| items.into_iter().nth(i)) {
            self.palette.open = false;
            match (terminal, &cmd) {
                (Some(true), Cmd::Go(u)) => s.set_ends(true, vec![*u]),
                (Some(false), Cmd::Go(u)) => s.set_ends(false, vec![*u]),
                _ => self.exec(s, cmd),
            }
        } else if close {
            self.palette.open = false;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn search_ignores_accents_and_prefers_exact_ids() {
        assert!(matches("pagina", "Página principal"));
        assert!(matches("run rank", "Run: PageRank"));
        let g = Demo::Fraud.build();
        let id = fold(g.id(5));
        assert_eq!(find_nodes(&g, &id, 10)[0], 5);
        assert!(find_nodes(&g, "", 10).is_empty());
    }
}
