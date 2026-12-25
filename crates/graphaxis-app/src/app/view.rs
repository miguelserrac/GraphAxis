//! Selección, cámara, aislamiento y disposición.

use super::*;

impl App {
    pub fn select(&mut self, s: &mut SharedGraphState, u: Option<u32>, add: bool) {
        s.selected_edge = None;
        match u {
            Some(u) if add => {
                if let Some(i) = s.selection.iter().position(|&x| x == u) {
                    s.selection.remove(i);
                } else {
                    s.selection.push(u);
                }
            }
            Some(u) => s.selection = vec![u],
            None if !add => s.selection.clear(),
            None => {}
        }
        // Elegir un nodo ajeno al subgrafo resaltado cierra el resaltado.
        if u.is_some_and(|u| !s.focus.is_empty() && !s.focus.nodes.contains(&u)) {
            s.focus = Default::default();
        }
        // Seleccionar no modifica el proyecto.
        s.version += 1;
        self.table.reveal = u;
    }

    pub fn fly(&mut self, s: &SharedGraphState, nodes: &[u32]) {
        self.auto_fit = false;
        let p = nodes.iter().filter_map(|&u| self.place_of(u));
        if let Some(b) = camera::bounds(p) {
            let same = b.0 == b.1;
            let max = match (self.on_map(), nodes.len() == 1) {
                (true, true) => 8.0,
                // Lo justo para que se desplieguen los que coinciden.
                (true, _) if same => 24.0,
                (true, _) => 400.0,
                (_, true) => 2.4,
                _ => 4.0,
            };
            self.frame_bounds(s, b, 0.86, max);
        }
    }

    pub fn fit(&mut self, s: &SharedGraphState) {
        if self.on_map() {
            let n = s.graph.as_ref().map_or(0, Graph::node_count) as u32;
            let b = self.map_bounds((0..n).filter(|&u| s.masks.is_node_visible(u)));
            self.frame_bounds(s, b, 0.92, 8.0);
            return;
        }
        let p = self
            .positions
            .iter()
            .enumerate()
            .filter(|(u, _)| s.masks.is_node_visible(*u as u32))
            .map(|(_, p)| *p);
        // Unos pocos nodos no deben llenar la pantalla.
        let max = if self.positions.len() < 8 { 2.0 } else { 4.0 };
        if let Some(b) = camera::bounds(p) {
            self.frame_bounds(s, b, 1.0, max);
        }
    }

    /// Maximiza la ventana si no cabe entera con su marco y la barra de tareas.
    /// Devuelve `false` mientras el sistema no informe del tamaño de la pantalla.
    pub(super) fn place_window(&self) -> bool {
        let (screen, inner) = self
            .ctx
            .input(|i| (i.viewport().monitor_size, i.viewport().inner_rect));
        let (Some(screen), Some(inner)) = (screen, inner) else {
            return false;
        };
        if inner.width() > screen.x || inner.height() + 80.0 > screen.y {
            self.ctx.send_viewport_cmd(ViewportCommand::Maximized(true));
        }
        true
    }

    /// Encuadra un rectángulo dejando libre la franja de los controles flotantes.
    pub(super) fn frame_bounds(
        &mut self,
        s: &SharedGraphState,
        (a, b): ([f32; 2], [f32; 2]),
        fill: f32,
        max: f32,
    ) {
        let bottom = if s.timeline.is_some() { 108.0 } else { 52.0 };
        let top = 44.0;
        let height = (self.canvas[1] - bottom - top).max(80.0);
        self.camera
            .frame(a, b, [self.canvas[0] * fill, height * fill], max);
        let (mut c, z) = self.camera.target();
        c[1] += (bottom - top) * 0.5 / z;
        self.camera.fly_to(c, z);
    }

    /// Resalta un subgrafo, atenúa el resto y lleva la cámara hasta él.
    pub fn focus(&mut self, s: &mut SharedGraphState, mut nodes: Vec<u32>, edges: Vec<u32>) {
        if let Some(g) = &s.graph {
            for &e in &edges {
                nodes.push(g.topo.edge_sources[e as usize]);
                nodes.push(g.topo.edge_targets[e as usize]);
            }
        }
        nodes.sort_unstable();
        nodes.dedup();
        s.checkpoint("Resaltar subgrafo", "Highlight subgraph");
        s.selection.clear();
        s.selected_edge = None;
        s.focus.nodes.clone_from(&nodes);
        s.focus.edges = edges;
        s.version += 1;
        self.fly(s, &nodes);
    }

