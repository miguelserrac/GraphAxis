//! Verificación contra soluciones analíticas y casos de libro.

use graphaxis_algo::{
    anomaly::{self, BrokerParams, CycleParams, CycleRank, PassThroughParams},
    centrality::*,
    community::{self, Method, Params},
    connectivity::*,
    flow::{max_flow, Ends},
    paths::*,
    report,
    resilience::*,
    structure::*,
    AlgoError, Task,
};
use graphaxis_core::{demos::Demo, view::Lang, GraphView, Masks, Rng, Topology};

fn unit(n: usize, directed: bool, e: &[(u32, u32)]) -> Topology {
    let e: Vec<_> = e.iter().map(|&(a, b)| (a, b, 1.0)).collect();
    Topology::from_edges(n, directed, &e)
}

fn near(a: f64, b: f64, tol: f64) {
    assert!((a - b).abs() <= tol, "{a} ≠ {b}");
}

fn raw() -> SampleParams {
    SampleParams {
        normalized: false,
        ..Default::default()
    }
}

/// Club de kárate de Zachary (34 nodos, 78 aristas).
fn karate() -> Topology {
    const E: &[(u32, u32)] = &[
        (0, 1),
        (0, 2),
        (0, 3),
        (0, 4),
        (0, 5),
        (0, 6),
        (0, 7),
        (0, 8),
        (0, 10),
        (0, 11),
        (0, 12),
        (0, 13),
        (0, 17),
        (0, 19),
        (0, 21),
        (0, 31),
        (1, 2),
        (1, 3),
        (1, 7),
        (1, 13),
        (1, 17),
        (1, 19),
        (1, 21),
        (1, 30),
        (2, 3),
        (2, 7),
        (2, 8),
        (2, 9),
        (2, 13),
        (2, 27),
        (2, 28),
        (2, 32),
        (3, 7),
        (3, 12),
        (3, 13),
        (4, 6),
        (4, 10),
        (5, 6),
        (5, 10),
        (5, 16),
        (6, 16),
        (8, 30),
        (8, 32),
        (8, 33),
        (9, 33),
        (13, 33),
        (14, 32),
        (14, 33),
        (15, 32),
        (15, 33),
        (18, 32),
        (18, 33),
        (19, 33),
        (20, 32),
        (20, 33),
        (22, 32),
        (22, 33),
        (23, 25),
        (23, 27),
        (23, 29),
        (23, 32),
        (23, 33),
        (24, 25),
        (24, 27),
        (24, 31),
        (25, 31),
        (26, 29),
        (26, 33),
        (27, 33),
        (28, 31),
        (28, 33),
        (29, 32),
        (29, 33),
        (30, 32),
        (30, 33),
        (31, 32),
        (31, 33),
        (32, 33),
    ];
    assert_eq!(E.len(), 78);
    unit(34, false, E)
}

#[test]
fn pagerank_without_dangling_nodes() {
    // Ciclo dirigido: distribución uniforme.
    let t = unit(4, true, &[(0, 1), (1, 2), (2, 3), (3, 0)]);
    let r = pagerank(
        &GraphView::full(&t),
        PageRankParams::default(),
        &Task::default(),
    )
    .unwrap();
    r.values.iter().for_each(|&x| near(x, 0.25, 1e-9));
    // 0→1, 0→2, 1→2, 2→0: solución del sistema lineal con d = 0,85.
    let t = unit(3, true, &[(0, 1), (0, 2), (1, 2), (2, 0)]);
    let r = pagerank(
        &GraphView::full(&t),
        PageRankParams::default(),
        &Task::default(),
    )
    .unwrap();
    let d = 0.85;
    let b = (1.0 - d) / 3.0;
    let x = &r.values;
    near(x[0], b + d * x[2], 1e-9);
    near(x[1], b + d * x[0] / 2.0, 1e-9);
    near(x[2], b + d * (x[0] / 2.0 + x[1]), 1e-9);
    near(x.iter().sum(), 1.0, 1e-9);
    assert!(x[2] > x[0] && x[0] > x[1] && r.converged);
}

#[test]
fn pagerank_redistributes_dangling_mass() {
    // 0→1 con 1 colgante: x1 = b + d(x1/2 + x0), x0 = b + d·x1/2.
    let t = unit(2, true, &[(0, 1)]);
    let r = pagerank(
        &GraphView::full(&t),
        PageRankParams::default(),
        &Task::default(),
    )
    .unwrap();
    let x0 = 1.0 / (2.0 + 0.85);
    near(r.values[0], x0, 1e-9);
    near(r.values[1], 1.0 - x0, 1e-9);
    // Estrella hacia un sumidero más un nodo aislado.
    let t = unit(5, true, &[(0, 3), (1, 3), (2, 3)]);
    let r = pagerank(
        &GraphView::full(&t),
        PageRankParams::default(),
        &Task::default(),
    )
    .unwrap();
    near(r.values.iter().sum(), 1.0, 1e-9);
    assert!(r.values[3] > r.values[0]);
    near(r.values[4], r.values[0], 1e-12);
}

