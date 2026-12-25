//! Ubicación de nodos a través del estado: resolver, corregir, deshacer y guardar.

use graphaxis_core::{
    demos::Demo,
    io::Mapping,
    project::{Project, Source},
    view::column,
    Edit, On, Value,
};
use graphaxis_geo::{haversine_km, resolve::Problem, LatLon, Precision};
use graphaxis_mcp::SharedGraphState;

fn demo() -> SharedGraphState {
    let mut s = SharedGraphState::default();
    s.load(
        Demo::GeoSupply.build(),
        Source::Embedded,
        Mapping::default(),
    );
    s
}

fn node(s: &SharedGraphState, u: u32, c: &str) -> Value {
    s.graph
        .as_ref()
        .unwrap()
        .nodes
        .data(c)
        .map_or(Value::Null, |d| d.value(u))
}

#[test]
fn doubtful_places_are_left_for_the_user() {
    let mut s = demo();
    let before = s.graph.clone().unwrap();
    let r = s.resolve_places(None).unwrap();
    assert_eq!((r.found.len(), r.pending.len()), (7, 5));
    let problems: Vec<_> = r.pending.iter().map(|p| p.problem).collect();
    assert_eq!(
        problems,
        [
            Problem::Ambiguous,
            Problem::Ambiguous,
            Problem::Ambiguous,
            Problem::Unknown,
            Problem::Empty
        ]
    );
    for (u, spot) in &r.found {
        let (lat, lon) = (node(&s, *u, "latitude"), node(&s, *u, "longitude"));
        assert_eq!(
            (lat, lon),
            (Value::Float(spot.at.lat), Value::Float(spot.at.lon))
        );
        let how = node(&s, *u, column::PRECISION);
        assert_eq!(how.text(), spot.precision.key());
    }
    assert!(r
        .pending
        .iter()
        .all(|p| node(&s, p.node, "latitude") == Value::Null));

    s.undo().unwrap();
    assert_eq!(s.graph.as_ref().unwrap().hash(), before.hash());
}

#[test]
fn distances_follow_the_nodes_that_move() {
    let mut s = demo();
    let g = s.graph.clone().unwrap();
    let n = s.measure_distances().unwrap();
    assert!(n > 0 && n < g.edge_count());
    let u = g.topo.edge_sources[0];
    let to = LatLon { lat: 0.0, lon: 0.0 };
    s.locate(&[(u, to, Precision::Manual)]).unwrap();
    let g = s.graph.as_ref().unwrap();
    let at = graphaxis_geo::locate(&s.geo_columns(), g);
    for e in 0..g.edge_count() {
        let ends = [g.topo.edge_sources[e], g.topo.edge_targets[e]].map(|x| at[x as usize]);
        let km = g.edges.data(column::DISTANCE).unwrap().num(e as u32);
        match ends {
            [Some(a), Some(b)] => {
                assert!(
                    (km.unwrap() - haversine_km(a, b)).abs() < 1e-3,
                    "arista {e}"
                );
            }
            _ => assert_eq!(km, None),
        }
    }
}

#[test]
fn a_project_remembers_the_map() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("mapa.graphaxis");
    let mut s = demo();
    s.map_mode = true;
    s.style.width_by = Some("capacity".into());
    s.save_job(true).unwrap().write(&path).unwrap();
    let mut t = SharedGraphState::default();
    t.open(Project::load(&path).unwrap());
    assert!(t.map_mode);
    assert_eq!(t.style.width_by.as_deref(), Some("capacity"));
    assert_eq!(t.geo_columns(), s.geo_columns());
}

#[test]
fn places_without_coordinate_columns_get_new_ones() {
    let mut g = Demo::GeoSupply.build();
    let mut e = Edit::new(&g);
    for c in ["latitude", "longitude"] {
        e.remove_column(On::Nodes, c).unwrap();
    }
    g = e.finish().unwrap().graph;
    let mut s = SharedGraphState::default();
    s.load(g, Source::Embedded, Mapping::default());
    let r = s.resolve_places(None).unwrap();
    // Los topónimos repetidos llevan país, así que casi todos se sitúan.
    assert!(r.found.len() > 120, "{}", r.found.len());
    let c = s.geo_columns();
    assert!(c.lat.is_some() && c.lon.is_some());
    let located = graphaxis_geo::locate(&c, s.graph.as_ref().unwrap());
    assert_eq!(located.iter().flatten().count(), r.found.len());
}
