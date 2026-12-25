//! Libros de Excel: lectura de una hoja como tabla y escritura con tipos.

use super::{delimited, mapping::looks_like, RawTable};
use crate::{
    columns::{ColumnData, TextBuilder, NULL_INT},
    datetime,
    error::{Error, Result},
};
use calamine::{open_workbook_auto, Data, Reader};
use rust_xlsxwriter::{Format, Workbook};
use std::{borrow::Cow, collections::HashSet, path::Path};

pub(super) const EXTENSIONS: &[&str] = &["xlsx", "xls", "xlsm", "xlsb"];

/// Filas de datos que caben en una hoja, sin contar la cabecera.
const MAX_ROWS: usize = 1_048_575;
/// Caracteres que admite una celda.
const MAX_TEXT: usize = 32_767;
/// Un número más largo perdería cifras: Excel solo guarda quince.
const MAX_INT: u64 = 1_000_000_000_000_000;
/// Día de Excel que corresponde al 1970-01-01.
const EPOCH_DAY: i64 = 25_569;
/// Antes del 1900-03-01 el calendario de Excel tiene un día de más.
const FIRST_DAY: i64 = 61;

pub fn is_workbook(path: &Path) -> bool {
    path.extension()
        .is_some_and(|e| EXTENSIONS.iter().any(|x| e.eq_ignore_ascii_case(x)))
}

fn unreadable(e: &calamine::Error) -> Error {
    Error::invalid(
        format!("No se pudo leer el libro de Excel: {e}"),
        format!("Could not read the Excel workbook: {e}"),
    )
}

/// Nombres de las hojas, en su orden.
pub fn workbook_sheets(path: &Path) -> Result<Vec<String>> {
    let book = open_workbook_auto(path).map_err(|e| unreadable(&e))?;
    Ok(book.sheet_names())
}

/// Hojas cuya cabecera se consulta como máximo.
const MAX_PEEK: usize = 12;

/// Hojas que parecen contener las aristas y los nodos: por su nombre o, si no
/// lo dice, por las cabeceras.
pub fn guess_sheets(path: &Path, names: &[String]) -> (Option<String>, Option<String>) {
    let (mut edges, mut nodes) = by_name(names);
    if names.len() > 1 && (edges.is_none() || nodes.is_none()) {
        for n in names.iter().take(MAX_PEEK) {
            if [&edges, &nodes].contains(&&Some(n.clone())) {
                continue;
            }
            let Ok(t) = read_sheet(path, n) else { continue };
            let (e, v) = looks_like(&t);
            if e && edges.is_none() {
                edges = Some(n.clone());
            } else if v && nodes.is_none() {
                nodes = Some(n.clone());
            }
        }
    }
    let edges = edges
        .or_else(|| names.iter().find(|n| nodes.as_ref() != Some(n)).cloned())
        .or_else(|| nodes.clone());
    let nodes = nodes.filter(|n| edges.as_ref() != Some(n));
    (edges, nodes)
}

fn by_name(names: &[String]) -> (Option<String>, Option<String>) {
    let find = |exact: &[&str], part: &[&str]| {
        let low = |n: &&String| n.trim().to_lowercase();
        names
            .iter()
            .find(|n| exact.contains(&&*low(n)))
            .or_else(|| {
                names
                    .iter()
                    .find(|n| part.iter().any(|k| low(n).contains(k)))
            })
            .cloned()
    };
    let nodes = find(
        &["nodos", "nodes"],
        &["nodo", "node", "entidad", "entit", "vertex", "vértice"],
    );
    let edges = find(
        &["aristas", "edges"],
        &["arista", "edge", "enlace", "link", "relaci", "relation"],
    )
    .filter(|e| nodes.as_ref() != Some(e));
    (edges, nodes)
}

