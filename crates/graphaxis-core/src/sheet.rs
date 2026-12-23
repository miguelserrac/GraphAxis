//! Escritura de celdas y rangos copiados de una hoja de cálculo.

use crate::{
    edit::{Edit, On},
    error::{Error, Msg, Result},
    Value,
};

/// Columna de la tabla en la que se escribe.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum Field {
    Id,
    Source,
    Target,
    Weight,
    Attribute(String),
    /// Métrica calculada: solo lectura.
    Metric(String),
}

impl Field {
    pub fn editable(&self) -> bool {
        !matches!(self, Self::Metric(_))
    }
}

/// Divide el texto del portapapeles en filas y celdas. Las hojas de cálculo
/// entrecomillan las celdas con saltos de línea, tabuladores o comillas.
pub fn grid(text: &str) -> Vec<Vec<String>> {
    let mut rows = vec![vec![String::new()]];
    let mut it = text.chars().peekable();
    let mut quoted = false;
    let mut start = true;
    while let Some(c) = it.next() {
        let row = rows.last_mut().expect("siempre hay una fila");
        let cell = row.last_mut().expect("siempre hay una celda");
        match c {
            '"' if quoted => {
                if it.peek() == Some(&'"') {
                    it.next();
                    cell.push('"');
                } else {
                    quoted = false;
                }
            }
            '"' if start => quoted = true,
            _ if quoted => cell.push(c),
            '\t' => {
                row.push(String::new());
                start = true;
                continue;
            }
            '\n' => {
                rows.push(vec![String::new()]);
                start = true;
                continue;
            }
            '\r' => {}
            _ => cell.push(c),
        }
        start = false;
    }
    // El salto final de una hoja de cálculo no es una fila más.
    if rows.len() > 1 && rows.last().is_some_and(|r| r.len() == 1 && r[0].is_empty()) {
        rows.pop();
    }
    rows
}

fn node(e: &Edit, id: &str) -> Result<u32> {
    let id = id.trim();
    e.find(id).ok_or_else(|| {
        Error::invalid(
            format!("No existe el nodo «{id}»"),
            format!("Node \"{id}\" does not exist"),
        )
    })
}

/// Escribe el texto de una celda según el tipo de su columna.
pub fn write(e: &mut Edit, on: On, row: u32, f: &Field, text: &str) -> Result<()> {
    match f {
        Field::Id => e.rename_node(row, text.trim()),
        Field::Source => {
            let u = node(e, text)?;
            let (_, b) = e.ends(row);
            e.set_ends(row, u, b)
        }
        Field::Target => {
            let v = node(e, text)?;
            let (a, _) = e.ends(row);
            e.set_ends(row, a, v)
        }
        Field::Weight => {
            let w = crate::cell::parse_number(text).ok_or_else(|| {
                Error::invalid(
                    format!("«{text}» no es un peso válido"),
                    format!("\"{text}\" is not a valid weight"),
                )
            })?;
            e.set_weight(row, w)
        }
        Field::Attribute(c) => e.set(on, row, c, &Value::Text(text.to_owned())),
        Field::Metric(c) => Err(Error::invalid(
            format!("«{c}» es una métrica calculada y es de solo lectura"),
            format!("\"{c}\" is a computed metric and is read-only"),
        )),
    }
}

