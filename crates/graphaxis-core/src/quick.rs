//! Entrada rápida: una relación por línea.
//!
//! `A -> B`, `A <- B`, `A -- B`, con peso opcional tras dos puntos, o columnas
//! separadas por tabulador, punto y coma o coma. Una línea con un solo nombre
//! crea un nodo suelto y las que empiezan por `#` se ignoran.

use crate::{cell::parse_number, edit::Edit, error::Msg, error::Result};

#[derive(Clone, Debug, PartialEq)]
pub enum Entry {
    Node(String),
    Edge {
        source: String,
        target: String,
        /// `None` equivale a 1.
        weight: Option<f64>,
    },
}

/// Línea interpretada, numerada desde 1.
#[derive(Clone, Debug, PartialEq)]
pub struct Line {
    pub number: usize,
    pub entry: std::result::Result<Entry, Msg>,
}

/// Quita comillas envolventes, que permiten nombres con separadores.
fn clean(s: &str) -> String {
    let s = s.trim();
    let inner = s.strip_prefix('"').and_then(|s| s.strip_suffix('"'));
    inner.map_or_else(|| s.to_owned(), |s| s.replace("\"\"", "\""))
}

/// Posición de `pat` fuera de comillas.
fn find_outside(s: &str, pat: &str) -> Option<usize> {
    let mut quoted = false;
    s.char_indices().find_map(|(i, c)| {
        quoted ^= c == '"';
        (!quoted && s[i..].starts_with(pat)).then_some(i)
    })
}

fn split_outside(s: &str, sep: char) -> Vec<&str> {
    let mut quoted = false;
    s.split(move |c| {
        quoted ^= c == '"';
        c == sep && !quoted
    })
    .collect()
}

fn weight(s: &str) -> std::result::Result<Option<f64>, Msg> {
    let s = clean(s);
    if s.is_empty() {
        return Ok(None);
    }
    match parse_number(&s).filter(|x| x.is_finite() && x.abs() <= f64::from(f32::MAX)) {
        Some(x) => Ok(Some(x)),
        None => Err(Msg::new(
            format!("«{s}» no es un peso válido"),
            format!("\"{s}\" is not a valid weight"),
        )),
    }
}

fn edge(a: &str, b: &str, w: &str) -> std::result::Result<Entry, Msg> {
    let (source, target) = (clean(a), clean(b));
    if source.is_empty() || target.is_empty() {
        return Err(Msg::new(
            "Falta uno de los extremos",
            "One of the ends is missing",
        ));
    }
    Ok(Entry::Edge {
        source,
        target,
        weight: weight(w)?,
    })
}

fn parse_line(s: &str) -> std::result::Result<Entry, Msg> {
    let arrows = [
        ("->", false),
        ("→", false),
        ("<-", true),
        ("←", true),
        ("--", false),
    ];
    let first = arrows
        .iter()
        .filter_map(|&(p, back)| Some((find_outside(s, p)?, p, back)))
        .min_by_key(|x| x.0);
    if let Some((i, p, back)) = first {
        let (a, rest) = (&s[..i], &s[i + p.len()..]);
        if arrows.iter().any(|x| find_outside(rest, x.0).is_some()) {
            return Err(Msg::new(
                "Solo se admite una relación por línea",
                "Only one relation per line is allowed",
            ));
        }
        // El peso va tras los últimos dos puntos, si lo que sigue es un número.
        let cut = rest
            .char_indices()
            .filter(|&(_, c)| c == ':')
            .map(|(i, _)| i)
            .rfind(|&i| find_outside(&rest[i..], ":") == Some(0));
        let (b, w) = match cut {
            // «A -> urn:x» es un nombre con dos puntos, no un peso erróneo.
            Some(k)
                if parse_number(rest[k + 1..].trim()).is_some()
                    || rest[..k].ends_with(' ')
                    || rest[k + 1..].starts_with(' ') =>
            {
                (&rest[..k], &rest[k + 1..])
            }
            _ => (rest, ""),
        };
        return if back { edge(b, a, w) } else { edge(a, b, w) };
    }
    let sep = ['\t', ';', ',']
        .into_iter()
        .find(|&c| split_outside(s, c).len() > 1);
    let Some(sep) = sep else {
        return Ok(Entry::Node(clean(s)));
    };
    let mut cols = split_outside(s, sep);
    // «A,B,12,5»: la coma decimal española parte el peso en dos.
    let joined;
    if sep == ',' && cols.len() == 4 && cols[2..].iter().all(|c| c.trim().parse::<u32>().is_ok()) {
        joined = format!("{}.{}", cols[2].trim(), cols[3].trim());
        cols.truncate(2);
        cols.push(&joined);
    }
    match cols[..] {
        [a, b] => edge(a, b, ""),
        [a, b, w] => edge(a, b, w),
        _ => Err(Msg::new(
            format!(
                "Hay {} columnas; se esperan origen, destino y peso",
                cols.len()
            ),
            format!(
                "Found {} columns; expected source, target and weight",
                cols.len()
            ),
        )),
    }
}

