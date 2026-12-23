//! Lienzo central: cámara, selección, etiquetas, HUD, leyenda y línea temporal.

use crate::{
    app::{App, Cmd},
    icons::{self, Icon},
    names,
    scene::Legend,
    theme::{self, Tokens, WARN},
    widgets::{self, elide, gradient, Btn, Kind},
};
use egui::{
    pos2, vec2, Align, Align2, Color32, CornerRadius, CursorIcon, FontId, Layout, Modifiers,
    PointerButton, Pos2, Rect, RichText, Sense, Stroke, StrokeKind, Ui, UiBuilder,
};
use graphaxis_algo::report::fmt_num;
use graphaxis_core::{datetime, demos::Demo};
use graphaxis_layout::TimeMode;
use graphaxis_mcp::SharedGraphState;
use graphaxis_render::{node_radius_px, pipeline::FrameParams, GraphCallback, Theme};

/// Etiquetas automáticas simultáneas como máximo.
const MAX_LABELS: usize = 60;

pub fn color(c: [u8; 3]) -> Color32 {
    Color32::from_rgb(c[0], c[1], c[2])
}

/// Contorno del color del fondo que separa el texto de nodos y aristas.
pub fn halo(p: &egui::Painter, at: Pos2, text: &std::sync::Arc<egui::Galley>, c: Color32) {
    for (x, y) in [
        (1.4, 0.0),
        (-1.4, 0.0),
        (0.0, 1.4),
        (0.0, -1.4),
        (1.0, 1.0),
        (-1.0, 1.0),
        (1.0, -1.0),
        (-1.0, -1.0),
    ] {
        p.galley_with_override_text_color(at + vec2(x, y), text.clone(), c);
    }
}

impl App {
    pub fn frame_params(&self, s: &SharedGraphState, size: [f32; 2], ppp: f32) -> FrameParams {
        FrameParams {
            camera: self.camera,
            viewport: [size[0] * ppp, size[1] * ppp],
            pixels_per_point: ppp,
            edge_alpha: s.style.edge_opacity,
            arrows: s.style.show_arrows,
            theme: Theme::new(self.settings.dark, self.accent()),
        }
    }

    pub fn canvas(&mut self, ui: &mut Ui, s: &mut SharedGraphState) {
        let rect = ui.available_rect_before_wrap();
        ui.advance_cursor_after_rect(rect);
        ui.set_clip_rect(rect.intersect(ui.clip_rect()));
        let size = [rect.width().max(1.0), rect.height().max(1.0)];
        if size != self.canvas {
            self.canvas = size;
            if self.auto_fit {
                self.fit(s);
            }
        }
        let ppp = ui.ctx().pixels_per_point();
        ui.painter().add(egui_wgpu::Callback::new_paint_callback(
            rect,
            GraphCallback {
                scene: self.scene.clone(),
                positions: self.positions.clone(),
                position_version: self.position_version,
                params: self.frame_params(s, size, ppp),
            },
        ));
        if s.graph.is_none() {
            self.welcome(ui, s, rect);
            self.notices(ui, s, rect);
            return;
        }
        self.interact(ui, s, rect);
        self.labels(ui, s, rect);
        self.show_legend(ui, s, rect);
        self.hud(ui, s, rect);
        self.notices(ui, s, rect);
    }

    /// Punto de pantalla relativo al centro del lienzo.
    fn local(rect: Rect, p: Pos2) -> [f32; 2] {
        let d = p - rect.center();
        [d.x, d.y]
    }

    fn screen(&self, rect: Rect, u: u32) -> Pos2 {
        let p = self.camera.to_screen(self.positions[u as usize]);
        rect.center() + vec2(p[0], p[1])
    }