    pub fn show_finding(&mut self, s: &mut SharedGraphState, i: usize) {
        if let Some(f) = s.findings.get(i).cloned() {
            self.forms.review.open = Some(f.clone());
            self.focus(s, f.nodes, f.edges);
        }
    }

    pub fn show_path(&mut self, s: &mut SharedGraphState, i: usize) {
        if let Some(p) = self.paths.get(i).cloned() {
            self.focus(s, p.nodes, p.edges);
        }
    }

    pub fn isolate(&mut self, s: &mut SharedGraphState, nodes: Option<Vec<u32>>) {
        s.checkpoint("Aislar nodos", "Isolate nodes");
        s.set_isolated(nodes.clone().map(Arc::new));
        match nodes {
            Some(n) => self.fly(s, &n),
            None => self.fit(s),
        }
    }

    pub(super) fn ego(&mut self, s: &mut SharedGraphState, depth: u32) {
        let Some(&u) = s.selection.first() else {
            self.error(self.t("Selecciona un nodo primero", "Select a node first"));
            return;
        };
        let Some(g) = &s.graph else { return };
        let mut m = s.masks.clone();
        m.isolated_nodes.fill();
        let e = ego_network(&m.view(&g.topo), u, depth, Direction::Both, usize::MAX);
        self.isolate(s, Some(e.nodes));
    }

    /// Añade o quita nodos de la simulación de caídas.
    pub fn toggle_drop(&mut self, s: &mut SharedGraphState, nodes: &[u32]) {
        if nodes.is_empty() {
            self.error(self.t("Selecciona al menos un nodo", "Select at least one node"));
            return;
        }
        s.checkpoint("Simular caída", "Simulate removal");
        let mut set = s.masks.dropped_nodes.clone();
        let all = nodes.iter().all(|&u| set.get(u));
        for &u in nodes {
            set.set(u, !all);
        }
        let (n, e): (Vec<u32>, Vec<u32>) =
            (set.iter().collect(), s.masks.dropped_edges.iter().collect());
        s.set_dropped(&n, &e);
        self.settings.inspector_open = true;
    }

    pub fn apply_layout(&mut self, s: &mut SharedGraphState, kind: LayoutKind) {
        s.layout = kind;
        s.dirty = true;
        if s.map_mode {
            // Una disposición solo tiene sentido sobre el grafo.
            s.map_mode = false;
            self.sync_map(s);
        }
        let (Some(g), Some(engine)) = (&s.graph, &self.engine) else {
            return;
        };
        self.auto_fit = true;
        if kind.is_physics() {
            s.force.kind = if kind == LayoutKind::ForceAtlas2 {
                ForceKind::ForceAtlas2
            } else {
                ForceKind::FruchtermanReingold
            };
            engine.set_params(s.force);
            engine.set_running(true);
            return;
        }
        engine.set_running(false);
        let (g, masks, prev) = (g.clone(), s.masks.clone(), engine.frames.snapshot());
        let labels = s.community_labels();
        let center = s.selection.first().copied();
        let ring = self.forms.radial_metric.clone();
        let rev = s.graph_revision;
        self.spawn("layout", move || {
            // El layout abarca lo filtrado, con independencia de aislamientos y caídas.
            let v = graphaxis_core::GraphView::new(&g.topo, masks.filter_nodes, masks.filter_edges);
            let pos = match (kind, center) {
                (LayoutKind::Circular, _) => {
                    structural::circular_by_community(&v, labels.as_deref(), &prev)
                }
                (LayoutKind::Radial, Some(u)) => structural::radial_bfs(&v, u, &prev),
                (LayoutKind::Radial, None) => {
                    let x: Vec<f64> = match g.nodes.data(&ring) {
                        Some(c) => (0..v.n() as u32)
                            .map(|u| c.num(u).unwrap_or(f64::NAN))
                            .collect(),
                        None => (0..v.n() as u32)
                            .map(|u| f64::from(g.topo.degree(u)))
                            .collect(),
                    };
                    structural::radial_metric(&v, &x, &prev)
                }
                _ => structural::hierarchical(&v, &prev),
            };
            Some(Event::LayoutReady(rev, pos))
        });
    }

    /// Vuelve a repartir los nodos con la semilla activa.
    pub fn reseed(&mut self, s: &mut SharedGraphState) {
        let Some(engine) = &self.engine else { return };
        s.dirty = true;
        if s.layout.is_physics() {
            engine.move_to(
                initial_positions(engine.frames.len(), s.seed),
                Duration::from_millis(1),
            );
            engine.set_running(true);
            self.auto_fit = true;
        }
    }
}
