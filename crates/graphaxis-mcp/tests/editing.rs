//! Edición sobre el estado compartido: historial, remapeo y guardado.

use graphaxis_algo::Task;
use graphaxis_core::{
    demos::Demo,
    io::Mapping,
    project::{Loaded, Project, Source},
    view::{metric, AttrFilter, AttrOp, Finding, FindingKind, Palette},
    ColumnType, Edit, Graph, GraphBuilder, On, Rng, Value,
};
use graphaxis_mcp::{
    jobs::{self, Structure},
    Job, JobInput, SharedGraphState,
};

fn demo() -> SharedGraphState {
    let d = Demo::SupplyChain;
    let source = Source::Demo {
        demo: d.key().into(),
    };
    let mut s = SharedGraphState::default();
    s.load(d.build(), source, Mapping::default());
    s
}

fn run(s: &mut SharedGraphState, j: &Job) {
    let input = JobInput::capture(s).unwrap();
    let out = jobs::execute(j, &input, &Task::default()).unwrap();
    assert!(jobs::apply(s, j, &out));
}

const PAGERANK: Job = Job::PageRank {
    damping: 0.85,
    tolerance: 1e-10,
};

fn graph(s: &SharedGraphState) -> &Graph {
    s.graph.as_ref().unwrap()
}

fn small(directed: bool, edges: &[(&str, &str, f32)]) -> SharedGraphState {
    let mut b = GraphBuilder::new("t", directed);
    for &(x, y, w) in edges {
        let (x, y) = (b.node(x), b.node(y));
        b.edge(x, y, w);
    }
    let mut s = SharedGraphState::default();
    let g = b.finish(vec![], vec![]).unwrap();
    s.load(g, Source::Embedded, Mapping::default());
    s
}

#[test]
fn structure_results_respect_masks_and_report_cycles() {
    let mut s = small(true, &[("a", "b", 2.0), ("b", "c", 3.0), ("c", "a", 1.0)]);
    let exec = |s: &mut SharedGraphState, j: Job| {
        let out = jobs::execute(&j, &JobInput::capture(s).unwrap(), &Task::default()).unwrap();
        assert!(jobs::apply(s, &j, &out));
        out.structure.unwrap()
    };
    let Structure::Blocked(c) = exec(&mut s, Job::Topological) else {
        panic!()
    };
    assert_eq!(c[0].nodes, [0, 1, 2]);
    assert_eq!(
        (s.findings.len(), s.findings[0].kind),
        (1, FindingKind::Cycle)
    );
    assert!(graph(&s).nodes.data(metric::TOPO_ORDER).is_none());
    // Sin la arista que cierra el ciclo sí hay orden.
    s.set_dropped(&[], &[2]);
    assert!(matches!(
        exec(&mut s, Job::Topological),
        Structure::Sorted(o) if o == [0, 1, 2]
    ));
    let Structure::Critical(p) = exec(&mut s, Job::CriticalPath) else {
        panic!()
    };
    assert_eq!((p.length, p.nodes.len()), (5.0, 3));
    let c = graph(&s).edges.data(metric::CRITICAL).unwrap();
    assert_eq!(
        [0, 1, 2].map(|e| c.num(e)),
        [Some(1.0), Some(1.0), Some(0.0)]
    );
    // Con el ciclo de vuelta, los resultados anteriores se retiran.
    s.set_dropped(&[], &[]);
    exec(&mut s, Job::Topological);
    exec(&mut s, Job::CriticalPath);
    assert!(graph(&s).nodes.data(metric::TOPO_ORDER).is_none());
    assert!(graph(&s).edges.data(metric::CRITICAL).is_none());
    for maximum in [false, true] {
        let Structure::Forest(f) = exec(&mut s, Job::Forest { maximum }) else {
            panic!()
        };
        assert_eq!(f.total, if maximum { 5.0 } else { 3.0 });
    }
    assert!(graph(&s).edges.data(metric::FOREST).is_some());
    assert!(graph(&s).edges.data(metric::FOREST_MAX).is_some());
}

