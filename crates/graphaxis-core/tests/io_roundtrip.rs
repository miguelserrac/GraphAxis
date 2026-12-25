//! Ida y vuelta de todos los formatos soportados.

use arrow_array::{ArrayRef, Float64Array, Int64Array, RecordBatch, StringArray};
use graphaxis_core::{
    demos::Demo,
    io::{self, Imported, Mapping},
    project::{Project, Snapshot, Source, SCHEMA_VERSION},
    view::{FilterState, LayoutKind, VisualStyle},
    ColumnData, Graph, GraphBuilder, ParallelPolicy, TextColumn,
};
use std::sync::Arc;

fn sample() -> Graph {
    let mut b = GraphBuilder::new("Muestra <&> \"ñ\"", true);
    for id in ["a&b", "c<d>", "ñandú", "x"] {
        b.node(id);
    }
    b.edge(0, 1, 1.5);
    b.edge(1, 2, 0.1);
    b.edge(2, 0, 1e-7);
    b.edge(0, 1, 3.0);
    b.label_col = Some("label".into());
    b.timestamp_col = Some("when".into());
    let text = |v: &[Option<&str>]| ColumnData::Text(v.iter().copied().collect::<TextColumn>());
    b.finish(
        vec![
            (
                "label".into(),
                text(&[Some("Año & \"cía\""), Some("2"), None, Some("x < y")]),
            ),
            ("count".into(), ColumnData::Int64(vec![1, -2, i64::MIN, 4])),
            (
                "score".into(),
                ColumnData::Float64(vec![0.1, 2.0, f64::NAN, 1e300]),
            ),
        ],
        vec![
            (
                "when".into(),
                ColumnData::Timestamp(vec![0, 1_700_000_000, 5, 86_400]),
            ),
            (
                "ok".into(),
                ColumnData::Bool(graphaxis_core::BitSet::from_indices(4, [1, 3])),
            ),
        ],
    )
    .unwrap()
}

fn assert_same(a: &Graph, b: &Graph) {
    assert_eq!(a.topo.directed, b.topo.directed);
    assert_eq!(a.topo.edge_sources, b.topo.edge_sources);
    assert_eq!(a.topo.edge_targets, b.topo.edge_targets);
    assert_eq!(a.topo.edge_weights, b.topo.edge_weights);
    for u in 0..a.node_count() as u32 {
        assert_eq!(a.id(u), b.id(u));
        assert_eq!(a.label(u), b.label(u));
    }
    for (x, y) in [(&a.nodes, &b.nodes), (&a.edges, &b.edges)] {
        for c in x.columns() {
            let d = y
                .data(&c.name)
                .unwrap_or_else(|| panic!("falta la columna {}", c.name));
            assert_eq!(d.type_name(), c.data.type_name(), "tipo de {}", c.name);
            for i in 0..x.len() as u32 {
                assert_eq!(d.text(i), c.data.text(i), "{} fila {i}", c.name);
            }
        }
    }
}

#[test]
fn graphml_and_gexf_preserve_everything() {
    let g = sample();
    let dir = tempfile::tempdir().unwrap();
    let pos: Vec<[f32; 2]> = vec![[0.5, -1.25], [3.0, 4.0], [1e6, 0.1], [0.0, 0.0]];
    let col = vec![0xff10_2030, 0xffff_ffff, 0xff00_0000, 0xff01_0203];
    for ext in ["graphml", "gexf"] {
        let p = dir.path().join(format!("m.{ext}"));
        if ext == "gexf" {
            io::write_gexf(&p, &g, Some(&pos), Some(&col)).unwrap();
        } else {
            io::write_graphml(&p, &g, Some(&pos), Some(&col)).unwrap();
        }
        let Imported::Graph(h) = io::open(&p).unwrap() else {
            panic!("se esperaba un grafo");
        };
        assert_same(&g, &h);
        assert_eq!(**h.positions.as_ref().unwrap(), pos);
        assert_eq!(**h.colors.as_ref().unwrap(), col);
        assert_eq!(h.timestamp_col.as_deref(), Some("when"));
        assert_eq!(h.name, g.name);
    }
}

#[test]
fn undirected_flag_survives() {
    let g = Demo::Community10k.build();
    let dir = tempfile::tempdir().unwrap();
    let p = dir.path().join("c.graphml");
    io::write_graphml(&p, &g, None, None).unwrap();
    let h = io::read_graphml(&p).unwrap();
    assert_same(&g, &h);
    assert_eq!(g.hash(), h.hash());
}

