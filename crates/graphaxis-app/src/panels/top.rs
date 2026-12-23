//! Barra superior.

use crate::{
    app::{App, Cmd},
    icons::{self, Icon},
    names,
    theme::{self, Tokens},
    widgets::{elide, Btn, Kind},
};
use egui::{
    pos2, vec2, Align, Align2, CornerRadius, Layout, Popup, Rect, RichText, Sense, Stroke,
    StrokeKind, Ui,
};
use graphaxis_core::{demos::Demo, view::Lang};
use graphaxis_mcp::SharedGraphState;

impl App {
    pub fn top_bar(&mut self, ui: &mut Ui, s: &mut SharedGraphState) {
        let l = self.lang();
        let t = Tokens::of(ui);
        let full = ui.max_rect();
        ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
            ui.spacing_mut().item_spacing.x = 5.0;
            ui.add(egui::Image::new(&self.icon).fit_to_exact_size(vec2(22.0, 22.0)));
            ui.label(RichText::new("GraphAxis").font(theme::strong(14.0)));
            if s.graph.is_some() {
                ui.add_space(4.0);
                let name = format!("{}{}", s.name, if s.dirty { " *" } else { "" });
                let g = elide(ui, &name, egui::FontId::proportional(12.5), t.text2, 150.0);
                let (r, resp) = ui.allocate_exact_size(g.size(), Sense::hover());
                ui.painter().galley(r.min, g, t.text2);
                let hint = match (&s.path, s.dirty) {
                    (Some(p), _) => p.display().to_string(),
                    (None, true) => l.t("Cambios sin guardar", "Unsaved changes").into(),
                    (None, false) => name,
                };
                resp.on_hover_text(hint);
            }
            ui.add_space(6.0);
            // En ventanas estrechas los botones secundarios se quedan en el icono.
            let wide = full.width() > 1240.0;
            let label = |es, en| if wide { l.t(es, en) } else { "" };
            let btn = |ui: &mut Ui, icon, text: &str, hint: &str| {
                Btn::new(text)
                    .with(icon)
                    .kind(Kind::Ghost)
                    .hint(hint)
                    .show(ui)
            };
            if btn(
                ui,
                Icon::New,
                l.t("Nuevo", "New"),
                l.t("Proyecto nuevo (Ctrl+N)", "New project (Ctrl+N)"),
            )
            .clicked()
            {
                self.exec(s, Cmd::New);
            }
            if btn(
                ui,
                Icon::Import,
                l.t("Importar", "Import"),
                l.t("Importar datos (Ctrl+I)", "Import data (Ctrl+I)"),
            )
            .clicked()
            {
                self.exec(s, Cmd::Import);
            }
            let demos = btn(ui, Icon::Demo, "Demos", "");
            Popup::menu(&demos).show(|ui| {
                ui.set_min_width(300.0);
                for d in Demo::ALL {
                    let (name, about) = names::demo(d, l);
                    let (r, resp) =
                        ui.allocate_exact_size(vec2(ui.available_width(), 42.0), Sense::click());
                    if resp.hovered() {
                        ui.painter().rect_filled(r, theme::RADIUS, t.hover);
                    }
                    ui.painter().text(
                        r.min + vec2(9.0, 6.0),
                        Align2::LEFT_TOP,
                        name,
                        theme::strong(12.5),
                        t.text,
                    );
                    let g = elide(
                        ui,
                        about,
                        egui::FontId::proportional(11.0),
                        t.text2,
                        r.width() - 18.0,
                    );
                    ui.painter().galley(r.min + vec2(9.0, 23.0), g, t.text2);
                    if resp.clicked() {
                        self.exec(s, Cmd::Demo(d));
                        ui.close();
                    }
                }
            });
            if btn(
                ui,
                Icon::Open,
                label("Abrir", "Open"),
                l.t("Abrir proyecto (Ctrl+O)", "Open project (Ctrl+O)"),
            )
            .clicked()
            {
                self.exec(s, Cmd::Open);
            }
            if btn(
                ui,
                Icon::Save,
                label("Guardar", "Save"),
                l.t("Guardar proyecto (Ctrl+S)", "Save project (Ctrl+S)"),
            )
            .clicked()
            {
                self.exec(s, Cmd::Save);
            }
            let left_end = ui.cursor().left();

            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if btn(ui, Icon::Settings, "", l.t("Ajustes", "Settings")).clicked() {
                    self.exec(s, Cmd::Settings);
                }
                let (icon, hint) = if self.settings.dark {
                    (Icon::Sun, l.t("Tema claro", "Light theme"))
                } else {
                    (Icon::Moon, l.t("Tema oscuro", "Dark theme"))
                };
                if btn(ui, icon, "", hint).clicked() {
                    self.exec(s, Cmd::ToggleTheme);
                }
                let (code, other) = match l {
                    Lang::Es => ("ES", Lang::En),
                    Lang::En => ("EN", Lang::Es),
                };
                if Btn::new(code)
                    .kind(Kind::Ghost)
                    .hint(l.t("Switch to English", "Cambiar a español"))
                    .show(ui)
                    .clicked()
                {
                    self.exec(s, Cmd::SetLang(other));
                }
                self.mcp_pill(ui, s);
                if btn(
                    ui,
                    Icon::Export,
                    label("Exportar", "Export"),
                    l.t("Exportar (Ctrl+E)", "Export (Ctrl+E)"),
                )
                .clicked()
                {
                    self.exec(s, Cmd::Export);
                }
                let right_start = ui.cursor().right();
                self.search_box(ui, s, left_end, right_start, full);
            });
        });
        // La paleta se ancla bajo la barra.
        ui.painter().hline(
            full.x_range(),
            full.bottom() - 0.5,
            Stroke::new(1.0, t.border),
        );
    }

    fn search_box(
        &mut self,
        ui: &mut Ui,
        s: &mut SharedGraphState,
        left: f32,
        right: f32,
        full: Rect,
    ) {
        let room = right - left - 16.0;
        if room < 70.0 {
            return;
        }
        let t = Tokens::of(ui);
        let w = room.min(360.0);
        // Centrado en la ventana siempre que quepa.
        let x = full
            .center()
            .x
            .clamp(left + 8.0 + w / 2.0, right - 8.0 - w / 2.0);
        let r = Rect::from_center_size(pos2(x, full.center().y), vec2(w, 26.0));
        let resp = ui.interact(r, ui.scope_id().with("search"), Sense::click());
        let line = if resp.hovered() { t.muted } else { t.border };
        let p = ui.painter();
        p.rect(
            r,
            theme::RADIUS,
            t.card,
            Stroke::new(1.0, line),
            StrokeKind::Inside,
        );
        let i = Rect::from_center_size(pos2(r.left() + 15.0, r.center().y), vec2(14.0, 14.0));
        icons::paint(p, i, Icon::Search, t.text2);
        let hint = self.t("Buscar nodos o acciones", "Search nodes or actions");
        let g = elide(
            ui,
            hint,
            egui::FontId::proportional(12.0),
            t.muted,
            w - 86.0,
        );
        p.galley(
            pos2(r.left() + 28.0, r.center().y - g.size().y / 2.0),
            g,
            t.muted,
        );
        if w > 130.0 {
            p.text(
                pos2(r.right() - 9.0, r.center().y),
                Align2::RIGHT_CENTER,
                "Ctrl+K",
                theme::mono(10.0),
                t.muted,
            );
        }
        if resp.on_hover_cursor(egui::CursorIcon::Text).clicked() {
            self.exec(s, Cmd::Palette);
        }
    }

    fn mcp_pill(&mut self, ui: &mut Ui, s: &mut SharedGraphState) {
        let t = Tokens::of(ui);
        let l = self.lang();
        let port = self
            .server
            .as_ref()
            .map_or(self.mcp.port, |s| s.addr().port());
        let (dot, state) = match (&self.server, &self.server_error) {
            (Some(_), _) => (
                t.accent_text,
                l.t("Servidor MCP activo", "MCP server running").to_owned(),
            ),
            (None, Some(e)) => (t.alert_text(), e.clone()),
            (None, None) => (
                t.muted,
                l.t("Servidor MCP desactivado", "MCP server disabled")
                    .to_owned(),
            ),
        };
        let g = ui
            .painter()
            .layout_no_wrap(format!("MCP :{port}"), theme::mono(11.0), t.text);
        let (r, resp) = ui.allocate_exact_size(vec2(g.size().x + 30.0, 24.0), Sense::click());
        let line = if resp.hovered() { t.muted } else { t.border };
        let p = ui.painter();
        p.rect(
            r,
            CornerRadius::same(12),
            t.card,
            Stroke::new(1.0, line),
            StrokeKind::Inside,
        );
        p.circle_filled(pos2(r.left() + 12.0, r.center().y), 3.5, dot);
        p.galley(
            pos2(r.left() + 20.0, r.center().y - g.size().y / 2.0),
            g,
            t.text,
        );
        if resp.on_hover_text(state).clicked() {
            self.exec(s, Cmd::Mcp);
        }
    }
}
