//! Exportación de datos, imágenes e informes.

use crate::{
    app::{App, Event},
    canvas::{color, halo},
    scene::Legend,
    theme::{self, Tokens},
};
use egui::{pos2, vec2, Align2, Color32, FontId, LayerId, Pos2, Rect, Stroke, StrokeKind};
use graphaxis_algo::report::{self, ReportInput, ReportView};
use graphaxis_core::{io, view::Lang};
use graphaxis_mcp::{state::now, SharedGraphState};
use graphaxis_render::offscreen;
use std::path::PathBuf;

/// Exportación preparada, a falta de escribirla.
pub type Writer = Box<dyn FnOnce() -> graphaxis_core::Result<()> + Send>;

/// Imagen por dibujar.
pub type Shot = Box<dyn FnOnce() -> Result<offscreen::Image, String> + Send>;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Format {
    Png,
    Svg,
    Xlsx,
    NodesCsv,
    EdgesCsv,
    /// Diferencias de la comparación activa.
    ChangesCsv,
    GraphMl,
    Gexf,
    Markdown,
    Html,
}

impl Format {
    pub const ALL: [Self; 10] = [
        Self::Png,
        Self::Svg,
        Self::Html,
        Self::Markdown,
        Self::Xlsx,
        Self::NodesCsv,
        Self::EdgesCsv,
        Self::ChangesCsv,
        Self::GraphMl,
        Self::Gexf,
    ];

    pub fn name(self, l: Lang) -> &'static str {
        match self {
            Self::Png => l.t("Imagen PNG", "PNG image"),
            Self::Svg => l.t("Imagen vectorial SVG", "SVG vector image"),
            Self::Xlsx => l.t("Libro de Excel (XLSX)", "Excel workbook (XLSX)"),
            Self::NodesCsv => l.t("Nodos con métricas (CSV)", "Nodes with metrics (CSV)"),
            Self::EdgesCsv => l.t("Aristas con métricas (CSV)", "Edges with metrics (CSV)"),
            Self::ChangesCsv => l.t("Comparación (CSV)", "Comparison (CSV)"),
            Self::GraphMl => "GraphML",
            Self::Gexf => "GEXF (Gephi)",
            Self::Markdown => l.t("Informe de auditoría (Markdown)", "Audit report (Markdown)"),
            Self::Html => l.t("Informe de auditoría (HTML)", "Audit report (HTML)"),
        }
    }

    pub fn extension(self) -> &'static str {
        match self {
            Self::Png => "png",
            Self::Svg => "svg",
            Self::Xlsx => "xlsx",
            Self::NodesCsv | Self::EdgesCsv | Self::ChangesCsv => "csv",
            Self::GraphMl => "graphml",
            Self::Gexf => "gexf",
            Self::Markdown => "md",
            Self::Html => "html",
        }
    }

    /// Formatos que se piden por su extensión.
    pub fn from_extension(e: &str) -> Option<Self> {
        let known = [Self::Png, Self::Svg, Self::Html, Self::Markdown];
        known.into_iter().find(|f| f.extension() == e)
    }

    /// Sufijo del nombre propuesto, para no pisar exportaciones hermanas.
    pub fn suffix(self, l: Lang) -> &'static str {
        match self {
            Self::NodesCsv => l.t("-nodos", "-nodes"),
            Self::EdgesCsv => l.t("-aristas", "-edges"),
            Self::ChangesCsv => l.t("-cambios", "-changes"),
            Self::Markdown | Self::Html => l.t("-informe", "-report"),
            _ => "",
        }
    }
}

impl App {
    pub fn export(&mut self, s: &mut SharedGraphState, f: Format, path: PathBuf) {
        let l = self.lang();
        let Some(write) = self.writer(s, f, path.clone()) else {
            return;
        };
        self.spawn("export", move || {
            Some(match write() {
                Ok(()) => Event::Exported(path),
                Err(e) => Event::Failed("export", e.text(l)),
            })
        });
    }

