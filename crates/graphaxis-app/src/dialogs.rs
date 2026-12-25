//! Diálogos modales: importación, exportación, MCP, ajustes y confirmaciones.

use crate::{
    app::{App, Dest, Event, Pending, Pick},
    build::{ColumnDraft, CombineDraft, EdgeDraft, NewDraft, QuickDraft},
    export::Format,
    icons::Icon,
    panels::{inspector::cell, relations::MergeDraft, status::thousands},
    theme::{self, Tokens, ACCENTS},
    widgets::{self, card, combo, field, section, segmented, Btn, Kind},
};
use egui::{
    vec2, Align, DragValue, Id, Layout, Modal, RichText, ScrollArea, Sense, Stroke, TextEdit, Ui,
    WidgetInfo,
};
use egui_extras::{Column, TableBuilder};
use graphaxis_core::{
    generate::Spec,
    io::{self, guess_mapping, Mapping, RawTable},
    project::Source,
    view::Lang,
    ParallelPolicy,
};
use graphaxis_mcp::{recovery, McpConfig, SharedGraphState};
use std::{path::PathBuf, sync::Arc};

pub enum Dialog {
    Import(Box<ImportDraft>),
    /// Formato y escala de imagen.
    Export(Format, u32),
    Mcp(McpDraft),
    Settings,
    New(Box<NewDraft>),
    Generate(Spec),
    Quick(QuickDraft),
    Edge(EdgeDraft),
    Column(ColumnDraft),
    Combine(Box<CombineDraft>),
    Recover(Vec<recovery::Copy>),
    /// Dos nodos lado a lado, para fusionarlos.
    Merge(MergeDraft),
    /// Acción pendiente y si se está guardando antes de continuarla.
    Unsaved(Pending, bool),
}

impl Dialog {
    pub fn mcp(c: &McpConfig) -> Self {
        Self::Mcp(McpDraft {
            enabled: c.enabled,
            port: c.port,
            token: c.token.clone(),
            allow_write: c.allow_write,
            copied: None,
        })
    }
}

pub struct McpDraft {
    enabled: bool,
    port: u16,
    token: String,
    allow_write: bool,
    /// Fragmento copiado por última vez.
    copied: Option<u8>,
}

/// Importación pendiente de asignar columnas.
pub struct ImportDraft {
    path: PathBuf,
    nodes_path: Option<PathBuf>,
    pub edges: Option<Arc<RawTable>>,
    pub nodes: Option<Arc<RawTable>>,
    pub mapping: Mapping,
    /// Tablas disponibles si el origen es una base de datos.
    tables: Vec<String>,
    query: String,
    /// Hojas del libro de aristas y, si es otro archivo, del de nodos.
    pub sheets: Vec<String>,
    pub edge_sheet: Option<String>,
    pub node_sheets: Vec<String>,
    pub node_sheet: Option<String>,
    pub busy: bool,
    pub error: Option<String>,
    pub dest: Dest,
}

impl ImportDraft {
    pub fn new(path: PathBuf, edges: RawTable, nodes: Option<RawTable>) -> Self {
        Self {
            mapping: guess_mapping(&edges, nodes.as_ref()),
            path,
            nodes_path: None,
            edges: Some(Arc::new(edges)),
            nodes: nodes.map(Arc::new),
            tables: Vec::new(),
            query: String::new(),
            sheets: Vec::new(),
            edge_sheet: None,
            node_sheets: Vec::new(),
            node_sheet: None,
            busy: false,
            error: None,
            dest: Dest::Project,
        }
    }

    pub fn database(path: PathBuf, tables: Vec<String>) -> Self {
        Self {
            edges: None,
            query: tables.first().cloned().unwrap_or_default(),
            tables,
            ..Self::new(path, RawTable::default(), None)
        }
    }

    /// Libro de Excel, con las hojas que parecen de aristas y de nodos.
    pub fn workbook(path: PathBuf, sheets: Vec<String>) -> graphaxis_core::Result<Self> {
        let (edge, node) = io::guess_sheets(&path, &sheets);
        let edges = io::read_sheet(&path, edge.as_deref().unwrap_or_default())?;
        let nodes = match &node {
            Some(n) => io::read_sheet(&path, n).ok(),
            None => None,
        };
        Ok(Self {
            edge_sheet: edge,
            node_sheet: node.filter(|_| nodes.is_some()),
            sheets,
            ..Self::new(path, edges, nodes)
        })
    }

