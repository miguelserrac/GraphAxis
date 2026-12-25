//! Ratón sobre el lienzo: navegación, selección y edición directa.

use crate::{
    app::{App, Cmd},
    icons::Icon,
    map, names, scene,
    theme::{self, Tokens},
    widgets::{menu_item, Btn, Kind},
};
use egui::{
    pos2, vec2, CursorIcon, Id, Key, Modifiers, PointerButton, Pos2, Rect, RichText, Sense, Stroke,
    StrokeKind, TextEdit, Ui,
};
use graphaxis_core::{BitSet, Edit, Graph};
use graphaxis_geo::Precision;
use graphaxis_mcp::SharedGraphState;
use graphaxis_render::{geometry::EdgeShape, node_radius_px};

/// Herramienta activa del lienzo.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Tool {
    #[default]
    Select,
    Node,
    Edge,
}

/// Nodo que se está escribiendo sobre el lienzo. No existe hasta confirmarlo,
/// de modo que crear y nombrar es un único paso del historial.
pub struct Naming {
    pub at: [f32; 2],
    pub text: String,
    /// Nodo del que saldrá una arista hacia el nuevo.
    pub from: Option<u32>,
    error: bool,
    opened: bool,
}

/// Operación que espera a que se elija un nodo con un clic.
pub enum Aim {
    Connect(u32),
    Merge(u32),
}

/// Gesto de arrastre en curso.
pub enum Drag {
    Pan,
    /// Rectángulo de selección desde este punto de la pantalla.
    Area(Pos2),
    Nodes {
        before: Vec<(u32, [f32; 2])>,
        /// Punto del grafo por el que se ha cogido.
        grab: [f32; 2],
    },
    Link(u32),
}

/// Qué había bajo el cursor al abrir el menú contextual.
#[derive(Clone, Copy, PartialEq)]
pub enum Spot {
    Node(u32),
    Edge(u32),
    Empty([f32; 2]),
}

/// Estado de la edición en el lienzo.
#[derive(Default)]
pub struct Editing {
    pub tool: Tool,
    pub naming: Option<Naming>,
    pub aim: Option<Aim>,
    pub drag: Option<Drag>,
    spot: Option<Spot>,
    /// El inspector debe llevar el cursor a su primer campo.
    pub focus_field: bool,
}

impl Editing {
    /// Olvida lo que apunta a nodos concretos, por ejemplo al cambiar el grafo.
    pub fn forget(&mut self) {
        let tool = self.tool;
        let focus_field = self.focus_field;
        *self = Self {
            tool,
            focus_field,
            ..Default::default()
        };
    }

    /// Cancela lo que esté a medias; `false` si no había nada.
    pub fn cancel(&mut self) -> bool {
        let busy = self.naming.take().is_some() | self.aim.take().is_some();
        if !busy && self.tool != Tool::Select {
            self.tool = Tool::Select;
            return true;
        }
        busy
    }
}

impl App {
    /// Punto de pantalla relativo al centro del lienzo.
    fn local(rect: Rect, p: Pos2) -> [f32; 2] {
        let d = p - rect.center();
        [d.x, d.y]
    }

    fn world(&self, rect: Rect, p: Pos2) -> [f32; 2] {
        self.camera.to_world(Self::local(rect, p))
    }

    fn node_at(&mut self, w: [f32; 2]) -> Option<u32> {
        self.refresh_grid();
        self.grid.pick(
            &self.positions,
            &self.radii,
            w,
            (self.camera.zoom, self.camera.node_zoom()),
            4.0,
        )
    }

    /// Arista visible más cercana al punto, a menos de 6 puntos.
    fn edge_at(&self, s: &SharedGraphState, g: &Graph, w: [f32; 2]) -> Option<u32> {
        let p = self.camera.to_screen(w);
        if self.on_map() {
            return self.arc_at(s, g, p);
        }
        let mut best = (6.0f32, None);
        for e in 0..g.edge_count() as u32 {
            if !s.masks.is_edge_visible(&g.topo, e) {
                continue;
            }
            let (a, b) = (
                g.topo.edge_sources[e as usize],
                g.topo.edge_targets[e as usize],
            );
            let inst = scene::edge_instance(g, &self.bends, e, 0, 1.0, 0);
            let at = |u: u32| self.camera.to_screen(self.positions[u as usize]);
            let r = node_radius_px(self.radii[a as usize], self.camera.zoom);
            let d = EdgeShape::new(&inst, at(a), at(b), r).distance(p);
            if d < best.0 {
                best = (d, Some(e));
            }
        }
        best.1
    }

    pub fn interact(&mut self, ui: &mut Ui, s: &mut SharedGraphState, rect: Rect) {
        let id = ui.scope_id().with("canvas");
        let r = ui.interact(rect, id, Sense::click_and_drag());
        self.gestures(ui, s, rect, &r);
        // Fuera de `gestures`: el menú sigue abierto con el ratón sobre él.
        if let Some(spot) = self.editing.spot {
            r.context_menu(|ui| self.canvas_menu(ui, s, spot));
        }
    }