    fn interact(&mut self, ui: &mut Ui, s: &mut SharedGraphState, rect: Rect) {
        let id = ui.scope_id().with("canvas");
        let r = ui.interact(rect, id, Sense::click_and_drag());
        let (mods, scroll, pinch) =
            ui.input(|i| (i.modifiers, i.smooth_scroll_delta(), i.zoom_delta()));
        let origin = egui::Id::unique("graphaxis-box");
        if r.drag_started_by(PointerButton::Primary) && mods.shift {
            if let Some(p) = ui.input(|i| i.pointer.press_origin()) {
                ui.data_mut(|d| d.insert_temp(origin, p));
            }
        }
        let start: Option<Pos2> = ui.data(|d| d.get_temp(origin));
        if let (Some(a), Some(b)) = (start, r.interact_pointer_pos()) {
            let area = Rect::from_two_pos(a, b).intersect(rect);
            let t = Tokens::of(ui);
            ui.painter().rect(
                area,
                2.0,
                t.accent.gamma_multiply(0.12),
                Stroke::new(1.0, t.accent),
                StrokeKind::Inside,
            );
            if r.drag_stopped() {
                ui.data_mut(|d| d.remove::<Pos2>(origin));
                self.refresh_grid();
                let lo = self.camera.to_world(Self::local(rect, area.min));
                let hi = self.camera.to_world(Self::local(rect, area.max));
                let mut hit = self.grid.in_rect(&self.positions, lo, hi);
                if mods.command {
                    hit.extend(&s.selection);
                }
                hit.sort_unstable();
                hit.dedup();
                s.selection = hit;
                s.selected_edge = None;
                s.version += 1;
            }
        } else {
            if start.is_some() && !ui.input(|i| i.pointer.any_down()) {
                ui.data_mut(|d| d.remove::<Pos2>(origin));
            }
            if r.dragged_by(PointerButton::Primary) || r.dragged_by(PointerButton::Middle) {
                let d = r.drag_delta();
                if d != egui::Vec2::ZERO {
                    self.camera.pan([d.x, d.y]);
                    self.auto_fit = false;
                }
                ui.set_cursor_icon(CursorIcon::Grabbing);
            }
        }
        self.hover = None;
        let Some(p) = r.hover_pos() else { return };
        let local = Self::local(rect, p);
        let factor = pinch * (scroll.y * 0.0035).exp();
        if (factor - 1.0).abs() > 1e-4 && !mods.shift {
            self.camera.zoom_at(local, factor);
            self.auto_fit = false;
            ui.ctx().request_repaint();
        }
        if r.dragged() {
            return;
        }
        self.refresh_grid();
        let w = self.camera.to_world(local);
        self.hover = self
            .grid
            .pick(&self.positions, &self.radii, w, self.camera.zoom, 4.0);
        if self.hover.is_some() {
            ui.set_cursor_icon(CursorIcon::PointingHand);
        }
        if r.double_clicked() {
            if let Some(u) = self.hover {
                self.exec(s, Cmd::Go(u));
            }
        } else if r.clicked() {
            let add = mods.matches_logically(Modifiers::SHIFT) || mods.command;
            if self.hover.is_none() && !add && !s.focus.is_empty() {
                self.exec(s, Cmd::Escape);
            }
            self.select(s, self.hover, add);
        } else if r.secondary_clicked() && self.hover.is_some_and(|u| !s.selection.contains(&u)) {
            self.select(s, self.hover, false);
        }
        if s.selection.is_empty() {
            return;
        }
        let l = self.lang();
        r.context_menu(|ui| {
            ui.set_min_width(210.0);
            let dropped = s.selection.iter().all(|&u| s.masks.dropped_nodes.get(u));
            let items = [
                (
                    l.t(
                        "Aislar vecinos directos (r = 1)",
                        "Isolate direct neighbours (r = 1)",
                    ),
                    Cmd::Ego(1),
                ),
                (
                    l.t(
                        "Aislar red a 2 saltos (r = 2)",
                        "Isolate 2-hop network (r = 2)",
                    ),
                    Cmd::Ego(2),
                ),
                (l.t("Fijar como origen", "Set as source"), Cmd::SetSource),
                (l.t("Fijar como destino", "Set as target"), Cmd::SetTarget),
                (
                    if dropped {
                        l.t("Restaurar nodo", "Restore node")
                    } else {
                        l.t("Simular caída", "Simulate removal")
                    },
                    Cmd::Simulate,
                ),
            ];
            for (label, cmd) in items {
                if ui.button(label).clicked() {
                    self.exec(s, cmd);
                    ui.close();
                }
            }
        });
    }