#[test]
fn hits_on_bipartite_star() {
    let t = unit(4, true, &[(0, 3), (1, 3), (2, 3)]);
    let h = hits(&GraphView::full(&t), 1e-12, 200, &Task::default()).unwrap();
    near(h.authority[3], 1.0, 1e-9);
    near(h.hub[0], 1.0 / 3.0, 1e-9);
    near(h.hub[3], 0.0, 1e-12);
}

#[test]
fn betweenness_star_path_cycle() {
    // Estrella S_n: el centro media entre todos los pares de hojas.
    let leaves = 7;
    let e: Vec<_> = (1..=leaves).map(|i| (0, i)).collect();
    let t = unit(leaves as usize + 1, false, &e);
    let v = GraphView::full(&t);
    let b = betweenness(&v, raw(), &Task::default()).unwrap();
    assert!(b.exact);
    near(b.values[0], 7.0 * 6.0 / 2.0, 1e-9);
    b.values[1..].iter().for_each(|&x| near(x, 0.0, 1e-12));
    let nb = betweenness(&v, SampleParams::default(), &Task::default()).unwrap();
    near(nb.values[0], 1.0, 1e-9);
    // Camino P_n: b(i) = i (n − 1 − i).
    let n = 9u32;
    let t = unit(
        n as usize,
        false,
        &(0..n - 1).map(|i| (i, i + 1)).collect::<Vec<_>>(),
    );
    let b = betweenness(&GraphView::full(&t), raw(), &Task::default()).unwrap();
    for i in 0..n {
        near(b.values[i as usize], f64::from(i * (n - 1 - i)), 1e-9);
    }
    // Ciclo C_n: (n−1)(n−3)/8 si n es impar, (n−2)²/8 si es par.
    for n in [7u32, 8] {
        let e: Vec<_> = (0..n).map(|i| (i, (i + 1) % n)).collect();
        let t = unit(n as usize, false, &e);
        let b = betweenness(&GraphView::full(&t), raw(), &Task::default()).unwrap();
        let n = f64::from(n);
        let expect = if n % 2.0 == 1.0 {
            (n - 1.0) * (n - 3.0) / 8.0
        } else {
            (n - 2.0) * (n - 2.0) / 8.0
        };
        b.values.iter().for_each(|&x| near(x, expect, 1e-9));
    }
}

#[test]
fn karate_reference_values() {
    let t = karate();
    let v = GraphView::full(&t);
    let b = betweenness(&v, SampleParams::default(), &Task::default()).unwrap();
    near(b.values[0], 0.437_635, 1e-5);
    near(b.values[33], 0.304_075, 1e-5);
    let c = clustering(&v, &Task::default()).unwrap();
    assert_eq!(c.total_triangles, 45);
    near(c.average, 0.570_638, 1e-5);
    assert_eq!(k_core(&v).into_iter().max(), Some(4));
}

#[test]
fn sampled_betweenness_is_deterministic_and_close() {
    let g = Demo::Fraud.build();
    let v = GraphView::full(&g.topo);
    let p = SampleParams {
        exact_limit: 100,
        pivots: 256,
        ..Default::default()
    };
    let a = betweenness(&v, p, &Task::default()).unwrap();
    let b = betweenness(&v, p, &Task::default()).unwrap();
    assert!(!a.exact && a.pivots == 256);
    assert_eq!(a.values, b.values);
    let e = betweenness(&v, SampleParams::default(), &Task::default()).unwrap();
    let top = |x: &Sampled| top_k(&x.values, 10).iter().map(|t| t.0).collect::<Vec<_>>();
    let common = top(&a).iter().filter(|u| top(&e).contains(u)).count();
    assert!(common >= 6, "{common} coincidencias en el Top-10");
}

#[test]
fn harmonic_on_disconnected_graph() {
    let t = unit(5, false, &[(0, 1), (1, 2)]);
    let p = SampleParams::default();
    let h = harmonic(&GraphView::full(&t), p, &Task::default()).unwrap();
    near(h.values[1], 2.0 / 4.0, 1e-12);
    near(h.values[0], 1.5 / 4.0, 1e-12);
    near(h.values[4], 0.0, 1e-12);
    // En dirigido cuentan los caminos entrantes.
    let t = unit(3, true, &[(0, 1), (1, 2)]);
    let h = harmonic(&GraphView::full(&t), raw(), &Task::default()).unwrap();
    assert_eq!(h.values, vec![0.0, 1.0, 1.5]);
}

fn clique(k: u32) -> Vec<(u32, u32)> {
    (0..k).flat_map(|i| (0..i).map(move |j| (i, j))).collect()
}

