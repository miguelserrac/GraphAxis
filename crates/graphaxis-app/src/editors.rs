//! Campos que editan una copia y solo entregan el valor al confirmarlo.

use crate::{
    icons::Icon,
    theme::{self, Tokens},
    widgets::{self, menu_item, Btn},
};
use egui::{Id, Key, RichText, Stroke, StrokeKind, TextEdit, Ui};
use graphaxis_core::{view::Lang, ColumnType, Value};

/// Campo de texto con borrador propio. Devuelve el texto al pulsar Intro o salir
/// del campo si ha cambiado y es válido. `Esc` lo descarta y un texto inválido
/// se queda a la vista con su explicación.
pub fn draft_field(
    ui: &mut Ui,
    id: Id,
    shown: &str,
    hint: &str,
    width: f32,
    check: impl Fn(&str) -> Option<String>,
) -> Option<String> {
    let t = Tokens::of(ui);
    let key = id.with("draft");
    let draft: Option<String> = ui.data(|d| d.get_temp(key));
    let mut text = draft.clone().unwrap_or_else(|| shown.to_owned());
    let error = draft.as_ref().and_then(|d| check(d));
    let r = ui.add(
        TextEdit::singleline(&mut text)
            .id(id)
            .hint_text(hint)
            .desired_width(width)
            .text_color_opt(error.as_ref().map(|_| t.alert_text())),
    );
    if let Some(e) = &error {
        ui.painter().rect_stroke(
            r.rect,
            theme::RADIUS,
            Stroke::new(1.0, t.alert_text()),
            StrokeKind::Outside,
        );
        error_tip(ui, &r, e);
    }
    if r.changed() {
        ui.data_mut(|d| d.insert_temp(key, text.clone()));
    }
    if !r.lost_focus() {
        return None;
    }
    if ui.input(|i| i.key_pressed(Key::Escape)) {
        ui.data_mut(|d| d.remove::<String>(key));
        return None;
    }
    if (draft.is_none() && !r.changed()) || check(&text).is_some() {
        return None;
    }
    ui.data_mut(|d| d.remove::<String>(key));
    (text != shown).then_some(text)
}

/// Motivo del error junto al campo. Se ve siempre, no solo al pasar el cursor.
pub fn error_tip(ui: &Ui, r: &egui::Response, e: &str) {
    let c = Tokens::of(ui).alert_text();
    egui::Tooltip::always_open(
        ui.ctx().clone(),
        ui.layer_id(),
        r.id.with("error"),
        egui::PopupAnchor::from(r),
    )
    .show(|ui| ui.label(RichText::new(e).size(11.5).color(c)));
}

/// Explica qué se espera en una columna de ese tipo.
pub fn expected(ty: ColumnType, l: Lang) -> &'static str {
    match ty {
        ColumnType::Text => "",
        ColumnType::Int => l.t("Escribe un número entero", "Type a whole number"),
        ColumnType::Float => l.t("Escribe un número", "Type a number"),
        ColumnType::Bool => l.t("Escribe sí o no", "Type yes or no"),
        ColumnType::Timestamp => l.t(
            "Escribe una fecha: 2026-01-31 o 31/01/2026 12:30",
            "Type a date: 2026-01-31 or 2026-01-31 12:30",
        ),
    }
}

/// Control adecuado al tipo. `value` es `None` cuando los elementos editados
/// tienen valores distintos.
pub fn value_field(
    ui: &mut Ui,
    id: Id,
    value: Option<&Value>,
    ty: ColumnType,
    options: &[String],
    l: Lang,
) -> Option<Value> {
    let mixed = l.t("Varios", "Mixed");
    if ty == ColumnType::Bool {
        let mut on = matches!(value, Some(Value::Bool(true)));
        let label = match value {
            None => mixed,
            Some(_) if on => l.t("Sí", "Yes"),
            Some(_) => "No",
        };
        return widgets::check(ui, &mut on, label)
            .changed()
            .then_some(Value::Bool(on));
    }
    let shown = value.map(Value::text).unwrap_or_default();
    let menu = if options.is_empty() { 0.0 } else { 38.0 };
    let width = ui.available_width() - menu;
    let hint = if value.is_none() {
        mixed
    } else {
        match ty {
            ColumnType::Timestamp => "2026-01-31",
            _ => "—",
        }
    };
    let bad = |s: &str| ty.parse(s).is_none().then(|| expected(ty, l).to_owned());
    let mut out = draft_field(ui, id, &shown, hint, width, bad).and_then(|s| ty.parse(&s));
    if !options.is_empty() {
        let b = Btn::icon(Icon::Down)
            .height(22.0)
            .hint(l.t("Valores usados", "Used values"))
            .show(ui);
        egui::Popup::menu(&b).show(|ui| {
            ui.set_width(170.0);
            egui::ScrollArea::vertical()
                .max_height(260.0)
                .show(ui, |ui| {
                    for o in options {
                        if menu_item(ui, Icon::Label, o, "", false) {
                            out = Some(Value::Text(o.clone()));
                            ui.close();
                        }
                    }
                });
        });
    }
    out
}
