//! Abrir, importar y guardar.

use super::*;

impl App {
    pub fn load_graph(
        &mut self,
        s: &mut SharedGraphState,
        g: Graph,
        source: Source,
        mapping: Mapping,
    ) {
        s.seed = self.settings.seed;
        s.load(g, source, mapping);
        self.attach(s);
    }

    /// Conecta layout, cámara y escena con el grafo recién cargado.
    pub fn attach(&mut self, s: &mut SharedGraphState) {
        self.revision = s.graph_revision;
        self.load_revision = s.load_revision;
        s.pending = None;
        for r in &self.running {
            r.task.cancel();
        }
        self.done.clear();
        self.paths.clear();
        self.hover = None;
        self.mapped = None;
        self.active = Default::default();
        self.community_ptr = 0;
        self.impact_key = Default::default();
        let tab = self.table.tab;
        self.table = TableState::default();
        self.table.tab = tab;
        self.editing.forget();
        self.forms.links.forget();
        self.forms.places.forget();
        self.forms.zone.forget();
        self.forms.review = ReviewForm::default();
        self.forms.group = GroupForm::default();
        self.options.clear();
        self.recalc = Recalc::default();
        // Los avisos del proyecto anterior dejan de tener sentido.
        self.notices.retain(|n| n.at.elapsed().as_millis() < 500);
        self.new_filter = None;
        self.forms.radial_metric = metric::DEGREE.into();
        self.engine = None;
        if let Some(m) = self.map.take() {
            self.camera = m.graph_camera();
        }
        self.map_camera = None;
        self.map_seen = u64::MAX;
        self.seen_frame = usize::MAX;
        let Some(g) = &s.graph else { return };
        self.bends = scene::bends(g);
        let (pos, given) = match &g.positions {
            Some(p) => (p.to_vec(), true),
            None => (initial_positions(g.node_count(), s.seed), false),
        };
        let ctx = self.ctx.clone();
        let e = LayoutEngine::new(g.topo.clone(), &pos, s.force, move || ctx.request_repaint());
        e.set_pinned(s.pinned.clone());
        s.frames = Some(e.frames.clone());
        self.positions = Arc::new(pos);
        self.position_version += 1;
        self.engine = Some(e);
        self.auto_fit = true;
        self.fit(s);
        self.camera.jump();
        if !given {
            let kind = s.layout;
            let dirty = s.dirty;
            self.apply_layout(s, kind);
            s.dirty = dirty;
        }
    }

    /// Lee un archivo de datos o un proyecto.
    pub fn open_path(&mut self, p: &Path, dest: Dest) {
        let l = self.lang();
        let aside = dest != Dest::Project;
        let path = p.to_owned();
        let is_project = p
            .extension()
            .is_some_and(|e| e.eq_ignore_ascii_case("graphaxis"));
        self.spawn("open", move || {
            if is_project {
                return Some(match Project::load(&path) {
                    Ok(p) if aside => {
                        let mut g = p.graph;
                        g.positions = p.positions.map(Arc::new).or(g.positions);
                        Event::OtherReady(Box::new(g), p.project.name, dest)
                    }
                    Ok(p) => Event::ProjectReady(Box::new(p), path),
                    Err(e) => Event::Failed("open", e.text(l)),
                });
            }
            let source = Source::File {
                edges: path.clone(),
                nodes: None,
                query: None,
                node_sheet: None,
            };
            Some(match io::open(&path) {
                Ok(Imported::Graph(g)) if aside => {
                    let name = path.file_name().unwrap_or_default();
                    Event::OtherReady(g, name.to_string_lossy().into_owned(), dest)
                }
                Ok(Imported::Graph(g)) => Event::GraphReady(g, source, Mapping::default()),
                Ok(Imported::Tables { edges, nodes }) => Event::Tables(Box::new(
                    ImportDraft::new(path, edges, nodes).into_dest(dest),
                )),
                Ok(Imported::Workbook { sheets }) => match ImportDraft::workbook(path, sheets) {
                    Ok(d) => Event::Tables(Box::new(d.into_dest(dest))),
                    Err(e) => Event::Failed("open", e.text(l)),
                },
                Ok(Imported::Database { tables }) => Event::Tables(Box::new(
                    ImportDraft::database(path, tables).into_dest(dest),
                )),
                Err(e) => Event::Failed("open", e.text(l)),
            })
        });
    }

