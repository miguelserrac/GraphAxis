//! Similitud y predicción de enlaces contra valores calculados a mano.

use graphaxis_algo::{similarity::*, AlgoError, Task};
use graphaxis_core::{view::Suggestion, BitSet, GraphView, Rng, Topology};
use std::collections::HashSet;

fn graph(n: usize, directed: bool, e: &[(u32, u32)]) -> Topology {
    let e: Vec<_> = e.iter().map(|&(a, b)| (a, b, 1.0)).collect();
    Topology::from_edges(n, directed, &e)
}

fn near(a: f64, b: f64) {
    assert!((a - b).abs() < 1e-9, "{a} ≠ {b}");
}

/// 0 y 1 comparten el 2, que tiene tres vecinos, y el 3, que tiene dos.
const HAND: [(u32, u32); 6] = [(0, 2), (0, 3), (1, 2), (1, 3), (1, 4), (5, 2)];

fn by_hand(m: Metric) -> f64 {
    match m {
        Metric::CommonNeighbors => 2.0,
        Metric::Jaccard => 2.0 / 3.0,
        Metric::AdamicAdar => 1.0 / 3f64.ln() + 1.0 / 2f64.ln(),
        Metric::ResourceAllocation => 1.0 / 3.0 + 1.0 / 2.0,
        Metric::Cosine => 2.0 / 6f64.sqrt(),
        Metric::PreferentialAttachment => 6.0,
    }
}

fn pair(v: &GraphView<'_>, m: Metric, dir: Vicinity, a: u32, b: u32) -> Option<Suggestion> {
    let p = predict(v, m, dir, 100, &HashSet::new(), &Task::default()).unwrap();
    let ends = |c: &Suggestion| (c.source.min(c.target), c.source.max(c.target));
    p.links.into_iter().find(|c| ends(c) == (a, b))
}

#[test]
fn every_metric_matches_hand_values() {
    let t = graph(6, false, &HAND);
    let v = GraphView::full(&t);
    for m in Metric::ALL {
        let c = pair(&v, m, Vicinity::Both, 0, 1).unwrap();
        near(c.score, by_hand(m));
        assert_eq!(c.common, [2, 3]);
        if m == Metric::PreferentialAttachment {
            continue;
        }
        let s = similar(&v, 0, m, Vicinity::Both, 10).unwrap();
        let one = s.iter().find(|x| x.node == 1).unwrap();
        near(one.score, by_hand(m));
        assert_eq!(
            (one.common.as_slice(), one.linked),
            ([2, 3].as_slice(), false)
        );
    }
    assert!(matches!(
        similar(&v, 0, Metric::PreferentialAttachment, Vicinity::Both, 5),
        Err(AlgoError::Invalid(_))
    ));
}

#[test]
fn directed_graphs_choose_their_vicinity() {
    let t = graph(6, true, &HAND);
    let v = GraphView::full(&t);
    for m in Metric::ALL {
        near(pair(&v, m, Vicinity::Out, 0, 1).unwrap().score, by_hand(m));
    }
    // Por entrantes, 2 y 3 comparten a 0 (dos salientes) y a 1 (tres).
    let c = pair(&v, Metric::AdamicAdar, Vicinity::In, 2, 3).unwrap();
    near(c.score, 1.0 / 2f64.ln() + 1.0 / 3f64.ln());
    assert_eq!(c.common, [0, 1]);
    assert!(pair(&v, Metric::Jaccard, Vicinity::Out, 2, 3).is_none());
    assert!(pair(&v, Metric::Jaccard, Vicinity::In, 0, 1).is_none());
}

