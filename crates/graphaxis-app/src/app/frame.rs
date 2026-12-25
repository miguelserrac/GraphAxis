//! Lo que se pone al día en cada fotograma.

use super::*;

impl App {
    pub(super) fn tick(&mut self, s: &mut SharedGraphState) {
        let ctx = self.ctx.clone();
        let dt = ctx.input(|i| i.unstable_dt);
        if dt < 0.25 {
            self.frame_ms += (dt * 1000.0 - self.frame_ms) * 0.08;
        }
        if !ctx.input(|i| i.pointer.any_down()) {
            self.gesture = false;
        }
        while let Ok(c) = self.commands.try_recv() {
            match c {
                VisualCommand::GraphReplaced | VisualCommand::Refresh => {}
                VisualCommand::FlyTo(n) => {
                    self.sync_graph(s);
                    self.fly(s, &n);
                }
                VisualCommand::FitAll => {
                    self.sync_graph(s);
                    self.auto_fit = true;
                    self.fit(s);
                }
                VisualCommand::Camera(center, zoom) => {
                    self.refresh(s);
                    self.camera.fly_to(center, zoom);
                    self.auto_fit = false;
                }
                VisualCommand::ApplyLayout => {
                    self.sync_graph(s);
                    let k = s.layout;
                    self.apply_layout(s, k);
                }
                VisualCommand::Notice(t, undo) => {
                    self.push_notice(t, true, false);
                    if let Some(n) = self.notices.last_mut() {
                        n.undo = undo;
                    }
                }
                VisualCommand::Saved(p) => self.settings.remember(&p),
                VisualCommand::Export(kind, path, reply) => {
                    self.refresh(s);
                    let f = Format::from_extension(&kind);
                    // Sin formato conocido se suelta `reply` y el cliente se entera.
                    if let Some(write) = f.and_then(|f| self.writer(s, f, path)) {
                        self.spawn("export", move || {
                            // Si el cliente ya no espera, no hay a quién contestar.
                            let _ = reply.send(write().map_err(|e| e.text(Lang::En)));
                            None
                        });
                    }
                }
            }
        }
        while let Ok(e) = self.events.try_recv() {
            self.on_event(s, e);
        }
        self.sync_graph(s);
        self.shortcuts(s);
        let dropped = ctx.input(|i| i.raw.dropped_files.first().map(|f| f.path().to_owned()));
        if let Some(p) = dropped {
            self.exec(s, Cmd::OpenPath(p));
        }

        if let Some(t) = &mut s.timeline {
            if t.advance(f64::from(dt.min(0.1))) {
                ctx.request_repaint();
                s.apply_timeline();
            }
        }
        self.next_recalc(s);
        self.autosave(s);
        self.sync_map(s);
        self.read_positions();
        self.sync_derived(s);
        if self.auto_fit && self.position_moving() {
            self.fit(s);
        }
        if self.camera.animate(dt) {
            ctx.request_repaint();
        }
        if self.on_map() {
            // Un cambio de zoom puede agrupar o desplegar nodos.
            self.sync_derived(s);
        }
        self.notices.retain(|n| n.at.elapsed() < NOTICE);
        if !self.running.is_empty() || !self.notices.is_empty() {
            ctx.request_repaint_after(Duration::from_millis(120));
        }
        if self.memory.0.elapsed() > Duration::from_secs(1) || self.memory.1 == 0 {
            let used = memory_stats::memory_stats().map_or(0, |m| m.physical_mem);
            self.memory = (Instant::now(), used);
        }
        if self.settings != self.saved_settings {
            if let Err(e) = self.settings.save() {
                let t = format!(
                    "{}: {e}",
                    self.t(
                        "No se pudieron guardar los ajustes",
                        "Could not save settings"
                    )
                );
                self.error(t);
            }
            self.saved_settings = self.settings.clone();
        }
        if !self.placed {
            self.placed = self.place_window();
        }
        let title = self.title(s);
        if self.window_title != title {
            ctx.send_viewport_cmd(ViewportCommand::Title(title.clone()));
            self.window_title = title;
        }
        if ctx.input(|i| i.viewport().close_requested()) && s.dirty && !self.quitting {
            ctx.send_viewport_cmd(ViewportCommand::CancelClose);
            self.dialog = Some(Dialog::Unsaved(Pending::Quit, false));
        }
    }