fn project(g: &Graph, data: Option<Snapshot>, source: Source) -> Project {
    Project {
        schema_version: SCHEMA_VERSION,
        name: g.name.clone(),
        seed: 42,
        data_hash: g.hash().to_owned(),
        source,
        mapping: Mapping::default(),
        data,
        positions: (0..g.node_count() * 2).map(|i| i as f32 * 0.1).collect(),
        layout: LayoutKind::Radial,
        layout_params: serde_json::json!({ "theta": 0.8 }),
        filters: FilterState {
            degree: Some([1.0, 9.0]),
            ..Default::default()
        },
        style: VisualStyle::default(),
        bookmarks: vec![],
        dropped_nodes: vec![1, 9_999_999],
        dropped_edges: vec![],
        reviewed: vec![],
        findings: vec![],
        pinned: vec![1],
        stale: Default::default(),
        geo: Default::default(),
        roles: Default::default(),
        map_mode: false,
        relations: Default::default(),
    }
}

#[test]
fn project_round_trip_embedded_and_by_source() {
    let dir = tempfile::tempdir().unwrap();
    let p = dir.path().join("p.graphaxis");
    let mut g = sample();
    g.nodes.set_metric("pagerank", vec![0.1, 0.2, 0.3, 0.4]);
    project(&g, Some(Snapshot::capture(&g)), Source::Embedded)
        .save(&p)
        .unwrap();
    let l = Project::load(&p).unwrap();
    assert!(l.hash_matches);
    assert_same(&g, &l.graph);
    assert_eq!(l.graph.nodes.metrics().count(), 1);
    assert_eq!(l.positions.unwrap()[1], [0.2, 0.3]);
    assert_eq!(l.project.dropped_nodes, vec![1]);
    assert_eq!(l.project.layout, LayoutKind::Radial);
    assert_eq!(l.project.filters.degree, Some([1.0, 9.0]));

    let g = Demo::Fraud.build();
    let src = Source::Demo {
        demo: "fraud".into(),
    };
    project(&g, None, src).save(&p).unwrap();
    let l = Project::load(&p).unwrap();
    assert!(l.hash_matches);
    assert_same(&g, &l.graph);
}

#[test]
fn csv_pair_with_mapping_and_policy() {
    let dir = tempfile::tempdir().unwrap();
    let (e, n) = (dir.path().join("e.csv"), dir.path().join("n.csv"));
    std::fs::write(
        &e,
        "from,to,amount,date\n1,2,10,2024-01-01\n1,2,5,2024-01-02\n2,3,7,2024-02-01\n,3,1,2024-02-01\n",
    )
    .unwrap();
    std::fs::write(&n, "id;name;type\n1;Uno;a\n2;Dos;b\n9;Aislado;a\n").unwrap();
    let (et, nt) = (
        io::read_table(&e, None).unwrap(),
        io::read_table(&n, None).unwrap(),
    );
    let mut m = io::guess_mapping(&et, Some(&nt));
    assert_eq!((m.source.as_str(), m.target.as_str()), ("from", "to"));
    assert_eq!(m.weight.as_deref(), Some("amount"));
    assert_eq!(m.timestamp.as_deref(), Some("date"));
    assert_eq!(m.label.as_deref(), Some("name"));
    m.parallel = ParallelPolicy::Sum;
    let g = io::build_graph("t", &et, Some(&nt), &m).unwrap();
    assert_eq!((g.node_count(), g.edge_count()), (4, 2));
    assert_eq!(g.topo.edge_weights, vec![15.0, 7.0]);
    assert_eq!(g.label(g.resolve("2").unwrap()), "Dos");
    assert_eq!(g.resolve("Aislado"), g.resolve("9"));
    assert_eq!(g.label(g.resolve("3").unwrap()), "3");

    let mut out = Vec::new();
    io::write_nodes_csv(&mut out, &g, None).unwrap();
    assert!(String::from_utf8(out).unwrap().starts_with("id,label,x,y,"));
    let mut out = Vec::new();
    io::write_edges_csv(&mut out, &g).unwrap();
    assert!(String::from_utf8(out).unwrap().contains("1,2,15,"));
}