/// Lee una hoja. La cabecera es la primera fila con más de una celda escrita.
pub fn read_sheet(path: &Path, name: &str) -> Result<RawTable> {
    let mut book = open_workbook_auto(path).map_err(|e| unreadable(&e))?;
    let sheets = book.sheet_names();
    if !sheets.iter().any(|s| s == name) {
        return Err(Error::invalid(
            format!("No existe la hoja «{name}». Hojas: {}", sheets.join(", ")),
            format!(
                "There is no sheet \"{name}\". Sheets: {}",
                sheets.join(", ")
            ),
        ));
    }
    let range = book.worksheet_range(name).map_err(|e| unreadable(&e))?;
    let written = |r: &[Data]| r.iter().filter(|c| !is_blank(c)).count();
    let mut rows = range.rows().skip_while(|r| written(r) == 0);
    let need = range.width().min(2);
    let mut body: Vec<&[Data]> = rows.clone().skip_while(|r| written(r) < need).collect();
    if body.is_empty() {
        body = rows.by_ref().collect();
    }
    body.retain(|r| written(r) > 0);
    let used: Vec<usize> = (0..range.width())
        .filter(|&i| body.iter().any(|r| !is_blank(&r[i])))
        .collect();
    let Some(first) = body.first().copied() else {
        return Err(Error::invalid(
            format!("La hoja «{name}» está vacía"),
            format!("Sheet \"{name}\" is empty"),
        ));
    };
    // Hay cabecera si todo lo escrito en la primera fila son textos.
    let title = |i: usize| match &first[i] {
        Data::String(s) => s.trim().to_owned(),
        _ => String::new(),
    };
    let header = used.iter().all(|&i| {
        is_blank(&first[i])
            || !title(i).is_empty() && title(i).replace(',', ".").parse::<f64>().is_err()
    }) && !(used.len() == 2 && title(used[0]) == title(used[1]));
    let data = if header { &body[1..] } else { &body[..] };
    let mut seen = HashSet::new();
    let names = used
        .iter()
        .enumerate()
        .map(|(k, &i)| {
            let base = match title(i) {
                t if header && !t.is_empty() => t,
                _ => format!("col{}", k + 1),
            };
            let mut n = base.clone();
            let mut j = 2;
            while !seen.insert(n.clone()) {
                n = format!("{base} ({j})");
                j += 1;
            }
            n
        })
        .collect();
    let cols = used.iter().map(|&i| column(data, i)).collect();
    Ok(RawTable { names, cols })
}

fn is_blank(c: &Data) -> bool {
    match c {
        Data::Empty | Data::Error(_) => true,
        Data::String(s) => s.trim().is_empty(),
        _ => false,
    }
}

/// Fecha en segundos epoch; `None` si es solo una hora o una duración.
fn date(c: &Data) -> Option<i64> {
    match c {
        Data::DateTime(d) if d.is_datetime() && d.as_f64() >= 1.0 => {
            let (y, m, d, h, min, s, ms) = d.to_ymd_hms_milli();
            let day = datetime::days_from_civil(y.into(), m.into(), d.into());
            let secs = i64::from(h) * 3600 + i64::from(min) * 60 + i64::from(s);
            Some(day * 86_400 + secs + i64::from(ms >= 500))
        }
        Data::DateTimeIso(s) => datetime::parse_timestamp(s),
        _ => None,
    }
}

fn number(c: &Data) -> Option<f64> {
    match c {
        Data::Int(v) => Some(*v as f64),
        Data::Float(v) => Some(*v),
        Data::DateTime(d) if d.is_duration() => Some(d.as_f64()),
        _ => None,
    }
}

fn text(c: &Data) -> String {
    if let Some(t) = date(c) {
        return datetime::format_iso(t);
    }
    match c {
        // Un identificador numérico no debe acabar en «.0».
        Data::Float(v) if v.trunc() == *v && v.abs() < 1e15 => format!("{v:.0}"),
        Data::Bool(v) => v.to_string(),
        Data::DateTime(d) if d.is_datetime() => {
            let s = (d.as_f64() * 86_400.0).round() as i64;
            format!("{:02}:{:02}:{:02}", s / 3600, s / 60 % 60, s % 60)
        }
        Data::String(s) => s.trim().to_owned(),
        Data::Empty | Data::Error(_) => String::new(),
        c => c.to_string(),
    }
}