    pub fn title(&self, s: &SharedGraphState) -> String {
        if s.graph.is_none() {
            return "GraphAxis".into();
        }
        format!("{}{} — GraphAxis", s.name, if s.dirty { "*" } else { "" })
    }

    /// Pone al día layout, posiciones y escena tras cambiar los datos a mitad
    /// de un fotograma.
    pub fn refresh(&mut self, s: &mut SharedGraphState) {
        self.sync_graph(s);
        self.sync_map(s);
        self.sync_derived(s);
    }

    pub(super) fn sync_graph(&mut self, s: &mut SharedGraphState) {
        if s.load_revision != self.load_revision {
            self.attach(s);
        } else if s.graph_revision != self.revision {
            self.resync(s);
        }
        if !s.moves.is_empty() {
            let moves = std::mem::take(&mut s.moves);
            if let Some(e) = &self.engine {
                e.place(moves);
            }
        }
    }

    /// Traslada una edición al layout y a las cachés sin mover nada de sitio.
    pub(super) fn resync(&mut self, s: &mut SharedGraphState) {
        self.revision = s.graph_revision;
        for r in &self.running {
            r.task.cancel();
        }
        self.paths.clear();
        self.hover = None;
        self.mapped = None;
        self.editing.forget();
        self.forms.links.forget();
        self.options.clear();
        self.community_ptr = 0;
        self.impact_key = Default::default();
        let Some(g) = &s.graph else { return };
        if let Some(p) = s.pending.take() {
            self.bends = scene::bends(g);
            self.active = Default::default();
            // Fuerza el reenvío de los radios al motor nuevo.
            self.radii = Arc::default();
            if let Some(e) = &mut self.engine {
                e.set_topology(g.topo.clone(), &p, s.force, s.pinned.clone());
                s.frames = Some(e.frames.clone());
            }
            if !self.on_map() {
                self.positions = p;
                self.position_version += 1;
            }
            self.seen_frame = usize::MAX;
        }
    }

    pub fn position_moving(&self) -> bool {
        !self.on_map()
            && self
                .engine
                .as_ref()
                .is_some_and(|e| e.status.running() || e.status.animating())
    }

    pub(super) fn read_positions(&mut self) {
        let Some(e) = &self.engine else { return };
        let g = e.frames.generation();
        // En el mapa, el motor guarda las posiciones del grafo hasta volver.
        if g == self.seen_frame || self.on_map() {
            return;
        }
        // Reutiliza el buffer anterior cuando el renderer ya lo ha soltado.
        match Arc::get_mut(&mut self.spare) {
            Some(v) => e.frames.read_into(v),
            None => self.spare = Arc::new(e.frames.snapshot()),
        }
        std::mem::swap(&mut self.positions, &mut self.spare);
        self.position_version += 1;
        self.seen_frame = g;
        // El último fotograma de una animación también debe quedar encuadrado.
        if self.auto_fit {
            self.ctx.request_repaint();
        }
    }