#[test]
fn suggested_links_are_new_and_follow_the_flow() {
    // 0 → 1 → 2: falta 0 → 2, y no 2 → 0.
    let t = graph(3, true, &[(0, 1), (1, 2)]);
    let v = GraphView::full(&t);
    let c = pair(&v, Metric::CommonNeighbors, Vicinity::Both, 0, 2).unwrap();
    assert_eq!((c.source, c.target), (0, 2));
    let t = graph(3, true, &[(2, 1), (1, 0)]);
    let c = pair(&GraphView::full(&t), Metric::Cosine, Vicinity::Both, 0, 2).unwrap();
    assert_eq!((c.source, c.target), (2, 0));
    // Lo descartado y lo ya conectado no aparece, tampoco en paralelo.
    let t = graph(6, false, &HAND);
    let v = GraphView::full(&t);
    let skip = HashSet::from([(0, 1)]);
    for m in Metric::ALL {
        let p = predict(&v, m, Vicinity::Both, 100, &skip, &Task::default()).unwrap();
        for c in p.links {
            let key = (c.source.min(c.target), c.source.max(c.target));
            assert_ne!(key, (0, 1));
            assert!(!HAND.iter().any(|&(a, b)| (a.min(b), a.max(b)) == key));
            assert_ne!(c.source, c.target);
        }
    }
}

fn random(n: usize, m: usize, seed: u64) -> Topology {
    let mut r = Rng::new(seed);
    let mut seen = HashSet::new();
    let mut e = Vec::new();
    while e.len() < m {
        let (a, b) = (r.below(n) as u32, r.below(n) as u32);
        if a != b && seen.insert((a.min(b), a.max(b))) {
            e.push((a, b));
        }
    }
    graph(n, false, &e)
}

/// Grupos de 20 nodos muy conectados entre sí.
fn groups(n: usize, seed: u64) -> Topology {
    let mut r = Rng::new(seed);
    let mut e = Vec::new();
    for a in 0..n as u32 {
        for b in a + 1..n as u32 {
            let p = if a / 20 == b / 20 { 0.5 } else { 0.002 };
            if r.f64() < p {
                e.push((a, b));
            }
        }
    }
    graph(n, false, &e)
}

#[test]
fn the_ranking_equals_brute_force() {
    let t = random(120, 700, 3);
    let mut nodes = BitSet::from_indices(120, 0..120);
    nodes.set(7, false);
    let v = GraphView::new(&t, nodes, BitSet::from_indices(700, 0..700));
    for m in Metric::ALL {
        let p = predict(&v, m, Vicinity::Both, 40, &HashSet::new(), &Task::default()).unwrap();
        let mut brute = Vec::new();
        for a in 0..120u32 {
            for b in a + 1..120 {
                let linked = v.neighbors(a).any(|x| x.0 == b);
                let common = common_neighbors(&v, a, b, Vicinity::Both);
                let deg = |u: u32| v.neighbors(u).count() as f64;
                let far = common.is_empty() && m != Metric::PreferentialAttachment;
                if linked || far || a == 7 || b == 7 {
                    continue;
                }
                let c = common.len() as f64;
                let s = match m {
                    Metric::CommonNeighbors => c,
                    Metric::Jaccard => c / (deg(a) + deg(b) - c),
                    Metric::AdamicAdar => common.iter().map(|&z| 1.0 / deg(z).ln()).sum(),
                    Metric::ResourceAllocation => common.iter().map(|&z| 1.0 / deg(z)).sum(),
                    Metric::Cosine => c / (deg(a) * deg(b)).sqrt(),
                    Metric::PreferentialAttachment => deg(a) * deg(b),
                };
                brute.push((s, a, b));
            }
        }
        brute.sort_by(|x, y| y.0.total_cmp(&x.0));
        assert_eq!(p.links.len(), 40);
        for (l, b) in p.links.iter().zip(&brute) {
            near(l.score, b.0);
        }
    }
}

