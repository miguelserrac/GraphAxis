//! Proyectos vacíos con las columnas habituales de cada caso ya tipadas.

use crate::{cell::ColumnType, error::Result, view::Lang, Edit, Graph, GraphBuilder, On};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Template {
    MoneyFlow,
    SupplyChain,
    Dependencies,
    Contacts,
}

type Cols = [(&'static str, &'static str, ColumnType)];

impl Template {
    pub const ALL: [Self; 4] = [
        Self::MoneyFlow,
        Self::SupplyChain,
        Self::Dependencies,
        Self::Contacts,
    ];

    pub fn key(self) -> &'static str {
        match self {
            Self::MoneyFlow => "money_flow",
            Self::SupplyChain => "supply_chain",
            Self::Dependencies => "dependencies",
            Self::Contacts => "contacts",
        }
    }

    pub fn from_key(k: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|t| t.key() == k)
    }

    pub fn name(self, l: Lang) -> &'static str {
        match self {
            Self::MoneyFlow => l.t("Flujo de dinero", "Money flow"),
            Self::SupplyChain => l.t("Cadena de suministro", "Supply chain"),
            Self::Dependencies => l.t("Dependencias", "Dependencies"),
            Self::Contacts => l.t("Red de contactos", "Contact network"),
        }
    }

    pub fn directed(self) -> bool {
        self != Self::Contacts
    }

    /// Columnas de nodos y de aristas. Las dos primeras de nodos son la
    /// etiqueta y la categoría; la primera de tipo fecha, el momento de la arista.
    fn columns(self) -> (&'static Cols, &'static Cols) {
        use ColumnType::{Bool, Float, Int, Text, Timestamp};
        match self {
            Self::MoneyFlow => (
                &[
                    ("nombre", "name", Text),
                    ("tipo", "type", Text),
                    ("país", "country", Text),
                    ("riesgo", "risk", Float),
                ],
                &[
                    ("fecha", "date", Timestamp),
                    ("concepto", "reference", Text),
                    ("canal", "channel", Text),
                ],
            ),
            Self::SupplyChain => (
                &[
                    ("nombre", "name", Text),
                    ("tipo", "type", Text),
                    ("región", "region", Text),
                    ("capacidad", "capacity", Float),
                ],
                &[
                    ("producto", "product", Text),
                    ("coste", "cost", Float),
                    ("plazo (días)", "lead time (days)", Int),
                ],
            ),
            Self::Dependencies => (
                &[
                    ("nombre", "name", Text),
                    ("capa", "layer", Text),
                    ("versión", "version", Text),
                    ("crítico", "critical", Bool),
                ],
                &[("tipo", "kind", Text), ("opcional", "optional", Bool)],
            ),
            Self::Contacts => (
                &[
                    ("nombre", "name", Text),
                    ("grupo", "group", Text),
                    ("correo", "email", Text),
                    ("ciudad", "city", Text),
                ],
                &[
                    ("relación", "relationship", Text),
                    ("desde", "since", Timestamp),
                ],
            ),
        }
    }

    /// Nombres de las columnas, para explicarlas antes de crear el proyecto.
    pub fn summary(self, l: Lang) -> (Vec<&'static str>, Vec<&'static str>) {
        let names = |c: &Cols| c.iter().map(|c| l.t(c.0, c.1)).collect();
        let (n, e) = self.columns();
        (names(n), names(e))
    }

    /// Añade al lote las columnas y sus papeles.
    pub fn apply(self, e: &mut Edit, l: Lang) -> Result<()> {
        let (nodes, edges) = self.columns();
        for (on, cols) in [(On::Nodes, nodes), (On::Edges, edges)] {
            for c in cols {
                e.add_column(on, l.t(c.0, c.1), c.2)?;
            }
        }
        e.set_label_column(Some(l.t(nodes[0].0, nodes[0].1)))?;
        e.set_category_column(Some(l.t(nodes[1].0, nodes[1].1)))?;
        if let Some(c) = edges.iter().find(|c| c.2 == ColumnType::Timestamp) {
            e.set_timestamp_column(Some(l.t(c.0, c.1)))?;
        }
        Ok(())
    }

    pub fn graph(self, name: &str, directed: bool, l: Lang) -> Result<Graph> {
        let mut e = Edit::new(&empty(name, directed)?);
        self.apply(&mut e, l)?;
        Ok(e.finish()?.graph)
    }
}

/// Grafo sin nodos ni columnas.
pub fn empty(name: &str, directed: bool) -> Result<Graph> {
    GraphBuilder::new(name, directed).finish(Vec::new(), Vec::new())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn templates_create_typed_columns_ready_to_edit() {
        for t in Template::ALL {
            for l in [Lang::Es, Lang::En] {
                let g = t.graph("p", t.directed(), l).unwrap();
                assert_eq!((g.node_count(), g.edge_count()), (0, 0));
                assert!(g.label_col.is_some() && g.category_col.is_some());
                let (n, e) = t.summary(l);
                assert_eq!(g.nodes.columns().len(), n.len());
                assert_eq!(g.edges.columns().len(), e.len());
                let mut x = Edit::new(&g);
                let a = x.add_node("a", None).unwrap();
                x.set(On::Nodes, a, n[0], &"Ana".into()).unwrap();
                x.add_edge(a, a, 2.0).unwrap();
                assert_eq!(x.finish().unwrap().graph.label(0), "Ana");
            }
            assert_eq!(Template::from_key(t.key()), Some(t));
        }
        assert_eq!(empty("x", true).unwrap().node_count(), 0);
    }
}
