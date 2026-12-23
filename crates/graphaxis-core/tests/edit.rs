//! Operaciones de edición y su reversibilidad.

use graphaxis_core::{
    demos::Demo,
    edit::{Delta, Edited},
    ColumnKind, ColumnType, Edit, Graph, GraphBuilder, On, Rng, TextColumn, Value,
};

fn sample() -> Graph {
    let mut b = GraphBuilder::new("t", true);
    let ids: Vec<u32> = ["a", "b", "c", "d"].map(|s| b.node(s)).to_vec();
    b.edge(ids[0], ids[1], 1.0);
    b.edge(ids[1], ids[2], 2.0);
    b.edge(ids[2], ids[0], 3.0);
    b.edge(ids[2], ids[3], 4.0);
    b.label_col = Some("label".into());
    let labels: TextColumn = [Some("A"), Some("B"), None, Some("A")]
        .into_iter()
        .collect();
    let kinds: TextColumn = [Some("x"), None, Some("y"), Some("x")]
        .into_iter()
        .collect();
    b.finish(
        vec![
            ("label".into(), graphaxis_core::ColumnData::Text(labels)),
            ("kind".into(), graphaxis_core::ColumnData::Text(kinds)),
            (
                "n".into(),
                graphaxis_core::ColumnData::Int64(vec![1, 2, i64::MIN, 4]),
            ),
        ],
        vec![(
            "cost".into(),
            graphaxis_core::ColumnData::Float64(vec![0.5, 1.5, f64::NAN, 2.5]),
        )],
    )
    .unwrap()
}

fn edit(g: &Graph, f: impl FnOnce(&mut Edit)) -> Edited {
    let mut e = Edit::new(g);
    f(&mut e);
    let r = e.finish().unwrap();
    check(&r.graph);
    r
}

/// Coherencia interna entre topología, tablas e identificadores.
fn check(g: &Graph) {
    let (n, m) = (g.node_count(), g.edge_count());
    assert_eq!((g.ids.len(), g.nodes.len(), g.edges.len()), (n, n, m));
    for c in g.nodes.columns() {
        assert_eq!(c.data.len(), n, "{}", c.name);
    }
    for c in g.edges.columns() {
        assert_eq!(c.data.len(), m, "{}", c.name);
    }
    for u in 0..n as u32 {
        assert_eq!(g.ids.find(g.id(u)), Some(u));
    }
    let ends = g.topo.edge_sources.iter().chain(&g.topo.edge_targets);
    assert!(ends.into_iter().all(|&u| (u as usize) < n));
    let out: usize = (0..n as u32).map(|u| g.topo.raw_out(u).count()).sum();
    assert_eq!(out, m);
}

/// Igualdad total: contenido, columnas especiales, métricas y orden.
fn same(a: &Graph, b: &Graph) {
    // Una edición vacía descarta el hash heredado y obliga a recalcularlo.
    let fresh = |g: &Graph| Edit::new(g).finish().unwrap().graph.hash().to_owned();
    assert_eq!(fresh(a), fresh(b));
    assert_eq!(a.hash(), fresh(a));
    assert_eq!(a.label_col, b.label_col);
    assert_eq!(a.category_col, b.category_col);
    assert_eq!(a.timestamp_col, b.timestamp_col);
    assert_eq!(a.colors, b.colors);
    let t = |g: &Graph| {
        let bits: Vec<u32> = g.topo.edge_weights.iter().map(|w| w.to_bits()).collect();
        (
            g.topo.edge_sources.clone(),
            g.topo.edge_targets.clone(),
            bits,
        )
    };
    assert_eq!(t(a), t(b));
}

fn undo(r: &Edited) -> (Graph, Delta) {
    let (g, redo) = r.undo.apply(&r.graph).unwrap();
    check(&g);
    (g, redo)
}

/// Comprueba que la edición se deshace y se rehace de forma exacta.
fn round(g: &Graph, r: &Edited) {
    let (back, redo) = undo(r);
    same(&back, g);
    let (again, back2) = redo.apply(&back).unwrap();
    same(&again, &r.graph);
    same(&back2.apply(&again).unwrap().0, g);
}

