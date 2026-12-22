//! Iconos vectoriales sobre una retícula de 16×16.

use egui::{pos2, vec2, Color32, Painter, Pos2, Rect, Shape, Stroke};

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Icon {
    Import,
    Export,
    Open,
    Save,
    Demo,
    Search,
    Settings,
    Sun,
    Moon,
    Play,
    Pause,
    Fit,
    Label,
    Undo,
    Close,
    Check,
    Pin,
    Trash,
    Down,
    Up,
    Target,
    Bookmark,
    Warning,
    Clock,
    Copy,
    Node,
    Command,
    Panel,
    Table,
}

/// Dibuja `icon` centrado en `rect`.
pub fn paint(p: &Painter, rect: Rect, icon: Icon, color: Color32) {
    let k = rect.width().min(rect.height()) / 16.0;
    let o = rect.center() - vec2(8.0, 8.0) * k;
    let at = |x: f32, y: f32| -> Pos2 { pos2(o.x + x * k, o.y + y * k) };
    let s = Stroke::new((1.25 * k).max(1.0), color);
    let line = |pts: &[(f32, f32)]| {
        p.add(Shape::line(pts.iter().map(|&(x, y)| at(x, y)).collect(), s));
    };
    let ring = |x, y, r: f32| {
        p.circle_stroke(at(x, y), r * k, s);
    };
    let dot = |x, y, r: f32| {
        p.circle_filled(at(x, y), r * k, color);
    };
    let fill = |pts: &[(f32, f32)]| {
        let pts = pts.iter().map(|&(x, y)| at(x, y)).collect();
        p.add(Shape::convex_polygon(pts, color, Stroke::NONE));
    };
    match icon {
        Icon::Import => {
            line(&[(8.0, 2.5), (8.0, 10.0)]);
            line(&[(5.0, 7.2), (8.0, 10.2), (11.0, 7.2)]);
            line(&[(2.8, 10.5), (2.8, 13.3), (13.2, 13.3), (13.2, 10.5)]);
        }
        Icon::Export => {
            line(&[(8.0, 10.2), (8.0, 2.7)]);
            line(&[(5.0, 5.6), (8.0, 2.6), (11.0, 5.6)]);
            line(&[(2.8, 10.5), (2.8, 13.3), (13.2, 13.3), (13.2, 10.5)]);
        }
        Icon::Open => {
            line(&[
                (2.2, 12.8),
                (2.2, 3.6),
                (6.2, 3.6),
                (7.7, 5.2),
                (13.2, 5.2),
                (13.2, 7.4),
            ]);
            line(&[
                (2.2, 12.8),
                (4.4, 7.4),
                (15.0, 7.4),
                (12.8, 12.8),
                (2.2, 12.8),
            ]);
        }
        Icon::Save => {
            line(&[
                (2.7, 2.7),
                (10.8, 2.7),
                (13.3, 5.2),
                (13.3, 13.3),
                (2.7, 13.3),
                (2.7, 2.7),
            ]);
            line(&[(5.2, 2.9), (5.2, 5.9), (9.8, 5.9), (9.8, 2.9)]);
            line(&[(4.9, 13.2), (4.9, 9.0), (11.1, 9.0), (11.1, 13.2)]);
        }
        Icon::Demo | Icon::Node => {
            line(&[(4.0, 11.5), (8.0, 4.5), (12.0, 11.5), (4.0, 11.5)]);
            dot(8.0, 4.0, 2.0);
            dot(3.8, 11.8, 2.0);
            dot(12.2, 11.8, 2.0);
        }
        Icon::Search => {
            ring(7.0, 7.0, 4.2);
            line(&[(10.2, 10.2), (13.6, 13.6)]);
        }
        Icon::Settings => {
            for (y, x) in [(4.0, 10.2), (8.0, 5.4), (12.0, 9.0)] {
                line(&[(2.4, y), (x - 1.7, y)]);
                line(&[(x + 1.7, y), (13.6, y)]);
                ring(x, y, 1.7);
            }
        }
        Icon::Sun => {
            ring(8.0, 8.0, 2.8);
            for i in 0..8 {
                let (s, c) = (i as f32 * std::f32::consts::FRAC_PI_4).sin_cos();
                line(&[
                    (8.0 + c * 4.9, 8.0 + s * 4.9),
                    (8.0 + c * 6.4, 8.0 + s * 6.4),
                ]);
            }
        }
        Icon::Moon => {
            // Arco exterior y arco interior de la luna creciente.
            let arc = |cx: f32, cy: f32, r: f32, a: f32, b: f32| {
                (0..=14).map(move |i| {
                    let t = (a + (b - a) * i as f32 / 14.0).to_radians();
                    (cx + r * t.cos(), cy + r * t.sin())
                })
            };
            let mut pts: Vec<(f32, f32)> = arc(8.0, 8.0, 5.6, 5.0, 265.0).collect();
            pts.extend(arc(10.9, 5.1, 4.4, 230.0, 40.0));
            line(&pts);
        }
        Icon::Play => fill(&[(4.8, 3.0), (13.0, 8.0), (4.8, 13.0)]),
        Icon::Pause => {
            for x in [4.4, 9.2] {
                fill(&[(x, 3.2), (x + 2.4, 3.2), (x + 2.4, 12.8), (x, 12.8)]);
            }
        }
        Icon::Fit => {
            line(&[(2.6, 6.0), (2.6, 2.6), (6.0, 2.6)]);
            line(&[(10.0, 2.6), (13.4, 2.6), (13.4, 6.0)]);
            line(&[(13.4, 10.0), (13.4, 13.4), (10.0, 13.4)]);
            line(&[(6.0, 13.4), (2.6, 13.4), (2.6, 10.0)]);
            dot(8.0, 8.0, 1.6);
        }
        Icon::Label => {
            line(&[
                (2.6, 4.2),
                (9.4, 4.2),
                (13.6, 8.0),
                (9.4, 11.8),
                (2.6, 11.8),
                (2.6, 4.2),
            ]);
            dot(9.4, 8.0, 1.0);
        }
        Icon::Undo => {
            line(&[(5.8, 3.0), (2.8, 6.0), (5.8, 9.0)]);
            line(&[
                (2.9, 6.0),
                (9.4, 6.0),
                (11.9, 7.0),
                (13.0, 9.3),
                (11.9, 11.6),
                (9.4, 12.6),
                (6.0, 12.6),
            ]);
        }
        Icon::Close => {
            line(&[(4.0, 4.0), (12.0, 12.0)]);
            line(&[(12.0, 4.0), (4.0, 12.0)]);
        }
        Icon::Check => line(&[(3.0, 8.4), (6.6, 12.0), (13.0, 4.6)]),
        Icon::Pin => {
            line(&[(5.6, 2.6), (10.4, 2.6)]);
            line(&[
                (6.3, 2.6),
                (6.3, 6.8),
                (4.4, 9.2),
                (11.6, 9.2),
                (9.7, 6.8),
                (9.7, 2.6),
            ]);
            line(&[(8.0, 9.2), (8.0, 13.6)]);
        }
        Icon::Trash => {
            line(&[(3.0, 4.4), (13.0, 4.4)]);
            line(&[(6.2, 4.2), (6.2, 2.6), (9.8, 2.6), (9.8, 4.2)]);
            line(&[(4.2, 4.6), (4.9, 13.4), (11.1, 13.4), (11.8, 4.6)]);
        }
        Icon::Down => line(&[(4.0, 6.2), (8.0, 10.2), (12.0, 6.2)]),
        Icon::Up => line(&[(4.0, 9.8), (8.0, 5.8), (12.0, 9.8)]),
        Icon::Target => {
            ring(8.0, 8.0, 4.6);
            dot(8.0, 8.0, 1.5);
            for (a, b) in [
                ((8.0, 1.4), (8.0, 4.0)),
                ((8.0, 12.0), (8.0, 14.6)),
                ((1.4, 8.0), (4.0, 8.0)),
                ((12.0, 8.0), (14.6, 8.0)),
            ] {
                line(&[a, b]);
            }
        }
        Icon::Bookmark => line(&[
            (4.2, 2.6),
            (11.8, 2.6),
            (11.8, 13.4),
            (8.0, 10.2),
            (4.2, 13.4),
            (4.2, 2.6),
        ]),
        Icon::Warning => {
            line(&[(8.0, 2.4), (14.2, 13.2), (1.8, 13.2), (8.0, 2.4)]);
            line(&[(8.0, 6.4), (8.0, 9.6)]);
            dot(8.0, 11.4, 0.8);
        }
        Icon::Clock => {
            ring(8.0, 8.0, 5.6);
            line(&[(8.0, 4.6), (8.0, 8.2), (10.6, 9.6)]);
        }
        Icon::Copy => {
            line(&[
                (5.6, 5.6),
                (13.2, 5.6),
                (13.2, 13.2),
                (5.6, 13.2),
                (5.6, 5.6),
            ]);
            line(&[
                (3.6, 10.4),
                (2.8, 10.4),
                (2.8, 2.8),
                (10.4, 2.8),
                (10.4, 3.6),
            ]);
        }
        Icon::Command => {
            line(&[(3.0, 4.4), (6.6, 8.0), (3.0, 11.6)]);
            line(&[(8.4, 11.8), (13.2, 11.8)]);
        }
        Icon::Panel | Icon::Table => {
            line(&[
                (2.4, 3.0),
                (13.6, 3.0),
                (13.6, 13.0),
                (2.4, 13.0),
                (2.4, 3.0),
            ]);
            if icon == Icon::Table {
                line(&[(2.4, 9.4), (13.6, 9.4)]);
            } else {
                line(&[(9.8, 3.0), (9.8, 13.0)]);
            }
        }
    }
}
