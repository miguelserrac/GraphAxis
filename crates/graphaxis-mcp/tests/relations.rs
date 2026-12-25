//! Sugerencias y duplicados sobre el estado compartido.

use graphaxis_algo::{
    duplicates::DuplicateParams,
    report::{self, ReportInput},
    similarity::{Metric, Vicinity},
    Task,
};
use graphaxis_core::{
    io::Mapping,
    project::{Project, Source},
    view::{column, metric, Lang},
    ColumnType, Edit, GraphBuilder, On, Value,
};
use graphaxis_mcp::{jobs, Job, JobInput, SharedGraphState};

fn run(s: &mut SharedGraphState, j: &Job) {
    let input = JobInput::capture(s).unwrap();
    let out = jobs::execute(j, &input, &Task::default()).unwrap();
    assert!(jobs::apply(s, j, &out));
}

const LINKS: Job = Job::Links {
    metric: Metric::AdamicAdar,
    dir: Vicinity::Both,
    limit: 100,
};

/// Cuadrado a-b-c-d sin diagonales, más una entidad escrita de dos maneras.
fn state() -> SharedGraphState {
    let mut b = GraphBuilder::new("t", false);
    for (x, y) in [("a", "b"), ("b", "c"), ("c", "d"), ("d", "a")] {
        let (x, y) = (b.node(x), b.node(y));
        b.edge(x, y, 1.0);
    }
    for (x, y) in [
        ("Duero Consulting SL", "a"),
        ("Duero Consulting, S.L.", "b"),
    ] {
        let (x, y) = (b.node(x), b.node(y));
        b.edge(x, y, 1.0);
    }
    let mut s = SharedGraphState::default();
    let g = b.finish(vec![], vec![]).unwrap();
    s.load(g, Source::Embedded, Mapping::default());
    s
}

#[test]
fn accepting_marks_the_edge_and_undo_brings_the_suggestion_back() {
    let mut s = state();
    run(&mut s, &LINKS);
    let before = s.relations.clone();
    let n = before.links.len();
    assert!(n >= 2);
    let m = s.graph.as_ref().unwrap().edge_count();
    let first = before.links[0].clone();
    let hash = s.graph.as_ref().unwrap().hash().to_owned();
    s.accept_links(&[0]).unwrap();
    let g = s.graph.clone().unwrap();
    assert_eq!(g.edge_count(), m + 1);
    let e = m as u32;
    let origin = g.edges.data(column::LINK_ORIGIN).unwrap();
    assert_eq!(origin.text(e), "suggested (adamic_adar)");
    assert!(column::is_suggested(&origin.text(e)));
    assert!((0..e).all(|e| origin.is_null(e)));
    // Lo aceptado sale de la lista; el resto queda marcado como desactualizado.
    let pair = |x: &graphaxis_core::view::Suggestion| (x.source, x.target);
    assert!(s.relations.links.iter().all(|x| pair(x) != pair(&first)));
    assert_eq!(s.relations.links.len(), n - 1);
    assert!(s.stale.links);

    let view = s.masks.view(&g.topo);
    let input = ReportInput {
        graph: &g,
        view: &view,
        lang: Lang::Es,
        seed: 1,
        generated_at: 0,
        modularity: None,
        communities: &[],
        findings: &[],
        impact: None,
        curves: &[],
        views: &[],
        compare: None,
        top: 5,
        accent: [0, 0, 0],
    };
    let md = report::markdown(&input);
    assert!(md.contains("Enlaces sugeridos aceptados") && md.contains("no hechos comprobados"));
    assert!(md.contains("| 1 | ") && md.contains("Adamic-Adar"));

    s.undo().unwrap();
    assert_eq!(s.relations, before);
    let g = s.graph.as_ref().unwrap();
    assert_eq!(g.hash(), hash);
    assert!(g.edges.data(column::LINK_ORIGIN).is_none());
    s.redo().unwrap();
    assert_eq!(s.relations.links.len(), n - 1);
}

#[test]
fn accepting_in_bulk_is_one_step() {
    let mut s = state();
    run(&mut s, &LINKS);
    let n = s.relations.links.len();
    let m = s.graph.as_ref().unwrap().edge_count();
    s.accept_links(&(0..n).collect::<Vec<_>>()).unwrap();
    assert_eq!(s.graph.as_ref().unwrap().edge_count(), m + n);
    assert!(s.relations.links.is_empty());
    assert!(s.accept_links(&[0]).is_err());
    s.undo().unwrap();
    assert_eq!(s.graph.as_ref().unwrap().edge_count(), m);
    assert_eq!(s.relations.links.len(), n);
}

