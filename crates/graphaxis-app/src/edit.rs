//! Órdenes que modifican los datos, portapapeles, recálculo y autoguardado.

use crate::{
    app::{App, Cmd, Event},
    build::{ColumnDraft, EdgeDraft, NewDraft, QuickDraft},
    dialogs::Dialog,
    interact::{Aim, Tool},
};
use egui::ViewportCommand;
use graphaxis_core::{
    clip::{self, Clip},
    edit::{Edit, On},
    generate::{self, Spec},
    quick,
    sheet::{self, Field},
    Value,
};
use graphaxis_mcp::{recovery, Job, SharedGraphState};
use std::{
    collections::{HashSet, VecDeque},
    thread::JoinHandle,
    time::{Duration, Instant},
};

/// Tiempo entre copias de recuperación mientras hay cambios.
const AUTOSAVE: Duration = Duration::from_secs(20);

/// Papel que puede tener una columna.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Role {
    Label,
    Category,
    Date,
}

/// Análisis que se repiten uno tras otro sin tocar el aspecto del grafo.
#[derive(Default)]
pub struct Recalc {
    pub queue: VecDeque<Job>,
    /// Claves lanzadas desde la cola.
    pub quiet: HashSet<&'static str>,
}

/// Copia de recuperación de esta ventana.
pub struct Autosave {
    session: Option<recovery::Session>,
    last: Instant,
    /// Carga y versión ya copiadas.
    saved: (u64, u64),
    writing: Option<JoinHandle<()>>,
    /// Copia recuperada que aún no tiene sustituta.
    recovered: Option<recovery::Copy>,
}

impl Autosave {
    pub fn new() -> Self {
        Self {
            session: recovery::Session::start(),
            last: Instant::now(),
            saved: (0, 0),
            writing: None,
            recovered: None,
        }
    }

    fn clear(&mut self) {
        // Si hay una escritura en curso, la borra `on_autosaved` al terminar.
        if self.writing.is_none() {
            if let Some(x) = &self.session {
                x.clear();
            }
        }
        if let Some(c) = self.recovered.take() {
            c.remove();
        }
    }
}

impl App {
    /// Aplaza una orden al final del fotograma: los paneles siguen dibujando
    /// con el grafo que tenían al empezar.
    pub fn later(&mut self, c: Cmd) {
        self.queue.push(c);
    }

    pub fn run_queue(&mut self, s: &mut SharedGraphState) {
        for c in std::mem::take(&mut self.queue) {
            self.exec(s, c);
        }
    }