    /// Etiquetas de los nodos relevantes, sin solaparse entre sí.
    fn labels(&self, ui: &Ui, s: &SharedGraphState, rect: Rect) {
        let Some(g) = &s.graph else { return };
        let t = Tokens::of(ui);
        let p = ui.painter().with_clip_rect(rect);
        let mut boxes: Vec<Rect> = Vec::new();
        let mut forced: Vec<u32> = self.hover.into_iter().collect();
        forced.extend(s.selection.iter().take(12));
        if s.focus.nodes.len() <= 40 {
            forced.extend(&s.focus.nodes);
        }
        forced.extend(self.hover_edge_ends(s));
        let view = rect.expand(20.0);
        let place = |u: u32, strong: bool, boxes: &mut Vec<Rect>| -> bool {
            let c = self.screen(rect, u);
            if !view.contains(c) {
                return false;
            }
            let radius = node_radius_px(self.radii[u as usize], self.camera.zoom);
            let size = if strong {
                12.5
            } else {
                (radius * 0.55).clamp(10.5, 14.0)
            };
            let font = if strong {
                theme::strong(size)
            } else {
                FontId::proportional(size)
            };
            let fg = t.text;
            let galley = elide(ui, g.label(u), font, fg, 170.0);
            let at = pos2(c.x - galley.size().x / 2.0, c.y + radius + 3.0);
            let area = Rect::from_min_size(at, galley.size()).expand2(vec2(5.0, 2.0));
            if boxes.iter().any(|b| b.intersects(area)) && Some(u) != self.hover {
                return false;
            }
            if strong {
                p.rect(
                    area,
                    CornerRadius::same(4),
                    t.panel.gamma_multiply(0.92),
                    Stroke::new(1.0, t.border),
                    StrokeKind::Inside,
                );
            } else {
                halo(&p, at, &galley, t.canvas);
            }
            p.galley(at, galley, fg);
            boxes.push(area);
            true
        };
        for &u in &forced {
            if s.masks.is_node_visible(u) {
                place(u, true, &mut boxes);
            }
        }
        if let Some(u) = self.hover {
            let r = node_radius_px(self.radii[u as usize], self.camera.zoom);
            p.circle_stroke(self.screen(rect, u), r + 2.5, Stroke::new(1.5, t.text));
        }
        if !s.style.show_labels || !s.focus.is_empty() {
            return;
        }
        // Más zoom deja sitio a más etiquetas; el resto lo decide la colisión.
        let budget = ((rect.area() / 16_000.0) as usize).clamp(8, MAX_LABELS);
        let mut placed = 0;
        let mut tried = 0;
        for &u in &self.ranking {
            if placed >= budget || tried > budget * 8 {
                break;
            }
            if !s.masks.is_node_visible(u) || forced.contains(&u) {
                continue;
            }
            if !rect.contains(self.screen(rect, u)) {
                continue;
            }
            if node_radius_px(self.radii[u as usize], self.camera.zoom) < 3.2 {
                // El ranking va de mayor a menor: ninguno posterior será legible.
                break;
            }
            tried += 1;
            placed += usize::from(place(u, false, &mut boxes));
        }
    }

    fn hover_edge_ends(&self, s: &SharedGraphState) -> Vec<u32> {
        match (&s.graph, s.selected_edge) {
            (Some(g), Some(e)) => vec![
                g.topo.edge_sources[e as usize],
                g.topo.edge_targets[e as usize],
            ],
            _ => Vec::new(),
        }
    }

