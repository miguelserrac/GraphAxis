//! Herramientas de relaciones, lugares, suministro y revisión.

mod harness;

use graphaxis_core::view::column;
use graphaxis_mcp::VisualCommand;
use harness::{start, writable, Harness};
use serde_json::{json, Value};

fn edges(list: &[(&str, &str)]) -> Value {
    list.iter()
        .map(|(s, t)| json!({ "source": s, "target": t }))
        .collect()
}

fn project(h: &Harness, directed: bool, list: &[(&str, &str)]) {
    h.call(
        "create_project",
        json!({ "name": "p", "directed": directed, "discard_changes": true }),
    );
    h.call(
        "add_edges",
        json!({ "edges": edges(list), "create_missing_nodes": true }),
    );
}

fn close(v: &Value, x: f64) {
    let v = v.as_f64().unwrap_or(f64::NAN);
    assert!((v - x).abs() < 1e-3, "{v} != {x}");
}

/// a y b comparten c y d; e solo cuelga de d.
const SQUARE: [(&str, &str); 5] = [("a", "c"), ("a", "d"), ("b", "c"), ("b", "d"), ("d", "e")];

#[test]
fn suggestions_are_explained_accepted_and_undone() {
    let h = writable();
    project(&h, false, &SQUARE);
    let v = h.call(
        "find_similar_nodes",
        json!({ "node_id": "a", "metric": "jaccard" }),
    );
    // N(a) = N(b) = {c, d}; N(e) = {d}, así que a y e comparten 1 de 2.
    assert_eq!(v["nodes"][0]["id"], "b");
    close(&v["nodes"][0]["score"], 1.0);
    assert_eq!(v["nodes"][0]["common_neighbors"], json!(["c", "d"]));
    close(&v["nodes"][1]["score"], 0.5);
    assert_eq!((&v["total"], &v["has_more"]), (&json!(2), &json!(false)));
    let page = h.call(
        "find_similar_nodes",
        json!({ "node_id": "a", "metric": "jaccard", "offset": 1, "limit": 1 }),
    );
    assert_eq!(page["nodes"][0]["id"], "e");

    let links = |args: Value| h.call("predict_links", args);
    let v = links(json!({ "metric": "common_neighbors", "limit": 1 }));
    // Sin conectar y a distancia 2: ab y cd con 2 comunes; ae y be con 1.
    assert_eq!((&v["total"], &v["has_more"]), (&json!(4), &json!(true)));
    close(&v["suggestions"][0]["score"], 2.0);
    assert!(v["warning"]
        .as_str()
        .unwrap()
        .contains("not a verified fact"));
    let version = h.hub.state.read().relations.links.clone();
    let rest = links(json!({ "metric": "common_neighbors", "offset": 1 }));
    assert_eq!(rest["returned"], 3);
    assert_eq!(rest.get("elapsed_ms"), None, "pasar página no recalcula");
    assert_eq!(h.hub.state.read().relations.links, version);
    // Las sugerencias no cuentan como aristas.
    assert_eq!(h.call("get_graph_summary", json!({}))["edges"], 5);

    let e = h.fails(
        "add_edges",
        json!({ "accept_suggestions": [{ "source": "a", "target": "c" }] }),
    );
    assert!(e.contains("no such suggestion"), "{e}");
    let v = h.call(
        "add_edges",
        json!({ "accept_suggestions": [{ "source": "b", "target": "a" }] }),
    );
    assert_eq!(
        (&v["accepted_suggestions"], &v["edges"]),
        (&json!(1), &json!(6))
    );
    {
        let s = h.hub.state.read();
        let g = s.graph.as_ref().unwrap();
        let origin = g.edges.data(column::LINK_ORIGIN).unwrap();
        assert_eq!(origin.text(5), column::suggested_by("common_neighbors"));
        assert_eq!(s.relations.links.len(), 3);
    }
    h.call("undo", json!({}));
    assert_eq!(h.hub.state.read().relations.links.len(), 4);
    assert_eq!(h.call("get_graph_summary", json!({}))["edges"], 5);

    // Descartada, no vuelve a proponerse.
    h.call(
        "annotate",
        json!({ "discard_suggestions": [{ "source": "c", "target": "d" }] }),
    );
    let v = links(json!({ "metric": "common_neighbors" }));
    assert_eq!(v["total"], 3);
    assert!(h
        .fails("find_similar_nodes", json!({ "node_id": "zz" }))
        .contains("not found"));
}