#[test]
fn k_core_and_clustering_on_cliques_and_stars() {
    let t = unit(6, false, &clique(6));
    let v = GraphView::full(&t);
    assert!(k_core(&v).iter().all(|&c| c == 5));
    let c = clustering(&v, &Task::default()).unwrap();
    assert!(c.coefficient.iter().all(|&x| x == 1.0));
    assert_eq!(c.total_triangles, 20);
    let t = unit(6, false, &[(0, 1), (0, 2), (0, 3), (0, 4), (0, 5)]);
    let v = GraphView::full(&t);
    assert!(k_core(&v).iter().all(|&c| c == 1));
    assert_eq!(clustering(&v, &Task::default()).unwrap().average, 0.0);
    // K5 con una cola: núcleos 4 y 1. Las aristas paralelas no cuentan.
    let mut e = clique(5);
    e.extend([(4, 5), (5, 6), (6, 5), (1, 0)]);
    let t = unit(7, true, &e);
    assert_eq!(k_core(&GraphView::full(&t)), vec![4, 4, 4, 4, 4, 1, 1]);
}

#[test]
fn degrees_and_strengths() {
    let t = Topology::from_edges(3, true, &[(0, 1, 2.0), (0, 2, 3.0), (2, 0, 5.0)]);
    let d = degrees(&GraphView::full(&t));
    assert_eq!((d.outbound[0], d.inbound[0], d.total[0]), (2, 1, 3));
    assert_eq!((d.out_strength[0], d.in_strength[0]), (5.0, 5.0));
}

#[test]
fn dinic_on_textbook_networks() {
    // Red de Cormen et al.: flujo máximo 23.
    let t = Topology::from_edges(
        6,
        true,
        &[
            (0, 1, 16.0),
            (0, 2, 13.0),
            (1, 2, 10.0),
            (2, 1, 4.0),
            (1, 3, 12.0),
            (3, 2, 9.0),
            (2, 4, 14.0),
            (4, 3, 7.0),
            (3, 5, 20.0),
            (4, 5, 4.0),
        ],
    );
    let v = GraphView::full(&t);
    let f = max_flow(&v, &Ends::pair(0, 5), None, &Task::default()).unwrap();
    near(f.value, 23.0, 1e-9);
    let cut: f64 = f.min_cut.iter().map(|&e| v.weight(e)).sum();
    near(cut, 23.0, 1e-9);
    assert_eq!(f.min_cut, vec![4, 7, 9]);
    // Rombo con atajo: necesita el arco residual.
    let t = unit(4, true, &[(0, 1), (0, 2), (1, 2), (1, 3), (2, 3)]);
    let f = max_flow(
        &GraphView::full(&t),
        &Ends::pair(0, 3),
        None,
        &Task::default(),
    )
    .unwrap();
    near(f.value, 2.0, 1e-9);
    assert!(max_flow(
        &GraphView::full(&t),
        &Ends::pair(0, 0),
        None,
        &Task::default()
    )
    .is_err());
}

#[test]
fn max_flow_equals_min_cut_and_conserves_flow() {
    let mut r = Rng::new(3);
    for case in 0..40 {
        let n = 12;
        let directed = case % 2 == 0;
        let e: Vec<_> = (0..40)
            .map(|_| {
                (
                    r.below(n) as u32,
                    r.below(n) as u32,
                    (r.below(20) + 1) as f32,
                )
            })
            .collect();
        let t = Topology::from_edges(n, directed, &e);
        let v = GraphView::full(&t);
        let f = max_flow(&v, &Ends::pair(0, 11), None, &Task::default()).unwrap();
        let cut: f64 = f.min_cut.iter().map(|&e| v.weight(e)).sum();
        near(cut, f.value, 1e-6);
        let mut net = vec![0.0; n];
        for (i, x) in f.edge_flow.iter().enumerate() {
            net[e[i].0 as usize] -= x;
            net[e[i].1 as usize] += x;
            assert!(x.abs() <= f64::from(e[i].2) + 1e-9);
            assert!(!directed || *x >= 0.0);
        }
        near(net[11], f.value, 1e-6);
        near(net[0], -f.value, 1e-6);
        net[1..11].iter().for_each(|&x| near(x, 0.0, 1e-6));
    }
}

#[test]
fn strong_and_weak_components() {
    let t = unit(
        8,
        true,
        &[(0, 1), (1, 2), (2, 0), (2, 3), (3, 4), (4, 3), (5, 6)],
    );
    let v = GraphView::full(&t);
    let s = strong_components(&v);
    assert_eq!(s.sizes, vec![3, 2, 1, 1, 1]);
    assert_eq!(s.label[..5], [0, 0, 0, 1, 1]);
    let w = weak_components(&v);
    assert_eq!(w.sizes, vec![5, 2, 1]);
}

#[test]
fn deep_graphs_do_not_overflow_the_stack() {
    let n = 200_000u32;
    let mut e: Vec<_> = (0..n - 1).map(|i| (i, i + 1)).collect();
    let t = unit(n as usize, true, &e);
    let c = critical_points(&GraphView::full(&t));
    assert_eq!((c.articulation.len(), c.bridges.len()), (199_998, 199_999));
    e.push((n - 1, 0));
    let t = unit(n as usize, true, &e);
    let v = GraphView::full(&t);
    assert_eq!(strong_components(&v).count(), 1);
    let c = critical_points(&v);
    assert!(c.articulation.is_empty() && c.bridges.is_empty());
}

