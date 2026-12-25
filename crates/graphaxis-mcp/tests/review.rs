//! Estados y notas de los hallazgos, notas en los datos y vistas guardadas.

use graphaxis_algo::report::{self, ReportInput, ReportView};
use graphaxis_core::{
    demos::Demo,
    io::Mapping,
    project::{Project, Source},
    view::{column, metric, AttrFilter, AttrOp, Finding, FindingKind, Lang, ReviewStatus},
    On, Value,
};
use graphaxis_mcp::SharedGraphState;
use std::sync::Arc;

fn demo() -> SharedGraphState {
    let mut s = SharedGraphState::default();
    s.load(Demo::Fraud.build(), Source::Embedded, Mapping::default());
    s
}

fn finding(nodes: &[u32], score: f64) -> Finding {
    Finding {
        kind: FindingKind::Cycle,
        score,
        details: vec![],
        nodes: nodes.to_vec(),
        edges: vec![],
        pinned: false,
        status: ReviewStatus::Pending,
        note: String::new(),
    }
}

const CYCLES: &[FindingKind] = &[FindingKind::Cycle];

fn reopen(s: &SharedGraphState) -> SharedGraphState {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("p.graphaxis");
    s.save_job(true).unwrap().write(&path).unwrap();
    let mut t = SharedGraphState::default();
    t.open(Project::load(&path).unwrap());
    t
}

#[test]
fn a_review_survives_recalculation() {
    let mut s = demo();
    s.replace_findings(
        CYCLES,
        vec![finding(&[1, 2, 3], 5.0), finding(&[4, 5], 2.0)],
    );
    s.review_finding(0, ReviewStatus::Confirmed);
    s.note_finding(0, "  Hablado con el banco ");
    // El mismo ciclo, empezado por otro nodo y con otra puntuación.
    s.replace_findings(CYCLES, vec![finding(&[2, 3, 1], 9.0)]);
    assert_eq!(s.findings.len(), 1);
    let f = &s.findings[0];
    assert_eq!(
        (f.status, &*f.note),
        (ReviewStatus::Confirmed, "Hablado con el banco")
    );
    assert_eq!(f.score, 9.0);
    // Deja de salir, se guarda el proyecto y vuelve a salir.
    s.replace_findings(CYCLES, vec![]);
    assert!(s.findings.is_empty());
    let mut s = reopen(&s);
    s.replace_findings(
        CYCLES,
        vec![finding(&[4, 5], 2.0), finding(&[1, 2, 3], 5.0)],
    );
    assert_eq!(s.findings[0].status, ReviewStatus::Pending);
    assert_eq!(s.findings[1].status, ReviewStatus::Confirmed);
    assert!(s.reviewed.is_empty());
    // Otro tipo de hallazgo con los mismos nodos no hereda nada.
    let mut other = finding(&[1, 2, 3], 1.0);
    other.kind = FindingKind::Broker;
    s.replace_findings(&[FindingKind::Broker], vec![other]);
    assert!(!s.findings.last().unwrap().is_reviewed());
}

#[test]
fn a_review_follows_its_nodes_after_an_edit() {
    let mut s = demo();
    s.replace_findings(CYCLES, vec![finding(&[5, 6], 1.0)]);
    s.review_finding(0, ReviewStatus::Dismissed);
    s.replace_findings(CYCLES, vec![]);
    s.apply_edit("a", "a", |e| e.remove_node(0)).unwrap();
    s.replace_findings(CYCLES, vec![finding(&[4, 5], 1.0)]);
    assert_eq!(s.findings[0].status, ReviewStatus::Dismissed);
}

#[test]
fn notes_are_data_and_can_be_undone() {
    let mut s = demo();
    let before = s.graph.as_ref().unwrap().hash().to_owned();
    s.annotate(On::Nodes, &[3], " Pendiente de contrato ")
        .unwrap();
    s.annotate(On::Edges, &[2], "Factura duplicada").unwrap();
    let t = reopen(&s);
    let g = t.graph.as_ref().unwrap();
    let node = g.nodes.data(column::NOTE).unwrap();
    assert_eq!(node.text(3), "Pendiente de contrato");
    assert!(node.is_null(2));
    assert_eq!(
        g.edges.data(column::NOTE).unwrap().text(2),
        "Factura duplicada"
    );
    s.annotate(On::Nodes, &[3], "").unwrap();
    let g = s.graph.as_ref().unwrap();
    assert!(g.nodes.data(column::NOTE).unwrap().is_null(3));
    for _ in 0..3 {
        s.undo().unwrap();
    }
    assert_eq!(s.graph.as_ref().unwrap().hash(), before);
}

