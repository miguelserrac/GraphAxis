//! Red de suministro: qué columnas hacen de coste y capacidad, de dónde sale y
//! adónde llega el flujo, y qué queda tras la caída de una zona.

use crate::{jobs::JobInput, state::SharedGraphState};
use graphaxis_algo::{
    flow::{Ends, Flow},
    regional::Regional,
    AlgoError, AlgoResult,
};
use graphaxis_core::{
    detect::{Measure, Roles},
    ColumnData, Graph, Msg,
};
use std::sync::Arc;

/// Último flujo calculado.
#[derive(Clone, Debug, PartialEq)]
pub struct FlowSummary {
    /// Lo que se minimizó; vacío en el flujo máximo.
    pub by: Option<Measure>,
    pub value: f64,
    pub cost: Option<f64>,
    pub cut: usize,
    pub saturated: usize,
    pub edges: usize,
    /// Demanda declarada de los destinos, si todos la tienen.
    pub demand: Option<f64>,
    pub sources: usize,
    pub sinks: usize,
    /// Destinos que reciben menos de lo que piden, con lo que les falta.
    pub short: Vec<(u32, f64)>,
    /// Aristas y nodos que no participan porque les falta un dato.
    pub skipped: Skipped,
}

/// Elementos sin el dato que hacía falta.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Skipped {
    pub nodes: usize,
    pub edges: usize,
}

impl Skipped {
    pub fn any(self) -> bool {
        self.nodes + self.edges > 0
    }
}

impl FlowSummary {
    pub(crate) fn new(f: &Flow, by: Option<Measure>, ends: &Ends, skipped: Skipped) -> Self {
        let demand: f64 = ends.sinks.iter().map(|x| x.1).sum();
        let mut short: Vec<(u32, f64)> = ends
            .sinks
            .iter()
            .zip(&f.received)
            .filter(|(want, got)| want.1.is_finite() && want.1 - got.1 > want.1 * 1e-9)
            .map(|(want, got)| (want.0, want.1 - got.1))
            .collect();
        short.sort_by(|a, b| b.1.total_cmp(&a.1).then(a.0.cmp(&b.0)));
        Self {
            by,
            value: f.value,
            cost: f.cost,
            cut: f.min_cut.len(),
            saturated: f.saturated.len(),
            edges: f.edge_flow.iter().filter(|x| **x != 0.0).count(),
            demand: demand.is_finite().then_some(demand),
            sources: ends.sources.len(),
            sinks: ends.sinks.len(),
            short,
            skipped,
        }
    }
}

/// Resultado de simular la caída de una zona.
#[derive(Clone, Debug, PartialEq)]
pub struct Scenario {
    pub zone: Msg,
    pub by: Measure,
    /// Se midió el suministro; si no, solo la conectividad.
    pub supply: bool,
    pub result: Regional,
    pub skipped: Skipped,
}

fn invalid<T>(es: &str, en: &str) -> AlgoResult<T> {
    Err(AlgoError::Invalid(Msg::new(es, en)))
}

/// Valores de una columna, con `NaN` donde no hay dato.
fn column(c: &ColumnData) -> Vec<f64> {
    (0..c.len() as u32)
        .map(|r| c.num(r).unwrap_or(f64::NAN))
        .collect()
}

impl JobInput {
    /// Valor de cada arista según la medida; `None` son saltos o pesos.
    pub(crate) fn measured(&self, m: Measure) -> AlgoResult<Option<Vec<f64>>> {
        match m {
            Measure::Hops => Ok(None),
            Measure::Weight => {
                let w = &self.graph.topo.edge_weights;
                Ok(Some(w.iter().map(|&x| f64::from(x)).collect()))
            }
            _ => match self.roles.column(m).and_then(|c| self.graph.edges.data(c)) {
                Some(c) => Ok(Some(column(c))),
                None => invalid(
                    "Elige antes qué columna contiene esa medida",
                    "Choose first which column holds that measure",
                ),
            },
        }
    }

    pub(crate) fn capacity(&self) -> Option<Vec<f64>> {
        let c = self.roles.capacity.as_ref()?;
        Some(column(self.graph.edges.data(c)?))
    }

    fn amounts(&self, c: &Option<String>) -> Option<Vec<f64>> {
        Some(column(self.graph.nodes.data(c.as_ref()?)?))
    }

