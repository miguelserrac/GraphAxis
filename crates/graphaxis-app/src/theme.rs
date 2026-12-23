//! Identidad visual: colores, tipografías y estilo de `egui`.

use egui::{
    epaint::Shadow, style::ScrollStyle, Color32, Context, CornerRadius, FontData, FontDefinitions,
    FontFamily, FontId, Margin, Stroke, TextStyle, Theme, Vec2, Visuals,
};
use std::sync::Arc;

const fn hex(c: u32) -> Color32 {
    Color32::from_rgb((c >> 16) as u8, (c >> 8) as u8, c as u8)
}

/// Colores semánticos del tema activo.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Tokens {
    pub dark: bool,
    pub canvas: Color32,
    pub panel: Color32,
    pub card: Color32,
    pub hover: Color32,
    pub border: Color32,
    pub text: Color32,
    pub text2: Color32,
    pub muted: Color32,
    /// Acento sólido de botones principales y su texto.
    pub solid: Color32,
    pub solid_hover: Color32,
    pub on_solid: Color32,
    /// Acento para trazos, tiradores y selección del lienzo.
    pub accent: Color32,
    /// Acento legible como texto pequeño.
    pub accent_text: Color32,
    /// Fondo de lo seleccionado o activo.
    pub selection: Color32,
}

/// Color de acento elegido por el usuario; `None` es el monocromo.
pub type Accent = Option<[u8; 3]>;

/// Acentos predefinidos: nombre en español, en inglés y color.
pub const ACCENTS: [(&str, &str, Accent); 6] = [
    ("Monocromo", "Monochrome", None),
    ("Verde bosque", "Forest green", Some([0x2B, 0x8A, 0x6B])),
    ("Pizarra", "Slate", Some([0x5B, 0x7F, 0xA3])),
    ("Azul petróleo", "Petrol blue", Some([0x1F, 0x6F, 0x8B])),
    ("Ocre", "Ochre", Some([0xB0, 0x85, 0x3A])),
    ("Ciruela", "Plum", Some([0x86, 0x58, 0x8E])),
];

/// Rojo y ámbar reservados para alertas y hallazgos.
pub const ALERT: Color32 = hex(0xB04A48);
pub const WARN: Color32 = hex(0xA8803B);

/// Contraste mínimo del texto y de los trazos con su fondo (WCAG AA).
const TEXT: f32 = 4.5;
const SHAPE: f32 = 3.0;

fn luminance(c: Color32) -> f32 {
    let f = |v: u8| {
        let v = f32::from(v) / 255.0;
        if v <= 0.04045 {
            v / 12.92
        } else {
            ((v + 0.055) / 1.055).powf(2.4)
        }
    };
    0.2126 * f(c.r()) + 0.7152 * f(c.g()) + 0.0722 * f(c.b())
}

pub fn contrast(a: Color32, b: Color32) -> f32 {
    let (a, b) = (luminance(a), luminance(b));
    (a.max(b) + 0.05) / (a.min(b) + 0.05)
}

fn mix(a: Color32, b: Color32, k: f32) -> Color32 {
    let f = |x: u8, y: u8| (f32::from(x) * (1.0 - k) + f32::from(y) * k).round() as u8;
    Color32::from_rgb(f(a.r(), b.r()), f(a.g(), b.g()), f(a.b(), b.b()))
}

/// Acerca `c` a `towards` lo justo para alcanzar `min` sobre todos los fondos.
fn readable(c: Color32, towards: Color32, backs: &[Color32], min: f32) -> Color32 {
    (0..=20)
        .map(|i| mix(c, towards, i as f32 / 20.0))
        .find(|x| backs.iter().all(|b| contrast(*x, *b) >= min))
        .unwrap_or(towards)
}