    /// Órdenes de edición. Requieren un grafo salvo las de creación.
    pub fn exec_edit(&mut self, s: &mut SharedGraphState, c: Cmd) {
        let l = self.lang();
        match c {
            Cmd::New => {
                let d = NewDraft::new(l, self.settings.seed);
                self.dialog = Some(Dialog::New(Box::new(d)));
            }
            Cmd::Quick => self.dialog = Some(Dialog::Quick(QuickDraft::default())),
            Cmd::Generate => {
                let spec = Spec::new(generate::Kind::Tree, self.settings.seed);
                self.dialog = Some(Dialog::Generate(spec));
            }
            Cmd::NewEdge => {
                let name = |i: usize| match (&s.graph, s.selection.get(i)) {
                    (Some(g), Some(&u)) => g.id(u).to_owned(),
                    _ => String::new(),
                };
                self.dialog = Some(Dialog::Edge(EdgeDraft {
                    source: name(0),
                    target: name(1),
                    ..Default::default()
                }));
            }
            Cmd::Column(on, from) => {
                let ty = s.graph.as_ref().zip(from.as_ref()).and_then(|(g, c)| {
                    let t = if on == On::Edges { &g.edges } else { &g.nodes };
                    t.data(c).map(|d| d.column_type())
                });
                self.dialog = Some(Dialog::Column(ColumnDraft {
                    on,
                    name: from.clone().unwrap_or_default(),
                    from,
                    ty: ty.unwrap_or_default(),
                    lossy: false,
                    error: None,
                }));
            }
            Cmd::RemoveColumn(on, name) => {
                self.change(s, "Borrar campo", "Delete field", |e| {
                    e.remove_column(on, &name)
                });
            }
            Cmd::Role(r, name) => {
                let label = ("Cambiar el papel de un campo", "Change field role");
                self.change(s, label.0, label.1, |e| match r {
                    Role::Label => e.set_label_column(name.as_deref()),
                    Role::Category => e.set_category_column(name.as_deref()),
                    Role::Date => e.set_timestamp_column(name.as_deref()),
                });
            }
            Cmd::Set(on, rows, field, v) => self.set_cells(s, on, &rows, &field, &v),
            Cmd::PasteCells(on, rows, fields, text) => {
                let grid = sheet::grid(&text);
                let made = self.change(s, "Pegar celdas", "Paste cells", |e| {
                    sheet::paste(e, on, &rows, &fields, &grid)
                });
                if made.is_some() {
                    self.table.keep_order = true;
                    self.notify_undo(format!(
                        "{}: {}",
                        l.t("Filas pegadas", "Rows pasted"),
                        grid.len()
                    ));
                }
            }
            Cmd::AddRow => {
                let at = self.free_spot(0.0);
                let made = self.change(s, "Añadir nodo", "Add node", |e| {
                    let id = e.unique_id(l.t("Nodo", "Node"));
                    e.add_node(&id, Some(at))
                });
                if let Some((u, _)) = made {
                    self.select(s, Some(u), false);
                    self.table.begin_new(u);
                }
            }
            Cmd::Tool(t) => {
                self.editing.aim = None;
                self.editing.tool = t;
            }
            Cmd::Edit => {
                self.settings.inspector_open = true;
                self.editing.focus_field = true;
            }
            Cmd::Delete => self.delete_selection(s),
            Cmd::Duplicate => self.duplicate_selection(s),
            Cmd::Connect(u) => self.editing.aim = Some(Aim::Connect(u)),
            Cmd::MergeWith(u) => self.editing.aim = Some(Aim::Merge(u)),
            Cmd::Merge(u, others) => self.merge(s, u, &others),
            Cmd::TogglePin => self.toggle_pin(s),
            Cmd::NodeAt(w) => {
                self.editing.tool = Tool::Select;
                self.start_naming(s, w, None);
            }
            Cmd::Paste(at) => {
                self.paste_at = Some(at);
                self.ctx.send_viewport_cmd(ViewportCommand::RequestPaste);
            }
            Cmd::Copy => self.copy_selection(s),
            Cmd::SelectAll => {
                let n = s.graph.as_ref().map_or(0, |g| g.node_count() as u32);
                s.selection = (0..n).filter(|&u| s.masks.is_node_visible(u)).collect();
                s.selected_edge = None;
                s.version += 1;
            }
            Cmd::Reverse => {
                let sel: HashSet<u32> = s.selection.iter().copied().collect();
                let edges: Vec<u32> = match (s.selected_edge, &s.graph) {
                    (Some(e), _) => vec![e],
                    (None, Some(g)) => (0..g.edge_count() as u32)
                        .filter(|&e| {
                            let i = e as usize;
                            sel.contains(&g.topo.edge_sources[i])
                                && sel.contains(&g.topo.edge_targets[i])
                        })
                        .collect(),
                    _ => Vec::new(),
                };
                if edges.is_empty() {
                    self.error(l.t(
                        "Selecciona una arista o varios nodos conectados",
                        "Select an edge or several connected nodes",
                    ));
                    return;
                }
                self.change(s, "Invertir aristas", "Reverse edges", |e| {
                    edges.iter().try_for_each(|&x| e.reverse_edge(x))
                });
            }
            Cmd::Directed(on) => {
                self.change(s, "Cambiar el tipo de grafo", "Change graph type", |e| {
                    e.set_directed(on);
                    Ok(())
                });
            }
            Cmd::DropEdge(e) => self.toggle_edge_drop(s, e),
            Cmd::Extract => {
                let made = match (&s.graph, s.selection.is_empty()) {
                    (Some(g), false) => {
                        let name = format!("{} · {}", s.name, l.t("selección", "selection"));
                        clip::extract(g, &s.selection, &self.positions, &name)
                    }
                    _ => {
                        self.error(l.t("Selecciona algo primero", "Select something first"));
                        return;
                    }
                };
                match made {
                    Ok(g) => self.create_project(s, g),
                    Err(e) => self.error(e.text(l)),
                }
            }
            Cmd::Recalculate => self.recalc.queue = s.stale_jobs().into(),
            Cmd::DropStale => {
                s.drop_stale();
                self.refresh(s);
            }
            Cmd::Recoveries => {
                let c = recovery::list();
                if c.is_empty() {
                    self.notify(l.t(
                        "No hay copias de recuperación",
                        "There are no recovery copies",
                    ));
                } else {
                    self.dialog = Some(Dialog::Recover(c));
                }
            }
            Cmd::Recover(c) => self.spawn("open", move || {
                Some(match graphaxis_core::project::Project::load(&c.file) {
                    Ok(p) => Event::Recovered(Box::new(p), c),
                    Err(e) => Event::Failed("open", e.text(l)),
                })
            }),
            _ => {}
        }
    }

    fn set_cells(&mut self, s: &mut SharedGraphState, on: On, rows: &[u32], f: &Field, v: &Value) {
        let (es, en) = match f {
            Field::Id => ("Renombrar nodo", "Rename node"),
            Field::Source | Field::Target => ("Reconectar arista", "Reconnect edge"),
            Field::Weight => ("Cambiar peso", "Change weight"),
            _ if rows.len() > 1 => ("Editar en bloque", "Bulk edit"),
            _ => ("Editar dato", "Edit value"),
        };
        self.change(s, es, en, |e: &mut Edit| {
            rows.iter().try_for_each(|&r| match f {
                Field::Attribute(c) => e.set(on, r, c, v),
                _ => sheet::write(e, on, r, f, &v.text()),
            })
        });
    }