    /// Hoja leída en segundo plano.
    pub fn set_sheet(&mut self, nodes: bool, name: String, t: RawTable) {
        self.busy = false;
        self.error = None;
        if nodes {
            self.node_sheet = Some(name);
            self.set_node_table(t);
        } else {
            let old = std::mem::take(&mut self.mapping);
            self.mapping = Mapping {
                directed: old.directed,
                parallel: old.parallel,
                ..guess_mapping(&t, self.nodes.as_deref())
            };
            self.edge_sheet = Some(name);
            self.edges = Some(Arc::new(t));
        }
    }

    pub fn into_dest(self, dest: Dest) -> Self {
        Self { dest, ..self }
    }

    pub fn set_nodes(
        &mut self,
        path: PathBuf,
        t: RawTable,
        sheets: Vec<String>,
        sheet: Option<String>,
    ) {
        self.node_sheet = sheet;
        self.node_sheets = sheets;
        self.nodes_path = Some(path);
        self.set_node_table(t);
    }

    fn set_node_table(&mut self, t: RawTable) {
        if let Some(e) = &self.edges {
            let m = guess_mapping(e, Some(&t));
            self.mapping.node_id = m.node_id;
            self.mapping.label = m.label;
            self.mapping.category = m.category;
        }
        self.nodes = Some(Arc::new(t));
        self.error = None;
    }

    fn load_query(&mut self, l: Lang) {
        match io::sqlite_query(&self.path, self.query.trim()) {
            Ok(t) => {
                self.mapping = guess_mapping(&t, self.nodes.as_deref());
                self.edges = Some(Arc::new(t));
                self.error = None;
            }
            Err(e) => self.error = Some(e.text(l)),
        }
    }

    pub fn name(&self) -> String {
        self.path
            .file_stem()
            .map(|s| s.to_string_lossy().into_owned())
            .unwrap_or_default()
    }

    pub fn source(&self) -> Source {
        Source::File {
            edges: self.path.clone(),
            nodes: self.nodes_path.clone(),
            query: if self.tables.is_empty() {
                self.edge_sheet.clone()
            } else {
                Some(self.query.trim().to_owned())
            },
            node_sheet: self.node_sheet.clone(),
        }
    }
}

/// Resultado de mostrar un diálogo.
pub enum Next {
    Keep(Dialog),
    Close,
}

pub fn title(ui: &mut Ui, text: &str) {
    ui.label(RichText::new(text).font(theme::strong(16.0)));
    ui.add_space(4.0);
}

/// Botones inferiores, con el principal a la derecha.
pub fn footer(ui: &mut Ui, cancel: &str, ok: &str, enabled: bool) -> (bool, bool) {
    ui.add_space(8.0);
    ui.allocate_ui_with_layout(
        vec2(ui.available_width(), 30.0),
        Layout::right_to_left(Align::Center),
        |ui| {
            let ok = ui
                .add_enabled_ui(enabled, |ui| {
                    Btn::new(ok)
                        .kind(Kind::Primary)
                        .height(28.0)
                        .show(ui)
                        .clicked()
                })
                .inner;
            let cancel = Btn::new(cancel).height(28.0).show(ui).clicked();
            (cancel, ok)
        },
    )
    .inner
}

