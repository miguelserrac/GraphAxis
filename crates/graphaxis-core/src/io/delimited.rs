//! CSV y TSV.

use super::RawTable;
use crate::{
    columns::{decimal_comma, ColumnData, TextBuilder, TextColumn},
    compare::{Change, Comparison},
    edit::On,
    error::{Error, Result},
    graph::Graph,
    table::Table,
};
use std::{
    io::{Read, Write},
    path::Path,
};

/// Delimitador más consistente entre las primeras líneas no vacías.
fn detect_delimiter(sample: &str) -> u8 {
    let count = |line: &str, d: char| {
        let mut quoted = false;
        line.chars()
            .filter(|&c| {
                if c == '"' {
                    quoted = !quoted;
                }
                c == d && !quoted
            })
            .count()
    };
    let lines: Vec<&str> = sample.lines().filter(|l| !l.is_empty()).take(20).collect();
    let mut best = (0, b',');
    for d in [',', ';', '\t', '|'] {
        let n = lines.first().map_or(0, |l| count(l, d));
        let steady = lines.iter().filter(|l| count(l, d) == n).count();
        if n > 0 && n * steady > best.0 {
            best = (n * steady, d as u8);
        }
    }
    best.1
}

/// Lee texto delimitado autodetectando delimitador, cabecera y tipos.
pub fn read_delimited(path: &Path) -> Result<RawTable> {
    let mut bytes = Vec::new();
    std::fs::File::open(path)?.read_to_end(&mut bytes)?;
    // Los CSV exportados en Windows suelen venir en Latin-1.
    let text = match String::from_utf8(bytes) {
        Ok(s) => s,
        Err(e) => e.into_bytes().iter().map(|&b| b as char).collect(),
    };
    parse_delimited(text.strip_prefix('\u{feff}').unwrap_or(&text))
}

pub(crate) fn parse_delimited(text: &str) -> Result<RawTable> {
    let mut end = text.len().min(65_536);
    while !text.is_char_boundary(end) {
        end -= 1;
    }
    let delim = detect_delimiter(&text[..end]);
    let mut reader = csv::ReaderBuilder::new()
        .delimiter(delim)
        .has_headers(false)
        .flexible(true)
        .from_reader(text.as_bytes());
    let mut rec = csv::StringRecord::new();
    if !reader.read_record(&mut rec)? {
        return Err(Error::invalid("El archivo está vacío", "The file is empty"));
    }
    // Hay cabecera si ninguna celda es numérica ni está vacía y no se repiten.
    let cells: Vec<String> = rec.iter().map(|s| s.trim().to_owned()).collect();
    let mut uniq = cells.clone();
    uniq.sort();
    uniq.dedup();
    let header = uniq.len() == cells.len()
        && cells.iter().filter(|c| c.is_empty()).count() <= 1
        && cells
            .iter()
            .all(|c| c.replace(',', ".").parse::<f64>().is_err());
    let mut names: Vec<String> = if header {
        cells
    } else {
        (1..=cells.len()).map(|i| format!("col{i}")).collect()
    };
    for (i, n) in names.iter_mut().enumerate() {
        if n.is_empty() {
            *n = format!("col{}", i + 1);
        }
    }
    let mut builders: Vec<TextBuilder> = names.iter().map(|_| TextBuilder::default()).collect();
    let mut push = |rec: &csv::StringRecord| {
        for (i, b) in builders.iter_mut().enumerate() {
            let v = rec.get(i).map(str::trim).filter(|s| !s.is_empty());
            b.push(v);
        }
    };
    if !header {
        push(&rec);
    }
    while reader.read_record(&mut rec)? {
        push(&rec);
    }
    let cols = builders
        .into_iter()
        .map(|b| infer(b.finish(), delim != b','))
        .collect();
    Ok(RawTable { names, cols })
}

pub(super) fn infer(col: TextColumn, comma_decimals: bool) -> ColumnData {
    match col.infer() {
        ColumnData::Text(t) if comma_decimals && t.pool_len() > 0 => {
            let ok = (0..t.pool_len() as u32)
                .all(|c| decimal_comma(t.pool(c)).is_some() || t.pool(c).parse::<f64>().is_ok());
            if !ok {
                return ColumnData::Text(t);
            }
            ColumnData::Float64(
                t.iter()
                    .map(|s| {
                        s.and_then(|s| {
                            decimal_comma(s)
                                .unwrap_or_else(|| s.to_owned())
                                .parse()
                                .ok()
                        })
                        .unwrap_or(f64::NAN)
                    })
                    .collect(),
            )
        }
        c => c,
    }
}