    fn show_legend(&self, ui: &Ui, s: &SharedGraphState, rect: Rect) {
        let Some(name) = &s.style.color_by else {
            return;
        };
        let t = Tokens::of(ui);
        let title = names::column(name, self.lang());
        let rows = match self.legend() {
            Legend::None => return,
            Legend::Categories(c) => c.len().min(8) + usize::from(c.len() > 8),
            Legend::Ramp(..) => 2,
        };
        let h = 30.0 + rows as f32 * 17.0;
        let area = Rect::from_min_size(rect.left_bottom() + vec2(12.0, -h - 12.0), vec2(172.0, h));
        let p = ui.painter();
        p.rect(
            area,
            theme::RADIUS,
            t.panel,
            Stroke::new(1.0, t.border),
            StrokeKind::Inside,
        );
        let x = area.left() + 11.0;
        let g = elide(ui, &title, theme::strong(11.0), t.text2, 150.0);
        p.galley(pos2(x, area.top() + 7.0), g, t.text2);
        let small = FontId::proportional(11.0);
        match self.legend() {
            Legend::Categories(c) => {
                for (i, (label, rgb, n)) in c.iter().take(8).enumerate() {
                    let y = area.top() + 33.0 + i as f32 * 17.0;
                    p.circle_filled(pos2(x + 4.0, y), 4.0, color(*rgb));
                    let g = elide(ui, label, small.clone(), t.text, 98.0);
                    p.galley(pos2(x + 15.0, y - g.size().y / 2.0), g, t.text);
                    p.text(
                        pos2(area.right() - 11.0, y),
                        Align2::RIGHT_CENTER,
                        n,
                        theme::mono(10.5),
                        t.text2,
                    );
                }
                if c.len() > 8 {
                    let more = format!("+{} {}", c.len() - 8, self.t("más", "more"));
                    p.text(
                        pos2(x + 15.0, area.bottom() - 13.0),
                        Align2::LEFT_CENTER,
                        more,
                        small,
                        t.muted,
                    );
                }
            }
            Legend::Ramp(v, pal) => {
                let bar = Rect::from_min_size(pos2(x, area.top() + 28.0), vec2(150.0, 8.0));
                gradient(ui, bar, |f| color(pal.sample_on(f, t.dark)));
                let date = s
                    .graph
                    .as_ref()
                    .and_then(|g| g.nodes.data(name))
                    .is_some_and(|c| matches!(**c, graphaxis_core::ColumnData::Timestamp(_)));
                let show = |x: f64| {
                    if date {
                        datetime::format_date(x as i64)
                    } else {
                        fmt_num(x)
                    }
                };
                let y = bar.bottom() + 10.0;
                for (x, a, v) in [
                    (bar.left(), Align2::LEFT_CENTER, v[0]),
                    (bar.center().x, Align2::CENTER_CENTER, v[1]),
                    (bar.right(), Align2::RIGHT_CENTER, v[2]),
                ] {
                    if !(date && a == Align2::CENTER_CENTER) {
                        p.text(pos2(x, y), a, show(v), theme::mono(10.0), t.text2);
                    }
                }
            }
            Legend::None => {}
        }
    }

    /// Superficie flotante que impide que el lienzo reciba el ratón.
    fn floating<R>(ui: &mut Ui, area: Rect, id: &str, add: impl FnOnce(&mut Ui) -> R) -> R {
        let t = Tokens::of(ui);
        ui.interact(area, ui.scope_id().with(id), Sense::click_and_drag());
        ui.painter().rect(
            area,
            CornerRadius::same(7),
            t.panel,
            Stroke::new(1.0, t.border),
            StrokeKind::Inside,
        );
        let b = UiBuilder::new()
            .id_salt(id)
            .max_rect(area.shrink2(vec2(6.0, 0.0)))
            .layout(Layout::left_to_right(Align::Center));
        let mut child = ui.new_child(b);
        child.spacing_mut().item_spacing.x = 3.0;
        add(&mut child)
    }

    fn hud(&mut self, ui: &mut Ui, s: &mut SharedGraphState, rect: Rect) {
        let l = self.lang();
        let has_time = s.timeline.is_some();
        let base = rect.bottom() - 12.0;
        if has_time {
            // Junto a la leyenda en lienzos anchos y por encima en los estrechos.
            let legend = if s.style.color_by.is_some() {
                196.0
            } else {
                12.0
            };
            let centered = rect.width() - 2.0 * legend;
            let beside = rect.width() - legend - 12.0;
            let (x, w, lift) = if centered > 380.0 {
                (rect.center().x, centered.min(720.0), 0.0)
            } else if beside > 300.0 {
                (rect.left() + legend + beside / 2.0, beside, 0.0)
            } else {
                (rect.center().x, (rect.width() - 24.0).max(200.0), 190.0)
            };
            let area = Rect::from_center_size(pos2(x, base - 26.0 - lift), vec2(w, 52.0));
            self.timeline(ui, s, area);
            self.controls(ui, s, pos2(x, area.top() - 25.0), l);
        } else {
            self.controls(ui, s, pos2(rect.center().x, base - 18.0), l);
        }
    }