#[test]
fn a_saved_view_restores_everything_it_shows() {
    let mut s = demo();
    s.filters.degree = Some([2.0, 9.0]);
    s.filters.attributes.push(AttrFilter {
        on_edges: false,
        column: metric::DEGREE.into(),
        op: AttrOp::Range { min: 1.0, max: 8.0 },
    });
    s.style.color_by = Some(metric::DEGREE.into());
    s.set_isolated(Some(Arc::new(vec![1, 2, 7])));
    s.map_mode = true;
    s.apply_filters();
    s.save_view("sospechosos", [10.0, 20.0], 3.0);
    s.bookmarks[0].in_report = true;
    let (filters, style) = (s.filters.clone(), s.style.clone());
    let id = |s: &SharedGraphState, u| s.graph.as_ref().unwrap().id(u).to_owned();
    let names = [1, 2, 7].map(|u| id(&s, u));

    // La vista sigue a los nodos aunque cambien de índice o de nombre.
    s.apply_edit("a", "a", |e| {
        e.rename_node(1, "Nuevo nombre")?;
        e.remove_node(0)
    })
    .unwrap();
    let mut t = reopen(&s);
    t.filters = Default::default();
    t.style = Default::default();
    t.map_mode = false;
    t.set_isolated(None);
    assert_eq!(t.apply_view(0), Some(([10.0, 20.0], 3.0)));
    assert_eq!((&t.filters, &t.style, t.map_mode), (&filters, &style, true));
    let shown: Vec<String> = t
        .isolated
        .as_ref()
        .unwrap()
        .iter()
        .map(|&u| id(&t, u))
        .collect();
    assert_eq!(shown, ["Nuevo nombre", &*names[1], &*names[2]]);
    assert!(t.bookmarks[0].in_report);
    t.undo().unwrap();
    assert!(t.isolated.is_none() && t.filters.is_empty() && !t.map_mode);

    // Con el mismo nombre se sustituye y sigue elegida para el informe.
    t.save_view("sospechosos", [0.0; 2], 1.0);
    assert_eq!((t.bookmarks.len(), t.bookmarks[0].in_report), (1, true));
    assert!(t.apply_view(5).is_none());
}

#[test]
fn old_bookmarks_only_move_the_camera() {
    let mut s = demo();
    let old = r#"{"name":"Vista 1","center":[1.5,-2.0],"zoom":0.75}"#;
    s.bookmarks = vec![serde_json::from_str(old).unwrap()];
    s.filters.degree = Some([2.0, 9.0]);
    s.map_mode = true;
    let (filters, style) = (s.filters.clone(), s.style.clone());
    assert_eq!(s.apply_view(0), Some(([1.5, -2.0], 0.75)));
    assert_eq!((&s.filters, &s.style), (&filters, &style));
    // Su encuadre es del grafo, no del mapa.
    assert!(!s.map_mode);
    assert_eq!(serde_json::to_string(&s.bookmarks[0]).unwrap(), old);
}

#[test]
fn a_foreign_note_column_is_not_overwritten() {
    let mut s = demo();
    s.apply_edit("a", "a", |e| {
        e.add_column(On::Nodes, column::NOTE, graphaxis_core::ColumnType::Int)?;
        e.set(On::Nodes, 0, column::NOTE, &Value::Int(7))
    })
    .unwrap();
    assert!(s.annotate(On::Nodes, &[0], "x").is_err());
}

#[test]
fn the_report_shows_states_notes_and_views() {
    let mut s = demo();
    s.replace_findings(CYCLES, (0..40).map(|i| finding(&[i, i + 1], 1.0)).collect());
    // El último quedaría fuera del recorte si no estuviera revisado.
    s.review_finding(39, ReviewStatus::Confirmed);
    s.note_finding(39, "Contrato | firmado <hoy>");
    s.annotate(On::Nodes, &[3], "Llamar a gestoría").unwrap();
    s.annotate(On::Edges, &[2], "Factura duplicada").unwrap();
    let view = ReportView {
        name: "Mapa del norte".into(),
        rows: vec![("Modo".into(), "Mapa".into())],
        png: Some(b"Man".to_vec()),
    };
    let g = s.graph.as_ref().unwrap();
    let v = s.masks.view(&g.topo);
    let input = ReportInput {
        graph: g,
        view: &v,
        lang: Lang::Es,
        seed: 1,
        generated_at: 0,
        modularity: None,
        communities: &[],
        findings: &s.findings,
        impact: None,
        curves: &[],
        views: &[view],
        compare: None,
        top: 5,
        accent: [0; 3],
    };
    let md = report::markdown(&input);
    let first = md
        .lines()
        .find(|l| l.starts_with("| 1 | ") && l.contains("Confirmado"));
    assert!(first.unwrap().contains("Contrato \\| firmado <hoy>"));
    assert!(md.contains("| Pendiente | 39 |") && md.contains("| Confirmado | 1 |"));
    assert!(md.contains("… (+15)"));
    assert!(md.contains(&format!("| {} | Llamar a gestoría |", g.label(3))));
    assert!(md.contains("| Factura duplicada |"));
    assert!(md.contains("### Mapa del norte") && md.contains("| Modo | Mapa |"));
    let html = report::html(&input);
    assert!(html.contains("src=\"data:image/png;base64,TWFu\""));
    assert!(html.contains("firmado &lt;hoy&gt;"));
}