/// Columna con el tipo de sus celdas; si están mezclados, como texto.
fn column(rows: &[&[Data]], i: usize) -> ColumnData {
    let cells = || rows.iter().map(|r| &r[i]);
    let written = || cells().filter(|c| !is_blank(c));
    if written().next().is_some() {
        if written().all(|c| number(c).is_some()) {
            let v: Vec<Option<f64>> = cells().map(number).collect();
            let whole = |x: &f64| x.trunc() == *x && x.abs() < 9e15;
            return if v.iter().flatten().all(whole) {
                let int = |x: Option<f64>| x.map_or(NULL_INT, |x| x as i64);
                ColumnData::Int64(v.into_iter().map(int).collect())
            } else {
                ColumnData::Float64(v.into_iter().map(|x| x.unwrap_or(f64::NAN)).collect())
            };
        }
        if written().all(|c| date(c).is_some()) {
            return ColumnData::Timestamp(cells().map(|c| date(c).unwrap_or(NULL_INT)).collect());
        }
    }
    let mut b = TextBuilder::default();
    for c in cells() {
        let s = text(c);
        b.push(Some(&*s).filter(|s| !s.is_empty()));
    }
    // Números y fechas guardados como texto, también con coma decimal.
    delimited::infer(b.finish(), true)
}

/// Hoja por escribir.
pub struct Sheet<'a> {
    pub name: String,
    pub cols: Vec<(String, Cow<'a, ColumnData>)>,
}

impl<'a> Sheet<'a> {
    pub fn new(name: &str) -> Self {
        Self {
            name: name.into(),
            cols: Vec::new(),
        }
    }

    pub fn push(&mut self, name: &str, data: Cow<'a, ColumnData>) {
        self.cols.push((name.into(), data));
    }

    pub fn texts(&mut self, name: &str, cells: impl Iterator<Item = String>) {
        let mut b = TextBuilder::default();
        for s in cells {
            b.push(Some(&*s).filter(|s| !s.is_empty()));
        }
        self.push(name, Cow::Owned(ColumnData::Text(b.finish())));
    }

    pub fn numbers(&mut self, name: &str, cells: impl Iterator<Item = f64>) {
        self.push(name, Cow::Owned(ColumnData::Float64(cells.collect())));
    }
}

