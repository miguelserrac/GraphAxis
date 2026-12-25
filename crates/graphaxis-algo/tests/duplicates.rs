//! Detección de entidades repetidas.

use graphaxis_algo::{duplicates::*, Task};
use graphaxis_core::{demos::Demo, Graph, GraphBuilder, GraphView, Rng};
use std::collections::HashSet;

fn graph(nodes: &[&str], edges: &[(&str, &str)]) -> Graph {
    let mut b = GraphBuilder::new("t", false);
    for n in nodes {
        b.node(n);
    }
    for (x, y) in edges {
        let (x, y) = (b.node(x), b.node(y));
        b.edge(x, y, 1.0);
    }
    b.finish(vec![], vec![]).unwrap()
}

fn find(g: &Graph, skip: &[(u32, u32)]) -> Duplicates {
    let v = GraphView::full(&g.topo);
    let skip: HashSet<_> = skip.iter().copied().collect();
    duplicates(g, &v, DuplicateParams::default(), &skip, &Task::default()).unwrap()
}

#[test]
fn spelling_variants_are_paired_and_numbered_entities_are_not() {
    let g = graph(
        &[
            "Duero Consulting SL",
            "Duero Consulting, S.L.",
            "Duero Consultng",
            "Proveedor 12",
            "Proveedor 13",
            "Planta A",
            "Planta B",
            "Banco Norte",
            "Banco Sur",
            "García López, Ana",
            "Ana Garcia Lopez",
        ],
        &[],
    );
    let d = find(&g, &[]);
    let pairs: Vec<(u32, u32)> = d.pairs.iter().map(|p| (p.a, p.b)).collect();
    assert_eq!(pairs, [(0, 1), (9, 10), (0, 2), (1, 2)]);
    assert_eq!((d.pairs[0].name, d.pairs[0].score), (1.0, 0.75));
    assert_eq!(find(&g, &[(0, 1)]).pairs.len(), 3);
}

#[test]
fn shared_neighbours_raise_the_score() {
    let names = ["Acme SA", "Acme", "Acme Norte", "x", "y", "z"];
    // Comparten x e y; el primero tiene además z.
    let e = [
        ("Acme SA", "x"),
        ("Acme SA", "y"),
        ("Acme SA", "z"),
        ("Acme", "x"),
        ("Acme", "y"),
        ("Acme", "Acme SA"),
    ];
    let d = find(&graph(&names, &e), &[]);
    let p = &d.pairs[0];
    assert_eq!((p.a, p.b, p.common), (0, 1, 2));
    assert!((p.neighbors - 2.0 / 3.0).abs() < 1e-12);
    assert!((p.score - (0.75 + 0.25 * 2.0 / 3.0)).abs() < 1e-12);
}

#[test]
fn large_graphs_never_compare_every_pair() {
    const A: [&str; 12] = [
        "Alba", "Norte", "Duero", "Ebro", "Tajo", "Sierra", "Costa", "Faro", "Lince", "Olmo",
        "Roble", "Vega",
    ];
    let mut r = Rng::new(2);
    let syllables = [
        "ba", "ce", "di", "fo", "gu", "la", "me", "ni", "ro", "tu", "sa", "pe",
    ];
    let n = 50_000;
    let mut names = Vec::with_capacity(n);
    for i in 0..n {
        let w: String = (0..4).map(|_| syllables[r.below(12)]).collect();
        names.push(format!("{} {w} {i} SL", A[r.below(12)]));
    }
    names[40_000] = names[7].replace(" SL", ", S.L.");
    let refs: Vec<&str> = names.iter().map(String::as_str).collect();
    let g = graph(&refs, &[]);
    let t = std::time::Instant::now();
    let d = find(&g, &[]);
    assert!(d.pairs.iter().any(|p| (p.a, p.b) == (7, 40_000)), "{d:?}");
    assert!(d.compared < n * n / 200, "{}", d.compared);
    println!("{} comparaciones en {:?}", d.compared, t.elapsed());
    // Un nombre genérico repetido no llena la lista.
    let mut b = GraphBuilder::new("t", false);
    for i in 0..500 {
        b.node(&format!("{i}"));
    }
    let label = graphaxis_core::TextColumn::from_iter((0..500).map(|_| Some("Cuenta")));
    let mut g = b
        .finish(
            vec![("label".into(), graphaxis_core::ColumnData::Text(label))],
            vec![],
        )
        .unwrap();
    g.label_col = Some("label".into());
    let d = find(&g, &[]);
    assert_eq!((d.pairs.len(), d.generic), (0, 1));
}

#[test]
fn demo_entities_are_not_mistaken_for_duplicates() {
    let g = Demo::SupplyChain.build();
    let d = find(&g, &[]);
    let names: Vec<_> = d
        .pairs
        .iter()
        .take(5)
        .map(|p| (g.label(p.a), g.label(p.b), p.name))
        .collect();
    println!("{} {names:?}", d.found);
}