    fn controls(
        &mut self,
        ui: &mut Ui,
        s: &mut SharedGraphState,
        at: Pos2,
        l: graphaxis_core::view::Lang,
    ) {
        let area = Rect::from_center_size(at, vec2(214.0, 36.0));
        let running = self.engine.as_ref().is_some_and(|e| e.status.running());
        Self::floating(ui, area, "hud", |ui| {
            let (icon, hint) = if running {
                (
                    Icon::Pause,
                    l.t("Pausar física (Espacio)", "Pause physics (Space)"),
                )
            } else {
                (
                    Icon::Play,
                    l.t("Reanudar física (Espacio)", "Resume physics (Space)"),
                )
            };
            if Btn::icon(icon)
                .active(running)
                .hint(hint)
                .show(ui)
                .clicked()
            {
                self.exec(s, Cmd::TogglePhysics);
            }
            ui.separator();
            let z = format!("{:.0} %", self.camera.zoom * 100.0);
            if Btn::new(&z)
                .kind(Kind::Ghost)
                .hint(l.t("Zoom al 100 %", "Zoom to 100 %"))
                .show(ui)
                .clicked()
            {
                let c = self.camera.center;
                self.camera.fly_to(c, 1.0);
                self.auto_fit = false;
            }
            if Btn::icon(Icon::Fit)
                .hint(l.t("Encuadrar todo (F)", "Fit to screen (F)"))
                .show(ui)
                .clicked()
            {
                self.exec(s, Cmd::Fit);
            }
            ui.separator();
            let on = s.style.show_labels;
            let text = if on { "Auto" } else { "Off" };
            if Btn::new(text)
                .with(Icon::Label)
                .kind(Kind::Ghost)
                .active(on)
                .hint(l.t("Etiquetas automáticas", "Automatic labels"))
                .show(ui)
                .clicked()
            {
                s.checkpoint("Mostrar u ocultar etiquetas", "Toggle labels");
                s.style.show_labels = !on;
                s.touch();
            }
        });
    }