    /// Orígenes y destinos con sus límites, y cuántos nodos carecen del dato.
    /// Si no se ha elegido ninguno, todos los que tienen oferta y demanda.
    pub(crate) fn ends(&self) -> AlgoResult<(Ends, usize)> {
        let (from, to) = &self.terminals;
        let supply = self.amounts(&self.roles.supply);
        let demand = self.amounts(&self.roles.demand);
        let val = |v: &Option<Vec<f64>>, u: u32| v.as_ref().map(|v| v[u as usize]);
        if from.is_empty() && to.is_empty() {
            if supply.is_none() || demand.is_none() {
                return invalid(
                    "Elige el origen y el destino, o las columnas de oferta y demanda",
                    "Choose the source and target, or the supply and demand columns",
                );
            }
            let mut ends = Ends::default();
            for u in 0..self.graph.node_count() as u32 {
                // Un nodo que produce y consume solo mueve la diferencia.
                let at = |v| val(v, u).filter(|x| x.is_finite()).unwrap_or(0.0).max(0.0);
                let net = at(&supply) - at(&demand);
                if net > 0.0 {
                    ends.sources.push((u, net));
                } else if net < 0.0 {
                    ends.sinks.push((u, -net));
                }
            }
            return Ok((ends, 0));
        }
        if from.is_empty() || to.is_empty() {
            return invalid(
                "Elige al menos un origen y un destino",
                "Choose at least one source and one target",
            );
        }
        if self.roles.unlimited {
            return Ok((Ends::unlimited(from, to), 0));
        }
        let mut missing = 0;
        let mut limit = |list: &[u32], v: &Option<Vec<f64>>| -> Vec<(u32, f64)> {
            list.iter()
                .filter_map(|&u| match val(v, u) {
                    None => Some((u, f64::INFINITY)),
                    Some(x) if x.is_finite() => Some((u, x.max(0.0))),
                    // Sin dato no se supone nada: el nodo no participa.
                    Some(_) => {
                        missing += 1;
                        None
                    }
                })
                .collect()
        };
        let ends = Ends {
            sources: limit(from, &supply),
            sinks: limit(to, &demand),
        };
        if !ends.is_open() {
            return invalid(
                "Los nodos elegidos no tienen oferta o demanda; desactiva sus límites para usarlos",
                "The chosen nodes have no supply or demand; turn their limits off to use them",
            );
        }
        Ok((ends, missing))
    }

    /// Aristas activas que no se pueden usar por falta de datos.
    pub(crate) fn without_data(
        &self,
        v: &graphaxis_core::GraphView<'_>,
        lists: &[Option<&[f64]>],
    ) -> usize {
        let bad = |e: u32| lists.iter().flatten().any(|x| !x[e as usize].is_finite());
        v.edges.iter().filter(|&e| bad(e)).count()
    }
}

impl SharedGraphState {
    /// Columnas en uso: las elegidas y, si faltan, las detectadas.
    pub fn supply_roles(&self) -> Roles {
        let g = self.graph.as_ref();
        g.map_or_else(Default::default, |g| {
            self.roles.or_detected(&g.nodes, &g.edges)
        })
    }

    /// Cambia los orígenes (`first`) o los destinos. Un nodo solo está en un lado.
    pub fn set_ends(&mut self, first: bool, nodes: Vec<u32>) {
        let (own, other) = if first {
            (&mut self.terminals.0, &mut self.terminals.1)
        } else {
            (&mut self.terminals.1, &mut self.terminals.0)
        };
        other.retain(|u| !nodes.contains(u));
        *own = nodes;
        self.version += 1;
    }

    /// Hay de dónde y adónde enviar, elegido o por oferta y demanda.
    pub fn can_flow(&self) -> bool {
        let (a, b) = &self.terminals;
        if a.is_empty() && b.is_empty() {
            let r = self.supply_roles();
            return r.supply.is_some() && r.demand.is_some();
        }
        !a.is_empty() && !b.is_empty()
    }

    /// Cambia el papel de las columnas y retira lo que dependía de él.
    pub fn set_roles(&mut self, roles: Roles) {
        if self.roles != roles {
            self.roles = roles;
            self.scenario = None;
            self.touch();
        }
    }

    /// Una columna que usaba el flujo ya no contiene lo mismo.
    pub(crate) fn supply_changed(&self, new: &Graph) -> bool {
        let Some(old) = &self.graph else { return false };
        let mut r = self.supply_roles();
        let same = |edges: bool, c: &Option<String>| {
            let Some(c) = c else { return true };
            let t = |g: &Graph| {
                let t = if edges { &g.edges } else { &g.nodes };
                t.data(c).map(|d| Arc::as_ptr(d) as usize)
            };
            t(old) == t(new)
        };
        let kept = r.columns_mut().into_iter().all(|(e, c)| same(e, c));
        !kept
    }
}
