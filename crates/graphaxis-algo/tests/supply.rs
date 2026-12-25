//! Flujo de coste mínimo y escenarios regionales contra valores a mano.

use graphaxis_algo::{
    flow::{max_flow, min_cost_flow, Ends, Flow, Rates},
    paths::{k_shortest_paths, shortest_path, Length},
    regional::regional,
    Task,
};
use graphaxis_core::{GraphView, Masks, Rng, Topology};

fn near(a: f64, b: f64) {
    assert!((a - b).abs() < 1e-6, "{a} != {b}");
}

fn solve(t: &Topology, ends: &Ends, cost: &[f64]) -> Flow {
    let rates = Rates {
        capacity: None,
        cost: Some(cost),
    };
    min_cost_flow(&GraphView::full(t), ends, rates, &Task::default()).unwrap()
}

#[test]
fn small_network_by_hand() {
    let t = Topology::from_edges(
        4,
        true,
        &[
            (0, 1, 4.0),
            (0, 2, 2.0),
            (1, 2, 2.0),
            (1, 3, 2.0),
            (2, 3, 3.0),
        ],
    );
    // 2 u. por 0-1-2-3 a 3, 2 u. por 0-1-3 a 5 y 1 u. por 0-2-3 a 6.
    let f = solve(&t, &Ends::pair(0, 3), &[1.0, 5.0, 1.0, 4.0, 1.0]);
    near(f.value, 5.0);
    near(f.cost.unwrap(), 22.0);
    assert_eq!(f.saturated, [0, 2, 3, 4]);
    assert_eq!(f.min_cut, [3, 4]);
    for (x, y) in f.edge_flow.iter().zip([4.0, 1.0, 2.0, 2.0, 3.0]) {
        near(*x, y);
    }
}

/// Dos fábricas (20 y 30) y tres clientes (10, 25 y 15).
fn transport() -> (Topology, Vec<f64>, Ends) {
    let e = [(0, 2), (0, 3), (0, 4), (1, 2), (1, 3), (1, 4)];
    let t = Topology::from_edges(5, true, &e.map(|(a, b)| (a, b, 100.0)));
    let ends = Ends {
        sources: vec![(0, 20.0), (1, 30.0)],
        sinks: vec![(2, 10.0), (3, 25.0), (4, 15.0)],
    };
    (t, vec![2.0, 4.0, 5.0, 3.0, 1.0, 7.0], ends)
}

#[test]
fn transport_problem_by_hand() {
    let (t, cost, ends) = transport();
    let f = solve(&t, &ends, &cost);
    // 5·2 + 15·5 desde la primera, 5·3 + 25·1 desde la segunda.
    near(f.value, 50.0);
    near(f.cost.unwrap(), 125.0);
    assert_eq!(f.sent, ends.sources);
    assert_eq!(f.received, ends.sinks);
    assert!(f.saturated.is_empty());
    let m = max_flow(&GraphView::full(&t), &ends, None, &Task::default()).unwrap();
    near(m.value, 50.0);
    assert_eq!(m.cost, None);
}

/// Un flujo es de coste mínimo si y solo si su red residual no tiene ciclos
/// de coste negativo.
fn no_negative_cycle(n: usize, directed: bool, e: &[(u32, u32, f32)], cost: &[f64], f: &Flow) {
    let mut arcs = Vec::new();
    for (i, &(a, b, cap)) in e.iter().enumerate() {
        let (x, cap) = (f.edge_flow[i], f64::from(cap));
        for (from, to, x) in [(a, b, x), (b, a, -x)] {
            let forward = from == a;
            if x > 1e-9 {
                arcs.push((to, from, -cost[i]));
            }
            if (forward || !directed) && x.max(0.0) < cap - 1e-9 {
                arcs.push((from, to, cost[i]));
            }
        }
    }
    let mut d = vec![0.0f64; n];
    for round in 0..=n {
        let mut moved = false;
        for &(a, b, c) in &arcs {
            if d[a as usize] + c < d[b as usize] - 1e-7 {
                d[b as usize] = d[a as usize] + c;
                moved = true;
            }
        }
        if !moved {
            return;
        }
        assert!(round < n, "queda un ciclo de coste negativo");
    }
}

