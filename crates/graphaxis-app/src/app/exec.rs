//! Órdenes de menús, atajos y paleta.

use super::*;

impl App {
    pub fn exec(&mut self, s: &mut SharedGraphState, c: Cmd) {
        self.ctx.request_repaint();
        // Sustituir el grafo descarta el trabajo: se pide confirmación.
        let replaces = matches!(
            c,
            Cmd::New
                | Cmd::Import
                | Cmd::Open
                | Cmd::OpenPath(_)
                | Cmd::Demo(_)
                | Cmd::Extract
                | Cmd::Recover(_)
        );
        if s.dirty && replaces {
            self.dialog = Some(Dialog::Unsaved(Pending::Cmd(c), false));
            return;
        }
        self.exec_now(s, c);
    }

    pub(super) fn exec_now(&mut self, s: &mut SharedGraphState, c: Cmd) {
        let has_graph = s.graph.is_some();
        match c {
            Cmd::Import => self.pick(Pick::Import, ""),
            Cmd::Open => self.pick(Pick::Open, ""),
            Cmd::OpenPath(p) => self.open_path(&p, Dest::Project),
            Cmd::Demo(d) => {
                let source = Source::Demo {
                    demo: d.key().into(),
                };
                self.spawn("open", move || {
                    Some(Event::GraphReady(
                        Box::new(d.build()),
                        source,
                        Mapping::default(),
                    ))
                });
            }
            Cmd::Undo(n) => {
                if !s.history.can_undo() {
                    self.notify(self.t("Nada que deshacer", "Nothing to undo"));
                }
                (0..n).for_each(|_| drop(s.undo()));
                // Lo que ofrecían deshacer ya no es el último paso.
                self.notices.retain(|n| !n.undo);
                self.refresh(s);
            }
            Cmd::Redo(n) => {
                if !s.history.can_redo() {
                    self.notify(self.t("Nada que rehacer", "Nothing to redo"));
                }
                (0..n).for_each(|_| drop(s.redo()));
                self.refresh(s);
            }
            Cmd::ToggleTheme => {
                self.settings.dark = !self.settings.dark;
                self.apply_theme();
            }
            Cmd::SetLang(l) => {
                self.settings.lang = l;
                s.lang = l;
            }
            Cmd::Settings => self.dialog = Some(Dialog::Settings),
            Cmd::Mcp => self.dialog = Some(Dialog::mcp(&self.mcp)),
            Cmd::Palette => self.palette.toggle(),
            Cmd::ToggleInspector => self.settings.inspector_open ^= true,
            Cmd::ToggleDrawer => self.settings.drawer_open ^= true,
            Cmd::New
            | Cmd::Quick
            | Cmd::Recoveries
            | Cmd::Recover(_)
            | Cmd::Paste(_)
            | Cmd::Tool(_) => self.exec_edit(s, c),
            // El resto necesita un grafo abierto.
            _ if !has_graph => self.error(self.t(
                "Abre o importa un grafo primero",
                "Open or import a graph first",
            )),
            Cmd::Save => self.save(s),
            Cmd::Combine => self.pick(Pick::Combine, ""),
            Cmd::Compare => self.pick(Pick::Compare, ""),
            Cmd::CloseCompare => s.clear_compare(),
            Cmd::SaveAs => self.pick(Pick::SaveAs, &file_name(&s.name)),
            Cmd::Export => self.dialog = Some(Dialog::Export(Format::Png, 2)),
            Cmd::ExportAs(f) => self.pick(Pick::Export(f), &file_name(&s.name)),
            Cmd::Fit => {
                self.auto_fit = true;
                self.fit(s);
            }
            Cmd::TogglePhysics if self.on_map() => {}
            Cmd::TogglePhysics => {
                if let Some(e) = &self.engine {
                    if e.status.running() {
                        e.set_running(false);
                    } else if s.layout.is_physics() {
                        e.set_params(s.force);
                        e.set_running(true);
                    } else {
                        self.apply_layout(s, LayoutKind::ForceAtlas2);
                    }
                }
            }
            Cmd::Escape if self.editing.cancel() || self.table.cancel() => {}
            Cmd::Escape => {
                if !s.focus.is_empty() || !s.selection.is_empty() || s.selected_edge.is_some() {
                    if !s.focus.is_empty() {
                        s.checkpoint("Quitar el resaltado", "Clear highlight");
                    }
                    s.focus = Default::default();
                    s.selection.clear();
                    s.selected_edge = None;
                    s.version += 1;
                }
            }
            Cmd::ResetView => {
                s.checkpoint("Restablecer la vista", "Reset view");
                s.reset_view();
                self.auto_fit = true;
                self.fit(s);
            }
            Cmd::Layout(k) => self.apply_layout(s, k),
            Cmd::Map(on) => {
                s.map_mode = on;
                s.dirty = true;
                self.editing.forget();
                self.refresh(s);
            }
            Cmd::Resolve => self.resolve_places(s),
            Cmd::Locate(spots) => self.locate_nodes(s, &spots),
            Cmd::Distances => match s.measure_distances() {
                Ok(n) => {
                    self.refresh(s);
                    self.notify_undo(format!(
                        "{}: {}",
                        self.t("Distancia en km", "Distance in km"),
                        names::edges(n, self.lang())
                    ));
                }
                Err(e) => self.error(e.text(self.lang())),
            },
            Cmd::Run(j) => self.run(s, j),
            Cmd::Ego(d) => self.ego(s, d),
            Cmd::ShowAll => self.isolate(s, None),
            Cmd::Simulate => {
                let n = s.selection.clone();
                self.toggle_drop(s, &n);
            }
            Cmd::RestoreDrops => {
                s.checkpoint("Restaurar caídas", "Restore removals");
                s.set_dropped(&[], &[]);
            }
            Cmd::Bookmark => {
                let name = match self.forms.bookmark.trim() {
                    "" => format!("{} {}", self.t("Vista", "View"), s.bookmarks.len() + 1),
                    t => t.to_owned(),
                };
                s.bookmarks.push(CameraBookmark {
                    name,
                    center: self.camera.center,
                    zoom: self.camera.zoom,
                });
                self.forms.bookmark.clear();
                s.dirty = true;
            }
            Cmd::Go(u) => {
                s.focus = Default::default();
                self.select(s, Some(u), false);
                self.settings.inspector_open = true;
                self.fly(s, &[u]);
                if self.on_map() && self.place_of(u).is_none() {
                    self.notify(self.t("Ese nodo no tiene ubicación", "That node has no location"));
                }
            }
            Cmd::SetSource | Cmd::SetTarget if s.selection.is_empty() => {}
            Cmd::SetSource => s.set_ends(true, s.selection.clone()),
            Cmd::SetTarget => s.set_ends(false, s.selection.clone()),
            Cmd::ZoneAt(p) => {
                self.forms.zone.by_radius = true;
                self.forms.zone.center = Some(p);
                self.left_tab = LeftTab::Audit;
            }
            Cmd::DropZone(zone, nodes) => self.drop_zone(s, zone, nodes),
            c @ (Cmd::Similar(_)
            | Cmd::AcceptLinks(_)
            | Cmd::DiscardLinks(_)
            | Cmd::ForgetDiscarded
            | Cmd::ForgetDistinct
            | Cmd::KeepDistinct(..)
            | Cmd::CompareNodes(..)) => self.exec_relation(s, c),
            c => self.exec_edit(s, c),
        }
    }