#[test]
fn add_and_remove_elements() {
    let g = sample();
    let r = edit(&g, |e| {
        let x = e.add_node("x", Some([5.0, 6.0])).unwrap();
        e.set(On::Nodes, x, "label", &"Equis".into()).unwrap();
        e.add_edge(x, 0, 7.5).unwrap();
        e.add_edge(x, x, 1.0).unwrap();
        assert!(e.add_node("a", None).is_err());
        assert!(e.add_node("  ", None).is_err());
        assert!(e.add_edge(0, 99, 1.0).is_err());
        assert!(e.add_edge(0, 1, f64::INFINITY).is_err());
    });
    assert_eq!((r.graph.node_count(), r.graph.edge_count()), (5, 6));
    assert_eq!(r.graph.label(4), "Equis");
    assert_eq!(r.placed, [(4, [5.0, 6.0])]);
    assert!(r.structural);
    round(&g, &r);

    let r = edit(&g, |e| {
        e.remove_node(2).unwrap();
        assert!(e.remove_node(2).is_err());
        assert_eq!(e.find("c"), None);
        // El identificador liberado se puede reutilizar en el mismo lote.
        e.add_node("c", None).unwrap();
    });
    assert_eq!((r.graph.node_count(), r.graph.edge_count()), (4, 1));
    assert_eq!(r.nodes.forward(), [0, 1, u32::MAX, 2]);
    assert_eq!(r.nodes.origin(), [0, 1, 3, u32::MAX]);
    assert_eq!(r.graph.id(3), "c");
    round(&g, &r);
}

#[test]
fn rename_ids_and_reject_duplicates() {
    let g = sample();
    let r = edit(&g, |e| {
        assert!(e.rename_node(0, "b").is_err());
        assert!(e.rename_node(0, "").is_err());
        e.rename_node(0, "z").unwrap();
        e.rename_node(1, "a").unwrap();
        assert_eq!(e.find("b"), None);
        assert_eq!(e.unique_id("z"), "z-2");
        assert_eq!(e.unique_id("libre"), "libre");
    });
    assert_eq!((r.graph.id(0), r.graph.id(1)), ("z", "a"));
    assert!(!r.structural, "renombrar no invalida los análisis");
    assert!(std::sync::Arc::ptr_eq(&r.graph.topo, &g.topo));
    round(&g, &r);
}

#[test]
fn edges_reverse_weights_and_direction() {
    let g = sample();
    let r = edit(&g, |e| {
        e.reverse_edge(0).unwrap();
        e.set_ends(1, 3, 3).unwrap();
        e.set_weight(2, 9.0).unwrap();
    });
    assert_eq!(r.graph.topo.edge_sources[0], 1);
    assert_eq!(r.graph.topo.edge_targets[1], 3);
    assert_eq!(r.graph.topo.edge_weights[2], 9.0);
    round(&g, &r);

    let r = edit(&g, |e| e.set_weight(3, 0.25).unwrap());
    assert!(r.structural);
    assert_eq!(r.graph.topo.out_offsets, g.topo.out_offsets);
    round(&g, &r);

    let r = edit(&g, |e| e.set_directed(false));
    assert!(r.structural && !r.graph.topo.directed);
    assert_eq!(r.graph.topo.degree(2), 3);
    round(&g, &r);
}

#[test]
fn merge_keeps_edges_and_fills_gaps() {
    let g = sample();
    let r = edit(&g, |e| e.merge_nodes(1, &[2, 1]).unwrap());
    let h = &r.graph;
    assert_eq!((h.node_count(), h.edge_count()), (3, 3));
    // b→c era interna; c→a y c→d salen ahora de b.
    assert_eq!(h.topo.edge_sources, [0, 1, 1]);
    assert_eq!(h.topo.edge_targets, [1, 0, 2]);
    // El atributo vacío de b se rellena con el de c; el resto se conserva.
    assert_eq!(h.nodes.data("kind").unwrap().text(1), "y");
    assert_eq!(h.label(1), "B");
    round(&g, &r);
}