/// Escribe un libro `.xlsx`. Los textos se guardan siempre como texto: uno que
/// empiece por «=» nunca se convierte en fórmula.
pub fn write_workbook(path: &Path, sheets: &[Sheet<'_>]) -> Result<()> {
    let fail = |e: rust_xlsxwriter::XlsxError| {
        Error::invalid(
            format!("No se pudo escribir el libro de Excel: {e}"),
            format!("Could not write the Excel workbook: {e}"),
        )
    };
    let mut book = Workbook::new();
    for s in sheets {
        let rows = s.cols.first().map_or(0, |c| c.1.len());
        // Lo que no cabe en una hoja sigue en otra.
        for part in 0..rows.div_ceil(MAX_ROWS).max(1) {
            let from = part * MAX_ROWS;
            let to = rows.min(from + MAX_ROWS);
            let name = match part {
                0 => s.name.clone(),
                p => format!("{} ({})", s.name, p + 1),
            };
            write_part(book.add_worksheet(), &name, s, from, to).map_err(fail)?;
        }
    }
    book.save(path).map_err(fail)
}

fn write_part(
    w: &mut rust_xlsxwriter::Worksheet,
    name: &str,
    s: &Sheet<'_>,
    from: usize,
    to: usize,
) -> std::result::Result<(), rust_xlsxwriter::XlsxError> {
    let bold = Format::new().set_bold();
    let day = Format::new().set_num_format("yyyy-mm-dd");
    let moment = Format::new().set_num_format("yyyy-mm-dd hh:mm:ss");
    w.set_name(name)?;
    for (c, (title, data)) in s.cols.iter().enumerate() {
        let c = c as u16;
        w.write_string_with_format(0, c, clip(title), &bold)?;
        let mut width = title.chars().count() + 2;
        let whole_days = match &**data {
            ColumnData::Timestamp(v) => v.iter().all(|t| *t == NULL_INT || t % 86_400 == 0),
            _ => false,
        };
        for i in from..to {
            let (r, row) = ((i - from + 1) as u32, i as u32);
            if data.is_null(row) {
                continue;
            }
            match &**data {
                ColumnData::Int64(v) if v[i].unsigned_abs() < MAX_INT => {
                    w.write_number(r, c, v[i] as f64)?;
                }
                ColumnData::Float64(v) if v[i].is_finite() => {
                    w.write_number(r, c, v[i])?;
                }
                ColumnData::Bool(b) => {
                    w.write_boolean(r, c, b.get(row))?;
                }
                ColumnData::Timestamp(v) if v[i] >= (FIRST_DAY - EPOCH_DAY) * 86_400 => {
                    let serial = v[i] as f64 / 86_400.0 + EPOCH_DAY as f64;
                    let f = if whole_days { &day } else { &moment };
                    w.write_number_with_format(r, c, serial, f)?;
                    width = width.max(if whole_days { 11 } else { 20 });
                }
                ColumnData::Text(t) => {
                    let x = t.get(row).unwrap_or_default();
                    if r < 200 {
                        width = width.max(x.chars().count() + 1);
                    }
                    w.write_string(r, c, clip(x))?;
                }
                d => {
                    w.write_string(r, c, clip(&d.text(row)))?;
                }
            }
        }
        w.set_column_width(c, width.min(48) as f64)?;
    }
    w.set_freeze_panes(1, 0)?;
    if !s.cols.is_empty() && to > from {
        w.autofilter(0, 0, (to - from) as u32, s.cols.len() as u16 - 1)?;
    }
    Ok(())
}

/// Recorta lo que no cabe en una celda y lo indica.
fn clip(s: &str) -> Cow<'_, str> {
    if s.len() <= MAX_TEXT || s.encode_utf16().count() <= MAX_TEXT {
        return Cow::Borrowed(s);
    }
    let mut left = MAX_TEXT - 4;
    let short: String = s
        .chars()
        .take_while(|c| {
            let n = c.len_utf16();
            let fits = n <= left;
            left = left.saturating_sub(n);
            fits
        })
        .collect();
    Cow::Owned(short + " […]")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn round(sheets: &[Sheet<'_>], name: &str) -> RawTable {
        let d = tempfile::tempdir().unwrap();
        let p = d.path().join("t.xlsx");
        write_workbook(&p, sheets).unwrap();
        read_sheet(&p, name).unwrap()
    }

    #[test]
    fn types_survive_a_round_trip() {
        let mut s = Sheet::new("Datos");
        let own = |c| Cow::Owned(c);
        s.texts(
            "texto",
            ["=1+1", "+34 600", "00123"].map(String::from).into_iter(),
        );
        s.push("entero", own(ColumnData::Int64(vec![1, NULL_INT, -7])));
        s.numbers("decimal", [0.1, f64::NAN, 2.5e-9].into_iter());
        let days = vec![0, NULL_INT, 1_709_251_199];
        s.push("fecha", own(ColumnData::Timestamp(days.clone())));
        let flags = crate::BitSet::from_indices(3, [1]);
        s.push("bool", own(ColumnData::Bool(flags.clone())));
        let t = round(&[Sheet::new("Vacía"), s], "Datos");
        assert_eq!(t.names, ["texto", "entero", "decimal", "fecha", "bool"]);
        // Sigue siendo el texto «=1+1», no el número 2.
        assert_eq!(t.cols[0].text(0), "=1+1");
        assert_eq!(t.cols[0].text(2), "00123");
        assert_eq!(t.cols[1], ColumnData::Int64(vec![1, NULL_INT, -7]));
        assert_eq!(
            (t.cols[2].num(0), t.cols[2].num(2)),
            (Some(0.1), Some(2.5e-9))
        );
        assert!(t.cols[2].is_null(1));
        assert_eq!(t.cols[3], ColumnData::Timestamp(days));
        assert_eq!(t.cols[4], ColumnData::Bool(flags));
    }

    #[test]
    fn long_numbers_and_old_dates_are_kept_as_text() {
        let mut s = Sheet::new("a");
        let (iban, old) = (9_121_000_418_450_200_051, -3_000_000_000);
        s.push("n", Cow::Owned(ColumnData::Int64(vec![iban])));
        s.push("f", Cow::Owned(ColumnData::Timestamp(vec![old])));
        let t = round(&[s], "a");
        assert_eq!(t.cols[0], ColumnData::Int64(vec![iban]));
        assert_eq!(t.cols[1], ColumnData::Timestamp(vec![old]));
    }

    #[test]
    fn titles_blank_rows_and_repeated_headers() {
        let d = tempfile::tempdir().unwrap();
        let p = d.path().join("t.xlsx");
        let mut b = Workbook::new();
        let w = b.add_worksheet();
        w.write_string(1, 1, "Informe de pagos").unwrap();
        for (i, x) in ["origen", "destino", "importe", "importe"]
            .iter()
            .enumerate()
        {
            w.write_string(3, i as u16 + 1, *x).unwrap();
        }
        for r in [4, 6] {
            w.write_number(r, 1, 7).unwrap();
            w.write_string(r, 2, "B").unwrap();
            w.write_string(r, 3, "1.234,50").unwrap();
        }
        w.write_number(4, 4, 3).unwrap();
        b.save(&p).unwrap();
        let t = read_sheet(&p, "Sheet1").unwrap();
        assert_eq!(t.names, ["origen", "destino", "importe", "importe (2)"]);
        assert_eq!((t.rows(), t.cols[0].text(1)), (2, "7".into()));
        assert_eq!(t.cols[2], ColumnData::Float64(vec![1234.5; 2]));
        assert_eq!(t.cols[3], ColumnData::Int64(vec![3, NULL_INT]));
        assert!(read_sheet(&p, "Otra").is_err());
    }

    #[test]
    fn sheets_are_guessed_by_name_and_headers() {
        let d = tempfile::tempdir().unwrap();
        let p = d.path().join("t.xlsx");
        let sheet = |n: &str, cols: &[&str]| {
            let mut s = Sheet::new(n);
            for c in cols {
                s.texts(c, ["a".to_owned()].into_iter());
            }
            s
        };
        let book = [
            sheet("Resumen", &["total"]),
            sheet("Empresas", &["código", "nombre"]),
            sheet("Pagos", &["Origen", "Destino"]),
        ];
        write_workbook(&p, &book).unwrap();
        let g = |v: &[&str]| guess_sheets(&p, &v.iter().map(|s| s.to_string()).collect::<Vec<_>>());
        let some = |s: &str| Some(s.to_owned());
        assert_eq!(g(&["Nodos", "Aristas"]), (some("Aristas"), some("Nodos")));
        let found = (some("Pagos"), some("Empresas"));
        assert_eq!(g(&["Resumen", "Empresas", "Pagos"]), found);
        assert_eq!(g(&["Hoja1"]), (some("Hoja1"), None));
        assert_eq!(
            g(&["Pagos", "Entidades"]),
            (some("Pagos"), some("Entidades"))
        );
        assert_eq!(g(&["Nodes"]), (some("Nodes"), None));
        assert_eq!(g(&[]), (None, None));
    }

    #[test]
    fn oversized_text_is_cut_and_marked() {
        let long = "ñ".repeat(40_000);
        let c = clip(&long);
        assert!(c.ends_with(" […]") && c.encode_utf16().count() <= MAX_TEXT);
        assert_eq!(clip("corto"), "corto");
    }
}