    fn gestures(&mut self, ui: &mut Ui, s: &mut SharedGraphState, rect: Rect, r: &egui::Response) {
        let (mods, scroll, pinch) =
            ui.input(|i| (i.modifiers, i.smooth_scroll_delta(), i.zoom_delta()));
        let t = Tokens::of(ui);

        if r.drag_started() {
            self.start_drag(ui, s, rect, r, mods);
        }
        if let Some(drag) = self.editing.drag.take() {
            let at = r.interact_pointer_pos();
            if let (Some(p), true) = (at, r.dragged() || r.drag_stopped()) {
                self.drag(ui, s, rect, drag, p, r, mods);
            } else {
                // El gesto se interrumpió fuera del lienzo.
                self.release(s, drag);
            }
        }

        self.hover = None;
        self.pointer = r.hover_pos().map(|p| self.world(rect, p));
        if r.clicked() || r.secondary_clicked() || r.drag_started() {
            self.table.cancel();
        }
        let Some(p) = r.hover_pos() else { return };
        let local = Self::local(rect, p);
        let factor = pinch * (scroll.y * 0.0035).exp();
        if (factor - 1.0).abs() > 1e-4 && !mods.shift {
            self.camera.zoom_at(local, factor);
            self.auto_fit = false;
            ui.ctx().request_repaint();
        }
        let linking = matches!(self.editing.drag, Some(Drag::Link(_)));
        if r.dragged() && !linking {
            return;
        }
        let w = self.camera.to_world(local);
        self.hover = self.node_at(w);
        if linking {
            return;
        }
        let crosshair = self.editing.tool != Tool::Select || self.editing.aim.is_some();
        if self.hover.is_some() {
            ui.set_cursor_icon(CursorIcon::PointingHand);
        } else if crosshair {
            ui.set_cursor_icon(CursorIcon::Crosshair);
        }
        if let Some(Aim::Connect(u) | Aim::Merge(u)) = self.editing.aim {
            let a = self.screen(rect, u);
            let b = self.hover.map_or(p, |v| self.screen(rect, v));
            ui.painter().add(egui::Shape::dashed_line(
                &[a, b],
                Stroke::new(1.5, t.accent),
                6.0,
                4.0,
            ));
        }
        let add = mods.shift || mods.command;
        if r.double_clicked() && self.editing.tool != Tool::Node && self.editing.aim.is_none() {
            let edge = s.graph.clone().and_then(|g| self.edge_at(s, &g, w));
            match (self.hover, edge) {
                (Some(u), _) if self.group_size(u) > 1 => {
                    let v = self.members(s, u);
                    self.fly(s, &v);
                }
                (Some(u), _) => self.exec(s, Cmd::Go(u)),
                (_, Some(_)) => self.exec(s, Cmd::Edit),
                _ => self.start_naming(s, w, None),
            }
        } else if r.clicked() {
            self.click(s, w, add);
        } else if r.secondary_clicked() {
            self.editing.aim = None;
            let edge = s.graph.clone().and_then(|g| self.edge_at(s, &g, w));
            self.editing.spot = Some(match (self.hover, edge) {
                (Some(u), _) => {
                    if !s.selection.contains(&u) {
                        self.select(s, Some(u), false);
                    }
                    Spot::Node(u)
                }
                (_, Some(e)) => {
                    self.pick_edge(s, e);
                    Spot::Edge(e)
                }
                _ => Spot::Empty(w),
            });
        }
    }

    fn click(&mut self, s: &mut SharedGraphState, w: [f32; 2], add: bool) {
        if let Some(aim) = self.editing.aim.take() {
            if let Some(v) = self.hover {
                match aim {
                    Aim::Connect(u) => self.connect(s, u, v),
                    Aim::Merge(u) if u != v => self.exec(s, Cmd::Merge(v, vec![u])),
                    Aim::Merge(_) => {}
                }
            }
            return;
        }
        if self.editing.tool == Tool::Node && self.hover.is_none() && !add {
            self.start_naming(s, w, None);
            return;
        }
        if self.hover.is_none() && !add {
            if !s.focus.is_empty() {
                self.exec(s, Cmd::Escape);
            }
            let edge = s.graph.clone().and_then(|g| self.edge_at(s, &g, w));
            if let Some(e) = edge {
                self.pick_edge(s, e);
                return;
            }
        }
        self.select(s, self.hover, add);
        if let Some(u) = self.hover.filter(|&u| self.group_size(u) > 1) {
            // Un grupo se elige entero.
            let all = self.members(s, u);
            if s.selection.contains(&u) {
                let new: Vec<u32> = all
                    .into_iter()
                    .filter(|v| !s.selection.contains(v))
                    .collect();
                s.selection.extend(new);
            } else {
                s.selection.retain(|v| !all.contains(v));
            }
            s.version += 1;
        }
    }

    /// Selecciona una arista sin mover la cámara.
    pub fn pick_edge(&mut self, s: &mut SharedGraphState, e: u32) {
        s.selection.clear();
        s.selected_edge = Some(e);
        s.version += 1;
    }