    /// Reúne lo que hace falta para exportar; escribir se deja a otro hilo.
    pub fn writer(&mut self, s: &mut SharedGraphState, f: Format, path: PathBuf) -> Option<Writer> {
        let g = s.graph.clone()?;
        let l = self.lang();
        let positions = s.positions();
        let colors = self.node_colors();
        match f {
            Format::Png => {
                let shot = self.shot(s, self.png_scale() as f32);
                return Some(Box::new(move || {
                    shot().and_then(|img| img.save_png(&path)).map_err(|e| {
                        graphaxis_core::Error::invalid(
                            format!("No se pudo exportar la imagen: {e}"),
                            format!("Could not export the image: {e}"),
                        )
                    })
                }));
            }
            Format::Svg => {
                let write = self.svg(s);
                return Some(Box::new(move || Ok(std::fs::write(&path, write())?)));
            }
            Format::Xlsx => {
                let job = s.workbook_job(l)?;
                return Some(Box::new(move || job.write(&path)));
            }
            _ => {}
        }
        let views = match f {
            Format::Html | Format::Markdown => self.report_views(s, f == Format::Html),
            _ => Vec::new(),
        };
        // El informe es siempre claro.
        let a = Tokens::current(&self.ctx, false).accent_text;
        let accent = [a.r(), a.g(), a.b()];
        let (masks, seed) = (s.masks.clone(), s.seed);
        let (communities, findings) = (s.communities.clone(), s.findings.clone());
        let (impact, curves) = (s.impact.clone(), s.curves.clone());
        let compare = s.compare.clone();
        Some(Box::new(move || {
            let views: Vec<ReportView> = views
                .into_iter()
                .map(|(v, shot)| {
                    // Sin imagen, la vista sigue descrita en su tabla.
                    let png = shot.and_then(|f| f().ok()).and_then(|i| i.png().ok());
                    ReportView { png, ..v }
                })
                .collect();
            let file = || std::fs::File::create(&path).map(std::io::BufWriter::new);
            match f {
                Format::NodesCsv => io::write_nodes_csv(file()?, &g, Some(&positions)),
                Format::EdgesCsv => io::write_edges_csv(file()?, &g),
                Format::ChangesCsv => match &compare {
                    Some(c) => io::write_changes_csv(file()?, &g, &c.other, &c.result),
                    None => Ok(()),
                },
                Format::GraphMl => {
                    io::write_graphml(&path, &g, Some(&positions), colors.as_deref())
                }
                Format::Gexf => io::write_gexf(&path, &g, Some(&positions), colors.as_deref()),
                Format::Markdown | Format::Html => {
                    let view = masks.view(&g.topo);
                    let input = ReportInput {
                        graph: &g,
                        view: &view,
                        lang: l,
                        seed,
                        generated_at: now(),
                        modularity: communities.as_ref().map(|c| c.modularity),
                        communities: communities.as_ref().map_or(&[], |c| &c.info),
                        findings: &findings,
                        impact: impact.as_ref(),
                        curves: &curves,
                        views: &views,
                        compare: compare.as_ref().map(|c| (&*c.name, &*c.other, &*c.result)),
                        top: 15,
                        accent,
                    };
                    let text = if f == Format::Html {
                        report::html(&input)
                    } else {
                        report::markdown(&input)
                    };
                    Ok(std::fs::write(&path, text)?)
                }
                Format::Png | Format::Svg | Format::Xlsx => Ok(()),
            }
        }))
    }

    /// Captura lo que se ve; el dibujo se deja para otro hilo.
    pub fn shot(&self, s: &SharedGraphState, wanted: f32) -> Shot {
        let limit = self.gpu.device.limits().max_texture_dimension_2d as f32;
        let side = self.canvas[0].max(self.canvas[1]);
        // Si la GPU no admite ese tamaño, se usa el mayor posible.
        let scale = wanted.min(limit / side);
        let params = self.frame_params(s, self.canvas, scale);
        let overlay = self.overlay(s, scale);
        let (gpu, scene, pos) = (self.gpu.clone(), self.scene.clone(), self.positions.clone());
        let map = self.base_map();
        Box::new(move || {
            let mut img =
                offscreen::render(&gpu.device, &gpu.queue, &scene, &pos, map.as_ref(), &params)?;
            let top = overlay.rasterize(&gpu.device, &gpu.queue, img.width, img.height)?;
            blend(&mut img.rgba, &top);
            Ok(img)
        })
    }