    fn timeline(&mut self, ui: &mut Ui, s: &mut SharedGraphState, area: Rect) {
        let l = self.lang();
        let Some(tl) = &mut s.timeline else { return };
        let mut changed = false;
        Self::floating(ui, area, "timeline", |ui| {
            let t = Tokens::of(ui);
            let icon = if tl.playing { Icon::Pause } else { Icon::Play };
            if Btn::icon(icon)
                .active(tl.playing)
                .hint(l.t("Reproducir la línea temporal", "Play timeline"))
                .show(ui)
                .clicked()
            {
                if tl.playing {
                    tl.playing = false;
                } else {
                    tl.play();
                    changed = true;
                }
            }
            let mode = match tl.mode {
                TimeMode::Cumulative => l.t("Acumulado", "Cumulative"),
                TimeMode::Window => l.t("Ventana", "Window"),
            };
            if Btn::new(mode)
                .kind(Kind::Ghost)
                .hint(l.t(
                    "Alterna entre acumulado y ventana deslizante",
                    "Switch between cumulative and sliding window",
                ))
                .show(ui)
                .clicked()
            {
                tl.mode = if tl.mode == TimeMode::Cumulative {
                    TimeMode::Window
                } else {
                    TimeMode::Cumulative
                };
                tl.enabled = true;
                changed = true;
            }
            // Velocidades como múltiplos de recorrer todo el rango en 12,5 s.
            let speed = tl.speed / 0.08;
            if Btn::new(&format!("{speed}×"))
                .kind(Kind::Ghost)
                .hint(l.t("Velocidad", "Speed"))
                .show(ui)
                .clicked()
            {
                tl.speed = 0.08 * if speed >= 4.0 { 0.25 } else { speed * 2.0 };
            }
            let w = ui.available_width() - if tl.enabled { 30.0 } else { 0.0 };
            let (track, r) =
                ui.allocate_exact_size(vec2(w.max(60.0), 44.0), Sense::click_and_drag());
            let r = r.on_hover_cursor(CursorIcon::ResizeHorizontal);
            let p = ui.painter();
            let bars = Rect::from_min_max(track.min + vec2(4.0, 3.0), track.max - vec2(4.0, 15.0));
            let range = (tl.max - tl.min) as f64;
            let (from, to) = if tl.enabled {
                tl.span()
            } else {
                (tl.min, tl.max)
            };
            let x_of = |v: f64| bars.left() + ((v - tl.min as f64) / range) as f32 * bars.width();
            let n = (bars.width() / 4.0) as usize;
            let h = tl.index.histogram(n);
            let peak = h.iter().copied().max().unwrap_or(1).max(1) as f32;
            for (i, &c) in h.iter().enumerate() {
                let x = bars.left() + i as f32 * bars.width() / n as f32;
                let hh = (c as f32 / peak).sqrt() * bars.height();
                let mid = f64::from(i as f32 + 0.5) / n as f64 * range + tl.min as f64;
                let on = mid >= from as f64 && mid <= to as f64;
                let c = if on { t.accent } else { t.border };
                p.rect_filled(
                    Rect::from_min_max(pos2(x, bars.bottom() - hh), pos2(x + 2.8, bars.bottom())),
                    0.0,
                    c,
                );
            }
            if tl.enabled {
                let x = x_of(tl.cursor);
                p.vline(x, bars.y_range(), Stroke::new(1.5, t.text));
                p.circle_filled(pos2(x, bars.bottom()), 3.5, t.text);
            }
            let short = range < 3.0 * 86_400.0;
            let show = |v: i64| {
                if short {
                    datetime::format_iso(v)
                } else {
                    datetime::format_date(v)
                }
            };
            let y = track.bottom() - 6.0;
            p.text(
                pos2(bars.left(), y),
                Align2::LEFT_CENTER,
                show(from.max(tl.min)),
                theme::mono(10.0),
                t.text2,
            );
            p.text(
                pos2(bars.right(), y),
                Align2::RIGHT_CENTER,
                show(to),
                theme::mono(10.0),
                t.text2,
            );
            if let Some(q) = r
                .interact_pointer_pos()
                .filter(|_| r.is_pointer_button_down_on() || r.clicked())
            {
                let f = f64::from(((q.x - bars.left()) / bars.width()).clamp(0.0, 1.0));
                tl.cursor = tl.min as f64 + f * range;
                tl.enabled = true;
                tl.playing = false;
                changed = true;
            }
            if r.hovered() && tl.mode == TimeMode::Window {
                let d = ui.input(|i| i.smooth_scroll_delta().y);
                if d != 0.0 {
                    tl.window =
                        (tl.window * f64::from((d * 0.004).exp())).clamp(range * 0.005, range);
                    tl.enabled = true;
                    changed = true;
                }
                r.on_hover_text(l.t("Rueda: ancho de la ventana", "Wheel: window width"));
            }
            if tl.enabled
                && Btn::icon(Icon::Close)
                    .hint(l.t("Mostrar todo el periodo", "Show the whole period"))
                    .show(ui)
                    .clicked()
            {
                tl.enabled = false;
                tl.playing = false;
                changed = true;
            }
        });
        if changed {
            s.apply_timeline();
        }
    }

    fn notices(&mut self, ui: &mut Ui, s: &mut SharedGraphState, rect: Rect) {
        let t = Tokens::of(ui);
        let l = self.lang();
        let mut undo = false;
        let mut close = None;
        let mut y = rect.top() + 26.0;
        for (i, n) in self.notices.iter().enumerate() {
            let g = elide(
                ui,
                &n.text,
                FontId::proportional(12.0),
                t.text,
                (rect.width() - 190.0).max(80.0),
            );
            let extra = if n.mcp { 152.0 } else { 58.0 };
            let area =
                Rect::from_center_size(pos2(rect.center().x, y), vec2(g.size().x + extra, 32.0));
            Self::floating(ui, area, &format!("notice{i}"), |ui| {
                let (icon, c) = if n.error {
                    (Icon::Warning, WARN)
                } else if n.mcp {
                    (Icon::Node, t.accent)
                } else {
                    (Icon::Check, t.accent)
                };
                let (r, _) = ui.allocate_exact_size(vec2(16.0, 16.0), Sense::hover());
                icons::paint(ui.painter(), r, icon, c);
                let (r, resp) = ui.allocate_exact_size(g.size() + vec2(4.0, 0.0), Sense::hover());
                ui.painter()
                    .galley(r.min + vec2(2.0, 0.0), g.clone(), t.text);
                resp.on_hover_text(&n.text);
                if n.mcp && s.history.can_undo() {
                    undo |= Btn::new(l.t("Deshacer", "Undo"))
                        .with(Icon::Undo)
                        .kind(Kind::Ghost)
                        .height(24.0)
                        .show(ui)
                        .clicked();
                }
                if Btn::icon(Icon::Close)
                    .height(22.0)
                    .hint(l.t("Cerrar", "Close"))
                    .show(ui)
                    .clicked()
                {
                    close = Some(i);
                }
            });
            y += 38.0;
        }
        if undo {
            self.exec(s, Cmd::Undo);
            self.notices.retain(|n| !n.mcp);
        } else if let Some(i) = close {
            self.notices.remove(i);
        }
    }