    fn start_drag(
        &mut self,
        ui: &Ui,
        s: &SharedGraphState,
        rect: Rect,
        r: &egui::Response,
        mods: Modifiers,
    ) {
        let Some(origin) = ui.input(|i| i.pointer.press_origin()) else {
            return;
        };
        if !r.drag_started_by(PointerButton::Primary) {
            self.editing.drag = r
                .drag_started_by(PointerButton::Middle)
                .then_some(Drag::Pan);
            return;
        }
        let w = self.world(rect, origin);
        self.editing.drag = Some(match self.node_at(w) {
            _ if mods.shift => Drag::Area(origin),
            Some(u) if self.editing.tool == Tool::Edge => Drag::Link(u),
            // Un grupo no es un sitio que se pueda corregir: primero hay que abrirlo.
            Some(u) if self.group_size(u) > 1 => Drag::Pan,
            Some(u) => {
                let nodes = if s.selection.contains(&u) {
                    s.selection.clone()
                } else {
                    vec![u]
                };
                // Mientras se arrastran, la física no los mueve pero sí reacciona.
                if self.on_map() {
                    let before = self.map_base(&nodes);
                    self.editing.drag = Some(Drag::Nodes { before, grab: w });
                    return;
                }
                if let Some(e) = &self.engine {
                    let mut held = s.pinned.clone();
                    nodes.iter().for_each(|&u| held.insert(u));
                    e.set_pinned(held);
                }
                let at = |u: u32| (u, self.positions[u as usize]);
                Drag::Nodes {
                    before: nodes.into_iter().map(at).collect(),
                    grab: w,
                }
            }
            None => Drag::Pan,
        });
    }

    #[allow(clippy::too_many_arguments)]
    fn drag(
        &mut self,
        ui: &mut Ui,
        s: &mut SharedGraphState,
        rect: Rect,
        drag: Drag,
        p: Pos2,
        r: &egui::Response,
        mods: Modifiers,
    ) {
        let t = Tokens::of(ui);
        let done = r.drag_stopped();
        match &drag {
            Drag::Pan => {
                let d = r.drag_delta();
                if d != egui::Vec2::ZERO {
                    self.camera.pan([d.x, d.y]);
                    self.auto_fit = false;
                }
                ui.set_cursor_icon(CursorIcon::Grabbing);
            }
            Drag::Area(from) => {
                let area = Rect::from_two_pos(*from, p).intersect(rect);
                ui.painter().rect(
                    area,
                    2.0,
                    t.accent.gamma_multiply(0.12),
                    Stroke::new(1.0, t.accent),
                    StrokeKind::Inside,
                );
                if done {
                    self.refresh_grid();
                    let (lo, hi) = (self.world(rect, area.min), self.world(rect, area.max));
                    let mut hit: Vec<u32> = self
                        .grid
                        .in_rect(&self.positions, lo, hi)
                        .into_iter()
                        .flat_map(|u| self.members(s, u))
                        .collect();
                    if mods.command {
                        hit.extend(&s.selection);
                    }
                    hit.sort_unstable();
                    hit.dedup();
                    s.selection = hit;
                    s.selected_edge = None;
                    s.version += 1;
                }
            }
            Drag::Nodes { before, grab } => {
                self.auto_fit = false;
                let w = self.world(rect, p);
                let d = [w[0] - grab[0], w[1] - grab[1]];
                let to = |(u, at): &(u32, [f32; 2])| (*u, [at[0] + d[0], at[1] + d[1]]);
                let moved: Vec<_> = before.iter().map(to).collect();
                if self.on_map() {
                    self.preview_move(s, moved);
                } else if let Some(e) = &self.engine {
                    e.place(moved);
                }
                ui.set_cursor_icon(CursorIcon::Grabbing);
                ui.ctx().request_repaint();
            }
            Drag::Link(u) => {
                self.auto_fit = false;
                let w = self.world(rect, p);
                let target = self.node_at(w);
                let line = Stroke::new(2.0, t.accent);
                let from = self.screen(rect, *u);
                match target {
                    Some(v) if v == *u => {
                        let radius = self.node_px(v);
                        let big = radius * 0.9 + 6.0;
                        ui.painter().circle_stroke(from - vec2(0.0, big), big, line);
                    }
                    Some(v) => {
                        ui.painter()
                            .line_segment([from, self.screen(rect, v)], line);
                    }
                    None => {
                        ui.painter().line_segment([from, p], line);
                        ui.painter().circle(p, 6.0, t.canvas, line);
                    }
                }
                if done {
                    match target {
                        Some(v) => self.connect(s, *u, v),
                        None if rect.contains(p) => self.start_naming(s, w, Some(*u)),
                        None => {}
                    }
                }
            }
        }
        if done {
            self.release(s, drag);
        } else {
            self.editing.drag = Some(drag);
        }
    }

    /// Termina un arrastre. Mover nodos es un solo paso del historial.
    fn release(&mut self, s: &mut SharedGraphState, drag: Drag) {
        if let Drag::Nodes { before, .. } = drag {
            if self.on_map() {
                self.drop_moved(s);
                return;
            }
            if let Some(e) = &self.engine {
                e.set_pinned(s.pinned.clone());
            }
            if before.len() == 1 {
                s.record_move(before, "Mover nodo", "Move node");
            } else {
                s.record_move(before, "Mover nodos", "Move nodes");
            }
        }
    }