impl App {
    pub fn show_dialogs(&mut self, s: &mut SharedGraphState) {
        let Some(d) = self.dialog.take() else { return };
        let ctx = self.ctx.clone();
        let width = match &d {
            Dialog::Import(_) => 640.0,
            Dialog::Mcp(_) => 520.0,
            Dialog::Settings | Dialog::New(_) | Dialog::Combine(_) => 460.0,
            Dialog::Quick(_) | Dialog::Merge(_) => 680.0,
            Dialog::Recover(_) => 520.0,
            _ => 400.0,
        };
        let r = Modal::new(Id::unique("dialog"))
            .frame(egui::Frame::popup(&ctx.global_style()).inner_margin(20))
            .show(&ctx, |ui| {
                ui.set_width(width);
                match d {
                    Dialog::Import(mut d) => {
                        // La primera tabla de una base de datos se lee sin pedirlo.
                        if d.edges.is_none() && d.error.is_none() {
                            d.load_query(self.lang());
                        }
                        self.import_dialog(ui, d)
                    }
                    Dialog::Export(f, x) => self.export_dialog(ui, s, f, x),
                    Dialog::Mcp(m) => self.mcp_dialog(ui, m),
                    Dialog::Settings => self.settings_dialog(ui, s),
                    Dialog::New(d) => self.new_dialog(ui, s, *d),
                    Dialog::Generate(d) => self.generate_dialog(ui, s, d),
                    Dialog::Quick(d) => self.quick_dialog(ui, s, d),
                    Dialog::Edge(d) => self.edge_dialog(ui, s, d),
                    Dialog::Column(d) => self.column_dialog(ui, s, d),
                    Dialog::Combine(d) => self.combine_dialog(ui, s, d),
                    Dialog::Recover(d) => self.recover_dialog(ui, s, d),
                    Dialog::Merge(d) => self.merge_dialog(ui, s, d),
                    Dialog::Unsaved(p, saving) => self.unsaved_dialog(ui, s, p, saving),
                }
            });
        let dismissed = r.should_close();
        if let Next::Keep(d) = r.inner {
            // Al confirmar cambios sin guardar pudo abrirse otro diálogo.
            if !dismissed && self.dialog.is_none() {
                self.dialog = Some(d);
            }
        }
    }