#[test]
fn columns_add_rename_retype_remove() {
    let g = sample();
    let r = edit(&g, |e| {
        e.add_column(On::Nodes, "score", ColumnType::Float).unwrap();
        e.set(On::Nodes, 1, "score", &"1,5".into()).unwrap();
        assert!(e.set(On::Nodes, 1, "score", &"hola".into()).is_err());
        assert!(e.set(On::Nodes, 1, "nope", &Value::Null).is_err());
        assert!(e.add_column(On::Nodes, "kind", ColumnType::Text).is_err());
        assert!(e
            .add_column(On::Nodes, "pagerank", ColumnType::Text)
            .is_err());
        assert!(e.add_column(On::Edges, "weight", ColumnType::Text).is_err());
        assert!(e.add_column(On::Edges, " ", ColumnType::Text).is_err());
        e.rename_column(On::Nodes, "label", "nombre").unwrap();
        e.rename_column(On::Nodes, "n", "label").unwrap();
        e.remove_column(On::Edges, "cost").unwrap();
        e.add_column(On::Edges, "cuando", ColumnType::Timestamp)
            .unwrap();
        e.set(On::Edges, 0, "cuando", &"2025-03-04".into()).unwrap();
        e.set_timestamp_column(Some("cuando")).unwrap();
        e.set_category_column(Some("kind")).unwrap();
        assert!(e.set_label_column(Some("score")).is_err());
    });
    let h = &r.graph;
    assert_eq!(h.nodes.data("score").unwrap().num(1), Some(1.5));
    assert_eq!(h.label_col.as_deref(), Some("nombre"));
    assert_eq!(h.label(0), "A");
    assert_eq!(h.nodes.data("label").unwrap().num(0), Some(1.0));
    assert!(h.edges.data("cost").is_none());
    assert_eq!(h.timestamps().unwrap()[0], 1_741_046_400);
    assert_eq!(r.renamed.len(), 2);
    assert!(!r.structural);
    round(&g, &r);

    let r = edit(&g, |e| {
        assert!(e
            .retype_column(On::Nodes, "kind", ColumnType::Int, false)
            .is_err());
        assert_eq!(
            e.retype_column(On::Nodes, "kind", ColumnType::Int, true)
                .unwrap(),
            3
        );
        assert_eq!(
            e.retype_column(On::Nodes, "n", ColumnType::Text, false)
                .unwrap(),
            0
        );
    });
    assert_eq!(r.graph.nodes.data("n").unwrap().text(3), "4");
    assert!(r.graph.nodes.data("kind").unwrap().is_null(0));
    round(&g, &r);
}

#[test]
fn metrics_are_read_only_and_follow_their_rows() {
    let mut g = sample();
    g.nodes.set_metric("pagerank", vec![0.1, 0.2, 0.3, 0.4]);
    let r = edit(&g, |e| {
        assert!(e.set(On::Nodes, 0, "pagerank", &Value::Float(1.0)).is_err());
        assert!(e.remove_column(On::Nodes, "pagerank").is_err());
        e.remove_node(1).unwrap();
        e.add_node("e", None).unwrap();
    });
    let c = r.graph.nodes.column("pagerank").unwrap();
    assert_eq!(c.kind, ColumnKind::Metric);
    assert_eq!((c.data.num(1), c.data.num(3)), (Some(0.3), None));
    round(&g, &r);
}

#[test]
fn empty_and_single_node_graphs() {
    let g = GraphBuilder::new("vacío", true)
        .finish(vec![], vec![])
        .unwrap();
    let r = edit(&g, |e| {
        let id = e.unique_id("");
        assert_eq!(id, "n1");
        e.add_node(&id, None).unwrap();
        e.add_column(On::Nodes, "label", ColumnType::Text).unwrap();
        e.set(On::Nodes, 0, "label", &"Uno".into()).unwrap();
        e.set_label_column(Some("label")).unwrap();
    });
    assert_eq!(r.graph.label(0), "Uno");
    round(&g, &r);
    let one = r.graph;
    let r = edit(&one, |e| e.remove_node(0).unwrap());
    assert_eq!(r.graph.node_count(), 0);
    round(&one, &r);
}