    pub fn png_scale(&self) -> u32 {
        self.ctx
            .data(|d| d.get_temp(egui::Id::unique("png-scale")))
            .unwrap_or(2)
    }

    pub fn set_png_scale(&self, x: u32) {
        self.ctx
            .data_mut(|d| d.insert_temp(egui::Id::unique("png-scale"), x));
    }

    /// Vista del lienzo en SVG. La escritura se deja para otro hilo.
    pub fn svg(&self, s: &SharedGraphState) -> impl FnOnce() -> String + Send + 'static {
        let params = self.frame_params(s, self.canvas, 1.0);
        let (shapes, mut textures, ..) = self.overlay_shapes(s, 1.0);
        // En SVG el texto no usa texturas.
        textures.clear();
        let (scene, pos) = (self.scene.clone(), self.positions.clone());
        let title = s.name.clone();
        let map = self.base_map();
        move || crate::svg::document(&title, &scene, &pos, map.as_deref(), &params, &shapes)
    }

    fn overlay(&self, s: &SharedGraphState, scale: f32) -> Overlay {
        let (shapes, textures, scale, ctx) = self.overlay_shapes(s, scale);
        Overlay {
            shapes: ctx.tessellate(shapes, scale),
            textures,
            scale,
        }
    }

    /// Texto de la exportación, maquetado en un contexto propio.
    fn overlay_shapes(
        &self,
        s: &SharedGraphState,
        scale: f32,
    ) -> (
        Vec<egui::epaint::ClippedShape>,
        egui::TexturesDelta,
        f32,
        egui::Context,
    ) {
        let ctx = egui::Context::default();
        theme::install(&ctx, self.settings.accent);
        ctx.add_font_provider(std::sync::Arc::new(
            egui_system_font_provider::SystemFontProvider::new(),
        ));
        let size = vec2(self.canvas[0], self.canvas[1]);
        let screen = Rect::from_min_size(Pos2::ZERO, size);
        let mut input = egui::RawInput {
            screen_rect: Some(screen),
            ..Default::default()
        };
        if let Some(v) = input.viewports.get_mut(&egui::ViewportId::ROOT) {
            v.native_pixels_per_point = Some(scale);
        }
        let mut textures = egui::TexturesDelta::default();
        let mut out = egui::FullOutput::default();
        // Las primeras pasadas cargan tipografías y glifos de reserva; la última pinta.
        for _ in 0..3 {
            out = ctx.run_ui(input.clone(), |ui| {
                let p = ui.ctx().layer_painter(LayerId::background());
                self.paint_overlay(&p, s, screen);
            });
            textures.append(std::mem::take(&mut out.textures_delta));
        }
        (out.shapes, textures, out.pixels_per_point, ctx)
    }

    fn paint_overlay(&self, p: &egui::Painter, s: &SharedGraphState, rect: Rect) {
        let Some(g) = &s.graph else { return };
        let t = Tokens::current(&self.ctx, self.settings.dark);
        let mut boxes: Vec<Rect> = Vec::new();
        self.paint_ghosts(p, rect, &t);
        self.paint_suggestions(p, s, rect, &t);
        self.paint_map(p, rect, &t);
        if let Some(name) = self.legend_title(s) {
            let rows: Vec<(String, Color32)> = match self.legend() {
                Legend::None => Vec::new(),
                Legend::Categories(c) => c
                    .iter()
                    .take(8)
                    .map(|c| (format!("{} ({})", c.0, c.2), color(c.1)))
                    .collect(),
                Legend::Ramp(v, pal) => v
                    .iter()
                    .zip([0.0, 0.5, 1.0])
                    .map(|(v, f)| (report::fmt_num(*v), color(pal.sample_on(f, t.dark))))
                    .collect(),
            };
            if !rows.is_empty() {
                let h = 30.0 + rows.len() as f32 * 17.0;
                let area =
                    Rect::from_min_size(pos2(14.0, rect.bottom() - h - 14.0), vec2(190.0, h));
                p.rect(
                    area,
                    theme::RADIUS,
                    t.panel,
                    Stroke::new(1.0, t.border),
                    StrokeKind::Inside,
                );
                p.text(
                    area.min + vec2(11.0, 8.0),
                    Align2::LEFT_TOP,
                    name,
                    theme::strong(11.0),
                    t.text2,
                );
                for (i, (label, c)) in rows.into_iter().enumerate() {
                    let y = area.top() + 33.0 + i as f32 * 17.0;
                    p.circle_filled(pos2(area.left() + 15.0, y), 4.0, c);
                    p.with_clip_rect(area.shrink(6.0)).text(
                        pos2(area.left() + 26.0, y),
                        Align2::LEFT_CENTER,
                        label,
                        FontId::proportional(11.0),
                        t.text,
                    );
                }
                boxes.push(area);
            }
        }
        if !s.style.show_labels {
            return;
        }
        let focus = !s.focus.is_empty();
        let order: Vec<u32> = if focus {
            s.focus.nodes.clone()
        } else {
            self.ranking.clone()
        };
        for u in order {
            if boxes.len() > 70 {
                break;
            }
            let c = self.camera.to_screen(self.positions[u as usize]);
            let c = rect.center() + vec2(c[0], c[1]);
            let r = self.node_px(u);
            if !s.masks.is_node_visible(u)
                || !self.is_drawn(u)
                || !rect.contains(c)
                || (r < 3.2 && !focus)
            {
                continue;
            }
            let font = FontId::proportional((r * 0.55).clamp(10.5, 14.0));
            let g = p.layout_no_wrap(self.label_of(g, u), font, t.text);
            let area = Rect::from_min_size(pos2(c.x - g.size().x / 2.0, c.y + r + 3.0), g.size());
            if boxes.iter().any(|b| b.intersects(area.expand(3.0))) {
                continue;
            }
            halo(p, area.min, &g, t.canvas);
            p.galley(area.min, g, t.text);
            boxes.push(area);
        }
    }
}