    fn import_dialog(&mut self, ui: &mut Ui, mut d: Box<ImportDraft>) -> Next {
        let l = self.lang();
        let t = Tokens::of(ui);
        title(
            ui,
            match d.dest {
                Dest::Project => l.t("Importar datos", "Import data"),
                Dest::Combine => l.t("Añadir datos al proyecto", "Add data to the project"),
                Dest::Compare => l.t("Comparar con otros datos", "Compare with other data"),
            },
        );
        ui.add(
            egui::Label::new(
                RichText::new(d.path.display().to_string())
                    .font(theme::mono(11.0))
                    .color(t.text2),
            )
            .truncate(),
        );
        if !d.tables.is_empty() {
            section(ui, l.t("Tabla o consulta SELECT", "Table or SELECT query"));
            ui.horizontal(|ui| {
                let items: Vec<_> = d.tables.iter().map(|t| (t.clone(), t.clone())).collect();
                if combo(ui, "sql-table", &mut d.query, &items, 150.0) {
                    d.load_query(l);
                }
                let w = ui.available_width() - 90.0;
                ui.add(
                    TextEdit::singleline(&mut d.query)
                        .font(theme::mono(11.5))
                        .desired_width(w),
                );
                if Btn::new(l.t("Leer", "Read")).show(ui).clicked() {
                    d.load_query(l);
                }
            });
        }
        let (mut sheet, mut drop) = (None, false);
        if d.sheets.len() > 1 {
            section(ui, l.t("Hojas del libro", "Workbook sheets"));
            ui.add_enabled_ui(!d.busy, |ui| {
                ui.columns(2, |c| {
                    let list = |none: Option<&str>| -> Vec<(Option<String>, String)> {
                        let none = none.map(|n| (None, n.to_owned()));
                        let all = d.sheets.iter().map(|n| (Some(n.clone()), n.clone()));
                        none.into_iter().chain(all).collect()
                    };
                    field(&mut c[0], l.t("Aristas", "Edges"), |ui| {
                        let (mut v, w) = (d.edge_sheet.clone(), ui.available_width());
                        if combo(ui, "sheet-e", &mut v, &list(None), w) {
                            sheet = v.map(|n| (false, d.path.clone(), n));
                        }
                    });
                    if d.nodes_path.is_none() {
                        field(&mut c[1], l.t("Nodos", "Nodes"), |ui| {
                            let (mut v, w) = (d.node_sheet.clone(), ui.available_width());
                            let items = list(Some(l.t("Ninguna", "None")));
                            if combo(ui, "sheet-n", &mut v, &items, w) {
                                match v {
                                    Some(n) => sheet = Some((true, d.path.clone(), n)),
                                    None => drop = true,
                                }
                            }
                        });
                    }
                });
            });
        }
        if let Some(e) = d.edges.clone() {
            section(
                ui,
                &format!(
                    "{} · {} {}",
                    l.t("Vista previa", "Preview"),
                    thousands(e.rows()),
                    l.t("filas", "rows")
                ),
            );
            preview(ui, &e, l);
            ui.columns(2, |c| {
                let none = l.t("Ninguna", "None");
                let cols = |t: &RawTable| -> Vec<(Option<String>, String)> {
                    let mut v = vec![(None, none.to_owned())];
                    v.extend(t.names.iter().map(|n| (Some(n.clone()), n.clone())));
                    v
                };
                let items = cols(&e);
                let must: Vec<(String, String)> =
                    e.names.iter().map(|n| (n.clone(), n.clone())).collect();
                let ui = &mut c[0];
                section(ui, l.t("Aristas", "Edges"));
                let m = &mut d.mapping;
                let w = |ui: &Ui| ui.available_width();
                field(ui, l.t("Origen", "Source"), |ui| {
                    combo(ui, "m-src", &mut m.source, &must, w(ui))
                });
                field(ui, l.t("Destino", "Target"), |ui| {
                    combo(ui, "m-dst", &mut m.target, &must, w(ui))
                });
                field(ui, l.t("Peso", "Weight"), |ui| {
                    combo(ui, "m-w", &mut m.weight, &items, w(ui))
                });
                field(ui, l.t("Fecha", "Timestamp"), |ui| {
                    combo(ui, "m-t", &mut m.timestamp, &items, w(ui))
                });
                widgets::check(ui, &mut m.directed, l.t("Grafo dirigido", "Directed graph"));
                let ui = &mut c[1];
                section(ui, l.t("Nodos (opcional)", "Nodes (optional)"));
                if let Some(n) = d.nodes.clone() {
                    let items = cols(&n);
                    if let Some(p) = d.nodes_path.clone().filter(|_| d.node_sheets.len() > 1) {
                        let list: Vec<_> = d
                            .node_sheets
                            .iter()
                            .map(|n| (Some(n.clone()), n.clone()))
                            .collect();
                        let mut v = d.node_sheet.clone();
                        field(ui, l.t("Hoja", "Sheet"), |ui| {
                            if combo(ui, "sheet-o", &mut v, &list, w(ui)) {
                                sheet = v.clone().map(|n| (true, p, n));
                            }
                        });
                    }
                    field(ui, "ID", |ui| {
                        combo(ui, "m-id", &mut m.node_id, &items, w(ui))
                    });
                    field(ui, l.t("Etiqueta", "Label"), |ui| {
                        combo(ui, "m-label", &mut m.label, &items, w(ui))
                    });
                    field(ui, l.t("Categoría", "Category"), |ui| {
                        combo(ui, "m-cat", &mut m.category, &items, w(ui))
                    });
                    if Btn::new(l.t("Quitar tabla de nodos", "Remove node table"))
                        .kind(Kind::Ghost)
                        .show(ui)
                        .clicked()
                    {
                        drop = true;
                    }
                } else {
                    ui.label(
                        RichText::new(l.t(
                            "Añade una tabla con etiquetas, categorías o atributos.",
                            "Add a table with labels, categories or attributes.",
                        ))
                        .color(t.muted),
                    );
                    if Btn::new(l.t("Elegir tabla de nodos", "Choose node table"))
                        .with(Icon::Open)
                        .show(ui)
                        .clicked()
                    {
                        self.pick(Pick::NodeTable, "");
                    }
                }
            });
            field(ui, l.t("Aristas paralelas", "Parallel edges"), |ui| {
                segmented(
                    ui,
                    &mut d.mapping.parallel,
                    &[
                        (ParallelPolicy::Keep, l.t("Conservar", "Keep")),
                        (ParallelPolicy::Sum, l.t("Sumar", "Sum")),
                        (ParallelPolicy::Mean, l.t("Media", "Mean")),
                        (ParallelPolicy::Max, l.t("Máximo", "Max")),
                    ],
                )
            });
        }
        if drop {
            (d.nodes, d.nodes_path, d.node_sheet) = (None, None, None);
            d.node_sheets.clear();
            let m = &mut d.mapping;
            (m.node_id, m.label, m.category) = (None, None, None);
        }
        if let Some((nodes, path, name)) = sheet {
            d.busy = true;
            d.error = None;
            self.spawn("open", move || {
                Some(match io::read_sheet(&path, &name) {
                    Ok(t) => Event::Sheet(nodes, name, t),
                    Err(e) => Event::Failed("open", e.text(l)),
                })
            });
        }
        if let Some(e) = &d.error {
            ui.label(RichText::new(e).color(t.alert_text()));
        }
        let ready = d.edges.is_some()
            && !d.busy
            && !d.mapping.source.is_empty()
            && !d.mapping.target.is_empty();
        let ok = if d.busy {
            l.t("Importando…", "Importing…")
        } else if d.dest == Dest::Combine {
            l.t("Continuar", "Continue")
        } else if d.dest == Dest::Compare {
            l.t("Comparar", "Compare")
        } else {
            l.t("Importar", "Import")
        };
        match footer(ui, l.t("Cancelar", "Cancel"), ok, ready) {
            (true, _) => return Next::Close,
            (_, true) => {
                d.busy = true;
                d.error = None;
                self.build_import(&d);
            }
            _ => {}
        }
        Next::Keep(Dialog::Import(d))
    }