#[test]
fn results_do_not_depend_on_the_number_of_threads() {
    let t = random(400, 3000, 5);
    let v = GraphView::full(&t);
    let run = |threads: usize| {
        let pool = rayon::ThreadPoolBuilder::new().num_threads(threads).build();
        pool.unwrap().install(|| {
            let all = Metric::ALL.map(|m| {
                predict(&v, m, Vicinity::Both, 60, &HashSet::new(), &Task::default()).unwrap()
            });
            (
                all,
                evaluate(&v, EvalParams::default(), &Task::default()).unwrap(),
            )
        })
    };
    assert_eq!(run(1), run(4));
}

#[test]
fn evaluation_is_near_chance_on_a_random_graph() {
    let t = random(2000, 10_000, 11);
    let v = GraphView::full(&t);
    let p = EvalParams {
        seed: 9,
        ..Default::default()
    };
    let e = evaluate(&v, p, &Task::default()).unwrap();
    assert_eq!((e.hidden, e.kept, e.best), (1000, 9000, None));
    for s in &e.scores {
        assert!((s.auc - 0.5).abs() < 0.05, "{s:?}");
        assert!(
            !s.beats_chance && s.precision.iter().all(|p| p.1 <= 0.1),
            "{s:?}"
        );
    }
    assert_eq!(e, evaluate(&v, p, &Task::default()).unwrap());
    let other = EvalParams { seed: 10, ..p };
    assert_ne!(e, evaluate(&v, other, &Task::default()).unwrap());
}

#[test]
fn evaluation_recognises_real_structure() {
    let t = groups(400, 4);
    let e = evaluate(
        &GraphView::full(&t),
        EvalParams::default(),
        &Task::default(),
    )
    .unwrap();
    let best = e.best.unwrap();
    assert_ne!(best, Metric::PreferentialAttachment);
    let s = e.scores.iter().find(|s| s.metric == best).unwrap();
    assert!(s.auc > 0.9 && s.precision[0].1 > 20.0 * e.chance, "{s:?}");
}

#[test]
fn small_or_complete_graphs_are_rejected() {
    let few = graph(6, false, &HAND);
    let mut all = Vec::new();
    for a in 0..10 {
        for b in a + 1..10 {
            all.push((a, b));
        }
    }
    let full = graph(10, false, &all);
    for t in [few, full] {
        let e = evaluate(
            &GraphView::full(&t),
            EvalParams::default(),
            &Task::default(),
        );
        assert!(matches!(e, Err(AlgoError::Invalid(_))));
    }
    let t = graph(0, false, &[]);
    let v = GraphView::full(&t);
    for m in Metric::ALL {
        let p = predict(&v, m, Vicinity::Both, 5, &HashSet::new(), &Task::default()).unwrap();
        assert!(p.links.is_empty());
    }
}

#[test]
fn large_scale_free_graphs_respond_and_can_be_cancelled() {
    // 50 000 nodos y 200 000 aristas con conexión preferencial.
    let (n, links) = (50_000u32, 4);
    let mut r = Rng::new(1);
    let mut ends: Vec<u32> = (0..5).collect();
    let mut e = Vec::new();
    for u in 5..n {
        for _ in 0..links {
            let w = ends[r.below(ends.len())];
            if w != u {
                e.push((u, w));
                ends.push(w);
            }
        }
        ends.push(u);
    }
    let t = graph(n as usize, false, &e);
    let v = GraphView::full(&t);
    let start = std::time::Instant::now();
    let p = predict(
        &v,
        Metric::AdamicAdar,
        Vicinity::Both,
        500,
        &HashSet::new(),
        &Task::default(),
    )
    .unwrap();
    assert_eq!(p.links.len(), 500);
    let took = start.elapsed();
    println!("{} aristas: {took:?}", e.len());
    assert!(took.as_secs() < 30, "{took:?}");
    let task = Task::default();
    task.cancel();
    let r = predict(
        &v,
        Metric::Jaccard,
        Vicinity::Both,
        5,
        &HashSet::new(),
        &task,
    );
    assert_eq!(r.unwrap_err(), AlgoError::Cancelled);
}