#[test]
fn articulation_points_and_bridges() {
    // Dos triángulos unidos por la arista 2–3 y una hoja en 5.
    let e = [
        (0, 1),
        (1, 2),
        (2, 0),
        (2, 3),
        (3, 4),
        (4, 5),
        (5, 3),
        (5, 6),
    ];
    let t = unit(7, false, &e);
    let c = critical_points(&GraphView::full(&t));
    let mut a = c.articulation.clone();
    a.sort_unstable();
    assert_eq!(a, vec![2, 3, 5]);
    assert_eq!(c.bridges, vec![3, 7]);
    assert_eq!((c.separated[2], c.separated[3], c.separated[5]), (2, 3, 1));
    // Una arista paralela deja de ser puente.
    let t = unit(3, false, &[(0, 1), (1, 0), (1, 2)]);
    let c = critical_points(&GraphView::full(&t));
    assert_eq!((c.bridges, c.articulation), (vec![2], vec![1]));
}

#[test]
fn critical_points_match_brute_force() {
    let mut r = Rng::new(17);
    for _ in 0..60 {
        let n = 14;
        let e: Vec<_> = (0..17)
            .map(|_| (r.below(n) as u32, r.below(n) as u32))
            .collect();
        let t = unit(n, true, &e);
        let v = GraphView::full(&t);
        let base = weak_components(&v).count();
        let c = critical_points(&v);
        for u in 0..n as u32 {
            let mut w = v.clone();
            w.drop_node(u);
            let i = impact(&v, &w, None, None, &Task::default()).unwrap();
            assert_eq!(
                c.articulation.contains(&u),
                i.new_components > 0,
                "nodo {u}"
            );
            assert_eq!(c.separated[u as usize], i.blast_radius.len());
        }
        for k in 0..e.len() as u32 {
            let mut w = v.clone();
            w.edges.remove(k);
            assert_eq!(c.bridges.contains(&k), weak_components(&w).count() > base);
        }
    }
}

#[test]
fn exact_cycle_enumeration() {
    let find = |t: &Topology, max_len| {
        let p = CycleParams {
            max_len,
            limit: 10_000,
            ..Default::default()
        };
        anomaly::cycles(&GraphView::full(t), p, &Task::default()).unwrap()
    };
    // Anillo de 5 con cola de entrada y salida.
    let t = Topology::from_edges(
        7,
        true,
        &[
            (0, 1, 9.0),
            (1, 2, 8.0),
            (2, 3, 7.0),
            (3, 4, 6.0),
            (4, 0, 5.0),
            (5, 0, 1.0),
            (3, 6, 1.0),
        ],
    );
    let c = find(&t, 6);
    assert_eq!(c.cycles.len(), 1);
    assert_eq!(c.cycles[0].nodes, vec![0, 1, 2, 3, 4]);
    assert_eq!((c.cycles[0].total, c.cycles[0].bottleneck), (35.0, 5.0));
    assert!(find(&t, 5).cycles.len() == 1 && find(&t, 4).cycles.is_empty());
    // Digrafo completo K5: Σ C(5,k)(k−1)! = 10 + 20 + 30 + 24.
    let e: Vec<_> = (0..5)
        .flat_map(|i| (0..5).filter(move |&j| j != i).map(move |j| (i, j)))
        .collect();
    let t = unit(5, true, &e);
    assert_eq!(find(&t, 5).found, 84);
    assert_eq!(find(&t, 3).found, 30);
    // DAG: ninguno. Los bucles no son ciclos de longitud ≥ 2.
    assert_eq!(
        find(&unit(3, true, &[(0, 1), (0, 2), (1, 2), (1, 1)]), 6).found,
        0
    );
}

#[test]
fn cycle_ranking_and_minimum_weight() {
    let t = Topology::from_edges(
        4,
        true,
        &[(0, 1, 100.0), (1, 0, 1.0), (2, 3, 40.0), (3, 2, 40.0)],
    );
    let v = GraphView::full(&t);
    let run = |rank, min_weight| {
        let p = CycleParams {
            rank,
            min_weight,
            ..Default::default()
        };
        anomaly::cycles(&v, p, &Task::default()).unwrap().cycles
    };
    assert_eq!(run(CycleRank::TotalFlow, 0.0)[0].nodes, vec![0, 1]);
    assert_eq!(run(CycleRank::Bottleneck, 0.0)[0].nodes, vec![2, 3]);
    assert_eq!(run(CycleRank::TotalFlow, 10.0).len(), 1);
}