#[test]
fn json_variants() {
    let dir = tempfile::tempdir().unwrap();
    let write = |name: &str, s: &str| {
        let p = dir.path().join(name);
        std::fs::write(&p, s).unwrap();
        p
    };
    let list = write(
        "a.json",
        r#"[{"source":"a","target":"b"},{"source":"b","target":"c","w":2}]"#,
    );
    let lines = write(
        "b.ndjson",
        "{\"source\":1,\"target\":2}\n\n{\"source\":2,\"target\":3}\n",
    );
    let lines_as_json = write(
        "c.json",
        "{\"source\":1,\"target\":2}\n{\"source\":2,\"target\":3}\n",
    );
    let full = write(
        "d.json",
        r#"{"nodes":[{"id":"a","label":"A"}],"edges":[{"source":"a","target":"b"}]}"#,
    );
    for (p, rows, nodes) in [
        (list, 2, false),
        (lines, 2, false),
        (lines_as_json, 2, false),
        (full, 1, true),
    ] {
        let Imported::Tables { edges, nodes: n } = io::open(&p).unwrap() else {
            panic!()
        };
        assert_eq!(edges.rows(), rows);
        assert_eq!(n.is_some(), nodes);
        let m = io::guess_mapping(&edges, n.as_ref());
        assert!(
            io::build_graph("j", &edges, n.as_ref(), &m)
                .unwrap()
                .edge_count()
                == rows
        );
    }
}

#[test]
fn parquet_by_row_groups() {
    let dir = tempfile::tempdir().unwrap();
    let p = dir.path().join("e.parquet");
    let n = 1000;
    let batch = RecordBatch::try_from_iter([
        (
            "src",
            Arc::new(StringArray::from_iter_values(
                (0..n).map(|i| format!("n{}", i % 50)),
            )) as ArrayRef,
        ),
        (
            "dst",
            Arc::new(Int64Array::from_iter_values(0..n)) as ArrayRef,
        ),
        (
            "amount",
            Arc::new(Float64Array::from_iter(
                (0..n).map(|i| (i % 7 != 0).then_some(i as f64)),
            )) as ArrayRef,
        ),
    ])
    .unwrap();
    let props = parquet::file::properties::WriterProperties::builder()
        .set_max_row_group_row_count(Some(256))
        .set_compression(parquet::basic::Compression::SNAPPY)
        .build();
    let mut w = parquet::arrow::ArrowWriter::try_new(
        std::fs::File::create(&p).unwrap(),
        batch.schema(),
        Some(props),
    )
    .unwrap();
    w.write(&batch).unwrap();
    assert!(w.close().unwrap().num_row_groups() > 1);
    let t = io::read_parquet(&p).unwrap();
    assert_eq!((t.rows(), t.names.len()), (1000, 3));
    assert!(t.cols[2].is_null(0) && t.cols[2].num(1) == Some(1.0));
    assert_eq!(t.cols[0].text(51), "n1");
}

#[test]
fn sqlite_is_strictly_read_only() {
    let dir = tempfile::tempdir().unwrap();
    let p = dir.path().join("t.db");
    let db = rusqlite::Connection::open(&p).unwrap();
    db.execute_batch(
        "CREATE TABLE tx(origen TEXT, destino TEXT, importe REAL);
         INSERT INTO tx VALUES ('a','b',1.5),('b','c',2.5);
         CREATE TABLE \"otra tabla\"(x INT);",
    )
    .unwrap();
    drop(db);
    let Imported::Database { tables } = io::open(&p).unwrap() else {
        panic!()
    };
    assert_eq!(tables, ["otra tabla", "tx"]);
    assert_eq!(io::sqlite_query(&p, "tx").unwrap().rows(), 2);
    let t = io::sqlite_query(&p, "SELECT * FROM tx WHERE importe > 2;").unwrap();
    assert_eq!(t.rows(), 1);
    for bad in [
        "DELETE FROM tx",
        "DROP TABLE tx",
        "SELECT 1; DROP TABLE tx",
        "WITH q AS (SELECT 1) DELETE FROM tx",
        "PRAGMA user_version = 3",
        "ATTACH 'x.db' AS y",
    ] {
        assert!(io::sqlite_query(&p, bad).is_err(), "{bad}");
    }
    assert_eq!(io::sqlite_query(&p, "tx").unwrap().rows(), 2);
}