struct Overlay {
    shapes: Vec<egui::ClippedPrimitive>,
    textures: egui::TexturesDelta,
    scale: f32,
}

impl Overlay {
    /// Dibuja el texto sobre fondo transparente (alfa premultiplicado).
    fn rasterize(
        mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        w: u32,
        h: u32,
    ) -> Result<Vec<u8>, String> {
        let format = wgpu::TextureFormat::Rgba8Unorm;
        let mut r = egui_wgpu::Renderer::new(device, format, egui_wgpu::RendererOptions::default());
        for (id, deltas) in &self.textures.set {
            for d in deltas {
                r.update_texture(device, queue, *id, d);
            }
        }
        // Las texturas ya están en la GPU: se marcan como atendidas.
        self.textures.clear();
        let screen = egui_wgpu::ScreenDescriptor {
            size_in_pixels: [w, h],
            pixels_per_point: self.scale,
        };
        offscreen::capture(device, queue, w, h, format, |enc, view| {
            let extra = r.update_buffers(device, queue, enc, &self.shapes, &screen);
            let pass = enc.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("graphaxis overlay"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT),
                        store: wgpu::StoreOp::Store,
                    },
                    depth_slice: None,
                })],
                depth_stencil_attachment: None,
                occlusion_query_set: None,
                timestamp_writes: None,
                multiview_mask: None,
            });
            r.render(&mut pass.forget_lifetime(), &self.shapes, &screen);
            extra
        })
    }
}

/// Compone `top` (premultiplicado) sobre `base`.
fn blend(base: &mut [u8], top: &[u8]) {
    for (b, t) in base
        .as_chunks_mut::<4>()
        .0
        .iter_mut()
        .zip(top.as_chunks::<4>().0)
    {
        let k = 255 - u32::from(t[3]);
        for i in 0..3 {
            b[i] = (u32::from(t[i]) + (u32::from(b[i]) * k + 127) / 255).min(255) as u8;
        }
        b[3] = 255;
    }
}