    fn connect(&mut self, s: &mut SharedGraphState, u: u32, v: u32) {
        let made = self.change(s, "Añadir arista", "Add edge", |e| e.add_edge(u, v, 1.0));
        if let Some((_, a)) = made {
            if let Some(&e) = a.created().1.first() {
                self.pick_edge(s, e);
            }
        }
    }

    /// Abre el campo para escribir el nombre de un nodo nuevo en ese punto.
    pub fn start_naming(&mut self, s: &mut SharedGraphState, at: [f32; 2], from: Option<u32>) {
        let Some(g) = &s.graph else { return };
        if let Some(n) = self.editing.naming.take() {
            self.finish_naming(s, n, false);
            // Lo escrito acaba de cambiar el grafo; `from` sigue siendo válido
            // porque añadir nodos no renumera los existentes.
            let Some(g) = &s.graph else { return };
            self.open_naming(g.clone(), at, from);
            return;
        }
        let g = g.clone();
        self.open_naming(g, at, from);
    }

    fn open_naming(&mut self, g: Graph, at: [f32; 2], from: Option<u32>) {
        let stem = self.t("Nodo", "Node");
        let text = (g.node_count() + 1..)
            .map(|i| format!("{stem} {i}"))
            .find(|id| g.ids.find(id).is_none())
            .unwrap_or_default();
        self.auto_fit = false;
        self.editing.naming = Some(Naming {
            at,
            text,
            from,
            error: false,
            opened: false,
        });
    }

    /// Crea el nodo escrito. Con `strict`, un nombre repetido se rechaza y el
    /// campo sigue abierto; si no, se numera.
    fn finish_naming(&mut self, s: &mut SharedGraphState, mut n: Naming, strict: bool) {
        let name = n.text.trim().to_owned();
        let taken = s
            .graph
            .as_ref()
            .is_some_and(|g| g.ids.find(&name).is_some());
        if strict && (taken || name.is_empty()) {
            n.error = true;
            n.opened = false;
            self.editing.naming = Some(n);
            return;
        }
        let (at, from) = (n.at, n.from);
        // En el mapa, el punto elegido son sus coordenadas.
        let place = self.on_map().then(|| (s.graph.clone(), s.geo_columns()));
        let made = self.change(s, "Añadir nodo", "Add node", |e| {
            let id = e.unique_id(&name);
            let u = e.add_node(&id, place.is_none().then_some(at))?;
            if let Some((Some(g), cols)) = &place {
                let spot = (u, map::coordinates(at), Precision::Manual);
                graphaxis_geo::resolve::write(e, g, cols, &[spot])?;
            }
            if let Some(f) = from {
                e.add_edge(f, u, 1.0)?;
            }
            Ok(u)
        });
        if let Some((u, _)) = made {
            s.selection = vec![u];
            s.selected_edge = None;
            s.version += 1;
        }
    }

    /// Campo de nombre flotante sobre el nodo que se está creando.
    pub fn naming_field(&mut self, ui: &mut Ui, s: &mut SharedGraphState, rect: Rect) {
        let Some(mut n) = self.editing.naming.take() else {
            return;
        };
        let t = Tokens::of(ui);
        let l = self.lang();
        let c = self.camera.to_screen(n.at);
        let c = rect.center() + vec2(c[0], c[1]);
        let line = Stroke::new(2.0, t.accent);
        if let Some(u) = n.from.filter(|&u| (u as usize) < self.positions.len()) {
            ui.painter().line_segment([self.screen(rect, u), c], line);
        }
        ui.painter().circle(c, 7.0, t.canvas, line);
        let field = Rect::from_center_size(c + vec2(0.0, 26.0), vec2(170.0, 26.0));
        let id = Id::unique("graphaxis-naming");
        let color = if n.error { t.alert_text() } else { t.text };
        let r = ui.put(
            field,
            TextEdit::singleline(&mut n.text)
                .id(id)
                .text_color(color)
                .align(egui::Align2::CENTER_CENTER)
                .hint_text(l.t("Nombre del nodo", "Node name")),
        );
        if n.error {
            ui.painter().rect_stroke(
                field,
                theme::RADIUS,
                Stroke::new(1.0, t.alert_text()),
                StrokeKind::Outside,
            );
            let text = if n.text.trim().is_empty() {
                l.t("Escribe un nombre", "Type a name")
            } else {
                l.t(
                    "Ese identificador ya existe",
                    "That identifier already exists",
                )
            };
            let g = ui.painter().layout_no_wrap(
                text.into(),
                egui::FontId::proportional(11.5),
                t.alert_text(),
            );
            let at = pos2(c.x - g.size().x / 2.0, field.bottom() + 5.0);
            let area = Rect::from_min_size(at, g.size()).expand(3.0);
            ui.painter().rect_filled(area, 3.0, t.panel);
            ui.painter().galley(at, g, t.alert_text());
        }
        if r.changed() {
            n.error = false;
        }
        if !n.opened {
            n.opened = true;
            r.request_focus();
            select_all(ui, id, &n.text);
            self.editing.naming = Some(n);
            return;
        }
        if r.lost_focus() {
            let (esc, enter) =
                ui.input(|i| (i.key_pressed(Key::Escape), i.key_pressed(Key::Enter)));
            if !esc {
                self.finish_naming(s, n, enter);
            }
            return;
        }
        self.editing.naming = Some(n);
    }

