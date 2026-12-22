//! Gráfico comparativo de curvas de percolación.

use crate::{
    canvas::color,
    theme::{self, Tokens},
};
use egui::{pos2, vec2, Align2, FontId, Rect, Sense, Shape, Stroke, Ui};
use graphaxis_algo::{
    report::{strategy_color, strategy_name},
    resilience::Curve,
};
use graphaxis_core::view::Lang;

pub fn percolation(ui: &mut Ui, curves: &[Curve], l: Lang) {
    let t = Tokens::of(ui);
    let (rect, r) = ui.allocate_exact_size(vec2(ui.available_width(), 168.0), Sense::hover());
    let plot = Rect::from_min_max(rect.min + vec2(32.0, 8.0), rect.max - vec2(8.0, 32.0));
    let xmax = curves
        .iter()
        .flat_map(|c| c.points.last())
        .fold(0.01, |m: f64, p| m.max(p.0));
    let at = |x: f64, y: f64| {
        pos2(
            plot.left() + (x / xmax) as f32 * plot.width(),
            plot.bottom() - y as f32 * plot.height(),
        )
    };
    let p = ui.painter();
    let font = theme::mono(9.5);
    for i in 0..=4 {
        let f = f64::from(i) / 4.0;
        let y = at(0.0, f).y;
        p.hline(plot.x_range(), y, Stroke::new(1.0, t.border));
        p.text(
            pos2(plot.left() - 5.0, y),
            Align2::RIGHT_CENTER,
            format!("{:.0}", f * 100.0),
            font.clone(),
            t.text2,
        );
        let x = at(xmax * f, 0.0).x;
        let a = match i {
            0 => Align2::LEFT_TOP,
            4 => Align2::RIGHT_TOP,
            _ => Align2::CENTER_TOP,
        };
        p.text(
            pos2(x, plot.bottom() + 4.0),
            a,
            format!("{:.0}", xmax * f * 100.0),
            font.clone(),
            t.text2,
        );
    }
    let axis = l.t(
        "% eliminado → % en componente gigante",
        "% removed → % in giant component",
    );
    p.text(
        pos2(plot.center().x, rect.bottom()),
        Align2::CENTER_BOTTOM,
        axis,
        FontId::proportional(10.5),
        t.text2,
    );
    for c in curves {
        let pts: Vec<_> = c.points.iter().map(|&(x, y)| at(x, y)).collect();
        p.add(Shape::line(
            pts,
            Stroke::new(1.8, color(strategy_color(c.strategy))),
        ));
    }
    if let Some(m) = r.hover_pos().filter(|m| plot.contains(*m)) {
        let x = f64::from((m.x - plot.left()) / plot.width()) * xmax;
        p.vline(m.x, plot.y_range(), Stroke::new(1.0, t.muted));
        r.on_hover_ui_at_pointer(|ui| {
            ui.label(egui::RichText::new(format!("{:.1} %", x * 100.0)).font(theme::mono(11.0)));
            for c in curves {
                let i = c
                    .points
                    .partition_point(|q| q.0 < x)
                    .min(c.points.len().saturating_sub(1));
                if let Some(q) = c.points.get(i) {
                    ui.horizontal(|ui| {
                        crate::widgets::swatch(ui, color(strategy_color(c.strategy)));
                        ui.label(format!(
                            "{}: {:.1} %",
                            strategy_name(c.strategy, l),
                            q.1 * 100.0
                        ));
                    });
                }
            }
        });
    }
}