#[test]
fn suggestions_do_not_change_other_results() {
    let mut s = state();
    run(&mut s, &Job::Components);
    let before = s.graph.as_ref().unwrap().nodes.clone();
    run(&mut s, &LINKS);
    run(&mut s, &Job::Components);
    let g = s.graph.as_ref().unwrap();
    assert_eq!(g.edge_count(), 6);
    let wcc = |t: &graphaxis_core::Table| {
        (0..6)
            .map(|u| t.data(metric::WCC).unwrap().text(u))
            .collect::<Vec<_>>()
    };
    assert_eq!(wcc(&before), wcc(&g.nodes));
}

#[test]
fn discarded_pairs_stay_out_and_survive_the_project() {
    let mut s = state();
    run(&mut s, &LINKS);
    let gone = s.relations.links[0].clone();
    s.discard_links(&[0]);
    run(&mut s, &LINKS);
    let pairs = |s: &SharedGraphState| -> Vec<(u32, u32)> {
        s.relations
            .links
            .iter()
            .map(|x| (x.source, x.target))
            .collect()
    };
    assert!(!pairs(&s).contains(&(gone.source, gone.target)));
    run(&mut s, &Job::Duplicates(DuplicateParams::default()));

    let dir = std::env::temp_dir().join(format!("graphaxis-rel-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("p.graphaxis");
    s.save_job(true).unwrap().write(&path).unwrap();
    let mut back = SharedGraphState::default();
    back.open(Project::load(&path).unwrap());
    assert_eq!(back.relations, s.relations);
    std::fs::remove_dir_all(&dir).unwrap();

    s.forget_discarded();
    run(&mut s, &LINKS);
    assert!(pairs(&s).contains(&(gone.source, gone.target)));
}

#[test]
fn duplicates_are_found_kept_apart_or_merged_with_chosen_values() {
    let mut s = state();
    let mut e = s.edit().unwrap();
    e.add_column(On::Nodes, "nif", ColumnType::Text).unwrap();
    let g = s.graph.clone().unwrap();
    let find = |k: &str| g.ids.find(k).unwrap();
    let (a, b) = (find("Duero Consulting SL"), find("Duero Consulting, S.L."));
    let text = |x: &str| Value::Text(x.into());
    e.set(On::Nodes, a, "nif", &text("B1")).unwrap();
    e.set(On::Nodes, b, "nif", &text("B2")).unwrap();
    s.commit(graphaxis_core::Msg::new("x", "x"), e).unwrap();
    run(&mut s, &Job::Duplicates(DuplicateParams::default()));
    assert_eq!(s.relations.duplicates.len(), 1);
    let d = s.relations.duplicates[0].clone();
    assert_eq!((d.a, d.b, d.name), (a.min(b), a.max(b), 1.0));

    s.merge_with(a, &[b], &[("nif".into(), text("B2"))])
        .unwrap();
    let g = s.graph.clone().unwrap();
    assert_eq!(g.node_count(), 5);
    let u = g.ids.find("Duero Consulting SL").unwrap();
    assert_eq!(g.nodes.data("nif").unwrap().text(u), "B2");
    assert_eq!(g.topo.degree(u), 2);
    assert!(s.relations.duplicates.is_empty());
    s.undo().unwrap();
    assert_eq!(s.relations.duplicates.len(), 1);

    s.keep_distinct(b, a);
    assert!(s.relations.duplicates.is_empty());
    run(&mut s, &Job::Duplicates(DuplicateParams::default()));
    assert!(s.relations.duplicates.is_empty());
    s.forget_distinct();
    run(&mut s, &Job::Duplicates(DuplicateParams::default()));
    assert_eq!(s.relations.duplicates.len(), 1);
}

#[test]
fn an_unrelated_edit_moves_the_pairs_with_their_nodes() {
    let mut s = state();
    run(&mut s, &LINKS);
    let g = s.graph.clone().unwrap();
    let name = |g: &graphaxis_core::Graph, s: &SharedGraphState| -> Vec<(String, String)> {
        s.relations
            .links
            .iter()
            .map(|x| (g.id(x.source).to_owned(), g.id(x.target).to_owned()))
            .collect()
    };
    let before = name(&g, &s);
    let gone = g.ids.find("a").unwrap();
    s.apply_edit("x", "x", |e: &mut Edit| e.remove_node(gone))
        .unwrap();
    let g = s.graph.clone().unwrap();
    let kept: Vec<_> = before
        .into_iter()
        .filter(|(x, y)| x != "a" && y != "a")
        .collect();
    assert_eq!(name(&g, &s), kept);
}