    fn export_dialog(
        &mut self,
        ui: &mut Ui,
        s: &mut SharedGraphState,
        mut f: Format,
        mut x: u32,
    ) -> Next {
        let l = self.lang();
        let t = Tokens::of(ui);
        title(ui, l.t("Exportar", "Export"));
        for k in Format::ALL {
            if k == Format::ChangesCsv && s.compare.is_none() {
                continue;
            }
            if widgets::radio(ui, f == k, k.name(l)).clicked() {
                f = k;
            }
        }
        if matches!(f, Format::Html | Format::Markdown) && !s.bookmarks.is_empty() {
            section(ui, l.t("Vistas en el informe", "Views in the report"));
            ScrollArea::vertical().max_height(120.0).show(ui, |ui| {
                for b in &mut s.bookmarks {
                    if widgets::check(ui, &mut b.in_report, &b.name).changed() {
                        s.dirty = true;
                    }
                }
            });
        }
        if f == Format::Png {
            ui.add_space(4.0);
            field(ui, l.t("Resolución", "Resolution"), |ui| {
                segmented(ui, &mut x, &[(1, "1×"), (2, "2×"), (4, "4×")])
            });
            let px = self.canvas.map(|v| (v * x as f32).round() as u32);
            ui.label(
                RichText::new(format!("{} × {} px", px[0], px[1]))
                    .font(theme::mono(11.0))
                    .color(t.text2),
            );
        }
        match footer(
            ui,
            l.t("Cancelar", "Cancel"),
            l.t("Elegir destino", "Choose location"),
            true,
        ) {
            (true, _) => return Next::Close,
            (_, true) => {
                self.set_png_scale(x);
                self.pick(Pick::Export(f), &crate::app::file_name(&s.name));
                return Next::Close;
            }
            _ => {}
        }
        Next::Keep(Dialog::Export(f, x))
    }