/// Aplica entre una y cinco operaciones al azar. Los errores de validación son
/// parte del ejercicio: no deben alterar el lote.
fn random_edit(g: &Graph, rng: &mut Rng, step: usize) -> Edited {
    let mut e = Edit::new(g);
    let types = ColumnType::ALL;
    for k in 0..1 + rng.below(5) {
        let (n, m) = (g.node_count() as u32 + 2, g.edge_count() as u32 + 2);
        let u = rng.below(n as usize) as u32;
        let v = rng.below(n as usize) as u32;
        let a = rng.below(m as usize) as u32;
        let on = On::edges(rng.chance(0.5));
        let cols = e.attributes(on);
        let col = (!cols.is_empty()).then(|| cols[rng.below(cols.len())].0.clone());
        let _ = match rng.below(17) {
            0 | 1 => e.add_node(&format!("nuevo-{step}-{k}"), None).map(drop),
            2 | 3 => e.add_edge(u, v, rng.uniform(-5.0, 5.0)).map(drop),
            4 => e.remove_node(u),
            5 => e.remove_edge(a),
            6 => e.rename_node(u, &format!("id-{}", rng.below(40))),
            7 => e.set_weight(a, rng.f64() * 10.0),
            8 => e.set_ends(a, u, v),
            9 => e.reverse_edge(a),
            10 => {
                e.set_directed(rng.chance(0.5));
                Ok(())
            }
            11 => e.merge_nodes(u, &[v]),
            12 => e.add_column(on, &format!("c{}", rng.below(6)), *rng.pick(&types)),
            13 => col.map_or(Ok(()), |c| {
                e.rename_column(on, &c, &format!("c{}", rng.below(6)))
            }),
            14 => col.map_or(Ok(()), |c| e.remove_column(on, &c)),
            15 => col.map_or(Ok(()), |c| {
                let ty = *rng.pick(&types);
                e.retype_column(on, &c, ty, true).map(drop)
            }),
            _ => {
                let row = if on == On::Nodes { u } else { a };
                let v = match rng.below(4) {
                    0 => Value::Null,
                    1 => Value::Int(rng.below(9) as i64),
                    2 => Value::Text(format!("t{}", rng.below(30))),
                    _ => "2024-05-06".into(),
                };
                col.map_or(Ok(()), |c| e.set(on, row, &c, &v))
            }
        };
    }
    let r = e.finish().unwrap();
    check(&r.graph);
    r
}

#[test]
fn random_sequences_undo_and_redo_exactly() {
    for seed in 0..60 {
        let mut rng = Rng::new(seed);
        let start = if seed % 6 == 0 {
            Demo::ALL[seed as usize / 6 % 3].build()
        } else {
            sample()
        };
        let mut states = vec![start.clone()];
        let mut back = Vec::new();
        let mut g = start;
        for step in 0..40 {
            let r = random_edit(&g, &mut rng, step);
            back.push(r.undo);
            g = r.graph;
            states.push(g.clone());
        }
        let last = g.clone();
        let mut forward = Vec::new();
        for i in (0..back.len()).rev() {
            let (h, redo) = back[i].apply(&g).unwrap();
            check(&h);
            same(&h, &states[i]);
            forward.push(redo);
            g = h;
        }
        while let Some(d) = forward.pop() {
            g = d.apply(&g).unwrap().0;
        }
        same(&g, &last);
    }
}

/// Con 50.000 nodos y 200.000 aristas un lote debe tardar menos de 100 ms.
#[test]
fn large_batches_are_fast() {
    let (n, m) = (50_000u32, 200_000);
    let mut rng = Rng::new(1);
    let mut b = GraphBuilder::new("grande", true);
    for u in 0..n {
        b.node(&format!("nodo-{u}"));
    }
    for _ in 0..m {
        let (x, y) = (rng.below(n as usize) as u32, rng.below(n as usize) as u32);
        b.edge(x, y, rng.f32());
    }
    let label: TextColumn = (0..n).map(|_| Some("etiqueta")).collect();
    let g = b
        .finish(
            vec![("label".into(), graphaxis_core::ColumnData::Text(label))],
            vec![],
        )
        .unwrap();
    let limit = if cfg!(debug_assertions) {
        3000.0
    } else {
        100.0
    };
    let run = |what: &str, f: &dyn Fn(&mut Edit)| {
        let t = std::time::Instant::now();
        let mut e = Edit::new(&g);
        f(&mut e);
        let r = e.finish().unwrap();
        let edit = t.elapsed().as_secs_f64() * 1e3;
        let t = std::time::Instant::now();
        let (back, _) = r.undo.apply(&r.graph).unwrap();
        let undo = t.elapsed().as_secs_f64() * 1e3;
        println!("{what}: {edit:.1} ms, deshacer {undo:.1} ms");
        assert!(
            edit < limit && undo < limit,
            "{what}: {edit:.1} / {undo:.1} ms"
        );
        assert_eq!(back.edge_count(), m);
    };
    run("añadir un nodo", &|e| {
        let u = e.add_node("x", None).unwrap();
        e.add_edge(u, 0, 1.0).unwrap();
    });
    run("borrar 1.000 nodos", &|e| {
        (0..1000).for_each(|u| e.remove_node(u * 7).unwrap());
    });
    run("editar 10.000 celdas", &|e| {
        for u in 0..10_000 {
            let v = Value::Text(format!("t{u}"));
            e.set(On::Nodes, u, "label", &v).unwrap();
        }
    });
}