    /// Texto recibido del portapapeles cuando no se está escribiendo.
    pub fn on_paste(&mut self, s: &mut SharedGraphState, text: String) {
        let l = self.lang();
        if let Some(c) = self.table.paste(s, &text) {
            self.exec(s, c);
            return;
        }
        let at = self.paste_at.take().or(self.pointer);
        if let Some(c) = Clip::from_text(&text) {
            if s.graph.is_none() {
                match graphaxis_core::templates::empty(
                    l.t("Proyecto sin título", "Untitled project"),
                    true,
                ) {
                    Ok(g) => self.create_project(s, g),
                    Err(e) => return self.error(e.text(l)),
                }
            }
            self.paste_clip(s, &c, at, ("Pegar", "Paste"));
        } else if quick::parse(&text).iter().any(|x| x.entry.is_ok()) {
            self.dialog = Some(Dialog::Quick(QuickDraft::with(text)));
        } else {
            self.error(l.t(
                "El portapapeles no contiene nodos ni relaciones",
                "The clipboard has no nodes or relations",
            ));
        }
    }

    pub fn on_copy(&mut self, s: &mut SharedGraphState, cut: bool) {
        if let Some(t) = self.table.copy(s, self.lang()) {
            self.ctx.copy_text(t);
        } else if !s.selection.is_empty() {
            self.copy_selection(s);
            if cut {
                self.delete_selection(s);
            }
        }
    }

    // --- Recálculo -----------------------------------------------------------

    /// Lanza el siguiente análisis pendiente cuando termina el anterior.
    pub fn next_recalc(&mut self, s: &mut SharedGraphState) {
        if self.recalc.queue.is_empty() || !self.recalc.quiet.is_empty() {
            return;
        }
        let Some(job) = self.recalc.queue.pop_front() else {
            return;
        };
        if !self.is_running(job.key()) {
            self.recalc.quiet.insert(job.key());
            self.run(s, job);
        }
    }

    pub fn recalculating(&self) -> bool {
        !self.recalc.queue.is_empty() || !self.recalc.quiet.is_empty()
    }

    // --- Autoguardado ----------------------------------------------------------

    pub fn autosave(&mut self, s: &SharedGraphState) {
        let a = &mut self.autosave;
        let now = (s.load_revision, s.version);
        if !s.dirty || s.graph.is_none() {
            if a.saved != (0, 0) || a.recovered.is_some() {
                a.saved = (0, 0);
                a.clear();
            }
            return;
        }
        if a.writing.is_some() || a.saved == now {
            return;
        }
        let wait = AUTOSAVE.saturating_sub(a.last.elapsed());
        if !wait.is_zero() {
            self.ctx.request_repaint_after(wait);
            return;
        }
        let (Some(x), Some(job), Some(g)) = (&a.session, s.save_job(true), &s.graph) else {
            return;
        };
        let info = recovery::Info {
            name: s.name.clone(),
            path: s.path.clone(),
            saved_at: graphaxis_mcp::state::now(),
            nodes: g.node_count(),
            edges: g.edge_count(),
            discarded: false,
        };
        let file = x.file().to_owned();
        let (tx, ctx) = (self.tx.clone(), self.ctx.clone());
        a.saved = now;
        a.writing = Some(std::thread::spawn(move || {
            let r = job
                .write(&file)
                .and_then(|()| recovery::describe(&file, &info));
            let _ = tx.send(Event::Autosaved(r.err()));
            ctx.request_repaint();
        }));
    }

    pub fn on_autosaved(&mut self, s: &SharedGraphState, error: Option<graphaxis_core::Error>) {
        let l = self.lang();
        let a = &mut self.autosave;
        a.last = Instant::now();
        if let Some(t) = a.writing.take() {
            // Ya ha terminado: el evento es lo último que envía.
            let _ = t.join();
        }
        if !s.dirty {
            a.saved = (0, 0);
            a.clear();
        } else if error.is_none() {
            if let Some(c) = a.recovered.take() {
                c.remove();
            }
        }
        if let Some(e) = error {
            let t = l.t("No se pudo autoguardar", "Autosave failed");
            self.error(format!("{t}: {}", e.text(l)));
        }
    }

    /// Conserva la copia de origen hasta que exista otra más reciente.
    pub fn on_recovered(&mut self, s: &mut SharedGraphState, c: recovery::Copy) {
        s.path.clone_from(&c.info.path);
        s.name.clone_from(&c.info.name);
        s.dirty = true;
        self.autosave.recovered = Some(c);
        self.autosave.saved = (0, 0);
        self.autosave.last = Instant::now()
            .checked_sub(AUTOSAVE)
            .unwrap_or_else(Instant::now);
    }

    /// Cierre de la ventana. Si quedan cambios sin resolver, la copia se
    /// conserva para ofrecerla la próxima vez.
    pub fn close_autosave(&mut self, dirty: bool) {
        let a = &mut self.autosave;
        if let Some(t) = a.writing.take() {
            let _ = t.join();
        }
        if !dirty {
            a.clear();
            if let Some(x) = a.session.take() {
                x.finish();
            }
        }
    }
}