/// Interpreta el texto omitiendo líneas vacías y comentarios.
pub fn parse(text: &str) -> Vec<Line> {
    let mut v: Vec<Line> = text
        .lines()
        .enumerate()
        .filter(|(_, s)| !s.trim().is_empty() && !s.trim_start().starts_with('#'))
        .map(|(i, s)| Line {
            number: i + 1,
            // Los espacios finales sobran, pero un tabulador separa columnas.
            entry: parse_line(s.trim_matches(' ').trim_end_matches('\r')),
        })
        .collect();
    // Una cabecera de hoja de cálculo no es una relación.
    let header = |l: &Line| match &l.entry {
        Ok(Entry::Edge { source, target, .. }) => is_header(source, target),
        Err(_) => {
            let first = text.lines().nth(l.number - 1).unwrap_or_default();
            let c: Vec<&str> = first.split(['\t', ';', ',']).collect();
            c.len() > 1 && is_header(&clean(c[0]), &clean(c[1]))
        }
        Ok(Entry::Node(_)) => false,
    };
    if v.first().is_some_and(header) {
        v.remove(0);
    }
    v
}

fn is_header(a: &str, b: &str) -> bool {
    let is = |s: &str, words: &[&str]| words.contains(&s.to_lowercase().as_str());
    is(a, &["source", "origen", "from", "desde"]) && is(b, &["target", "destino", "to", "hasta"])
}

/// Añade las relaciones al lote, reutilizando los nodos que ya existan.
/// Devuelve los nodos nuevos.
pub fn add_to(e: &mut Edit, lines: &[Line]) -> Result<Vec<u32>> {
    let mut new = Vec::new();
    let mut node = |e: &mut Edit, id: &str| match e.find(id) {
        Some(u) => Ok(u),
        None => e.add_node(id, None).inspect(|&u| new.push(u)),
    };
    for l in lines {
        match &l.entry {
            Ok(Entry::Node(id)) => {
                node(e, id)?;
            }
            Ok(Entry::Edge {
                source,
                target,
                weight,
            }) => {
                let (a, b) = (node(e, source)?, node(e, target)?);
                e.add_edge(a, b, weight.unwrap_or(1.0))?;
            }
            Err(_) => {}
        }
    }
    Ok(new)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn one(s: &str) -> std::result::Result<Entry, Msg> {
        let v = parse(s);
        assert_eq!(v.len(), 1, "{s}");
        v[0].entry.clone()
    }

    fn e(a: &str, b: &str, w: Option<f64>) -> std::result::Result<Entry, Msg> {
        Ok(Entry::Edge {
            source: a.into(),
            target: b.into(),
            weight: w,
        })
    }

    #[test]
    fn every_syntax() {
        assert_eq!(one("A -> B"), e("A", "B", None));
        assert_eq!(one("  Ana Ruiz->Luis  "), e("Ana Ruiz", "Luis", None));
        assert_eq!(one("A <- B"), e("B", "A", None));
        assert_eq!(one("A -- B"), e("A", "B", None));
        assert_eq!(one("A → B : 3"), e("A", "B", Some(3.0)));
        assert_eq!(one("A -> B : 12.5"), e("A", "B", Some(12.5)));
        assert_eq!(one("A -> B:12,5"), e("A", "B", Some(12.5)));
        assert_eq!(one("A -> urn:x"), e("A", "urn:x", None));
        assert_eq!(one("A,B"), e("A", "B", None));
        assert_eq!(one("A, B, 7"), e("A", "B", Some(7.0)));
        assert_eq!(one("A,B,12,5"), e("A", "B", Some(12.5)));
        assert_eq!(one("A;B;1,5"), e("A", "B", Some(1.5)));
        assert_eq!(one("A\tB, S.L.\t-2"), e("A", "B, S.L.", Some(-2.0)));
        assert_eq!(one("\"a -> b\" -> \"c, d\""), e("a -> b", "c, d", None));
        assert_eq!(one("solo"), Ok(Entry::Node("solo".into())));
        assert_eq!(one("a-b -> c"), e("a-b", "c", None));
    }

    #[test]
    fn errors_point_at_their_line() {
        let v = parse("# nota\nA -> B\n\nA -> \nA -> B : x\nA -> B -> C\nA,B,1,z,9\r\n");
        let bad: Vec<usize> = v
            .iter()
            .filter(|l| l.entry.is_err())
            .map(|l| l.number)
            .collect();
        assert_eq!(bad, [4, 5, 6, 7]);
        assert_eq!(v.len(), 5);
        assert_eq!(parse("source,target,weight\na,b,1\n").len(), 1);
        assert_eq!(parse("Origen\tDestino\tImporte\tX\na\tb").len(), 1);
        assert!(parse("").is_empty());
    }

    #[test]
    fn entries_reuse_existing_nodes() {
        let g = crate::templates::empty("t", true).unwrap();
        let mut x = Edit::new(&g);
        x.add_node("A", None).unwrap();
        let new = add_to(&mut x, &parse("A -> B : 2\nB -> C\nD\nA -> B")).unwrap();
        assert_eq!(new.len(), 3);
        let g = x.finish().unwrap().graph;
        assert_eq!((g.node_count(), g.edge_count()), (4, 3));
        assert_eq!(g.topo.edge_weights[0], 2.0);
    }
}