impl Tokens {
    const fn neutral(dark: bool) -> Self {
        let none = Color32::TRANSPARENT;
        if dark {
            Self {
                dark,
                canvas: hex(0x0B0D10),
                panel: hex(0x111418),
                card: hex(0x171B21),
                hover: hex(0x1E242C),
                border: hex(0x232A33),
                text: hex(0xE6EAF0),
                text2: hex(0x929CA8),
                muted: hex(0x74808D),
                solid: none,
                solid_hover: none,
                on_solid: none,
                accent: none,
                accent_text: none,
                selection: none,
            }
        } else {
            Self {
                dark,
                canvas: hex(0xF3F5F7),
                panel: hex(0xFFFFFF),
                card: hex(0xF8F9FB),
                hover: hex(0xEDF1F4),
                border: hex(0xD9DFE7),
                text: hex(0x141920),
                text2: hex(0x515C6B),
                muted: hex(0x6E7885),
                solid: none,
                solid_hover: none,
                on_solid: none,
                accent: none,
                accent_text: none,
                selection: none,
            }
        }
    }

    /// Deriva todos los colores del tema a partir del acento.
    pub fn new(dark: bool, accent: Accent) -> Self {
        let mut t = Self::neutral(dark);
        let base = accent.map_or(t.text, |[r, g, b]| Color32::from_rgb(r, g, b));
        let end = if dark { Color32::WHITE } else { Color32::BLACK };
        t.solid = base;
        // Entre blanco y negro siempre hay uno con 4,5:1; se prefieren los del tema.
        t.on_solid = [Color32::WHITE, hex(0x141920)]
            .into_iter()
            .filter(|c| contrast(*c, base) >= TEXT)
            .max_by(|a, b| contrast(*a, base).total_cmp(&contrast(*b, base)))
            .unwrap_or(if contrast(Color32::WHITE, base) >= TEXT {
                Color32::WHITE
            } else {
                Color32::BLACK
            });
        // Al pasar el cursor el botón se aleja del color de su texto.
        let away = if luminance(t.on_solid) > luminance(base) {
            Color32::BLACK
        } else {
            Color32::WHITE
        };
        t.solid_hover = mix(base, away, 0.16);
        if t.solid_hover == base || contrast(t.solid_hover, base) < 1.04 {
            let back = if away == Color32::BLACK {
                Color32::WHITE
            } else {
                Color32::BLACK
            };
            t.solid_hover = mix(base, back, 0.12);
        }
        t.accent = readable(base, end, &[t.canvas, t.panel, t.card, t.hover], SHAPE);
        // Un gris neutro en monocromo y un matiz tenue del acento en los demás.
        let tint = if accent.is_none() { 0.15 } else { 0.24 };
        t.selection = (0..=10)
            .map(|i| mix(t.panel, t.accent, tint * (1.0 - i as f32 / 10.0)))
            .find(|s| contrast(t.text, *s) >= 7.0)
            .unwrap_or(t.panel);
        let backs = [t.canvas, t.panel, t.card, t.hover, t.selection];
        t.accent_text = readable(t.accent, end, &backs, TEXT);
        t
    }

    fn key() -> egui::Id {
        egui::Id::unique("graphaxis-tokens")
    }

    /// Colores vigentes en la interfaz. [`install`] es su único origen.
    pub fn of(ui: &egui::Ui) -> Self {
        Self::current(ui.ctx(), ui.visuals().dark_mode)
    }

    pub fn current(ctx: &Context, dark: bool) -> Self {
        let pair: Option<[Self; 2]> = ctx.data(|d| d.get_temp(Self::key()));
        pair.map_or_else(|| Self::new(dark, None), |p| p[usize::from(dark)])
    }

    /// Rojo sobrio legible sobre el fondo del tema.
    pub fn alert_text(&self) -> Color32 {
        if self.dark {
            hex(0xD98A87)
        } else {
            hex(0xA43F3D)
        }
    }

    pub fn warn_text(&self) -> Color32 {
        if self.dark {
            hex(0xC9A25E)
        } else {
            hex(0x7A5A22)
        }
    }
}

pub const RADIUS: CornerRadius = CornerRadius::same(5);

pub fn semibold() -> FontFamily {
    FontFamily::Name("semibold".into())
}

pub fn mono(size: f32) -> FontId {
    FontId::new(size, FontFamily::Monospace)
}

pub fn strong(size: f32) -> FontId {
    FontId::new(size, semibold())
}