    fn canvas_menu(&mut self, ui: &mut Ui, s: &mut SharedGraphState, spot: Spot) {
        let l = self.lang();
        ui.set_width(262.0);
        ui.spacing_mut().item_spacing.y = 1.0;
        let mut run = None;
        let mut item = |ui: &mut Ui, icon, text: &str, key: &str, cmd: Cmd| {
            if menu_item(ui, icon, text, key, false) {
                run = Some(cmd);
            }
        };
        let many = s.selection.len() > 1;
        match spot {
            Spot::Node(u)
                if s.graph
                    .as_ref()
                    .is_some_and(|g| (u as usize) < g.node_count()) =>
            {
                item(ui, Icon::Edit, l.t("Editar", "Edit"), "", Cmd::Edit);
                item(
                    ui,
                    Icon::Copy,
                    l.t("Duplicar", "Duplicate"),
                    "Ctrl+D",
                    Cmd::Duplicate,
                );
                item(
                    ui,
                    Icon::Edge,
                    l.t("Conectar con…", "Connect to…"),
                    "",
                    Cmd::Connect(u),
                );
                if many {
                    let others = s.selection.iter().copied().filter(|&v| v != u).collect();
                    let text = l.t("Fusionar la selección aquí", "Merge selection here");
                    item(ui, Icon::Merge, text, "", Cmd::Merge(u, others));
                } else {
                    let text = l.t("Fusionar con…", "Merge into…");
                    item(ui, Icon::Merge, text, "", Cmd::MergeWith(u));
                }
                if let &[a, b] = s.selection.as_slice() {
                    let text = l.t("Comparar y fusionar…", "Compare and merge…");
                    item(ui, Icon::Compare, text, "", Cmd::CompareNodes(a, b));
                }
                let text = l.t("Nodos parecidos a este", "Nodes similar to this");
                item(ui, Icon::Search, text, "", Cmd::Similar(u));
                let text = if s.selection.iter().all(|&u| s.pinned.get(u)) {
                    l.t("Soltar posición", "Unpin position")
                } else {
                    l.t("Fijar posición", "Pin position")
                };
                item(ui, Icon::Pin, text, "", Cmd::TogglePin);
                ui.separator();
                for (d, text) in [
                    (
                        1,
                        l.t(
                            "Aislar vecinos directos (r = 1)",
                            "Isolate direct neighbours (r = 1)",
                        ),
                    ),
                    (
                        2,
                        l.t(
                            "Aislar red a 2 saltos (r = 2)",
                            "Isolate 2-hop network (r = 2)",
                        ),
                    ),
                ] {
                    item(ui, Icon::Node, text, "", Cmd::Ego(d));
                }
                item(
                    ui,
                    Icon::Target,
                    l.t("Usar como origen", "Use as source"),
                    "",
                    Cmd::SetSource,
                );
                item(
                    ui,
                    Icon::Target,
                    l.t("Usar como destino", "Use as target"),
                    "",
                    Cmd::SetTarget,
                );
                let text = l.t(
                    "Crear proyecto con la selección",
                    "New project from selection",
                );
                item(ui, Icon::New, text, "", Cmd::Extract);
                ui.separator();
                let dropped = s.selection.iter().all(|&u| s.masks.dropped_nodes.get(u));
                let text = if dropped {
                    l.t("Restaurar caída simulada", "Restore simulated removal")
                } else {
                    l.t("Simular caída (temporal)", "Simulate removal (temporary)")
                };
                item(ui, Icon::Power, text, "", Cmd::Simulate);
            }
            Spot::Edge(e)
                if s.graph
                    .as_ref()
                    .is_some_and(|g| (e as usize) < g.edge_count()) =>
            {
                item(ui, Icon::Edit, l.t("Editar", "Edit"), "", Cmd::Edit);
                item(
                    ui,
                    Icon::Copy,
                    l.t("Duplicar", "Duplicate"),
                    "Ctrl+D",
                    Cmd::Duplicate,
                );
                item(
                    ui,
                    Icon::Swap,
                    l.t("Invertir sentido", "Reverse direction"),
                    "",
                    Cmd::Reverse,
                );
                ui.separator();
                let text = if s.masks.dropped_edges.get(e) {
                    l.t("Restaurar caída simulada", "Restore simulated removal")
                } else {
                    l.t("Simular caída (temporal)", "Simulate removal (temporary)")
                };
                item(ui, Icon::Power, text, "", Cmd::DropEdge(e));
            }
            spot => {
                let at = match spot {
                    Spot::Empty(w) => w,
                    _ => self.camera.center,
                };
                if self.on_map() && matches!(spot, Spot::Empty(_)) {
                    let text = l.t("Simular caída en un radio…", "Simulate losing a radius…");
                    item(ui, Icon::Power, text, "", Cmd::ZoneAt(map::coordinates(at)));
                }
                item(
                    ui,
                    Icon::Node,
                    l.t("Crear nodo aquí", "Create node here"),
                    "",
                    Cmd::NodeAt(at),
                );
                item(
                    ui,
                    Icon::Copy,
                    l.t("Pegar", "Paste"),
                    "Ctrl+V",
                    Cmd::Paste(at),
                );
                item(
                    ui,
                    Icon::Generate,
                    l.t("Generar un grafo…", "Generate a graph…"),
                    "",
                    Cmd::Generate,
                );
                ui.separator();
                let text = l.t("Seleccionar todo", "Select all");
                item(ui, Icon::Cursor, text, "Ctrl+A", Cmd::SelectAll);
                item(
                    ui,
                    Icon::Fit,
                    l.t("Encuadrar todo", "Fit to screen"),
                    "F",
                    Cmd::Fit,
                );
                if s.isolated.is_some() {
                    let text = l.t("Mostrar todo el grafo", "Show whole graph");
                    item(ui, Icon::Node, text, "", Cmd::ShowAll);
                }
            }
        }
        if !matches!(spot, Spot::Empty(_)) {
            let text = l.t("Borrar datos", "Delete data");
            if menu_item(ui, Icon::Trash, text, l.t("Supr", "Del"), true) {
                run = Some(Cmd::Delete);
            }
        }
        if let Some(c) = run {
            self.exec(s, c);
            ui.close();
        }
    }