#[test]
fn random_networks_are_optimal_and_ship_the_maximum() {
    let mut r = Rng::new(9);
    for case in 0..60 {
        let (n, directed) = (12, case % 2 == 0);
        let mut e = Vec::new();
        let mut cost = Vec::new();
        for _ in 0..40 {
            let (a, b) = (r.below(n) as u32, r.below(n) as u32);
            if a != b {
                e.push((a, b, (r.below(20) + 1) as f32));
                cost.push(r.below(12) as f64);
            }
        }
        let t = Topology::from_edges(n, directed, &e);
        // Con límites grandes no actúan y basta con mirar las aristas.
        let ends = Ends::unlimited(&[0, 1], &[10, 11]);
        let f = solve(&t, &ends, &cost);
        let m = max_flow(&GraphView::full(&t), &ends, None, &Task::default()).unwrap();
        near(f.value, m.value);
        let mut net = vec![0.0; n];
        for (i, x) in f.edge_flow.iter().enumerate() {
            net[e[i].0 as usize] -= x;
            net[e[i].1 as usize] += x;
            assert!(x.abs() <= f64::from(e[i].2) + 1e-9);
        }
        net[2..10].iter().for_each(|&x| near(x, 0.0));
        near(net[10] + net[11], f.value);
        let total: f64 = f
            .edge_flow
            .iter()
            .zip(&cost)
            .map(|(x, c)| x.abs() * c)
            .sum();
        near(total, f.cost.unwrap());
        no_negative_cycle(n, directed, &e, &cost, &f);
    }
}

#[test]
fn missing_values_are_not_free_roads() {
    let t = Topology::from_edges(3, true, &[(0, 2, 5.0), (0, 1, 5.0), (1, 2, 5.0)]);
    let v = GraphView::full(&t);
    let cost = [f64::NAN, 2.0, 2.0];
    let f = solve(&t, &Ends::pair(0, 2), &cost);
    near(f.value, 5.0);
    near(f.cost.unwrap(), 20.0);
    let cap = [f64::NAN, 3.0, 9.0];
    let m = max_flow(&v, &Ends::pair(0, 2), Some(&cap), &Task::default()).unwrap();
    near(m.value, 3.0);
    let p = shortest_path(&v, 0, 2, Length::Values(&cost))
        .unwrap()
        .unwrap();
    assert_eq!((p.nodes, p.cost), (vec![0, 1, 2], 4.0));
    let k = k_shortest_paths(&v, 0, 2, 5, Length::Values(&cost), &Task::default()).unwrap();
    assert_eq!(k.len(), 1);
}

#[test]
fn wrong_inputs_are_explained() {
    let t = Topology::from_edges(3, true, &[(0, 1, 1.0), (1, 2, 1.0)]);
    let v = GraphView::full(&t);
    let run = |ends: &Ends, cost: &[f64]| {
        let rates = Rates {
            capacity: None,
            cost: Some(cost),
        };
        min_cost_flow(&v, ends, rates, &Task::default())
    };
    assert!(run(&Ends::pair(0, 2), &[1.0, -1.0]).is_err());
    assert!(run(&Ends::unlimited(&[0, 1], &[1]), &[1.0, 1.0]).is_err());
    assert!(run(&Ends::unlimited(&[0], &[]), &[1.0, 1.0]).is_err());
}

#[test]
fn losing_a_region_by_hand() {
    let (t, cost, ends) = transport();
    let mut m = Masks::all(5, 6);
    let before = m.view(&t);
    // Cae la segunda fábrica con el segundo cliente.
    m.dropped_nodes.insert(1);
    m.dropped_nodes.insert(3);
    let rates = Rates {
        capacity: None,
        cost: Some(&cost),
    };
    let r = regional(&before, &m.view(&t), &ends, rates, &Task::default()).unwrap();
    assert_eq!(r.demand, Some(50.0));
    near(r.served_before, 50.0);
    // Queda una fábrica de 20 para 25: sirve primero lo barato (10·2 + 10·5).
    near(r.served_after, 20.0);
    near(r.lost_inside, 25.0);
    near(r.lost_outside(), 5.0);
    assert_eq!(r.starved, [(4, 5.0)]);
    near(r.cost_before.unwrap(), 125.0);
    near(r.cost_after.unwrap(), 70.0);
    let (a, b) = r.unit_costs().unwrap();
    near(a, 2.5);
    near(b, 3.5);
    assert_eq!(r.impact.dropped_nodes, 2);

    // Si no queda ningún origen, no llega nada.
    m.dropped_nodes.insert(0);
    let r = regional(&before, &m.view(&t), &ends, rates, &Task::default()).unwrap();
    near(r.served_after, 0.0);
    assert_eq!(r.cost_after, Some(0.0));
}