/// Primer archivo disponible de la lista.
fn system_font(files: &[&str]) -> Option<FontData> {
    let mut dirs = Vec::new();
    if let Some(w) = std::env::var_os("WINDIR") {
        dirs.push(std::path::PathBuf::from(w).join("Fonts"));
    }
    if let Some(l) = std::env::var_os("LOCALAPPDATA") {
        dirs.push(std::path::PathBuf::from(l).join("Microsoft/Windows/Fonts"));
    }
    if cfg!(target_os = "linux") {
        dirs.extend(
            ["truetype/noto", "truetype/dejavu", "truetype/liberation"]
                .map(|d| std::path::Path::new("/usr/share/fonts").join(d)),
        );
    }
    let mut paths = files
        .iter()
        .flat_map(|f| dirs.iter().map(move |d| d.join(f)));
    paths.find_map(|p| std::fs::read(p).ok().map(FontData::from_owned))
}

/// Carga las tipografías del sistema y conserva las integradas como reserva.
pub fn fonts() -> FontDefinitions {
    let mut f = FontDefinitions::default();
    let base = f.families[&FontFamily::Proportional].clone();
    f.families.insert(semibold(), base);
    let sets: [(&str, FontFamily, &[&str]); 3] = [
        (
            "ui",
            FontFamily::Proportional,
            &["segoeui.ttf", "NotoSans-Regular.ttf", "DejaVuSans.ttf"],
        ),
        (
            "ui-semibold",
            semibold(),
            &[
                "seguisb.ttf",
                "segoeuib.ttf",
                "NotoSans-SemiBold.ttf",
                "NotoSans-Bold.ttf",
                "DejaVuSans-Bold.ttf",
            ],
        ),
        (
            "mono",
            FontFamily::Monospace,
            &[
                "CascadiaMono.ttf",
                "consola.ttf",
                "NotoSansMono-Regular.ttf",
                "DejaVuSansMono.ttf",
            ],
        ),
    ];
    for (name, family, files) in sets {
        if let Some(d) = system_font(files) {
            f.font_data.insert(name.into(), Arc::new(d));
            f.families.entry(family).or_default().insert(0, name.into());
        }
    }
    f
}

/// Registra tipografías, colores y estilos de ambos temas.
pub fn install(ctx: &Context, accent: Accent) {
    ctx.set_fonts(fonts());
    set_accent(ctx, accent);
}

/// Aplica el acento a todos los controles.
pub fn set_accent(ctx: &Context, accent: Accent) {
    let pair = [Tokens::new(false, accent), Tokens::new(true, accent)];
    ctx.data_mut(|d| d.insert_temp(Tokens::key(), pair));
    for (theme, dark) in [(Theme::Dark, true), (Theme::Light, false)] {
        ctx.style_mut_of(theme, |s| {
            s.visuals = visuals(&pair[usize::from(dark)]);
            let ui = FontFamily::Proportional;
            s.text_styles = [
                (TextStyle::Small, FontId::new(11.0, ui.clone())),
                (TextStyle::Body, FontId::new(12.5, ui.clone())),
                (TextStyle::Button, FontId::new(12.5, ui)),
                (TextStyle::Heading, strong(15.0)),
                (TextStyle::Monospace, mono(12.0)),
            ]
            .into();
            s.animation_time = 0.12;
            let p = &mut s.spacing;
            p.item_spacing = Vec2::new(8.0, 7.0);
            p.button_padding = Vec2::new(10.0, 4.0);
            p.interact_size = Vec2::new(36.0, 24.0);
            p.menu_margin = Margin::same(6);
            p.window_margin = Margin::same(16);
            p.slider_width = 118.0;
            p.slider_rail_height = 4.0;
            p.combo_width = 120.0;
            p.icon_width = 15.0;
            p.icon_width_inner = 9.0;
            p.icon_spacing = 7.0;
            p.tooltip_width = 320.0;
            p.scroll = ScrollStyle {
                bar_width: 7.0,
                floating_width: 3.0,
                floating_allocated_width: 8.0,
                handle_min_length: 28.0,
                foreground_color: false,
                dormant_handle_opacity: 0.35,
                active_handle_opacity: 0.6,
                interact_handle_opacity: 0.9,
                dormant_background_opacity: 0.0,
                active_background_opacity: 0.0,
                interact_background_opacity: 0.25,
                ..ScrollStyle::floating()
            };
            s.interaction.selectable_labels = false;
            s.interaction.tooltip_delay = 0.35;
        });
    }
}