#[test]
fn evaluation_is_reproducible() {
    let h = start("");
    h.call("load_demo_graph", json!({ "demo": "community_10k" }));
    let run = || h.call("evaluate_link_prediction", json!({ "hidden_percent": 5 }));
    let (mut a, mut b) = (run(), run());
    assert_eq!(a["scores"].as_array().unwrap().len(), 6);
    assert!(a["recommended"].is_string(), "{a}");
    for v in [&mut a, &mut b] {
        v["elapsed_ms"] = Value::Null;
    }
    assert_eq!(a, b);
}

#[test]
fn duplicates_are_shown_and_merged_on_request() {
    let h = writable();
    project(
        &h,
        false,
        &[
            ("Duero Consulting SL", "Banco"),
            ("Duero Consulting, S.L.", "Banco"),
            ("Tajo Obras SA", "Banco"),
        ],
    );
    h.call(
        "update_elements",
        json!({ "create_columns": true, "nodes": [
            { "node_id": "Duero Consulting SL", "attributes": { "nif": "B1", "tel": null } },
            { "node_id": "Duero Consulting, S.L.", "attributes": { "nif": "B2", "tel": "900" } }
        ] }),
    );
    let v = h.call("find_duplicates", json!({}));
    assert_eq!(v["total"], 1, "{v}");
    let p = &v["pairs"][0];
    close(&p["name_similarity"], 1.0);
    assert_eq!(p["differences"]["nif"], json!(["B1", "B2"]));
    assert_eq!(
        h.call("get_graph_summary", json!({}))["nodes"],
        4,
        "no fusiona"
    );
    let v = h.call(
        "update_elements",
        json!({ "merge": {
            "into": "Duero Consulting SL", "node_ids": ["Duero Consulting, S.L."],
            "attributes": { "nif": "B2" }
        } }),
    );
    assert_eq!(v["nodes"], 3);
    let d = h.call(
        "get_node_details",
        json!({ "node_id": "Duero Consulting SL" }),
    );
    assert_eq!(
        (&d["attributes"]["nif"], &d["attributes"]["tel"]),
        (&json!("B2"), &json!("900"))
    );
    h.call("undo", json!({}));
    h.call(
        "annotate",
        json!({ "distinct_pairs": [{ "a": "Duero Consulting SL", "b": "Duero Consulting, S.L." }] }),
    );
    assert_eq!(h.call("find_duplicates", json!({}))["total"], 0);
}

/// Dos fábricas y dos tiendas. Lo óptimo se calcula a mano en cada prueba.
fn network(h: &Harness) {
    h.call(
        "create_project",
        json!({ "name": "red", "discard_changes": true }),
    );
    let node = |id: &str, c: &str, city: &str, land: &str, o: Value, d: Value| {
        json!({ "id": id, "category": c, "attributes": {
            "city": city, "country": land, "supply": o, "demand": d } })
    };
    let none = Value::Null;
    h.call(
        "add_nodes",
        json!({ "create_columns": true, "nodes": [
            node("F1", "plant", "Madrid", "España", json!(10), none.clone()),
            node("F2", "plant", "Lisboa", "Portugal", json!(10), none.clone()),
            node("T1", "shop", "París", "Francia", none.clone(), json!(8)),
            node("T2", "shop", "Berlín", "DE", none, json!(6)),
        ] }),
    );
    let edge = |s: &str, t: &str, cost: i64, cap: i64| json!({ "source": s, "target": t, "attributes": { "cost": cost, "capacity": cap } });
    h.call(
        "add_edges",
        json!({ "create_columns": true, "edges": [
            edge("F1", "T1", 1, 5), edge("F1", "T2", 4, 9),
            edge("F2", "T1", 3, 9), edge("F2", "T2", 2, 4),
        ] }),
    );
}