    /// Barra de edición, centrada en la parte superior del lienzo.
    pub fn toolbar(&mut self, ui: &mut Ui, s: &mut SharedGraphState, rect: Rect) {
        let l = self.lang();
        // En lienzos estrechos se queda lo imprescindible; el resto está en Ctrl+K.
        let wide = rect.width() > 320.0;
        let w: f32 = if wide { 288.0 } else { 222.0 };
        let area = Rect::from_center_size(
            pos2(rect.center().x, rect.top() + 28.0),
            vec2(w.min(rect.width() - 8.0), 36.0),
        );
        Self::floating(ui, area, "toolbar", |ui| {
            for (tool, icon, hint) in [
                (
                    Tool::Select,
                    Icon::Cursor,
                    l.t("Seleccionar y mover (V)", "Select and move (V)"),
                ),
                (
                    Tool::Node,
                    Icon::AddNode,
                    l.t("Añadir nodo (N)", "Add node (N)"),
                ),
                (
                    Tool::Edge,
                    Icon::Edge,
                    l.t("Añadir arista (E)", "Add edge (E)"),
                ),
            ] {
                let on = self.editing.tool == tool;
                if Btn::icon(icon).active(on).hint(hint).show(ui).clicked() {
                    self.exec(s, Cmd::Tool(tool));
                }
            }
            let any = !s.selection.is_empty() || s.selected_edge.is_some();
            let del = ui.add_enabled_ui(any, |ui| {
                Btn::icon(Icon::Trash)
                    .hint(l.t(
                        "Borrar datos de la selección (Supr)",
                        "Delete the selected data (Del)",
                    ))
                    .show(ui)
            });
            if del.inner.clicked() {
                self.exec(s, Cmd::Delete);
            }
            ui.separator();
            if wide {
                let hint = l.t("Entrada rápida por texto (T)", "Quick text entry (T)");
                if Btn::icon(Icon::Text).hint(hint).show(ui).clicked() {
                    self.exec(s, Cmd::Quick);
                }
                let hint = l.t("Generar un grafo", "Generate a graph");
                if Btn::icon(Icon::Generate).hint(hint).show(ui).clicked() {
                    self.exec(s, Cmd::Generate);
                }
                ui.separator();
            }
            self.history_buttons(ui, s);
        });
        if let Some(aim) = &self.editing.aim {
            let text = match aim {
                Aim::Connect(_) => l.t(
                    "Haz clic en el nodo de destino · Esc cancela",
                    "Click the target node · Esc cancels",
                ),
                Aim::Merge(_) => l.t(
                    "Haz clic en el nodo que se conserva · Esc cancela",
                    "Click the node to keep · Esc cancels",
                ),
            };
            let t = Tokens::of(ui);
            let g =
                ui.painter()
                    .layout_no_wrap(text.into(), egui::FontId::proportional(12.0), t.text);
            let area = Rect::from_center_size(
                pos2(rect.center().x, area.bottom() + 20.0),
                g.size() + vec2(24.0, 12.0),
            );
            ui.painter().rect(
                area,
                theme::RADIUS,
                t.panel,
                Stroke::new(1.0, t.accent),
                StrokeKind::Inside,
            );
            ui.painter()
                .galley(area.center() - g.size() / 2.0, g, t.text);
        }
    }