fn visuals(t: &Tokens) -> Visuals {
    let dark = t.dark;
    let mut v = if dark {
        Visuals::dark()
    } else {
        Visuals::light()
    };
    v.panel_fill = t.panel;
    v.window_fill = t.panel;
    v.window_stroke = Stroke::new(1.0, t.border);
    v.window_corner_radius = CornerRadius::same(8);
    v.menu_corner_radius = CornerRadius::same(6);
    let shadow = Shadow {
        offset: [0, 6],
        blur: 22,
        spread: 0,
        color: Color32::from_black_alpha(if dark { 120 } else { 36 }),
    };
    v.window_shadow = shadow;
    v.popup_shadow = shadow;
    v.extreme_bg_color = t.card;
    v.text_edit_bg_color = Some(t.card);
    v.faint_bg_color = t.card;
    v.code.bg_color = t.card;
    v.hyperlink_color = t.accent_text;
    v.warn_fg_color = t.warn_text();
    v.error_fg_color = t.alert_text();
    v.weak_text_color = Some(t.text2);
    v.selection.bg_fill = t.selection;
    v.selection.stroke = Stroke::new(1.0, t.accent);
    v.slider_trailing_fill = true;
    v.disabled_alpha = 0.45;
    v.grid.striped = false;
    v.table.striped = false;
    let line = Stroke::new(1.0, t.border);
    let w = &mut v.widgets;
    for (x, fill, stroke, fg) in [
        (&mut w.noninteractive, t.panel, line, t.text),
        (&mut w.inactive, t.card, line, t.text),
        (&mut w.hovered, t.hover, Stroke::new(1.0, t.muted), t.text),
        (&mut w.active, t.hover, Stroke::new(1.0, t.accent), t.text),
        (&mut w.open, t.hover, Stroke::new(1.0, t.muted), t.text),
    ] {
        x.bg_fill = fill;
        x.weak_bg_fill = fill;
        x.bg_stroke = stroke;
        x.fg_stroke = Stroke::new(1.0, fg);
        x.corner_radius = RADIUS;
        x.expansion = 0.0;
    }
    // Carril y tirador de los deslizadores.
    v.widgets.inactive.bg_fill = t.border;
    v
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_accent_is_readable_in_both_themes() {
        let mut list: Vec<Accent> = ACCENTS.iter().map(|a| a.2).collect();
        for r in (0..=255u8).step_by(51) {
            for g in (0..=255u8).step_by(51) {
                for b in (0..=255u8).step_by(51) {
                    list.push(Some([r, g, b]));
                }
            }
        }
        for a in list {
            for dark in [true, false] {
                let t = Tokens::new(dark, a);
                let at = |x, y, min: f32, what: &str| {
                    assert!(
                        contrast(x, y) >= min,
                        "{what} {a:?} dark={dark}: {}",
                        contrast(x, y)
                    );
                };
                at(t.on_solid, t.solid, 4.5, "botón");
                at(t.on_solid, t.solid_hover, 4.5, "botón activo");
                for back in [t.panel, t.card, t.hover, t.selection] {
                    at(t.accent_text, back, 4.5, "acento");
                    at(t.text, back, 4.5, "texto");
                }
                at(t.accent, t.canvas, 3.0, "trazo");
                for back in [t.panel, t.card] {
                    at(t.text2, back, 4.5, "texto secundario");
                    at(t.alert_text(), back, 4.5, "alerta");
                    at(t.warn_text(), back, 4.5, "aviso");
                }
            }
        }
    }

    #[test]
    fn monochrome_uses_the_requested_colors() {
        let (d, l) = (Tokens::new(true, None), Tokens::new(false, None));
        assert_eq!((d.solid, l.solid), (hex(0xE6EAF0), hex(0x141920)));
        assert_eq!((d.on_solid, l.on_solid), (hex(0x141920), Color32::WHITE));
        for t in [d, l] {
            let s = t.selection;
            let (lo, hi) = (s.r().min(s.g()).min(s.b()), s.r().max(s.g()).max(s.b()));
            assert!(hi - lo < 12, "selección neutra: {s:?}");
        }
    }
}