    pub(super) fn shortcuts(&mut self, s: &mut SharedGraphState) {
        let ctx = self.ctx.clone();
        let c = Modifiers::COMMAND;
        let table = [
            (c | Modifiers::SHIFT, Key::S, Cmd::SaveAs),
            (c | Modifiers::SHIFT, Key::Z, Cmd::Redo(1)),
            (c, Key::N, Cmd::New),
            (c, Key::S, Cmd::Save),
            (c, Key::O, Cmd::Open),
            (c, Key::I, Cmd::Import),
            (c, Key::E, Cmd::Export),
            (c, Key::K, Cmd::Palette),
        ];
        let modal = self.dialog.is_some();
        for (m, k, cmd) in table {
            if ctx.input_mut(|i| i.consume_shortcut(&KeyboardShortcut::new(m, k))) && !modal {
                self.exec(s, cmd);
            }
        }
        // Mientras se escribe, estas teclas pertenecen al campo de texto.
        // Con un menú abierto, `Esc` solo cierra el menú.
        let busy = modal || self.palette.open || egui::Popup::is_any_open(&ctx);
        if busy || ctx.text_edit_focused() {
            return;
        }
        let plain = [
            (c, Key::Z, Cmd::Undo(1)),
            (c, Key::Y, Cmd::Redo(1)),
            (c, Key::A, Cmd::SelectAll),
            (c, Key::D, Cmd::Duplicate),
            (Modifiers::NONE, Key::V, Cmd::Tool(Tool::Select)),
            (Modifiers::NONE, Key::N, Cmd::Tool(Tool::Node)),
            (Modifiers::NONE, Key::E, Cmd::Tool(Tool::Edge)),
            (Modifiers::NONE, Key::T, Cmd::Quick),
            (Modifiers::NONE, Key::Delete, Cmd::Delete),
            (Modifiers::NONE, Key::Backspace, Cmd::Delete),
            (Modifiers::NONE, Key::Space, Cmd::TogglePhysics),
            (Modifiers::NONE, Key::F, Cmd::Fit),
            (Modifiers::NONE, Key::M, Cmd::Map(!s.map_mode)),
            (Modifiers::NONE, Key::Escape, Cmd::Escape),
        ];
        for (m, k, cmd) in plain {
            if ctx.input_mut(|i| i.consume_shortcut(&KeyboardShortcut::new(m, k)))
                && (s.graph.is_some() || matches!(cmd, Cmd::Quick))
            {
                self.exec(s, cmd);
            }
        }
        let clipboard: Vec<egui::Event> = ctx.input(|i| {
            let mine = |e: &&egui::Event| {
                matches!(
                    e,
                    egui::Event::Copy | egui::Event::Cut | egui::Event::Paste(_)
                )
            };
            i.events.iter().filter(mine).cloned().collect()
        });
        for e in clipboard {
            match e {
                egui::Event::Paste(t) => self.on_paste(s, t),
                egui::Event::Copy => self.on_copy(s, false),
                egui::Event::Cut => self.on_copy(s, true),
                _ => {}
            }
        }
    }
}