/// Pega `grid` a partir de la primera de `rows` y la primera de `fields`. Lo que
/// sobresale por abajo crea filas nuevas. Devuelve las filas creadas.
pub fn paste(
    e: &mut Edit,
    on: On,
    rows: &[u32],
    fields: &[Field],
    grid: &[Vec<String>],
) -> Result<Vec<u32>> {
    let width = grid.iter().map(Vec::len).max().unwrap_or(0);
    if width > fields.len() {
        return Err(Error::invalid(
            format!(
                "El rango tiene {width} columnas y desde esa celda solo hay {}",
                fields.len()
            ),
            format!(
                "The range has {width} columns but only {} are available from that cell",
                fields.len()
            ),
        ));
    }
    let mut new = Vec::new();
    for (i, cells) in grid.iter().enumerate() {
        let cell = |f: &Field| {
            let k = fields.iter().position(|x| x == f)?;
            cells.get(k).map(String::as_str)
        };
        let place = |err: Error| match err {
            Error::Invalid(m) => Error::Invalid(Msg::new(
                format!("Fila {}: {}", i + 1, m.es),
                format!("Row {}: {}", i + 1, m.en),
            )),
            other => other,
        };
        let (row, fresh) = match rows.get(i) {
            Some(&r) => (r, false),
            None if on == On::Nodes => {
                let id = match cell(&Field::Id) {
                    Some(id) if !id.trim().is_empty() => id.trim().to_owned(),
                    _ => e.unique_id(""),
                };
                (e.add_node(&id, None).map_err(place)?, true)
            }
            None => {
                let (Some(a), Some(b)) = (cell(&Field::Source), cell(&Field::Target)) else {
                    return Err(place(Error::invalid(
                        "para crear aristas el rango debe incluir origen y destino",
                        "to create edges the range must include source and target",
                    )));
                };
                let (a, b) = (node(e, a).map_err(place)?, node(e, b).map_err(place)?);
                (e.add_edge(a, b, 1.0)?, true)
            }
        };
        if fresh {
            new.push(row);
        }
        for (f, text) in fields.iter().zip(cells) {
            let done = fresh && matches!(f, Field::Id | Field::Source | Field::Target);
            // En una fila nueva, un peso vacío conserva el valor inicial.
            if done || (fresh && *f == Field::Weight && text.trim().is_empty()) {
                continue;
            }
            write(e, on, row, f, text).map_err(place)?;
        }
    }
    Ok(new)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{templates, ColumnType, Graph};

    fn base() -> Graph {
        let mut e = Edit::new(&templates::empty("t", true).unwrap());
        e.add_column(On::Nodes, "edad", ColumnType::Int).unwrap();
        e.add_column(On::Nodes, "alta", ColumnType::Timestamp)
            .unwrap();
        for id in ["a", "b", "c"] {
            e.add_node(id, None).unwrap();
        }
        e.add_edge(0, 1, 1.0).unwrap();
        e.finish().unwrap().graph
    }

    fn at(c: &str) -> Field {
        Field::Attribute(c.into())
    }

    #[test]
    fn clipboard_grids() {
        assert_eq!(grid("a\tb\r\nc\td\r\n"), [["a", "b"], ["c", "d"]]);
        assert_eq!(
            grid("\"x\ny\"\t\"di \"\"eso\"\"\"\nz"),
            [vec!["x\ny", "di \"eso\""], vec!["z"]]
        );
        assert_eq!(grid("5\" tubo"), [["5\" tubo"]]);
        assert_eq!(grid(""), [[""]]);
    }

    #[test]
    fn ranges_fill_cells_and_add_rows() {
        let g = base();
        let mut e = Edit::new(&g);
        let fields = [Field::Id, at("edad"), at("alta")];
        let t = "b2\t30\t2024-01-05\nc\t\t\nd\t7\t05/02/2024\n\t8\t";
        let new = paste(&mut e, On::Nodes, &[1, 2], &fields, &grid(t)).unwrap();
        assert_eq!(new.len(), 2);
        let g = e.finish().unwrap().graph;
        assert_eq!((g.id(1), g.id(3)), ("b2", "d"));
        let age = g.nodes.data("edad").unwrap();
        assert_eq!(
            (age.num(1), age.is_null(2), age.num(4)),
            (Some(30.0), true, Some(8.0))
        );
    }

    #[test]
    fn edges_need_known_ends() {
        let g = base();
        let fields = [Field::Source, Field::Target, Field::Weight];
        let run = |t: &str| {
            let mut e = Edit::new(&g);
            paste(&mut e, On::Edges, &[0], &fields, &grid(t))?;
            Ok::<_, Error>(e.finish()?.graph)
        };
        let g2 = run("a\tc\t2,5\nb\tc\t\nc\tc\t4").unwrap();
        assert_eq!(g2.topo.edge_weights, [2.5, 1.0, 4.0]);
        assert_eq!(g2.topo.edge_targets, [2, 2, 2]);
        let err = run("a\tb\t1\na\tz\t1").unwrap_err().to_string();
        assert!(err.contains("Row 2") && err.contains("\"z\""), "{err}");
        let mut e = Edit::new(&g);
        let r = paste(&mut e, On::Edges, &[0], &fields[2..], &grid("1\n2"));
        assert!(r.unwrap_err().to_string().contains("source"));
    }

    #[test]
    fn invalid_or_read_only_cells_are_rejected() {
        let mut e = Edit::new(&base());
        assert!(write(&mut e, On::Nodes, 0, &at("edad"), "mucha").is_err());
        assert!(write(&mut e, On::Nodes, 0, &Field::Id, "b").is_err());
        assert!(write(&mut e, On::Nodes, 0, &Field::Metric("pagerank".into()), "1").is_err());
        assert!(write(&mut e, On::Edges, 0, &Field::Weight, "").is_err());
        let wide = paste(&mut e, On::Nodes, &[0], &[at("edad")], &grid("1\t2"));
        assert!(wide.unwrap_err().to_string().contains("2 columns"));
    }
}