    fn mcp_dialog(&mut self, ui: &mut Ui, mut m: McpDraft) -> Next {
        let l = self.lang();
        let t = Tokens::of(ui);
        title(ui, l.t("Conexión MCP", "MCP connection"));
        ui.label(
            RichText::new(l.t(
                "Los clientes MCP compatibles pueden consultar y controlar esta ventana. El servidor solo acepta conexiones de este equipo.",
                "Compatible MCP clients can query and control this window. The server only accepts connections from this computer.",
            ))
            .color(t.text2),
        );
        card(ui, |ui| {
            ui.horizontal(|ui| {
                let (c, text) = match (&self.server, &self.server_error) {
                    (Some(s), _) => (
                        t.accent_text,
                        format!("{} · {}", l.t("Activo", "Running"), s.addr()),
                    ),
                    (_, Some(e)) => (
                        t.alert_text(),
                        format!("{} · {e}", l.t("No se pudo iniciar", "Could not start")),
                    ),
                    _ => (t.text2, l.t("Desactivado", "Disabled").to_owned()),
                };
                widgets::swatch(ui, c);
                ui.label(RichText::new(text).font(theme::mono(11.5)));
            });
            widgets::check(
                ui,
                &mut m.enabled,
                l.t("Servidor activado", "Server enabled"),
            );
            widgets::check(
                ui,
                &mut m.allow_write,
                l.t(
                    "Permitir que los clientes MCP modifiquen datos",
                    "Let MCP clients modify data",
                ),
            )
            .on_hover_text(l.t(
                "Pueden editar el grafo y guardar archivos. Cada cambio queda en el Registro MCP y se deshace con Ctrl+Z.",
                "They can edit the graph and save files. Every change is listed in the MCP log and undone with Ctrl+Z.",
            ));
            field(ui, l.t("Puerto", "Port"), |ui| {
                ui.add(DragValue::new(&mut m.port).range(1024..=65535))
            });
            field(ui, l.t("Token (opcional)", "Token (optional)"), |ui| {
                let w = ui.available_width() - 92.0;
                ui.add(
                    TextEdit::singleline(&mut m.token)
                        .font(theme::mono(11.5))
                        .desired_width(w),
                );
                if Btn::new(l.t("Generar", "Generate")).show(ui).clicked() {
                    m.token = random_token();
                }
            });
        });
        let next = McpConfig {
            enabled: m.enabled,
            port: m.port,
            token: m.token.trim().to_owned(),
            allow_write: m.allow_write,
        };
        let changed = next != self.mcp;
        section(
            ui,
            l.t("Configuración para el cliente", "Client configuration"),
        );
        let bridge = bridge_path();
        let snippets = [
            ("Streamable HTTP", next.http_snippet()),
            ("stdio (graphaxis-mcp.exe)", next.stdio_snippet(&bridge)),
        ];
        for (i, (name, text)) in snippets.into_iter().enumerate() {
            card(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.label(RichText::new(name).font(theme::strong(12.0)));
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        let done = m.copied == Some(i as u8);
                        let (icon, label) = if done {
                            (Icon::Check, l.t("Copiado", "Copied"))
                        } else {
                            (Icon::Copy, l.t("Copiar", "Copy"))
                        };
                        if Btn::new(label)
                            .with(icon)
                            .active(done)
                            .height(24.0)
                            .show(ui)
                            .clicked()
                        {
                            ui.ctx().copy_text(text.clone());
                            m.copied = Some(i as u8);
                        }
                    });
                });
                ScrollArea::horizontal().id_salt(i).show(ui, |ui| {
                    ui.add(
                        egui::Label::new(
                            RichText::new(&text).font(theme::mono(10.5)).color(t.text2),
                        )
                        .extend(),
                    );
                });
            });
        }
        match footer(ui, l.t("Cerrar", "Close"), l.t("Aplicar", "Apply"), changed) {
            (true, _) => return Next::Close,
            (_, true) => {
                self.mcp = next;
                if let Err(e) = self.mcp.save() {
                    self.error(format!(
                        "{}: {e}",
                        l.t(
                            "No se pudo guardar la configuración",
                            "Could not save the configuration"
                        )
                    ));
                }
                self.restart_server();
            }
            _ => {}
        }
        Next::Keep(Dialog::Mcp(m))
    }

    fn settings_dialog(&mut self, ui: &mut Ui, s: &mut SharedGraphState) -> Next {
        let l = self.lang();
        let t = Tokens::of(ui);
        title(ui, l.t("Ajustes", "Settings"));
        section(ui, l.t("Apariencia", "Appearance"));
        let mut lang = l;
        field(ui, l.t("Idioma", "Language"), |ui| {
            segmented(
                ui,
                &mut lang,
                &[(Lang::Es, "Español"), (Lang::En, "English")],
            )
        });
        if lang != l {
            self.settings.lang = lang;
            s.lang = lang;
        }
        let mut dark = self.settings.dark;
        field(ui, l.t("Tema", "Theme"), |ui| {
            segmented(
                ui,
                &mut dark,
                &[
                    (true, l.t("Oscuro", "Dark")),
                    (false, l.t("Claro", "Light")),
                ],
            )
        });
        if dark != self.settings.dark {
            self.settings.dark = dark;
            self.apply_theme();
        }
        self.accent_picker(ui);
        let mut scale = self.settings.scale;
        field(ui, l.t("Tamaño interfaz", "UI size"), |ui| {
            segmented(
                ui,
                &mut scale,
                &[
                    (0.9, "90 %"),
                    (1.0, "100 %"),
                    (1.15, "115 %"),
                    (1.3, "130 %"),
                    (1.5, "150 %"),
                ],
            )
        });
        if scale != self.settings.scale {
            self.settings.scale = scale;
            self.ctx.set_zoom_factor(scale);
        }
        section(ui, l.t("Proyectos", "Projects"));
        field(ui, l.t("Semilla inicial", "Default seed"), |ui| {
            ui.add(DragValue::new(&mut self.settings.seed))
        });
        widgets::check(
            ui,
            &mut self.settings.embed_data,
            l.t(
                "Guardar los datos dentro del proyecto",
                "Store data inside the project",
            ),
        );
        s.embed_data = self.settings.embed_data;
        ui.label(
            RichText::new(l.t(
                "Si se desactiva, el proyecto guarda la ruta del archivo original y lo vuelve a leer al abrirse; las métricas calculadas no se conservan.",
                "When off, the project stores the path of the original file and reads it again on opening; computed metrics are not kept.",
            ))
            .size(11.0)
            .color(t.muted),
        );
        ui.add_space(4.0);
        ui.label(
            RichText::new(format!(
                "GraphAxis {} · MIT · Miguel Serra Cortés",
                env!("CARGO_PKG_VERSION")
            ))
            .size(11.0)
            .color(t.text2),
        );
        ui.hyperlink_to(
            RichText::new("github.com/miguelserrac/GraphAxis").size(11.0),
            "https://github.com/miguelserrac/GraphAxis",
        );
        ui.add_space(6.0);
        ui.allocate_ui_with_layout(
            vec2(ui.available_width(), 28.0),
            Layout::right_to_left(Align::Center),
            |ui| {
                if Btn::new(l.t("Cerrar", "Close"))
                    .kind(Kind::Primary)
                    .height(28.0)
                    .show(ui)
                    .clicked()
                {
                    Next::Close
                } else {
                    Next::Keep(Dialog::Settings)
                }
            },
        )
        .inner
    }

    /// Muestras, color libre y vista previa. Cada cambio se aplica al momento.
    fn accent_picker(&mut self, ui: &mut Ui) {
        let l = self.lang();
        let t = Tokens::of(ui);
        let current = self.settings.accent;
        let mut next = current;
        field(ui, l.t("Color de acento", "Accent colour"), |ui| {
            ui.spacing_mut().item_spacing.x = 5.0;
            for (es, en, a) in ACCENTS {
                let (r, resp) = ui.allocate_exact_size(vec2(24.0, 24.0), Sense::click());
                let on = a == current;
                resp.widget_info(|| {
                    WidgetInfo::selected(egui::Role::RadioButton, true, on, l.t(es, en))
                });
                let p = ui.painter();
                p.circle_filled(r.center(), 8.0, Tokens::new(t.dark, a).solid);
                let line = if on {
                    Stroke::new(2.0, t.text)
                } else if resp.hovered() || resp.has_focus() {
                    Stroke::new(1.0, t.text2)
                } else {
                    Stroke::new(1.0, t.border)
                };
                p.circle_stroke(r.center(), 11.0, line);
                if resp.on_hover_text(l.t(es, en)).clicked() {
                    next = a;
                }
            }
            let mut rgb = current.unwrap_or_else(|| {
                let s = t.solid;
                [s.r(), s.g(), s.b()]
            });
            let r = ui
                .color_edit_button_srgb(&mut rgb)
                .on_hover_text(l.t("Color libre", "Custom colour"));
            if r.changed() {
                next = Some(rgb);
            }
            if current.is_some()
                && Btn::icon(Icon::Undo)
                    .hint(l.t("Restablecer el acento", "Reset the accent"))
                    .show(ui)
                    .clicked()
            {
                next = None;
            }
        });
        field(ui, l.t("Vista previa", "Preview"), |ui| {
            let _ = Btn::new(l.t("Principal", "Primary"))
                .kind(Kind::Primary)
                .show(ui);
            let _ = Btn::new(l.t("Activo", "Active")).active(true).show(ui);
            ui.label(RichText::new(l.t("Enlace", "Link")).color(t.accent_text));
            let (r, _) = ui.allocate_exact_size(vec2(40.0, 4.0), Sense::hover());
            ui.painter().rect_filled(r, 2, t.accent);
        });
        self.set_accent(next);
    }

    fn unsaved_dialog(
        &mut self,
        ui: &mut Ui,
        s: &mut SharedGraphState,
        p: Pending,
        saving: bool,
    ) -> Next {
        let l = self.lang();
        let t = Tokens::of(ui);
        title(ui, l.t("Cambios sin guardar", "Unsaved changes"));
        ui.label(
            RichText::new(l.t(
                "¿Quieres guardar el proyecto antes de continuar?",
                "Do you want to save the project before continuing?",
            ))
            .color(t.text2),
        );
        ui.add_space(8.0);
        let mut next = None;
        ui.allocate_ui_with_layout(
            vec2(ui.available_width(), 30.0),
            Layout::right_to_left(Align::Center),
            |ui| {
                if Btn::new(l.t("Guardar", "Save"))
                    .kind(Kind::Primary)
                    .height(28.0)
                    .show(ui)
                    .clicked()
                {
                    self.save(s);
                    next = Some(true);
                }
                if Btn::new(l.t("Descartar", "Discard"))
                    .height(28.0)
                    .show(ui)
                    .clicked()
                {
                    self.resume(s, p.clone());
                    next = Some(false);
                }
                if Btn::new(l.t("Cancelar", "Cancel"))
                    .kind(Kind::Ghost)
                    .height(28.0)
                    .show(ui)
                    .clicked()
                {
                    next = Some(false);
                }
            },
        );
        match next {
            Some(true) => Next::Keep(Dialog::Unsaved(p, true)),
            Some(false) => Next::Close,
            None => Next::Keep(Dialog::Unsaved(p, saving)),
        }
    }
}