#[test]
fn comparison_follows_edits_and_undo() {
    use graphaxis_core::compare::Change;
    let mut s = small(true, &[("a", "b", 2.0), ("b", "c", 3.0)]);
    let other = std::sync::Arc::new(graph(&s).clone());
    s.set_compare("antes".into(), other);
    let count = |s: &SharedGraphState| {
        let r = &s.compare.as_ref().unwrap().result;
        Change::ALL.map(|c| r.count(On::Nodes, c) + r.count(On::Edges, c))
    };
    assert_eq!(count(&s), [0, 0, 0]);
    assert!(!s.dirty);
    s.apply_edit("x", "x", |e| {
        let d = e.add_node("d", None)?;
        e.add_edge(0, d, 1.0)?;
        e.set_weight(0, 9.0)?;
        e.remove_node(2)
    })
    .unwrap();
    assert_eq!(count(&s), [2, 2, 1]);
    s.undo().unwrap();
    assert_eq!(count(&s), [0, 0, 0]);
}

/// Hash recalculado, sin fiarse del que se hereda al deshacer.
fn content(s: &SharedGraphState) -> String {
    let g = Edit::new(graph(s)).finish().unwrap().graph;
    g.hash().to_owned()
}

fn reopen(s: &SharedGraphState, embed: bool) -> SharedGraphState {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("p.graphaxis");
    s.save_job(embed).unwrap().write(&path).unwrap();
    let l: Loaded = Project::load(&path).unwrap();
    assert!(l.hash_matches);
    let mut t = SharedGraphState::default();
    t.open(l);
    t
}

#[test]
fn deleting_remaps_everything_and_undo_restores_it() {
    let mut s = demo();
    run(&mut s, &PAGERANK);
    run(&mut s, &Job::Critical);
    let last = graph(&s).node_count() as u32 - 1;
    s.selection = vec![0, last];
    s.focus.nodes = vec![last, 1];
    s.terminals = (vec![0], vec![last]);
    s.set_dropped(&[last - 1], &[5]);
    s.set_pinned(&[0, last], true);
    s.style.palette = Palette::Ember;
    s.bookmarks.push(graphaxis_core::view::CameraBookmark {
        name: "x".into(),
        center: [1.0, 2.0],
        zoom: 1.0,
        state: None,
        in_report: false,
    });
    s.findings.push(Finding {
        kind: FindingKind::Cycle,
        score: 1.0,
        details: vec![],
        nodes: vec![last, last - 1],
        edges: vec![],
        pinned: true,
        status: Default::default(),
        note: String::new(),
    });
    let (hash, findings, before) = (content(&s), s.findings.clone(), s.positions());
    let (id, revision, load) = (
        graph(&s).id(last).to_owned(),
        s.graph_revision,
        s.load_revision,
    );

    let (_, a) = s
        .apply_edit("Borrar nodo", "Delete node", |e| e.remove_node(0))
        .unwrap();
    assert!(a.structural);
    assert!(s.dirty && s.graph_revision > revision && s.load_revision == load);
    assert_eq!(s.selection, [last - 1]);
    assert_eq!(graph(&s).id(last - 1), id);
    assert_eq!(s.focus.nodes, [last - 1, 0]);
    assert_eq!(s.terminals, (vec![], vec![last - 1]));
    assert_eq!(s.masks.dropped_nodes.iter().collect::<Vec<_>>(), [last - 2]);
    assert_eq!(s.pinned.iter().collect::<Vec<_>>(), [last - 1]);
    assert_eq!(s.findings.last().unwrap().nodes, [last - 1, last - 2]);
    assert!(s.findings.iter().all(|f| f.nodes.iter().all(|&u| u < last)));
    assert_eq!((s.style.palette, s.bookmarks.len()), (Palette::Ember, 1));
    assert_eq!(s.positions()[0], before[1]);
    // Lo calculado antes sigue ahí, marcado como desactualizado.
    assert!(graph(&s).nodes.data(metric::PAGERANK).is_some());
    assert!(s.stale.metrics.contains(metric::PAGERANK));
    assert!(s.stale.metrics.contains(metric::BRIDGE));
    assert!(!s.stale.metrics.contains(metric::DEGREE));
    assert!(s.stale.findings.contains(&FindingKind::Articulation));

    assert_eq!(s.undo().unwrap().en, "Delete node");
    assert_eq!(content(&s), hash);
    assert_eq!(s.selection, [0, last]);
    assert_eq!(s.terminals, (vec![0], vec![last]));
    assert_eq!(s.pinned.iter().collect::<Vec<_>>(), [0, last]);
    assert_eq!(s.findings, findings);
    assert!(s.stale.is_empty(), "los análisis vuelven a ser válidos");
    assert_eq!(*s.positions(), *before);
    assert!(matches!(s.source, Source::Demo { .. }));
    let p = graph(&s).nodes.data(metric::PAGERANK).unwrap();
    assert!(!p.is_null(0));

    s.redo().unwrap();
    assert_eq!(graph(&s).node_count() as u32, last);
    assert!(s.stale.metrics.contains(metric::PAGERANK));
    assert!(matches!(s.source, Source::Embedded));
}