#[test]
fn communities_on_karate_and_disjoint_blocks() {
    let t = karate();
    let v = GraphView::full(&t);
    for method in [Method::Louvain, Method::Leiden] {
        for seed in 0..20 {
            let p = Params {
                method,
                seed,
                ..Default::default()
            };
            let c = community::detect(&v, p, &Task::default()).unwrap();
            assert!(
                c.modularity > 0.38,
                "{method:?} semilla {seed}: Q = {}",
                c.modularity
            );
            assert!(c.modularity <= 0.419_79);
            assert_eq!(
                c.label,
                community::detect(&v, p, &Task::default()).unwrap().label
            );
        }
    }
    // Cuatro cliques aislados: Q = 1 − 1/4.
    let e: Vec<_> = (0..4)
        .flat_map(|b| {
            clique(6)
                .into_iter()
                .map(move |(i, j)| (b * 6 + i, b * 6 + j))
        })
        .collect();
    let t = unit(24, false, &e);
    for method in [Method::Louvain, Method::Leiden] {
        let p = Params {
            method,
            ..Default::default()
        };
        let c = community::detect(&GraphView::full(&t), p, &Task::default()).unwrap();
        near(c.modularity, 0.75, 1e-12);
        assert_eq!(c.info.len(), 4);
        assert!(c.info.iter().all(|i| i.size == 6 && i.density == 1.0));
    }
}

#[test]
fn leiden_communities_are_connected() {
    for demo in [Demo::Fraud, Demo::Community10k] {
        let g = demo.build();
        let v = GraphView::full(&g.topo);
        let c = community::detect(&v, Params::default(), &Task::default()).unwrap();
        assert!(c.modularity > 0.35, "Q = {}", c.modularity);
        let mut inner = v.clone();
        for e in 0..g.edge_count() as u32 {
            let (s, t) = (
                g.topo.edge_sources[e as usize],
                g.topo.edge_targets[e as usize],
            );
            if c.label[s as usize] != c.label[t as usize] {
                inner.edges.remove(e);
            }
        }
        assert_eq!(weak_components(&inner).count(), c.info.len());
        near(
            community::modularity(&v, &c.label, 1.0),
            c.modularity,
            1e-12,
        );
    }
}

#[test]
fn planted_blocks_are_recovered() {
    let g = Demo::Community10k.build();
    let v = GraphView::full(&g.topo);
    let c = community::detect(&v, Params::default(), &Task::default()).unwrap();
    assert!(
        (8..=16).contains(&c.info.len()),
        "{} comunidades",
        c.info.len()
    );
}

#[test]
fn paths_bfs_dijkstra_and_yen() {
    let t = Topology::from_edges(
        5,
        true,
        &[
            (0, 1, 1.0),
            (1, 4, 10.0),
            (0, 2, 2.0),
            (2, 3, 2.0),
            (3, 4, 2.0),
            (1, 3, 4.0),
        ],
    );
    let v = GraphView::full(&t);
    let hops = shortest_path(&v, 0, 4, Length::Hops).unwrap().unwrap();
    assert_eq!((hops.nodes, hops.cost), (vec![0, 1, 4], 2.0));
    let cost = shortest_path(&v, 0, 4, Length::Weight).unwrap().unwrap();
    assert_eq!((cost.nodes, cost.cost), (vec![0, 2, 3, 4], 6.0));
    assert_eq!(shortest_path(&v, 4, 0, Length::Weight).unwrap(), None);
    let k = k_shortest_paths(&v, 0, 4, 9, Length::Weight, &Task::default()).unwrap();
    assert_eq!(
        k.iter().map(|p| p.cost).collect::<Vec<_>>(),
        vec![6.0, 7.0, 11.0]
    );
    let neg = Topology::from_edges(2, true, &[(0, 1, -1.0)]);
    assert!(shortest_path(&GraphView::full(&neg), 0, 1, Length::Weight).is_err());
}

#[test]
fn ego_networks_follow_direction() {
    let t = unit(5, true, &[(0, 1), (1, 2), (2, 3), (3, 4)]);
    let v = GraphView::full(&t);
    let run = |d, depth| ego_network(&v, 2, depth, d, 100).nodes;
    assert_eq!(run(Direction::Upstream, 9), vec![2, 1, 0]);
    assert_eq!(run(Direction::Downstream, 1), vec![2, 3]);
    assert_eq!(
        ego_network(&v, 2, 1, Direction::Both, 100).edges,
        vec![1, 2]
    );
    assert!(ego_network(&v, 2, 2, Direction::Both, 2).truncated);
}

#[test]
fn fraud_patterns_are_found() {
    let g = Demo::Fraud.build();
    let v = GraphView::full(&g.topo);
    let task = Task::default();
    let c = anomaly::cycles(
        &v,
        CycleParams {
            min_weight: 40_000.0,
            ..Default::default()
        },
        &task,
    )
    .unwrap();
    assert_eq!(c.cycles.len(), 7, "anillos sembrados");
    let (p, _) = anomaly::pass_through(&v, PassThroughParams::default()).unwrap();
    let mules = p
        .iter()
        .filter(|x| g.id(x.node).starts_with("ACC-8"))
        .count();
    assert_eq!(mules, 12);
    let com = community::detect(&v, Params::default(), &task).unwrap();
    let b = betweenness(&v, SampleParams::default(), &task).unwrap();
    let (brokers, part) = anomaly::brokers(&v, &com.label, &b.values, BrokerParams::default());
    assert!(brokers.iter().any(|x| g.id(x.node).starts_with("ACC-9")));
    assert!(part.iter().all(|&p| (0.0..1.0).contains(&p)));
    let o = anomaly::outliers(&v, &com.label, 3.5);
    assert!(!o.nodes.is_empty() && !o.edges.is_empty());
}

