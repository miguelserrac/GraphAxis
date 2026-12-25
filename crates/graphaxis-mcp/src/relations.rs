//! Decidir sobre enlaces sugeridos y posibles duplicados.

use crate::{history::Applied, state::SharedGraphState};
use graphaxis_core::{
    edit::{Edit, On},
    view::{column, Suggestion},
    ColumnType, Error, Msg, Result, Value,
};
use std::collections::HashSet;

/// Par con el índice menor delante.
pub fn key(a: u32, b: u32) -> (u32, u32) {
    (a.min(b), a.max(b))
}

/// Añade aristas marcadas como sugeridas.
pub fn add_suggested(e: &mut Edit, links: &[Suggestion]) -> Result<()> {
    if e.column_type(On::Edges, column::LINK_ORIGIN).is_none() {
        e.add_column(On::Edges, column::LINK_ORIGIN, ColumnType::Text)?;
    }
    for x in links {
        let r = e.add_edge(x.source, x.target, 1.0)?;
        let v = Value::Text(column::suggested_by(&x.metric));
        e.set(On::Edges, r, column::LINK_ORIGIN, &v)?;
    }
    Ok(())
}

impl SharedGraphState {
    /// Convierte sugerencias en aristas. Al deshacerlo vuelven a la lista.
    pub fn accept_links(&mut self, rows: &[usize]) -> Result<Applied> {
        let links: Vec<Suggestion> = rows
            .iter()
            .filter_map(|&i| self.relations.links.get(i).cloned())
            .collect();
        if links.is_empty() {
            return Err(Error::invalid(
                "No hay sugerencias que aceptar",
                "There are no suggestions to accept",
            ));
        }
        let (es, en) = if links.len() == 1 {
            ("Aceptar enlace sugerido", "Accept suggested link")
        } else {
            ("Aceptar enlaces sugeridos", "Accept suggested links")
        };
        let (_, a) = self.apply_edit(es, en, |e| add_suggested(e, &links))?;
        Ok(a)
    }

    /// Retira sugerencias y las recuerda para no volver a proponerlas.
    pub fn discard_links(&mut self, rows: &[usize]) {
        let gone: HashSet<usize> = rows.iter().copied().collect();
        let mut i = 0;
        let r = &mut self.relations;
        r.links.retain(|x| {
            let keep = !gone.contains(&i);
            i += 1;
            if !keep {
                let k = key(x.source, x.target);
                if !r.discarded.contains(&k) {
                    r.discarded.push(k);
                }
            }
            keep
        });
        self.analysis_changed();
        self.touch();
    }

    /// Los descartados pueden volver a proponerse.
    pub fn forget_discarded(&mut self) {
        self.relations.discarded.clear();
        self.analysis_changed();
        self.touch();
    }

    /// Marca una pareja como entidades distintas.
    pub fn keep_distinct(&mut self, a: u32, b: u32) {
        let k = key(a, b);
        let r = &mut self.relations;
        r.duplicates.retain(|d| (d.a, d.b) != k);
        if !r.distinct.contains(&k) {
            r.distinct.push(k);
        }
        self.analysis_changed();
        self.touch();
    }

    pub fn forget_distinct(&mut self) {
        self.relations.distinct.clear();
        self.analysis_changed();
        self.touch();
    }

    /// Fusiona `others` en `into` y deja en cada campo el valor elegido.
    pub fn merge_with(
        &mut self,
        into: u32,
        others: &[u32],
        values: &[(String, Value)],
    ) -> Result<Applied> {
        let mut e = self.edit()?;
        e.merge_nodes(into, others)?;
        for (c, v) in values {
            e.set(On::Nodes, into, c, v)?;
        }
        self.commit(Msg::new("Fusionar nodos", "Merge nodes"), e)
    }
}