#[test]
fn analyses_run_after_an_edit_do_not_survive_it_as_valid() {
    let mut s = demo();
    s.apply_edit("a", "a", |e| e.add_edge(0, 1, 1.0)).unwrap();
    run(&mut s, &PAGERANK);
    assert!(s.stale.is_empty());
    s.undo().unwrap();
    assert!(s.stale.metrics.contains(metric::PAGERANK));
    // Recalcular repite los mismos trabajos y limpia el aviso.
    let jobs = s.stale_jobs();
    assert_eq!(jobs.iter().map(Job::key).collect::<Vec<_>>(), ["pagerank"]);
    jobs.iter().for_each(|j| run(&mut s, j));
    assert!(s.stale.is_empty());
}

#[test]
fn attribute_edits_keep_analyses_valid() {
    let mut s = demo();
    run(&mut s, &PAGERANK);
    s.apply_edit("a", "a", |e| {
        e.set(On::Nodes, 3, "label", &"Nuevo nombre".into())
    })
    .unwrap();
    assert_eq!(graph(&s).label(3), "Nuevo nombre");
    assert!(s.stale.is_empty());
    s.undo().unwrap();
    assert_ne!(graph(&s).label(3), "Nuevo nombre");
    assert!(graph(&s).nodes.data(metric::PAGERANK).is_some());
}

#[test]
fn columns_in_use_follow_renames_and_removals() {
    let mut s = demo();
    s.style.color_by = Some("region".into());
    let filter = |on_edges, column: &str, op| AttrFilter {
        on_edges,
        column: column.into(),
        op,
    };
    let range = AttrOp::Range { min: 0.0, max: 1e9 };
    s.filters.attributes = vec![
        filter(
            false,
            "region",
            AttrOp::OneOf {
                values: vec!["Asia".into()],
            },
        ),
        filter(true, "cost", range),
    ];
    s.apply_filters();
    let visible = s.masks.filter_nodes.count();
    s.apply_edit("a", "a", |e| {
        e.rename_column(On::Nodes, "region", "zona")?;
        e.retype_column(On::Edges, "cost", ColumnType::Text, false)
    })
    .unwrap();
    assert_eq!(s.style.color_by.as_deref(), Some("zona"));
    assert_eq!(s.filters.attributes.len(), 1);
    assert_eq!(s.filters.attributes[0].column, "zona");
    assert_eq!(s.masks.filter_nodes.count(), visible);
    s.apply_edit("a", "a", |e| e.remove_column(On::Nodes, "zona"))
        .unwrap();
    assert_eq!(s.style.color_by, None);
    assert!(s.filters.attributes.is_empty());
    s.undo().unwrap();
    s.undo().unwrap();
    assert_eq!(s.filters.attributes.len(), 2);
    assert_eq!(s.style.color_by.as_deref(), Some("region"));
}