#[test]
fn robust_z_and_participation_by_hand() {
    let z = anomaly::robust_z(&[1.0, 2.0, 3.0, 4.0, 100.0]);
    near(z[2], 0.0, 1e-12);
    near(z[4], 97.0 * 0.6745, 1e-9);
    assert!(anomaly::robust_z(&[5.0; 6]).iter().all(|&z| z == 0.0));
    let t = unit(5, false, &[(0, 1), (0, 2), (0, 3), (0, 4)]);
    let p = anomaly::participation(&GraphView::full(&t), &[0, 0, 0, 1, 1]);
    near(p[0], 0.5, 1e-12);
    near(p[1], 0.0, 1e-12);
}

#[test]
fn impact_reports_exact_deltas() {
    // Dos triángulos unidos por el nodo 6.
    let t = Topology::from_edges(
        7,
        true,
        &[
            (0, 1, 1.0),
            (1, 2, 1.0),
            (2, 0, 1.0),
            (2, 6, 5.0),
            (6, 3, 4.0),
            (3, 4, 1.0),
            (4, 5, 1.0),
            (5, 3, 1.0),
        ],
    );
    let mut m = Masks::all(7, 8);
    let before = m.view(&t);
    m.dropped_nodes.insert(6);
    let i = impact(
        &before,
        &m.view(&t),
        Some(&Ends::pair(2, 3)),
        None,
        &Task::default(),
    )
    .unwrap();
    assert_eq!((i.lcc_before, i.lcc_after, i.new_components), (7, 3, 1));
    assert_eq!(i.blast_radius.len(), 3);
    assert_eq!((i.flow_before, i.flow_after), (Some(4.0), Some(0.0)));
}

#[test]
fn percolation_matches_direct_simulation() {
    // Clique K_n: s(q) = (n − q)/n, luego R = (n − 1)/(2n).
    let t = unit(20, false, &clique(20));
    let v = GraphView::full(&t);
    for c in percolation(&v, &CurveParams::default(), &Task::default()).unwrap() {
        near(c.robustness, 19.0 / 40.0, 1e-12);
        near(c.points[30].1, 0.7, 1e-12);
    }
    let g = Demo::Community10k.build();
    let v = GraphView::full(&g.topo);
    let p = CurveParams {
        strategies: vec![Strategy::Degree, Strategy::Random],
        ..Default::default()
    };
    let c = percolation(&v, &p, &Task::default()).unwrap();
    let (attack, random) = (&c[0], &c[1]);
    assert!(attack.robustness < random.robustness && random.robustness < 0.5);
    assert!(attack.points.windows(2).all(|w| w[0].1 >= w[1].1));
    // Comprobación directa del 5 % por grado.
    let mut order: Vec<u32> = v.active_nodes();
    order.sort_by_key(|&u| (std::cmp::Reverse(t_deg(&v, u)), u));
    let mut w = v.clone();
    order[..500].iter().for_each(|&u| w.drop_node(u));
    near(
        attack.points[5].1,
        weak_components(&w).largest() as f64 / 10_000.0,
        1e-12,
    );
}

fn t_deg(v: &GraphView<'_>, u: u32) -> usize {
    v.neighbors(u).count()
}

#[test]
fn masks_are_respected_everywhere() {
    let g = Demo::Fraud.build();
    let mut m = Masks::all(g.node_count(), g.edge_count());
    (0..50).for_each(|u| m.dropped_nodes.insert(u));
    let v = m.view(&g.topo);
    let r = pagerank(&v, PageRankParams::default(), &Task::default()).unwrap();
    assert!(r.values[..50].iter().all(|x| x.is_nan()));
    near(r.values[50..].iter().sum(), 1.0, 1e-9);
    let c = community::detect(&v, Params::default(), &Task::default()).unwrap();
    assert!(c.label[..50].iter().all(|&l| l < 0) && c.label[50..].iter().all(|&l| l >= 0));
}

#[test]
fn cancellation_stops_long_jobs() {
    let g = Demo::Community10k.build();
    let task = Task::default();
    task.cancel();
    let v = GraphView::full(&g.topo);
    let r = betweenness(&v, SampleParams::default(), &task);
    assert_eq!(r.unwrap_err(), AlgoError::Cancelled);
    assert!(percolation(&v, &CurveParams::default(), &task).is_err());
}