    /// Propaga a layout, simulación y escena los cambios del estado.
    pub(super) fn sync_derived(&mut self, s: &mut SharedGraphState) {
        let key = (
            Some(s.version),
            self.settings.dark,
            self.accent(),
            self.map_key(),
        );
        if self.scene_key == key {
            return;
        }
        self.scene_key = key;
        let Some(g) = s.graph.clone() else {
            self.scene = Arc::default();
            return;
        };
        if let Some(e) = &self.engine {
            if self.active.0 != s.masks.filter_nodes || self.active.1 != s.masks.filter_edges {
                self.active = (s.masks.filter_nodes.clone(), s.masks.filter_edges.clone());
                e.set_active(self.active.0.clone(), self.active.1.clone());
            }
            let col = g.nodes.data(metric::COMMUNITY);
            let ptr = col.map_or(0, |c| Arc::as_ptr(c) as usize);
            if ptr != self.community_ptr {
                self.community_ptr = ptr;
                if let Some(ColumnData::Int64(c)) = col.map(|c| &**c) {
                    e.set_communities(c.clone());
                }
            }
        }
        // Las caídas recalculan el impacto en segundo plano.
        if s.has_drops() {
            let k = (
                s.masks.dropped_nodes.iter().collect(),
                s.masks.dropped_edges.iter().collect(),
                s.terminals.clone(),
                s.supply_roles().capacity,
            );
            if k != self.impact_key && !self.is_running("impact") {
                self.impact_key = k;
                self.run(s, Job::Impact);
            }
        } else {
            self.impact_key = Default::default();
        }
        let ptr = |c: &Option<String>| {
            c.as_ref()
                .and_then(|c| g.nodes.data(c))
                .map_or(0, |c| Arc::as_ptr(c) as usize)
        };
        let k = (
            s.graph_revision,
            ptr(&s.style.color_by) ^ ptr(&s.style.size_by).rotate_left(17),
            s.style.color_by.clone(),
            s.style.size_by.clone(),
            (s.style.palette, self.settings.dark),
            s.style.node_scale.to_bits(),
            (
                s.compare
                    .as_ref()
                    .map_or(0, |c| Arc::as_ptr(&c.result) as usize),
                self.lang(),
            ),
        );
        self.ghosts.sync(&g, s.compare.as_ref());
        if self.mapped.as_ref().is_none_or(|m| m.key != k) {
            let r = scene::radii(&g, s.style.size_by.as_deref(), s.style.node_scale);
            self.ranking = scene::ranking(&g, &r);
            if *self.radii != r {
                self.radii = Arc::new(r.clone());
                if let Some(e) = &self.engine {
                    e.set_radii(r);
                }
            }
            self.mapped = Some(Mapped {
                coloring: match &s.compare {
                    Some(c) => {
                        Coloring::changes(c, g.node_count(), self.lang(), self.settings.dark)
                    }
                    None => Coloring::new(
                        &g,
                        s.style.color_by.as_deref(),
                        s.style.palette,
                        self.settings.dark,
                    ),
                },
                key: k,
            });
        }
        if let Some(m) = &self.mapped {
            let version = self.scene.version + 1;
            let look = scene::Look {
                dark: self.settings.dark,
                accent: self.accent(),
            };
            if self.map.is_some() {
                let (nodes, edges) = scene::parts(s, &g, &m.coloring, &self.bends, look);
                if let Some(x) = self.map_scene(&g, &nodes, &edges, version) {
                    self.scene = Arc::new(x);
                }
                return;
            }
            self.scene = Arc::new(scene::build(
                s,
                &g,
                &m.coloring,
                &self.radii,
                &self.bends,
                version,
                look,
            ));
        }
    }

    pub fn legend(&self) -> &Legend {
        self.mapped
            .as_ref()
            .map_or(&Legend::None, |m| &m.coloring.legend)
    }

    pub fn node_colors(&self) -> Option<Vec<u32>> {
        self.mapped.as_ref().map(|m| m.coloring.packed())
    }

    /// Mantiene la rejilla de selección al día; solo se usa con el cursor encima.
    pub fn refresh_grid(&mut self) {
        let k = (self.position_version, self.scene.version);
        if self.grid_version != k {
            self.grid_version = k;
            let scene = self.scene.clone();
            self.grid.rebuild(
                &self.positions,
                &self.radii,
                scene.nodes.iter().map(|n| n.id),
            );
        }
    }

    pub fn pin(&mut self, s: &mut SharedGraphState, i: usize) {
        if let Some(f) = s.findings.get_mut(i) {
            f.pinned = !f.pinned;
            s.dirty = true;
            s.analysis_changed();
        }
    }
}