#[test]
fn min_cost_flow_uses_the_chosen_columns() {
    let h = writable();
    network(&h);
    // Oferta 10 + 10 y demanda 8 + 6. F1→T1 lleva 5 (tope), F2→T1 3, F2→T2 4
    // (tope) y F1→T2 2: 5·1 + 3·3 + 4·2 + 2·4 = 30.
    let v = h.call("compute_min_cost_flow", json!({}));
    close(&v["flow"], 14.0);
    close(&v["total_cost"], 30.0);
    assert_eq!(
        (&v["minimized_column"], &v["capacity"]),
        (&json!("cost"), &json!("capacity"))
    );
    assert_eq!(
        (&v["saturated_count"], &v["unmet_count"]),
        (&json!(2), &json!(0))
    );
    // Por categoría y sin límites solo mandan las capacidades: 5 + 9 + 9 + 4.
    let ends =
        json!({ "source_category": "plant", "sink_category": "shop", "respect_limits": false });
    let v = h.call("compute_max_flow", ends);
    close(&v["max_flow"], 27.0);
    assert_eq!(v["min_cut_count"], 4);
    // Una sola pareja, con el país y otra columna de capacidad.
    let v = h.call(
        "compute_max_flow",
        json!({ "source_country": "PT", "sinks": ["T1"], "capacity_column": "cost", "respect_limits": false }),
    );
    close(&v["max_flow"], 3.0);
    let v = h.call(
        "find_shortest_path",
        json!({ "source": "F1", "target": "T2", "minimize": "cost" }),
    );
    close(&v["paths"][0]["cost"], 4.0);
    for (args, why) in [
        (json!({ "capacity_column": "nada" }), "Unknown column"),
        (json!({ "capacity_column": "city" }), "Unknown column"),
        (json!({ "sources": ["F1"] }), "together"),
        (json!({ "sources": ["F1"], "sinks": ["F1"] }), "both"),
        (
            json!({ "source_category": "zz", "sinks": ["T1"] }),
            "No node matches",
        ),
        (json!({ "minimize": "time" }), "time_column"),
    ] {
        let e = h.fails("compute_min_cost_flow", args);
        assert!(e.contains(why), "{e}");
    }
}

#[test]
fn places_are_resolved_and_zones_fail() {
    let h = writable();
    network(&h);
    let dry = h.call("resolve_locations", json!({ "dry_run": true }));
    assert_eq!(dry["resolved_count"], 4, "{dry}");
    assert_eq!(h.hub.state.read().geo_columns().lat, None);
    h.call(
        "add_nodes",
        json!({ "nodes": [
            { "id": "X", "attributes": { "city": "Ciudad Inventada" } }, { "id": "Y" }
        ] }),
    );
    let v = h.call("resolve_locations", json!({ "compute_distances": true }));
    assert_eq!(
        (&v["resolved_count"], &v["pending_count"]),
        (&json!(4), &json!(2))
    );
    assert_eq!(v["resolved"][0]["location"]["precision"], "city");
    let why: Vec<_> = v["pending"]
        .as_array()
        .unwrap()
        .iter()
        .map(|p| &p["problem"])
        .collect();
    assert_eq!(why, ["not_found", "no_city_or_country"]);
    assert_eq!(v["edges_with_distance"], 4);
    h.call(
        "resolve_locations",
        json!({ "assign": [{ "node_id": "X", "latitude": 40.0, "longitude": -3.0 }] }),
    );
    let v = h.call("resolve_locations", json!({}));
    assert_eq!(
        (&v["already_located"], &v["pending_count"]),
        (&json!(5), &json!(1))
    );

    // Sin F2 solo queda F1: 5 a T1 y 5 a T2, por 5·1 + 5·4 = 25.
    let v = h.call(
        "simulate_regional_failure",
        json!({ "country": "Portugal", "minimize": "cost" }),
    );
    assert_eq!(v["nodes_in_zone"], 1);
    let s = &v["supply"];
    close(&s["served_before"], 14.0);
    close(&s["served_after"], 10.0);
    close(&s["no_longer_served"], 4.0);
    close(&s["cost_before"], 30.0);
    close(&s["cost_after"], 25.0);
    assert!(h.hub.state.read().has_drops());
    h.call("reset_view", json!({}));
    // A París: Madrid 1.053 km, X algo menos, Berlín 878 y Lisboa 1.455.
    let v = h.call(
        "simulate_regional_failure",
        json!({ "center_node": "T1", "radius_km": 1100 }),
    );
    let gone: Vec<_> = v["nodes"]
        .as_array()
        .unwrap()
        .iter()
        .map(|n| &n["id"])
        .collect();
    assert_eq!(gone, ["F1", "T1", "T2", "X"]);
    for (args, why) in [
        (json!({}), "Provide country"),
        (json!({ "country": "Japón" }), "No node is in"),
        (json!({ "country": "PT", "radius_km": 5 }), "not both"),
        (json!({ "center_node": "Y", "radius_km": 5 }), "no location"),
        (
            json!({ "latitude": 0, "longitude": 0, "radius_km": 5 }),
            "within that radius",
        ),
    ] {
        let e = h.fails("simulate_regional_failure", args);
        assert!(e.contains(why), "{e}");
    }
}