#[test]
fn reports_include_every_section() {
    let mut g = Demo::Fraud.build();
    let topo = g.topo.clone();
    let v = GraphView::full(&topo);
    let task = Task::default();
    let pr = pagerank(&v, PageRankParams::default(), &task).unwrap();
    g.nodes.set_metric("pagerank", pr.values);
    let com = community::detect(&v, Params::default(), &task).unwrap();
    let cyc = anomaly::cycles(&v, CycleParams::default(), &task).unwrap();
    let curves = percolation(&v, &CurveParams::default(), &task).unwrap();
    let mut w = v.clone();
    w.drop_node(0);
    let imp = impact(&v, &w, None, None, &task).unwrap();
    let findings = anomaly::cycle_findings(&cyc);
    for (lang, word) in [
        (Lang::Es, "Curva de percolación"),
        (Lang::En, "Percolation curve"),
    ] {
        let r = report::ReportInput {
            graph: &g,
            view: &v,
            lang,
            seed: 42,
            generated_at: 0,
            modularity: Some(com.modularity),
            communities: &com.info,
            findings: &findings,
            impact: Some(&imp),
            curves: &curves,
            views: &[],
            compare: None,
            accent: [0x14, 0x19, 0x20],
            top: 10,
        };
        let (md, html) = (report::markdown(&r), report::html(&r));
        assert!(md.contains(word) && html.contains(word));
        assert!(html.contains("<svg") && !md.contains("<svg"));
        assert!(md.contains("PageRank") && md.contains(g.hash()));
    }
}

#[test]
fn eigenvector_and_katz_match_known_values() {
    // Valores de referencia de NetworkX para el club de kárate.
    let t = karate();
    let v = GraphView::full(&t);
    let e = eigenvector(&v, &Task::default()).unwrap();
    assert!(e.converged);
    near(e.values[0], 0.35548, 1e-4);
    near(e.values[33], 0.37337, 1e-4);
    near(e.values[16], 0.02363, 1e-4);
    let k = katz(&v, Some(0.1), &Task::default()).unwrap();
    assert!(k.converged);
    near(k.values[0], 0.32132, 1e-4);
    near(k.values[33], 0.33145, 1e-4);

    // Estrella: centro √½ y hojas √(1/2n). Es bipartita y aun así converge.
    let t = unit(5, false, &[(0, 1), (0, 2), (0, 3), (0, 4)]);
    let e = eigenvector(&GraphView::full(&t), &Task::default()).unwrap();
    assert!(e.converged);
    near(e.values[0], 0.5f64.sqrt(), 1e-8);
    near(e.values[1], 0.125f64.sqrt(), 1e-8);

    // Katz en un camino dirigido: 1, 1 + α, 1 + α + α².
    let t = unit(3, true, &[(0, 1), (1, 2)]);
    let k = katz(&GraphView::full(&t), Some(0.5), &Task::default()).unwrap();
    near(k.values[1] / k.values[0], 1.5, 1e-9);
    near(k.values[2] / k.values[0], 1.75, 1e-9);
}

#[test]
fn power_methods_report_when_they_do_not_converge() {
    // Un grafo acíclico no tiene valor propio dominante.
    let t = unit(3, true, &[(0, 1), (1, 2)]);
    let v = GraphView::full(&t);
    assert!(!eigenvector(&v, &Task::default()).unwrap().converged);
    assert!(katz(&v, None, &Task::default()).unwrap().converged);
    // λ = 1/α en un triángulo con α = 0,5: la serie diverge por encima.
    let t = unit(3, false, &[(0, 1), (1, 2), (2, 0)]);
    let v = GraphView::full(&t);
    assert!(matches!(
        katz(&v, Some(0.6), &Task::default()),
        Err(AlgoError::Invalid(_))
    ));
    assert!(katz(&v, None, &Task::default()).unwrap().converged);
    let t = unit(2, false, &[]);
    let e = eigenvector(&GraphView::full(&t), &Task::default()).unwrap();
    assert!(e.converged);
    near(e.values[0], 0.5f64.sqrt(), 1e-12);
}

/// Proyecto de libro: A3 B4 C2 D5 E1 F2 como pesos de arista.
fn project_plan() -> Topology {
    Topology::from_edges(
        6,
        true,
        &[
            (0, 1, 3.0),
            (0, 2, 2.0),
            (1, 3, 4.0),
            (2, 3, 1.0),
            (2, 4, 7.0),
            (3, 5, 3.0),
            (4, 5, 2.0),
        ],
    )
}

#[test]
fn topological_order_and_critical_path() {
    let t = project_plan();
    let mut v = GraphView::full(&t);
    let Order::Sorted(o) = topological_order(&v, &Task::default()).unwrap() else {
        panic!()
    };
    assert_eq!(o, [0, 1, 2, 3, 4, 5]);
    assert_eq!(ranks(6, &o), [1, 2, 3, 4, 5, 6]);
    let p = critical_path(&v, &Task::default()).unwrap().unwrap();
    assert_eq!((p.nodes, p.length), (vec![0, 2, 4, 5], 11.0));
    assert_eq!(p.edges, [1, 4, 6]);
    // Al caer un nodo se recalcula sobre lo que queda.
    v.drop_node(4);
    let p = critical_path(&v, &Task::default()).unwrap().unwrap();
    assert_eq!((p.nodes, p.length), (vec![0, 1, 3, 5], 10.0));
}