    pub(super) fn load_project(&mut self, s: &mut SharedGraphState, l: Loaded, path: PathBuf) {
        let hash_matches = l.hash_matches;
        s.open(l);
        self.attach(s);
        self.settings.remember(&path);
        s.path = Some(path);
        if hash_matches {
            let t = format!(
                "{} {}",
                self.t("Proyecto abierto:", "Project opened:"),
                s.name
            );
            self.notify(t);
        } else {
            self.error(self.t(
                "Los datos de origen han cambiado desde que se guardó el proyecto",
                "The source data has changed since the project was saved",
            ));
        }
    }

    pub(super) fn save_to(&mut self, s: &mut SharedGraphState, path: PathBuf) {
        if s.graph.is_none() {
            return;
        }
        if let Some(n) = path.file_stem() {
            s.name = n.to_string_lossy().into_owned();
        }
        let Some(job) = s.save_job(s.embed_data) else {
            return;
        };
        let (l, version) = (self.lang(), s.version);
        self.spawn("save", move || {
            Some(match job.write(&path) {
                Ok(()) => Event::Saved(path, version),
                Err(e) => Event::Failed("save", e.text(l)),
            })
        });
    }

    /// Abre un diálogo de archivo del sistema sin bloquear la interfaz.
    pub fn pick(&self, what: Pick, name: &str) {
        let l = self.lang();
        let file = name.to_owned();
        self.spawn("pick", move || {
            let d = rfd::FileDialog::new();
            let project = l.t("Proyecto GraphAxis", "GraphAxis project");
            let path = match &what {
                Pick::Combine | Pick::Compare => {
                    let all = [io::IMPORT_EXTENSIONS, &["graphaxis"]].concat();
                    d.add_filter(l.t("Proyecto o datos", "Project or data"), &all)
                        .pick_file()
                }
                Pick::Import | Pick::NodeTable => d
                    .add_filter(l.t("Datos de grafo", "Graph data"), io::IMPORT_EXTENSIONS)
                    .pick_file(),
                Pick::Open => d.add_filter(project, &["graphaxis"]).pick_file(),
                Pick::SaveAs => d
                    .add_filter(project, &["graphaxis"])
                    .set_file_name(format!("{file}.graphaxis"))
                    .save_file()
                    .map(|p| p.with_extension("graphaxis")),
                Pick::Export(f) => d
                    .add_filter(f.name(l), &[f.extension()])
                    .set_file_name(format!("{file}{}.{}", f.suffix(l), f.extension()))
                    .save_file()
                    .map(|p| p.with_extension(f.extension())),
            };
            path.map(|p| Event::Picked(what, p))
        });
    }