#[test]
fn new_nodes_appear_where_asked_or_next_to_their_neighbours() {
    let mut s = demo();
    let old = s.positions();
    let ((a, b), _) = s
        .apply_edit("a", "a", |e| {
            let a = e.add_node("aqui", Some([900.0, -900.0]))?;
            let b = e.add_node("vecino", None)?;
            e.add_edge(b, 0, 1.0)?;
            e.add_node("suelto", None)?;
            Ok((a, b))
        })
        .unwrap();
    let p = s.positions();
    assert_eq!(p[..old.len()], old[..]);
    assert_eq!(p[a as usize], [900.0, -900.0]);
    let d = |x: [f32; 2], y: [f32; 2]| (x[0] - y[0]).hypot(x[1] - y[1]);
    assert!(d(p[b as usize], old[0]) < 60.0);
    assert!(p.iter().flatten().all(|v| v.is_finite()));
}

#[test]
fn one_history_for_data_view_and_moves() {
    let mut s = demo();
    let start = (content(&s), s.positions());
    s.checkpoint("Vista", "View");
    s.style.show_labels = false;
    s.touch();
    let was = s.positions()[4];
    s.record_move(vec![(4, was)], "Mover", "Move");
    s.place(&[(4, [1.0, 1.0])]);
    s.apply_edit("Borrar", "Delete", |e| e.remove_node(2))
        .unwrap();
    s.checkpoint("Fijar", "Pin");
    s.set_pinned(&[7], true);
    // Un paso que no cambia nada no ocupa sitio al deshacer.
    s.checkpoint("Nada", "Nothing");
    let labels: Vec<_> = s.history.undo_labels().map(|m| m.en.clone()).collect();
    assert_eq!(labels, ["Nothing", "Pin", "Delete", "Move", "View"]);
    assert_eq!(s.undo().unwrap().en, "Pin");
    assert!(!s.pinned.any());
    assert_eq!(s.undo().unwrap().en, "Delete");
    assert_eq!(s.positions()[4], [1.0, 1.0]);
    assert_eq!(s.undo().unwrap().en, "Move");
    assert_eq!(s.positions()[4], was);
    assert_eq!(s.undo().unwrap().en, "View");
    assert!(s.style.show_labels && s.undo().is_none());
    assert_eq!((content(&s), s.positions()), start);
    for l in ["View", "Move", "Delete", "Pin"] {
        assert_eq!(s.redo().unwrap().en, l);
    }
    assert!(s.redo().is_none() && s.pinned.get(7) && !s.style.show_labels);
    assert_eq!(s.positions()[3], [1.0, 1.0]);
}

#[test]
fn failed_edits_leave_no_trace() {
    let mut s = demo();
    let (hash, revision) = (content(&s), s.graph_revision);
    let id = graph(&s).id(1).to_owned();
    let r = s.apply_edit("a", "a", |e| {
        e.remove_node(5)?;
        e.rename_node(0, &id)
    });
    assert!(r.is_err());
    assert_eq!((content(&s), s.graph_revision), (hash, revision));
    assert!(!s.dirty && !s.history.can_undo());
    let mut empty = SharedGraphState::default();
    assert!(empty.apply_edit("a", "a", |_| Ok(())).is_err());
    assert!(empty.undo().is_none());
}