#[test]
fn report_describes_structure_and_changes() {
    use graphaxis_core::{compare::compare, view::metric, BitSet, ColumnData, ColumnKind};
    let build = |w: f32| {
        let mut b = graphaxis_core::GraphBuilder::new("obra", true);
        let id = ["A", "B", "C", "D", "E", "F"].map(|x| b.node(x));
        let t = project_plan();
        for e in 0..t.edge_count() {
            let (x, y) = (t.edge_sources[e], t.edge_targets[e]);
            let k = if e == 0 { w } else { t.edge_weights[e] };
            b.edge(id[x as usize], id[y as usize], k);
        }
        b.finish(vec![], vec![]).unwrap()
    };
    let (mut g, old) = (build(3.0), build(9.0));
    let c = compare(&g, &old);
    let topo = g.topo.clone();
    let v = GraphView::full(&topo);
    let p = critical_path(&v, &Task::default()).unwrap().unwrap();
    let on = BitSet::from_indices(v.m(), p.edges);
    let edges = &mut g.edges;
    edges.set(metric::CRITICAL, ColumnKind::Metric, ColumnData::Bool(on));
    g.nodes
        .set_metric_int(metric::TOPO_ORDER, ranks(6, &[0, 1, 2, 3, 4, 5]));
    let md = report::markdown(&report::ReportInput {
        graph: &g,
        view: &v,
        lang: Lang::Es,
        seed: 1,
        generated_at: 0,
        modularity: None,
        communities: &[],
        findings: &[],
        impact: None,
        curves: &[],
        views: &[],
        compare: Some(("plan viejo", &old, &c)),
        accent: [0; 3],
        top: 5,
    });
    assert!(md.contains("A → B → C → D → E → F"), "{md}");
    assert!(md.contains("Longitud: 11"), "{md}");
    assert!(md.contains("| 1 | A | C | 2 |") && md.contains("| 3 | E | F | 2 |"));
    assert!(md.contains("plan viejo") && md.contains("weight: 9 → 3"));
}

#[test]
fn every_blocking_cycle_is_reported() {
    let t = unit(
        8,
        true,
        &[
            (0, 1),
            (1, 2),
            (2, 1),
            (3, 4),
            (4, 5),
            (5, 3),
            (6, 6),
            (2, 3),
        ],
    );
    let mut v = GraphView::full(&t);
    let Order::Blocked(c) = topological_order(&v, &Task::default()).unwrap() else {
        panic!()
    };
    let nodes: Vec<_> = c.iter().map(|c| c.nodes.clone()).collect();
    assert_eq!(nodes, [vec![1, 2], vec![3, 4, 5], vec![6]]);
    assert_eq!(critical_path(&v, &Task::default()).unwrap(), Err(c));
    // Fuera de la vista, los ciclos dejan de estorbar.
    [2, 6, 5].into_iter().for_each(|u| v.drop_node(u));
    assert!(matches!(
        topological_order(&v, &Task::default()).unwrap(),
        Order::Sorted(_)
    ));
    let t = unit(2, false, &[(0, 1)]);
    assert!(topological_order(&GraphView::full(&t), &Task::default()).is_err());
}

#[test]
fn spanning_forests() {
    // Ejemplo clásico de Kruskal: mínimo 39 con 7 nodos (A–G).
    let t = Topology::from_edges(
        8,
        false,
        &[
            (0, 1, 7.0),
            (0, 3, 5.0),
            (1, 2, 8.0),
            (1, 3, 9.0),
            (1, 4, 7.0),
            (2, 4, 5.0),
            (3, 4, 15.0),
            (3, 5, 6.0),
            (4, 5, 8.0),
            (4, 6, 9.0),
            (5, 6, 11.0),
            (6, 6, 1.0),
        ],
    );
    let v = GraphView::full(&t);
    let f = spanning_forest(&v, false, &Task::default()).unwrap();
    assert_eq!((f.total, f.edges.len(), f.trees), (39.0, 6, 2));
    let f = spanning_forest(&v, true, &Task::default()).unwrap();
    assert_eq!((f.total, f.edges.len(), f.trees), (59.0, 6, 2));
}

#[test]
fn structure_on_empty_views() {
    let t = Topology::from_edges(0, true, &[]);
    let v = GraphView::full(&t);
    let task = Task::default();
    assert_eq!(topological_order(&v, &task).unwrap(), Order::Sorted(vec![]));
    assert_eq!(
        critical_path(&v, &task).unwrap(),
        Ok(CriticalPath::default())
    );
    assert_eq!(spanning_forest(&v, true, &task).unwrap().trees, 0);
    assert!(eigenvector(&v, &task).is_err() && katz(&v, None, &task).is_err());
}