    /// Deshacer, rehacer y lista de los últimos pasos.
    fn history_buttons(&mut self, ui: &mut Ui, s: &mut SharedGraphState) {
        let l = self.lang();
        let undo = s.history.undo_labels().next().map(|m| m.get(l).to_owned());
        let redo = s.history.redo_labels().next().map(|m| m.get(l).to_owned());
        for (icon, name, key, step, cmd) in [
            (
                Icon::Undo,
                l.t("Deshacer", "Undo"),
                "Ctrl+Z",
                undo,
                Cmd::Undo(1),
            ),
            (
                Icon::Redo,
                l.t("Rehacer", "Redo"),
                "Ctrl+Y",
                redo,
                Cmd::Redo(1),
            ),
        ] {
            let hint = match &step {
                Some(x) => format!("{name}: {x} ({key})"),
                None => format!("{name} ({key})"),
            };
            let r = ui.add_enabled_ui(step.is_some(), |ui| Btn::icon(icon).hint(&hint).show(ui));
            if r.inner.clicked() {
                self.exec(s, cmd);
            }
        }
        let b = Btn::icon(Icon::History)
            .hint(l.t("Historial", "History"))
            .show(ui);
        egui::Popup::menu(&b).show(|ui| {
            ui.set_width(240.0);
            ui.spacing_mut().item_spacing.y = 1.0;
            let t = Tokens::of(ui);
            const SHOWN: usize = 12;
            let redo: Vec<String> = s
                .history
                .redo_labels()
                .take(4)
                .map(|m| m.get(l).to_owned())
                .collect();
            let undo: Vec<String> = s
                .history
                .undo_labels()
                .take(SHOWN)
                .map(|m| m.get(l).to_owned())
                .collect();
            if undo.is_empty() && redo.is_empty() {
                ui.label(RichText::new(l.t("Sin pasos todavía", "No steps yet")).color(t.muted));
                return;
            }
            let mut run = None;
            // Lo deshecho queda por encima del estado actual, como en una línea de tiempo.
            for (i, x) in redo.iter().enumerate().rev() {
                if menu_item(ui, Icon::Redo, x, "", false) {
                    run = Some(Cmd::Redo(i + 1));
                }
            }
            ui.horizontal(|ui| {
                ui.add_space(8.0);
                ui.label(
                    RichText::new(l.t("Estado actual", "Current state"))
                        .font(theme::strong(11.0))
                        .color(t.accent_text),
                );
            });
            for (i, x) in undo.iter().enumerate() {
                if menu_item(ui, Icon::Undo, x, "", false) {
                    run = Some(Cmd::Undo(i + 1));
                }
            }
            if let Some(c) = run {
                self.exec(s, c);
                ui.close();
            }
        });
    }

    /// Indicación para un proyecto sin nodos.
    pub fn empty_hint(&mut self, ui: &mut Ui, s: &mut SharedGraphState, rect: Rect) {
        if self.editing.naming.is_some() || s.graph.as_ref().is_none_or(|g| g.node_count() > 0) {
            return;
        }
        let l = self.lang();
        let t = Tokens::of(ui);
        let p = ui.painter();
        let c = rect.center();
        p.circle_stroke(c - vec2(0.0, 46.0), 13.0, Stroke::new(1.5, t.muted));
        p.text(
            c - vec2(0.0, 14.0),
            egui::Align2::CENTER_CENTER,
            l.t(
                "Doble clic para crear el primer nodo",
                "Double-click to create the first node",
            ),
            theme::strong(15.0),
            t.text,
        );
        p.text(
            c + vec2(0.0, 9.0),
            egui::Align2::CENTER_CENTER,
            l.t(
                "Con la herramienta de arista (E), arrastra de un nodo a otro",
                "With the edge tool (E), drag from one node to another",
            ),
            egui::FontId::proportional(12.5),
            t.text2,
        );
        let text = l.t("O escribe las relaciones", "Or type the relations");
        let row = Rect::from_center_size(c + vec2(0.0, 42.0), vec2(190.0, 28.0));
        let mut child = ui.new_child(
            egui::UiBuilder::new()
                .max_rect(row)
                .layout(egui::Layout::top_down(egui::Align::Center)),
        );
        if Btn::new(text)
            .with(Icon::Text)
            .kind(Kind::Normal)
            .full()
            .show(&mut child)
            .clicked()
        {
            self.exec(s, Cmd::Quick);
        }
    }

    // --- Órdenes de edición ----------------------------------------------------

    /// Aplica un lote y pone al día layout y escena en el mismo fotograma.
    pub fn change<T>(
        &mut self,
        s: &mut SharedGraphState,
        es: &str,
        en: &str,
        f: impl FnOnce(&mut Edit) -> graphaxis_core::Result<T>,
    ) -> Option<(T, graphaxis_mcp::Applied)> {
        match s.apply_edit(es, en, f) {
            Ok(x) => {
                self.refresh(s);
                Some(x)
            }
            Err(e) => {
                self.error(e.text(self.lang()));
                None
            }
        }
    }

    pub fn delete_selection(&mut self, s: &mut SharedGraphState) {
        let l = self.lang();
        let (nodes, edge) = (s.selection.clone(), s.selected_edge);
        if nodes.is_empty() && edge.is_none() {
            self.error(l.t("Selecciona algo primero", "Select something first"));
            return;
        }
        let made = self.change(s, "Borrar datos", "Delete data", |e| {
            nodes.iter().try_for_each(|&u| e.remove_node(u))?;
            edge.map_or(Ok(()), |x| e.remove_edge(x))
        });
        if let Some((_, a)) = made {
            let gone = |m: &graphaxis_core::edit::Remap| {
                m.forward().iter().filter(|&&x| x == u32::MAX).count()
            };
            self.notify_undo(format!(
                "{}: {}",
                l.t("Borrado", "Deleted"),
                names::both(gone(&a.nodes), gone(&a.edges), l)
            ));
        }
    }