    fn welcome(&mut self, ui: &mut Ui, s: &mut SharedGraphState, rect: Rect) {
        let l = self.lang();
        let t = Tokens::of(ui);
        let w = rect.width().min(560.0) - 24.0;
        let h = 440.0_f32.min(rect.height());
        let area = Rect::from_center_size(rect.center(), vec2(w, h));
        let mut ui = ui.new_child(
            UiBuilder::new()
                .max_rect(area)
                .layout(Layout::top_down(Align::Center)),
        );
        let ui = &mut ui;
        ui.add(egui::Image::new(&self.icon).fit_to_exact_size(vec2(64.0, 64.0)));
        ui.add_space(4.0);
        ui.label(RichText::new("GraphAxis").font(theme::strong(24.0)));
        ui.label(
            RichText::new(l.t(
                "Importa tus datos o arrastra un archivo aquí",
                "Import your data or drop a file here",
            ))
            .color(t.text2),
        );
        ui.add_space(10.0);
        ui.allocate_ui_with_layout(
            vec2(250.0, 32.0),
            Layout::left_to_right(Align::Center),
            |ui| {
                if Btn::new(l.t("Importar datos", "Import data"))
                    .with(Icon::Import)
                    .kind(Kind::Primary)
                    .height(32.0)
                    .show(ui)
                    .clicked()
                {
                    self.exec(s, Cmd::Import);
                }
                if Btn::new(l.t("Abrir proyecto", "Open project"))
                    .with(Icon::Open)
                    .height(32.0)
                    .show(ui)
                    .clicked()
                {
                    self.exec(s, Cmd::Open);
                }
            },
        );
        ui.add_space(14.0);
        ui.label(
            RichText::new(l.t("O explora un ejemplo", "Or explore an example")).color(t.muted),
        );
        ui.add_space(2.0);
        let gap = 8.0;
        let cell = vec2((w - gap) / 2.0, 62.0);
        for row in Demo::ALL.chunks(2) {
            ui.allocate_ui_with_layout(vec2(w, cell.y), Layout::left_to_right(Align::Min), |ui| {
                ui.spacing_mut().item_spacing.x = gap;
                for d in row {
                    let (name, about) = names::demo(*d, l);
                    let (r, resp) = ui.allocate_exact_size(cell, Sense::click());
                    let hot = resp.hovered();
                    let p = ui.painter();
                    let line = if hot { t.accent } else { t.border };
                    p.rect(
                        r,
                        theme::RADIUS,
                        if hot { t.hover } else { t.card },
                        Stroke::new(1.0, line),
                        StrokeKind::Inside,
                    );
                    p.text(
                        r.min + vec2(12.0, 10.0),
                        Align2::LEFT_TOP,
                        name,
                        theme::strong(12.5),
                        t.text,
                    );
                    let font = FontId::proportional(11.0);
                    let g = p.layout(about.to_owned(), font, t.text2, cell.x - 24.0);
                    p.galley(r.min + vec2(12.0, 28.0), g, t.text2);
                    resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, name));
                    if resp.on_hover_cursor(CursorIcon::PointingHand).clicked() {
                        self.exec(s, Cmd::Demo(*d));
                    }
                }
            });
        }
        let recent: Vec<_> = self.settings.recent.iter().take(3).cloned().collect();
        if !recent.is_empty() {
            ui.add_space(6.0);
            for p in recent {
                let name = p
                    .file_name()
                    .map(|n| n.to_string_lossy().into_owned())
                    .unwrap_or_default();
                if Btn::new(&name)
                    .with(Icon::Clock)
                    .kind(Kind::Ghost)
                    .hint(&p.to_string_lossy())
                    .show(ui)
                    .clicked()
                {
                    self.exec(s, Cmd::OpenPath(p.clone()));
                }
            }
        }
        widgets::empty(ui, "");
    }
}