    pub(super) fn on_event(&mut self, s: &mut SharedGraphState, e: Event) {
        let l = self.lang();
        match e {
            Event::Picked(Pick::Import | Pick::Open, p) => self.open_path(&p, Dest::Project),
            Event::Picked(Pick::Combine, p) => self.open_path(&p, Dest::Combine),
            Event::Picked(Pick::Compare, p) => self.open_path(&p, Dest::Compare),
            Event::Picked(Pick::NodeTable, p) => self.spawn("open", move || {
                let sheets = if io::is_workbook(&p) {
                    io::workbook_sheets(&p).unwrap_or_default()
                } else {
                    Vec::new()
                };
                let sheet = match io::guess_sheets(&p, &sheets) {
                    (_, Some(n)) => Some(n),
                    (e, _) => e,
                };
                Some(match io::read_table(&p, sheet.as_deref()) {
                    Ok(t) => Event::NodeTable(p, t, sheets, sheet),
                    Err(e) => Event::Failed("open", e.text(l)),
                })
            }),
            Event::Picked(Pick::SaveAs, p) => self.save_to(s, p),
            Event::Picked(Pick::Export(f), p) => self.export(s, f, p),
            Event::Tables(d) => self.dialog = Some(Dialog::Import(d)),
            Event::Sheet(nodes, name, t) => {
                if let Some(Dialog::Import(d)) = &mut self.dialog {
                    d.set_sheet(nodes, name, t);
                }
            }
            Event::NodeTable(p, t, sheets, sheet) => {
                if let Some(Dialog::Import(d)) = &mut self.dialog {
                    d.set_nodes(p, t, sheets, sheet);
                }
            }
            Event::GraphReady(g, source, mapping) => {
                if matches!(self.dialog, Some(Dialog::Import(_))) {
                    self.dialog = None;
                }
                self.load_graph(s, *g, source, mapping);
            }
            Event::ProjectReady(p, path) => self.load_project(s, *p, path),
            Event::OtherReady(g, name, Dest::Compare) => {
                if s.graph.is_some() {
                    self.start_compare(s, *g, name);
                }
            }
            Event::OtherReady(g, name, _) => {
                if s.graph.is_some() {
                    self.dialog = Some(Dialog::Combine(Box::new(CombineDraft::new(*g, name))));
                }
            }
            Event::Recovered(p, copy) => {
                s.open(*p);
                self.attach(s);
                self.on_recovered(s, copy);
            }
            Event::Autosaved(e) => self.on_autosaved(s, e),
            Event::Saved(p, version) => {
                // Lo modificado mientras se guardaba sigue pendiente.
                if s.version == version {
                    s.dirty = false;
                }
                self.settings.remember(&p);
                let t = format!("{} {}", l.t("Guardado en", "Saved to"), p.display());
                s.path = Some(p);
                self.notify(t);
                if let Some(Dialog::Unsaved(after, true)) = self.dialog.take() {
                    self.resume(s, after);
                }
            }
            Event::Exported(p) => {
                self.notify(format!(
                    "{} {}",
                    l.t("Exportado a", "Exported to"),
                    p.display()
                ));
            }
            Event::LayoutReady(rev, pos) => {
                if let Some(e) = self.engine.as_ref().filter(|_| rev == s.graph_revision) {
                    e.move_to(pos, Duration::from_millis(650));
                    self.auto_fit = true;
                }
            }
            Event::MapReady(m) => self.map_ready(m),
            Event::Job(key, job, r) => self.finish_job(s, key, job, r),
            Event::Failed(key, msg) => {
                self.running.retain(|r| r.key != key);
                self.recalc.quiet.remove(key);
                if let Some(Dialog::Import(d)) = &mut self.dialog {
                    d.busy = false;
                    d.error = Some(msg);
                } else {
                    self.error(msg);
                }
            }
        }
    }

    /// Continúa la acción aplazada por cambios sin guardar.
    pub fn resume(&mut self, s: &mut SharedGraphState, p: Pending) {
        match p {
            // El trabajo sigue pendiente hasta que algo lo sustituya: el diálogo
            // de archivo aún se puede cancelar.
            Pending::Cmd(c) => self.exec_now(s, c),
            Pending::Quit => {
                s.dirty = false;
                self.quitting = true;
                self.ctx.send_viewport_cmd(ViewportCommand::Close);
            }
        }
    }

    pub fn save(&mut self, s: &mut SharedGraphState) {
        match s.path.clone() {
            Some(p) => self.save_to(s, p),
            None => self.pick(Pick::SaveAs, &file_name(&s.name)),
        }
    }

    /// Construye el grafo del borrador de importación en segundo plano.
    pub fn build_import(&self, d: &ImportDraft) {
        let l = self.lang();
        let (edges, nodes, mapping, source) = (
            d.edges.clone(),
            d.nodes.clone(),
            d.mapping.clone(),
            d.source(),
        );
        let name = d.name();
        let dest = d.dest;
        self.spawn("open", move || {
            let r = match &edges {
                Some(e) => io::build_graph(&name, e, nodes.as_deref(), &mapping),
                None => load_source(&source, &mapping, &name),
            };
            Some(match r {
                Ok(g) if dest != Dest::Project => Event::OtherReady(Box::new(g), name, dest),
                Ok(g) => Event::GraphReady(Box::new(g), source, mapping),
                Err(e) => Event::Failed("open", e.text(l)),
            })
        });
    }
}
