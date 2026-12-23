//! Comparación con otro grafo: marcas en el lienzo y elementos eliminados.

use crate::{
    app::App,
    canvas::color,
    names,
    scene::{ADDED, MODIFIED},
    theme::Tokens,
};
use egui::{vec2, Color32, Painter, Pos2, Rect, Shape, Stroke};
use graphaxis_core::{
    compare::{Change, Field, Item},
    view::Lang,
    Graph, On,
};
use graphaxis_mcp::{state::Compared, SharedGraphState};
use std::{collections::HashMap, sync::Arc};

/// Eliminados que se dibujan como máximo; la tabla los lista todos.
const MAX_GHOSTS: usize = 600;

/// Extremo de una arista eliminada: un nodo actual o uno eliminado.
#[derive(Clone, Copy)]
enum End {
    Now(u32),
    Gone(usize),
}

/// Nodos y aristas eliminados, situados junto a los vecinos que quedan.
#[derive(Default)]
pub struct Ghosts {
    key: usize,
    /// Fila en el grafo de referencia, etiqueta y vecinos que siguen existiendo.
    nodes: Vec<(u32, String, Vec<u32>)>,
    edges: Vec<(u32, End, End)>,
}

impl Ghosts {
    /// Se rehace solo si cambia el resultado de la comparación.
    pub fn sync(&mut self, now: &Graph, c: Option<&Compared>) {
        let key = c.map_or(0, |c| Arc::as_ptr(&c.result) as usize);
        if key == self.key {
            return;
        }
        *self = Self {
            key,
            ..Default::default()
        };
        let Some(c) = c else { return };
        let old = &c.other;
        let gone = |on| {
            let it = c.result.items.iter();
            it.filter(move |i| i.on == on && i.change == Change::Removed)
                .map(|i| i.row)
                .take(MAX_GHOSTS)
        };
        let find = |u: u32| now.ids.find(old.id(u));
        let mut at = HashMap::new();
        for u in gone(On::Nodes) {
            at.insert(u, self.nodes.len());
            let near = old.topo.raw_out(u).chain(old.topo.raw_in(u));
            let near = near.take(64).filter_map(|(w, _)| find(w)).collect();
            self.nodes.push((u, old.label(u).to_owned(), near));
        }
        let end = |u: u32| {
            find(u)
                .map(End::Now)
                .or_else(|| at.get(&u).map(|&i| End::Gone(i)))
        };
        for e in gone(On::Edges) {
            let i = e as usize;
            let (a, b) = (end(old.topo.edge_sources[i]), end(old.topo.edge_targets[i]));
            if let (Some(a), Some(b)) = (a, b) {
                self.edges.push((e, a, b));
            }
        }
    }

    /// Posición de los nodos eliminados en el mundo.
    fn places(&self, positions: &[[f32; 2]]) -> Vec<[f32; 2]> {
        let center = |v: &mut dyn Iterator<Item = [f32; 2]>| {
            let (mut c, mut n) = ([0.0f32; 2], 0.0f32);
            for p in v {
                c = [c[0] + p[0], c[1] + p[1]];
                n += 1.0;
            }
            (n > 0.0).then(|| c.map(|x| x / n))
        };
        let all = center(&mut positions.iter().copied()).unwrap_or_default();
        self.nodes
            .iter()
            .enumerate()
            .map(|(i, (_, _, near))| {
                let base = center(&mut near.iter().map(|&u| positions[u as usize]));
                // Ángulo áureo: los que comparten vecinos no se tapan.
                let a = i as f32 * 2.399_963;
                let r = 45.0 + 9.0 * (i as f32).sqrt();
                let c = base.unwrap_or(all);
                [c[0] + r * a.cos(), c[1] + r * a.sin()]
            })
            .collect()
    }
}

impl App {
    /// Dibuja lo eliminado con trazo discontinuo y sin relleno.
    pub fn paint_ghosts(&self, p: &Painter, rect: Rect, t: &Tokens) {
        let g = &self.ghosts;
        if g.nodes.is_empty() && g.edges.is_empty() {
            return;
        }
        let screen = |w: [f32; 2]| {
            let c = self.camera.to_screen(w);
            rect.center() + vec2(c[0], c[1])
        };
        let places = g.places(&self.positions);
        let line = Stroke::new(1.3, t.muted);
        let r = (6.0 * self.camera.zoom).clamp(3.0, 16.0);
        let at = |e: End| match e {
            End::Now(u) => {
                let r = graphaxis_render::node_radius_px(self.radii[u as usize], self.camera.zoom);
                (screen(self.positions[u as usize]), r + 1.5)
            }
            End::Gone(i) => (screen(places[i]), r + 1.5),
        };
        let view = rect.expand(24.0);
        for &(_, a, b) in &g.edges {
            let ((a, ra), (b, rb)) = (at(a), at(b));
            let d = b - a;
            let len = d.length();
            if len > ra + rb && view.intersects(Rect::from_two_pos(a, b)) {
                let u = d / len;
                p.extend(Shape::dashed_line(
                    &[a + u * ra, b - u * rb],
                    line,
                    5.0,
                    4.0,
                ));
            }
        }
        for (i, (_, label, _)) in g.nodes.iter().enumerate() {
            let c = screen(places[i]);
            if !view.contains(c) {
                continue;
            }
            p.circle_filled(c, r, t.canvas);
            let n = 28;
            let ring: Vec<Pos2> = (0..=n)
                .map(|k| c + r * egui::Vec2::angled(k as f32 / n as f32 * std::f32::consts::TAU))
                .collect();
            p.extend(Shape::dashed_line(&ring, line, 3.5, 2.5));
            if g.nodes.len() <= 40 {
                let font = egui::FontId::proportional(11.0);
                let text = p.layout_no_wrap(label.clone(), font, t.muted);
                let at = egui::pos2(c.x - text.size().x / 2.0, c.y + r + 3.0);
                crate::canvas::halo(p, at, &text, t.canvas);
                p.galley(at, text, t.muted);
            }
        }
    }