fn preview(ui: &mut Ui, e: &RawTable, l: Lang) {
    let t = Tokens::of(ui);
    card(ui, |ui| {
        ScrollArea::horizontal().id_salt("preview").show(ui, |ui| {
            TableBuilder::new(ui)
                .id_salt("preview-table")
                .vscroll(false)
                .columns(
                    Column::initial(96.0).at_least(40.0).clip(true),
                    e.names.len(),
                )
                .header(20.0, |mut h| {
                    for n in &e.names {
                        h.col(|ui| {
                            ui.add(
                                egui::Label::new(
                                    RichText::new(n).font(theme::strong(11.0)).color(t.text2),
                                )
                                .truncate(),
                            );
                        });
                    }
                })
                .body(|mut b| {
                    for r in 0..e.rows().min(5) as u32 {
                        b.row(18.0, |mut row| {
                            for c in &e.cols {
                                row.col(|ui| {
                                    ui.add(
                                        egui::Label::new(
                                            RichText::new(cell(c, r, l)).font(theme::mono(11.0)),
                                        )
                                        .truncate(),
                                    );
                                });
                            }
                        });
                    }
                });
        });
    });
}

/// Ruta del puente stdio, junto al ejecutable de la aplicación.
fn bridge_path() -> PathBuf {
    let name = if cfg!(windows) {
        "graphaxis-mcp.exe"
    } else {
        "graphaxis-mcp"
    };
    std::env::current_exe()
        .ok()
        .and_then(|p| Some(p.parent()?.join(name)))
        .unwrap_or_else(|| name.into())
}

/// Token de 192 bits con la entropía del sistema que ya usa la biblioteca estándar.
fn random_token() -> String {
    use std::hash::{BuildHasher, RandomState};
    (0..3u8)
        .map(|i| format!("{:016x}", RandomState::new().hash_one(i)))
        .collect()
}

#[cfg(test)]
mod tests {
    #[test]
    fn tokens_are_long_and_distinct() {
        let (a, b) = (super::random_token(), super::random_token());
        assert_eq!(a.len(), 48);
        assert_ne!(a, b);
    }
}