#[test]
fn reviews_and_saved_views() {
    let h = writable();
    h.call("load_demo_graph", json!({ "demo": "geo_supply" }));
    h.call("find_critical_points", json!({}));
    let v = h.call("detect_anomalies", json!({ "limit": 5 }));
    let id = v
        .as_object()
        .unwrap()
        .values()
        .find_map(|x| x["items"][0]["finding_id"].as_str())
        .unwrap_or_else(|| panic!("{v}"))
        .to_owned();
    h.call(
        "annotate",
        json!({
            "findings": [{ "finding_id": id, "status": "confirmed", "note": "visto" }],
            "edges": [{ "edge_id": 0, "note": "arista" }],
        }),
    );
    let s = h.call("get_graph_summary", json!({}));
    assert_eq!(s["findings_by_status"]["confirmed"], 1);
    // El estado se conserva al repetir el análisis y vuelve en la respuesta.
    let v = h.call("detect_anomalies", json!({ "limit": 5 }));
    assert!(v.to_string().contains("\"note\":\"visto\""), "{v}");
    let e = h.fails(
        "annotate",
        json!({ "nodes": [{ "node_id": "zz", "note": "x" }],
            "findings": [{ "finding_id": id, "status": "dismissed" }] }),
    );
    assert!(e.contains("not found"));
    let s = h.call("get_graph_summary", json!({}));
    assert_eq!(s["findings_by_status"]["confirmed"], 1, "todo o nada");

    h.call(
        "style_and_filter",
        json!({ "mode": "map", "size_by": "", "color_by": "" }),
    );
    h.hub.state.write().save_view("Mapa", [1.0, 2.0], 0.5);
    h.call(
        "style_and_filter",
        json!({ "mode": "graph", "degree_range": [3, 100] }),
    );
    assert_eq!(
        h.call("get_graph_summary", json!({}))["visual"]["mode"],
        "graph"
    );
    h.commands();
    let v = h.call("style_and_filter", json!({ "saved_view": "Mapa" }));
    assert_eq!(v["mode"], "map");
    assert_eq!(
        h.call("get_graph_summary", json!({}))["visual"]["filters_active"],
        false
    );
    let sent = h.commands();
    let camera = |c: &VisualCommand| matches!(c, VisualCommand::Camera([1.0, 2.0], 0.5));
    assert!(sent.iter().any(camera));
    assert_eq!(
        h.call("get_graph_summary", json!({}))["saved_views"][0]["name"],
        "Mapa"
    );
    // La vista y lo pedido encima son un solo paso.
    h.hub.state.write().undo();
    assert!(!h.hub.state.read().map_mode);
    assert!(h
        .fails("style_and_filter", json!({ "saved_view": "otra" }))
        .contains("Available: Mapa"));
}
