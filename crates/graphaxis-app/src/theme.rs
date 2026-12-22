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
#[derive(Clone, Copy)]
pub struct Tokens {
    pub canvas: Color32,
    pub panel: Color32,
    pub card: Color32,
    pub hover: Color32,
    pub border: Color32,
    pub text: Color32,
    pub text2: Color32,
    pub muted: Color32,
    /// Acento sólido de botones principales.
    pub solid: Color32,
    pub solid_hover: Color32,
    /// Acento luminoso para trazos y texto.
    pub accent: Color32,
    pub selection: Color32,
}

pub const ALERT: Color32 = hex(0xB04A48);
pub const WARN: Color32 = hex(0xA8803B);
pub const ON_SOLID: Color32 = hex(0xE8F2EE);

impl Tokens {
    pub const DARK: Self = Self {
        canvas: hex(0x0B0D10),
        panel: hex(0x111418),
        card: hex(0x171B21),
        hover: hex(0x1E242C),
        border: hex(0x232A33),
        text: hex(0xE6EAF0),
        text2: hex(0x929CA8),
        muted: hex(0x5F6A77),
        solid: hex(0x0F4F3C),
        solid_hover: hex(0x15634C),
        accent: hex(0x2B8A6B),
        selection: hex(0x16382E),
    };
    pub const LIGHT: Self = Self {
        canvas: hex(0xF3F5F7),
        panel: hex(0xFFFFFF),
        card: hex(0xF8F9FB),
        hover: hex(0xEDF1F4),
        border: hex(0xD9DFE7),
        text: hex(0x141920),
        text2: hex(0x515C6B),
        muted: hex(0x86909D),
        solid: hex(0x0F4F3C),
        solid_hover: hex(0x15634C),
        accent: hex(0x0F4F3C),
        selection: hex(0xD6E8E1),
    };

    pub fn get(dark: bool) -> Self {
        if dark {
            Self::DARK
        } else {
            Self::LIGHT
        }
    }

    pub fn of(ui: &egui::Ui) -> Self {
        Self::get(ui.visuals().dark_mode)
    }

    /// Rojo sobrio legible sobre el fondo del tema.
    pub fn alert_text(&self) -> Color32 {
        if self.canvas == Self::DARK.canvas {
            hex(0xD27A77)
        } else {
            ALERT
        }
    }

    pub fn warn_text(&self) -> Color32 {
        if self.canvas == Self::DARK.canvas {
            hex(0xC9A25E)
        } else {
            hex(0x84632A)
        }
    }

    /// Acento legible como texto pequeño.
    pub fn accent_text(&self) -> Color32 {
        if self.canvas == Self::DARK.canvas {
            hex(0x55B594)
        } else {
            self.accent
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

/// Registra tipografías y estilos de ambos temas.
pub fn install(ctx: &Context) {
    ctx.set_fonts(fonts());
    for (theme, dark) in [(Theme::Dark, true), (Theme::Light, false)] {
        ctx.style_mut_of(theme, |s| {
            s.visuals = visuals(dark);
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

fn visuals(dark: bool) -> Visuals {
    let t = Tokens::get(dark);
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
    v.hyperlink_color = t.accent_text();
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
