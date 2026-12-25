//! Qué ocurre con el suministro cuando cae una zona entera.

use crate::{
    flow::{max_flow, min_cost_flow, Ends, Flow, Rates},
    resilience::{impact, Impact},
    task::{AlgoResult, Task},
};
use graphaxis_core::GraphView;

#[derive(Clone, Debug, PartialEq)]
pub struct Regional {
    pub impact: Impact,
    /// Demanda total declarada, si todos los destinos tienen un máximo.
    pub demand: Option<f64>,
    pub served_before: f64,
    pub served_after: f64,
    /// Demanda atendida que desaparece con los destinos de la zona.
    pub lost_inside: f64,
    /// Destinos supervivientes que reciben menos, de mayor a menor pérdida.
    pub starved: Vec<(u32, f64)>,
    pub cost_before: Option<f64>,
    pub cost_after: Option<f64>,
}

impl Regional {
    pub fn lost(&self) -> f64 {
        (self.served_before - self.served_after).max(0.0)
    }

    /// Lo que deja de llegar fuera de la zona.
    pub fn lost_outside(&self) -> f64 {
        (self.lost() - self.lost_inside).max(0.0)
    }

    /// Coste medio por unidad entregada, antes y después.
    pub fn unit_costs(&self) -> Option<(f64, f64)> {
        let per = |c: f64, x: f64| if x > 0.0 { c / x } else { 0.0 };
        Some((
            per(self.cost_before?, self.served_before),
            per(self.cost_after?, self.served_after),
        ))
    }
}

/// Compara el suministro antes y después de retirar los nodos de la zona. Sin
/// costes solo se mide cuánto llega.
pub fn regional(
    before: &GraphView<'_>,
    after: &GraphView<'_>,
    ends: &Ends,
    rates: Rates<'_>,
    task: &Task,
) -> AlgoResult<Regional> {
    let run = |v: &GraphView<'_>| -> AlgoResult<Option<Flow>> {
        if !ends.active(v).is_open() {
            return Ok(None);
        }
        // El progreso de cada mitad se mezclaría: solo se comparte la cancelación.
        let sub = task.sub();
        Ok(Some(if rates.cost.is_some() {
            min_cost_flow(v, ends, rates, &sub)?
        } else {
            max_flow(v, ends, rates.capacity, &sub)?
        }))
    };
    let a = run(before)?;
    task.set(1, 2);
    let b = run(after)?;
    let got = |f: &Option<Flow>| -> Vec<f64> {
        let mut v = vec![0.0; before.n()];
        for &(u, x) in f.iter().flat_map(|f| &f.received) {
            v[u as usize] = x;
        }
        v
    };
    let (x, y) = (got(&a), got(&b));
    let sinks = || ends.sinks.iter().map(|s| s.0 as usize);
    let gone = |u: &usize| !after.nodes.get(*u as u32);
    let mut starved: Vec<(u32, f64)> = sinks()
        .filter(|u| !gone(u) && x[*u] - y[*u] > x[*u] * 1e-9)
        .map(|u| (u as u32, x[u] - y[u]))
        .collect();
    starved.sort_by(|p, q| q.1.total_cmp(&p.1).then(p.0.cmp(&q.0)));
    let demand: f64 = ends.active(before).sinks.iter().map(|s| s.1).sum();
    let value = |f: &Option<Flow>| f.as_ref().map_or(0.0, |f| f.value);
    let cost = |f: &Option<Flow>| match f {
        Some(f) => f.cost,
        None => rates.cost.map(|_| 0.0),
    };
    Ok(Regional {
        impact: impact(before, after, None, None, task)?,
        demand: demand.is_finite().then_some(demand),
        served_before: value(&a),
        served_after: value(&b),
        lost_inside: sinks().filter(gone).map(|u| x[u]).sum(),
        starved,
        cost_before: cost(&a),
        cost_after: cost(&b),
    })
}