/// Editar, guardar y reabrir conserva los datos sea cual sea el origen, incluso
/// con el ajuste de incluir datos desactivado.
#[test]
fn edited_projects_always_store_their_data() {
    let dir = tempfile::tempdir().unwrap();
    let csv = dir.path().join("aristas.csv");
    std::fs::write(&csv, "source,target,weight\na,b,1\nb,c,2\n").unwrap();
    let original = std::fs::read(&csv).unwrap();
    let source = Source::File {
        edges: csv.clone(),
        nodes: None,
        query: None,
        node_sheet: None,
    };
    let mapping = Mapping {
        source: "source".into(),
        target: "target".into(),
        weight: Some("weight".into()),
        ..Default::default()
    };
    let mut imported = SharedGraphState::default();
    let g = graphaxis_core::project::load_source(&source, &mapping, "importado").unwrap();
    imported.load(g, source, mapping);
    let mut empty = SharedGraphState::default();
    let g = GraphBuilder::new("vacío", true)
        .finish(vec![], vec![])
        .unwrap();
    empty.load(g, Source::Embedded, Mapping::default());

    for mut s in [demo(), imported, empty] {
        for embed in [false, true] {
            let t = reopen(&s, embed);
            assert_eq!(content(&t), content(&s));
            assert_eq!(t.source, s.source);
        }
        s.apply_edit("a", "a", |e| {
            let u = e.add_node("nuevo", Some([3.0, 4.0]))?;
            e.add_edge(u, u, 2.5)?;
            e.add_column(On::Nodes, "nota", ColumnType::Text)?;
            e.set(On::Nodes, u, "nota", &Value::Text("hola".into()))
        })
        .unwrap();
        let u = graph(&s).ids.find("nuevo").unwrap();
        s.checkpoint("Fijar", "Pin");
        s.set_pinned(&[u], true);
        for embed in [false, true] {
            let t = reopen(&s, embed);
            assert_eq!(content(&t), content(&s));
            assert_eq!(graph(&t).nodes.data("nota").unwrap().text(u), "hola");
            assert_eq!(t.positions()[u as usize], [3.0, 4.0]);
            assert!(t.pinned.get(u) && !t.dirty);
            assert_eq!(t.stale, s.stale);
        }
    }
    assert_eq!(std::fs::read(&csv).unwrap(), original);
}

#[test]
fn long_random_sessions_rewind_to_the_start() {
    for seed in 0..12 {
        let mut s = demo();
        let mut rng = Rng::new(seed);
        let start = content(&s);
        let at = s.positions();
        for step in 0..40 {
            let n = graph(&s).node_count();
            let u = rng.below(n) as u32;
            let v = rng.below(n) as u32;
            match rng.below(9) {
                0 => {
                    s.checkpoint("v", "v");
                    s.set_dropped(&[u], &[]);
                }
                1 => {
                    s.checkpoint("v", "v");
                    s.set_isolated(Some(vec![u, v].into()));
                }
                2 => {
                    let p = s.positions()[u as usize];
                    s.record_move(vec![(u, p)], "m", "m");
                    s.place(&[(u, [step as f32, 0.0])]);
                }
                3 => run(&mut s, &Job::Components),
                4 => run(&mut s, &Job::Degree),
                _ => {
                    let k = rng.below(5);
                    let r = s.apply_edit("e", "e", |e| match k {
                        0 => e.remove_node(u),
                        1 => e.merge_nodes(u, &[v]),
                        2 => e.add_edge(u, v, 1.0).map(drop),
                        3 => e.add_node(&format!("n{step}"), None).map(drop),
                        _ => {
                            e.set_directed(rng.chance(0.5));
                            Ok(())
                        }
                    });
                    r.unwrap();
                }
            }
        }
        let (end, end_at) = (content(&s), s.positions());
        while s.undo().is_some() {}
        assert_eq!(content(&s), start, "semilla {seed}");
        assert_eq!(s.positions(), at, "semilla {seed}");
        assert!(!s.has_drops() && s.isolated.is_none());
        while s.redo().is_some() {}
        assert_eq!(content(&s), end);
        assert_eq!(s.positions(), end_at);
    }
}