    /// Lleva la cámara a un cambio y lo resalta.
    pub fn show_change(&mut self, s: &mut SharedGraphState, i: &Item) {
        if i.change != Change::Removed {
            match i.on {
                On::Nodes => self.focus(s, vec![i.row], vec![]),
                On::Edges => self.focus(s, vec![], vec![i.row]),
            }
            return;
        }
        let places = self.ghosts.places(&self.positions);
        let place = |e: End| match e {
            End::Now(u) => self.positions[u as usize],
            End::Gone(i) => places[i],
        };
        let at = match i.on {
            On::Nodes => {
                let k = self.ghosts.nodes.iter().position(|n| n.0 == i.row);
                k.map(|k| places[k])
            }
            On::Edges => {
                let e = self.ghosts.edges.iter().find(|e| e.0 == i.row);
                e.map(|&(_, a, b)| {
                    let (a, b) = (place(a), place(b));
                    [(a[0] + b[0]) / 2.0, (a[1] + b[1]) / 2.0]
                })
            }
        };
        match at {
            Some(c) => {
                self.auto_fit = false;
                self.camera.fly_to(c, self.camera.zoom.max(1.0));
            }
            None => self.notify(self.t(
                "Hay demasiados eliminados para dibujarlos todos",
                "There are too many removed items to draw them all",
            )),
        }
    }

    pub fn start_compare(&mut self, s: &mut SharedGraphState, other: Graph, name: String) {
        let l = self.lang();
        s.set_compare(name, Arc::new(other));
        self.dialog = None;
        self.settings.drawer_open = true;
        self.table.tab = crate::panels::drawer::Tab::Changes;
        if let Some(c) = &s.compare {
            let text = if c.result.is_empty() {
                l.t("No hay diferencias", "There are no differences")
                    .to_owned()
            } else {
                summary(c, l)
            };
            self.notify(text);
        }
    }
}

/// «3 añadidos · 1 eliminado · 2 modificados», contando nodos y aristas.
pub fn summary(c: &Compared, l: Lang) -> String {
    let parts: Vec<String> = Change::ALL
        .iter()
        .map(|&k| {
            let n = c.result.count(On::Nodes, k) + c.result.count(On::Edges, k);
            let name = if n == 1 { k.name(l) } else { plural(k, l) };
            let n = crate::panels::status::thousands(n);
            format!("{n} {}", name.to_lowercase())
        })
        .collect();
    parts.join(" · ")
}

pub fn plural(c: Change, l: Lang) -> &'static str {
    match c {
        Change::Added => l.t("Añadidos", "Added"),
        Change::Removed => l.t("Eliminados", "Removed"),
        Change::Modified => l.t("Modificados", "Modified"),
    }
}

pub fn tint(c: Change, t: &Tokens) -> Color32 {
    match c {
        Change::Added => color(ADDED),
        Change::Modified => color(MODIFIED),
        Change::Removed => t.muted,
    }
}

/// Nombre del elemento: la etiqueta del nodo o los extremos de la arista.
pub fn item_name(now: &Graph, old: &Graph, i: &Item) -> String {
    let g = if i.change == Change::Removed {
        old
    } else {
        now
    };
    match i.on {
        On::Nodes => g.label(i.row).to_owned(),
        On::Edges => {
            let e = i.row as usize;
            format!(
                "{} {} {}",
                g.label(g.topo.edge_sources[e]),
                if g.topo.directed { "→" } else { "—" },
                g.label(g.topo.edge_targets[e])
            )
        }
    }
}

/// «Ciudad: Lugo → Vigo · Peso: 1 → 3».
pub fn fields_text(fields: &[Field], l: Lang) -> String {
    let show = |v: &graphaxis_core::Value| {
        if v.is_null() {
            "∅".to_owned()
        } else {
            v.text()
        }
    };
    let one = |f: &Field| {
        let name = if &*f.name == "weight" {
            l.t("Peso", "Weight").to_owned()
        } else {
            names::column(&f.name, l)
        };
        format!("{name}: {} → {}", show(&f.before), show(&f.after))
    };
    fields.iter().map(one).collect::<Vec<_>>().join(" · ")
}
