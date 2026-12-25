//! Exportar a Excel y volver a importar.

use graphaxis_core::{
    demos::Demo,
    io::{self, Imported, Mapping},
    project::{read_file, Source},
    view::{column, Lang, Suggestion},
    On, Value,
};
use graphaxis_mcp::{jobs, Job, JobInput, SharedGraphState};
use std::path::{Path, PathBuf};

fn source(path: &Path) -> Source {
    Source::File {
        edges: path.to_owned(),
        nodes: None,
        query: Some("Aristas".into()),
        node_sheet: Some("Nodos".into()),
    }
}

#[test]
fn everything_comes_back_from_a_workbook() {
    let mut s = SharedGraphState::default();
    s.load(
        Demo::GeoSupply.build(),
        Source::Embedded,
        Mapping::default(),
    );
    s.apply_edit("a", "a", |e| {
        e.set(
            On::Nodes,
            0,
            "city",
            &Value::Text("=HYPERLINK(\"x\")".into()),
        )
    })
    .unwrap();
    let job = Job::PageRank {
        damping: 0.85,
        tolerance: 1e-10,
    };
    let input = JobInput::capture(&s).unwrap();
    let out = jobs::execute(&job, &input, &Default::default()).unwrap();
    assert!(jobs::apply(&mut s, &job, &out));
    let link = |a, b| Suggestion {
        source: a,
        target: b,
        score: 0.5,
        metric: "jaccard".into(),
        common: vec![3, 4],
    };
    s.relations.links = vec![link(0, 1), link(0, 2)];
    s.accept_links(&[0]).unwrap();

    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("todo.xlsx");
    s.workbook_job(Lang::Es).unwrap().write(&path).unwrap();
    let Imported::Workbook { sheets } = io::open(&path).unwrap() else {
        panic!("no es un libro");
    };
    assert_eq!(
        sheets,
        ["Nodos", "Aristas", "Métricas", "Hallazgos", "Sugerencias"]
    );
    let Imported::Tables { edges, nodes } = read_file(&source(&path)).unwrap() else {
        panic!("no son tablas");
    };
    let m = io::guess_mapping(&edges, nodes.as_ref());
    let g = io::build_graph("x", &edges, nodes.as_ref(), &m).unwrap();
    let old = s.graph.as_ref().unwrap();
    assert_eq!(g.node_count(), old.node_count());
    assert_eq!(g.topo.edge_sources, old.topo.edge_sources);
    assert_eq!(g.topo.edge_targets, old.topo.edge_targets);
    assert_eq!(g.topo.edge_weights, old.topo.edge_weights);
    for c in old.edges.attributes() {
        let back = g.edges.data(&c.name).unwrap();
        for e in 0..old.edge_count() as u32 {
            assert_eq!(back.text(e), c.data.text(e), "{}", c.name);
        }
    }
    for c in old.nodes.attributes().filter(|c| &*c.name != "label") {
        let back = g.nodes.data(&c.name).unwrap();
        for u in 0..old.node_count() as u32 {
            assert_eq!(back.text(u), c.data.text(u), "{}", c.name);
        }
    }
    assert_eq!(g.nodes.data("city").unwrap().text(0), "=HYPERLINK(\"x\")");
    let e = old.edge_count() as u32 - 1;
    let origin = g.edges.data(column::LINK_ORIGIN).unwrap().text(e);
    assert!(column::is_suggested(&origin));

    let metrics = io::read_sheet(&path, "Métricas").unwrap();
    assert!(metrics.col("pagerank").unwrap().num(0).is_some());
    let t = io::read_sheet(&path, "Sugerencias").unwrap();
    assert_eq!(t.rows(), 2);
    let state = t.col("Estado").unwrap();
    assert!(state.text(0).contains("Aceptada") && state.text(1).contains("Pendiente"));
    assert!((0..2).all(|i| state.text(i).contains("sin comprobar")));
}

/// Libro del formato antiguo de Excel (97-2003), con fechas y decimales.
#[test]
fn old_binary_workbooks_are_read() {
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/data/pagos.xls");
    let Imported::Workbook { sheets } = io::open(&path).unwrap() else {
        panic!("no es un libro");
    };
    assert_eq!(sheets, ["Empresas", "Pagos"]);
    let t = io::read_sheet(&path, "Pagos").unwrap();
    assert_eq!(t.names, ["origen", "destino", "importe", "fecha"]);
    let m = io::guess_mapping(&t, None);
    assert_eq!((&*m.source, &*m.target), ("origen", "destino"));
    assert_eq!(m.weight.as_deref(), Some("importe"));
    assert_eq!(m.timestamp.as_deref(), Some("fecha"));
    assert_eq!(t.cols[3].text(0), "2025-03-01T00:00:00Z");
    assert_eq!(t.cols[2].num(1), Some(99.95));
    let g = io::build_graph("x", &t, None, &m).unwrap();
    assert_eq!((g.node_count(), g.edge_count()), (3, 3));
}