fn write_table<W: Write>(
    out: W,
    fixed: &[&str],
    table: &Table,
    skip: &[&str],
    mut row: impl FnMut(u32) -> Vec<String>,
) -> Result<()> {
    let mut w = csv::Writer::from_writer(out);
    let cols: Vec<_> = table
        .columns()
        .iter()
        .filter(|c| !skip.contains(&&*c.name))
        .collect();
    w.write_record(fixed.iter().copied().chain(cols.iter().map(|c| &*c.name)))?;
    for i in 0..table.len() as u32 {
        let mut r = row(i);
        r.extend(cols.iter().map(|c| c.data.text(i)));
        w.write_record(&r)?;
    }
    w.flush()?;
    Ok(())
}

/// Exporta nodos con atributos, posiciones y métricas.
pub fn write_nodes_csv<W: Write>(out: W, g: &Graph, pos: Option<&[[f32; 2]]>) -> Result<()> {
    write_table(
        out,
        &["id", "label", "x", "y"],
        &g.nodes,
        &["id", "label", "x", "y"],
        |u| {
            let p = pos.and_then(|p| p.get(u as usize));
            vec![
                g.id(u).to_owned(),
                g.label(u).to_owned(),
                p.map_or(String::new(), |p| p[0].to_string()),
                p.map_or(String::new(), |p| p[1].to_string()),
            ]
        },
    )
}

/// Exporta aristas con atributos y métricas.
pub fn write_edges_csv<W: Write>(out: W, g: &Graph) -> Result<()> {
    write_table(
        out,
        &["source", "target", "weight"],
        &g.edges,
        &["source", "target", "weight"],
        |e| {
            let e = e as usize;
            vec![
                g.id(g.topo.edge_sources[e]).to_owned(),
                g.id(g.topo.edge_targets[e]).to_owned(),
                g.topo.edge_weights[e].to_string(),
            ]
        },
    )
}

/// Exporta una comparación, con una fila por dato cambiado.
pub fn write_changes_csv<W: Write>(out: W, now: &Graph, old: &Graph, c: &Comparison) -> Result<()> {
    let mut w = csv::Writer::from_writer(out);
    w.write_record([
        "change", "element", "id", "source", "target", "field", "before", "after",
    ])?;
    for i in &c.items {
        let g = if i.change == Change::Removed {
            old
        } else {
            now
        };
        let (kind, ends) = match i.on {
            On::Nodes => ("node", [g.id(i.row), "", ""]),
            On::Edges => {
                let e = i.row as usize;
                let (a, b) = (g.topo.edge_sources[e], g.topo.edge_targets[e]);
                ("edge", ["", g.id(a), g.id(b)])
            }
        };
        let mut row = |field: &str, before: &str, after: &str| {
            w.write_record([
                i.change.key(),
                kind,
                ends[0],
                ends[1],
                ends[2],
                field,
                before,
                after,
            ])
        };
        if i.fields.is_empty() {
            row("", "", "")?;
        }
        for f in &i.fields {
            row(&f.name, &f.before.text(), &f.after.text())?;
        }
    }
    w.flush()?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn semicolon_with_decimal_comma() {
        let t = parse_delimited("origen;destino;importe\nA;B;1.234,50\nB;C;2\n").unwrap();
        assert_eq!(t.names, ["origen", "destino", "importe"]);
        assert_eq!(t.cols[2], ColumnData::Float64(vec![1234.5, 2.0]));
    }

    #[test]
    fn headerless_tabs_and_missing_cells() {
        let t = parse_delimited("1\t2\t0.5\n2\t3\n").unwrap();
        assert_eq!(t.names, ["col1", "col2", "col3"]);
        assert_eq!(t.rows(), 2);
        assert!(t.cols[2].is_null(1));
    }

    #[test]
    fn changes_have_one_row_per_field() {
        let g = |w: f32, last: &str| {
            let mut b = crate::GraphBuilder::new("t", true);
            let (x, y, z) = (b.node("a,1"), b.node("b"), b.node(last));
            b.edge(x, y, w);
            b.edge(y, z, 1.0);
            b.finish(vec![], vec![]).unwrap()
        };
        let (now, old) = (g(2.5, "c"), g(1.0, "d"));
        let c = crate::compare::compare(&now, &old);
        let mut out = Vec::new();
        write_changes_csv(&mut out, &now, &old, &c).unwrap();
        assert_eq!(
            String::from_utf8(out).unwrap(),
            "change,element,id,source,target,field,before,after\n\
             added,node,c,,,,,\n\
             removed,node,d,,,,,\n\
             added,edge,,b,c,,,\n\
             removed,edge,,b,d,,,\n\
             modified,edge,,\"a,1\",b,weight,1,2.5\n"
        );
    }

    #[test]
    fn quoted_delimiters() {
        let t = parse_delimited("source,target,note\na,b,\"x, y; z\"\nb,c,\"q\"\n").unwrap();
        assert_eq!(t.cols[2].text(0), "x, y; z");
    }
}