    pub fn duplicate_selection(&mut self, s: &mut SharedGraphState) {
        let Some(g) = s.graph.clone() else { return };
        if let Some(x) = s.selected_edge {
            let i = x as usize;
            let made = self.change(s, "Duplicar arista", "Duplicate edge", |e| {
                let r = e.add_edge(
                    g.topo.edge_sources[i],
                    g.topo.edge_targets[i],
                    g.topo.edge_weights[i].into(),
                )?;
                for (c, _) in e.attributes(graphaxis_core::On::Edges) {
                    let v = e.value(graphaxis_core::On::Edges, x, &c);
                    e.set(graphaxis_core::On::Edges, r, &c, &v)?;
                }
                Ok(())
            });
            if let Some(&e) = made.and_then(|m| m.1.created().1.first().copied()).as_ref() {
                self.pick_edge(s, e);
            }
            return;
        }
        if s.selection.is_empty() {
            self.error(self.t("Selecciona algo primero", "Select something first"));
            return;
        }
        let clip = graphaxis_core::clip::Clip::capture(&g, &s.selection, &s.positions());
        self.paste_clip(s, &clip, None, ("Duplicar", "Duplicate"));
    }

    /// Pega una copia centrada en `at`, o junto al original si no se indica.
    pub fn paste_clip(
        &mut self,
        s: &mut SharedGraphState,
        clip: &graphaxis_core::clip::Clip,
        at: Option<[f32; 2]>,
        (es, en): (&str, &str),
    ) {
        let step = 36.0 / self.camera.zoom.clamp(0.2, 4.0);
        // En el mapa, las copias conservan sus coordenadas.
        let offset = at.filter(|_| !self.on_map()).map_or([step, step], |p| {
            let c = clip.center();
            [p[0] - c[0], p[1] - c[1]]
        });
        self.auto_fit = false;
        if let Some((nodes, _)) = self.change(s, es, en, |e| clip.paste(e, offset)) {
            s.selection = nodes;
            s.selected_edge = None;
            s.version += 1;
        }
    }

    pub fn copy_selection(&mut self, s: &SharedGraphState) {
        let l = self.lang();
        if let (Some(g), false) = (&s.graph, s.selection.is_empty()) {
            let clip = graphaxis_core::clip::Clip::capture(g, &s.selection, &s.positions());
            self.ctx.copy_text(clip.to_text());
            let n = clip.len();
            self.notify(format!(
                "{}: {}",
                l.t("Copiado", "Copied"),
                names::nodes(n, l)
            ));
        }
    }

    pub fn merge(&mut self, s: &mut SharedGraphState, into: u32, others: &[u32]) {
        let made = self.change(s, "Fusionar nodos", "Merge nodes", |e| {
            e.merge_nodes(into, others)
        });
        if let Some((_, a)) = made {
            let u = a.nodes.forward()[into as usize];
            self.select(s, Some(u), false);
        }
    }

    pub fn toggle_pin(&mut self, s: &mut SharedGraphState) {
        if s.selection.is_empty() {
            self.error(self.t("Selecciona un nodo primero", "Select a node first"));
            return;
        }
        let all = s.selection.iter().all(|&u| s.pinned.get(u));
        if all {
            s.checkpoint("Soltar nodos", "Unpin nodes");
        } else {
            s.checkpoint("Fijar nodos", "Pin nodes");
        }
        let n = s.selection.clone();
        s.set_pinned(&n, !all);
    }

    pub fn toggle_edge_drop(&mut self, s: &mut SharedGraphState, e: u32) {
        s.checkpoint("Simular caída de arista", "Simulate edge removal");
        let mut set: BitSet = s.masks.dropped_edges.clone();
        set.set(e, !set.get(e));
        let n: Vec<u32> = s.masks.dropped_nodes.iter().collect();
        s.set_dropped(&n, &set.iter().collect::<Vec<_>>());
        self.settings.inspector_open = true;
    }

    /// Punto libre a la derecha del dibujo, para añadir figuras sin pisarlo.
    pub fn free_spot(&self, radius: f32) -> [f32; 2] {
        let own = self.engine.as_ref().filter(|_| self.on_map());
        let graph = own.map(|e| e.frames.snapshot());
        let all = graph.as_deref().unwrap_or(&self.positions);
        match graphaxis_render::camera::bounds(all.iter().copied()) {
            Some((lo, hi)) => [hi[0] + radius + 80.0, (lo[1] + hi[1]) / 2.0],
            None => [0.0, 0.0],
        }
    }
}

/// Selecciona todo el texto de un campo recién abierto.
pub fn select_all(ui: &Ui, id: Id, text: &str) {
    let mut st = egui::text_edit::TextEditState::load(ui.ctx(), id).unwrap_or_default();
    let range = egui::text::CCursorRange::two(
        egui::text::CCursor::default(),
        egui::text::CCursor::new(text.chars().count()),
    );
    st.cursor.set_char_range(Some(range));
    st.store(ui.ctx(), id);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cancelling_goes_step_by_step() {
        let mut e = Editing {
            tool: Tool::Edge,
            aim: Some(Aim::Connect(3)),
            ..Default::default()
        };
        assert!(e.cancel() && e.tool == Tool::Edge && e.aim.is_none());
        assert!(e.cancel() && e.tool == Tool::Select);
        assert!(!e.cancel());
    }
}
