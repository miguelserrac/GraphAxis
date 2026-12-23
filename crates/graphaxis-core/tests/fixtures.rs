//! Los proyectos guardados con la 0.1.0 deben abrirse sin pérdidas.

use graphaxis_core::{
    project::{Loaded, Project, Source},
    view::{LayoutKind, Palette},
    Table,
};
use serde_json::Value;
use std::path::{Path, PathBuf};

fn dir() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/v0.1.0")
}

fn columns(t: &Table) -> Vec<String> {
    t.columns()
        .iter()
        .map(|c| format!("{}:{}", c.name, c.data.type_name()))
        .collect()
}

fn open(name: &str) -> Loaded {
    let text = std::fs::read_to_string(dir().join(name)).unwrap();
    let mut v: Value = serde_json::from_str(&text).unwrap();
    // El proyecto enlazado guarda rutas relativas a esta carpeta.
    if v["data"].is_null() && v["source"]["kind"] == "file" {
        for k in ["edges", "nodes"] {
            let p = dir().join(v["source"][k].as_str().unwrap());
            v["source"][k] = p.to_str().unwrap().into();
        }
    }
    let tmp = tempfile::tempdir().unwrap();
    let path = tmp.path().join(name);
    std::fs::write(&path, v.to_string()).unwrap();
    Project::load(&path).unwrap()
}

#[test]
fn every_project_keeps_its_contents() {
    let text = std::fs::read_to_string(dir().join("esperado.json")).unwrap();
    let expected: Value = serde_json::from_str(&text).unwrap();
    for (name, e) in expected.as_object().unwrap() {
        let l = open(name);
        let (g, p) = (&l.graph, &l.project);
        assert!(l.hash_matches, "{name}");
        assert_eq!(g.node_count() as u64, e["nodes"], "{name}");
        assert_eq!(g.edge_count() as u64, e["edges"], "{name}");
        assert_eq!(g.topo.directed, e["directed"], "{name}");
        assert_eq!(
            l.positions.as_ref().unwrap().len(),
            g.node_count(),
            "{name}"
        );
        assert_eq!(p.findings.len() as u64, e["findings"], "{name}");
        assert_eq!(p.dropped_nodes.len() as u64, e["dropped_nodes"], "{name}");
        assert_eq!(p.dropped_edges.len() as u64, e["dropped_edges"], "{name}");
        // Las métricas solo se guardan junto a los datos; el grado se recalcula.
        let want = |k: &str| -> Vec<String> {
            let list = e[k].as_array().unwrap().iter();
            list.map(|c| c.as_str().unwrap().to_owned())
                .filter(|c| c != "degree:int")
                .collect()
        };
        let mut nodes = columns(&g.nodes);
        nodes.retain(|c| c != "degree:int");
        assert_eq!(nodes, want("node_columns"), "{name}");
        assert_eq!(columns(&g.edges), want("edge_columns"), "{name}");
        let mut m = graphaxis_core::Masks::all(g.node_count(), g.edge_count());
        let mut g = g.clone();
        if g.nodes.data("degree").is_none() {
            let d = (0..g.node_count() as u32).map(|u| i64::from(g.topo.degree(u)));
            g.nodes.set_metric_int("degree", d.collect());
        }
        graphaxis_core::filter::apply(&g, &p.filters, &mut m);
        assert_eq!(m.filter_nodes.count() as u64, e["visible_nodes"], "{name}");
        assert_eq!(m.filter_edges.count() as u64, e["visible_edges"], "{name}");
    }
}

#[test]
fn view_state_is_preserved() {
    let l = open("demo.graphaxis");
    assert_eq!(l.project.style.palette, Palette::Forest);
    assert!(matches!(l.project.source, Source::Demo { .. }));

    let p = open("demo-auditada.graphaxis").project;
    assert_eq!((p.name.as_str(), p.seed), ("Cadena auditada", 7));
    assert_eq!(
        (p.style.palette, p.layout),
        (Palette::Ember, LayoutKind::Hierarchical)
    );
    assert_eq!(p.style.size_by.as_deref(), Some("pagerank"));
    assert_eq!(p.bookmarks.len(), 2);
    assert_eq!(p.dropped_nodes, [250, 251, 300]);
    assert_eq!(p.findings.iter().filter(|f| f.pinned).count(), 1);

    let l = open("importado.graphaxis");
    assert_eq!(l.project.filters.attributes.len(), 2);
    assert_eq!(l.project.layout_params["gravity"], 2.5);
    assert_eq!(l.graph.label(8), "Sin movimientos");
    assert_eq!(l.graph.topo.edge_sources[4], l.graph.topo.edge_targets[4]);
    assert!(l.graph.nodes.data("nivel").unwrap().is_null(4));
}

/// Un proyecto sin paleta guardada conserva la original y no la nueva.
#[test]
fn missing_palette_stays_forest() {
    let text = std::fs::read_to_string(dir().join("importado.graphaxis")).unwrap();
    let mut v: Value = serde_json::from_str(&text).unwrap();
    v["style"].as_object_mut().unwrap().remove("palette");
    let tmp = tempfile::tempdir().unwrap();
    let path = tmp.path().join("p.graphaxis");
    std::fs::write(&path, v.to_string()).unwrap();
    let p = Project::load(&path).unwrap().project;
    assert_eq!(p.style.palette, Palette::Forest);
}
