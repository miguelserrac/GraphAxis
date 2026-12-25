//! Paneles de la ventana principal.

pub mod drawer;
pub mod inspector;
pub mod left;
pub mod places;
pub mod relations;
pub mod review;
pub mod status;
pub mod supply;
pub mod top;

use crate::{app::App, theme::Tokens};
use egui::{CentralPanel, Frame, Margin, Panel, Stroke, Ui, UiBuilder};
use graphaxis_mcp::SharedGraphState;

/// Reserva el hueco del panel sin que un contenido más ancho lo ensanche.
fn contained(ui: &mut Ui, add: impl FnOnce(&mut Ui)) {
    let area = ui.available_rect_before_wrap();
    let mut child = ui.new_child(UiBuilder::new().max_rect(area));
    child.shrink_clip_rect(area);
    add(&mut child);
    ui.advance_cursor_after_rect(area);
}

impl App {
    pub fn layout_panels(&mut self, ui: &mut Ui, s: &mut SharedGraphState) {
        let t = Tokens::of(ui);
        let frame = |x, y| {
            Frame::new()
                .fill(t.panel)
                .inner_margin(Margin::symmetric(x, y))
        };
        Panel::top("top")
            .exact_size(40.0)
            .resizable(false)
            .frame(frame(10, 0))
            .show(ui, |ui| self.top_bar(ui, s));
        Panel::bottom("status")
            .exact_size(24.0)
            .resizable(false)
            .frame(frame(10, 0))
            .show(ui, |ui| self.status_bar(ui, s));
        Panel::left("left")
            .default_size(324.0)
            .size_range(272.0..=440.0)
            .resizable(true)
            .frame(frame(0, 0))
            .show(ui, |ui| contained(ui, |ui| self.left_panel(ui, s)));
        let mut open = self.settings.inspector_open;
        Panel::right("inspector")
            .default_size(278.0)
            .size_range(240.0..=460.0)
            .resizable(true)
            .frame(frame(0, 0))
            .show_collapsible(ui, &mut open, |ui| {
                contained(ui, |ui| self.inspector(ui, s))
            });
        self.settings.inspector_open = open;
        // Sin grafo no hay tablas que mostrar y la bienvenida usa todo el alto.
        if s.graph.is_some() || !s.log.is_empty() {
            let mut open = self.settings.drawer_open;
            Panel::bottom("drawer")
                .default_size(240.0)
                .size_range(130.0..=620.0)
                .resizable(true)
                .frame(frame(0, 0))
                .show_collapsible(ui, &mut open, |ui| {
                    // Sin contenido, el panel debe conservar la altura elegida.
                    ui.set_min_height(ui.available_height());
                    self.drawer(ui, s);
                });
            self.settings.drawer_open = open;
        }
        self.settle_note(s);
        let canvas = Frame::new().fill(t.canvas).stroke(Stroke::NONE);
        CentralPanel::no_frame()
            .frame(canvas)
            .show(ui, |ui| self.canvas(ui, s));
    }
}
