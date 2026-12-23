//! Integración del servidor por HTTP y del puente por stdio.

use crossbeam_channel::Receiver;
use graphaxis_mcp::{schema, Hub, McpConfig, McpServer, SharedGraphState, VisualCommand};
use serde_json::{json, Value};
use std::{
    io::Write,
    process::{Command, Stdio},
    sync::{
        atomic::{AtomicUsize, Ordering},
        Arc,
    },
};

struct Harness {
    server: McpServer,
    hub: Hub,
    rx: Receiver<VisualCommand>,
    repaints: Arc<AtomicUsize>,
    agent: ureq::Agent,
}

fn start(token: &str) -> Harness {
    start_with(token, false)
}

/// Servidor con permiso para modificar datos.
fn writable() -> Harness {
    start_with("", true)
}

/// Carpeta de configuración propia de las pruebas.
fn config_dir() -> &'static std::path::Path {
    static DIR: std::sync::OnceLock<tempfile::TempDir> = std::sync::OnceLock::new();
    DIR.get_or_init(|| {
        let d = tempfile::tempdir().unwrap();
        std::env::set_var("GRAPHAXIS_CONFIG_DIR", d.path());
        d
    })
    .path()
}

fn start_with(token: &str, allow_write: bool) -> Harness {
    config_dir();
    let (tx, rx) = crossbeam_channel::unbounded();
    let repaints = Arc::new(AtomicUsize::new(0));
    let r = repaints.clone();
    let hub = Hub {
        state: SharedGraphState::new_shared(),
        commands: tx,
        repaint: Arc::new(move || {
            r.fetch_add(1, Ordering::Relaxed);
        }),
        allow_write: false,
    };
    let cfg = McpConfig {
        port: 0,
        token: token.into(),
        allow_write,
        ..Default::default()
    };
    Harness {
        server: McpServer::start(&cfg, hub.clone()).unwrap(),
        hub,
        rx,
        repaints,
        agent: ureq::Agent::config_builder()
            .proxy(None)
            .http_status_as_error(false)
            .build()
            .into(),
    }
}

impl Harness {
    fn url(&self) -> String {
        format!("http://{}/mcp", self.server.addr())
    }

    fn post(&self, body: &str, headers: &[(&str, &str)]) -> (u16, String) {
        let mut r = self.agent.post(self.url());
        for (k, v) in headers {
            r = r.header(*k, *v);
        }
        let mut r = r.send(body).unwrap();
        (r.status().as_u16(), r.body_mut().read_to_string().unwrap())
    }

    fn rpc(&self, method: &str, params: Value) -> Value {
        let body = json!({ "jsonrpc": "2.0", "id": 7, "method": method, "params": params });
        let (code, text) = self.post(&body.to_string(), &[]);
        assert_eq!(code, 200, "{text}");
        let v: Value = serde_json::from_str(&text).unwrap();
        assert_eq!((&v["jsonrpc"], &v["id"]), (&json!("2.0"), &json!(7)));
        v
    }

    fn call(&self, name: &str, args: Value) -> Value {
        let v = self.rpc("tools/call", json!({ "name": name, "arguments": args }));
        let r = &v["result"];
        assert_eq!(r["isError"], json!(false), "{name}: {v}");
        let text = r["content"][0]["text"].as_str().unwrap();
        // Ninguna respuesta puede volcar el grafo entero.
        assert!(text.len() < 60_000, "{name}: {} bytes", text.len());
        assert_eq!(
            serde_json::from_str::<Value>(text).unwrap(),
            r["structuredContent"]
        );
        r["structuredContent"].clone()
    }

    fn fails(&self, name: &str, args: Value) -> String {
        let v = self.rpc("tools/call", json!({ "name": name, "arguments": args }));
        assert_eq!(v["result"]["isError"], json!(true), "{v}");
        v["result"]["content"][0]["text"]
            .as_str()
            .unwrap()
            .to_owned()
    }

    fn commands(&self) -> Vec<VisualCommand> {
        self.rx.try_iter().collect()
    }
}

#[test]
fn json_rpc_lifecycle_and_errors() {
    let h = start("");
    assert!(h.server.addr().ip().is_loopback());
    let v = h.rpc("initialize", json!({ "protocolVersion": "2025-06-18", "capabilities": {}, "clientInfo": { "name": "t", "version": "1" } }));
    assert_eq!(v["result"]["protocolVersion"], "2025-06-18");
    assert_eq!(v["result"]["serverInfo"]["name"], "graphaxis");
    let v = h.rpc("initialize", json!({ "protocolVersion": "1999-01-01" }));
    assert_eq!(v["result"]["protocolVersion"], "2025-11-25");
    assert_eq!(h.rpc("ping", json!({}))["result"], json!({}));

    let (code, text) = h.post(
        r#"{"jsonrpc":"2.0","method":"notifications/initialized"}"#,
        &[],
    );
    assert_eq!((code, text.as_str()), (202, ""));

    let code_of = |body: &str| -> Value {
        let (_, t) = h.post(body, &[]);
        serde_json::from_str::<Value>(&t).unwrap()["error"]["code"].clone()
    };
    assert_eq!(code_of("{"), -32700);
    assert_eq!(code_of("[]"), -32600);
    assert_eq!(code_of(r#"{"id":1,"method":"ping"}"#), -32600);
    assert_eq!(
        code_of(r#"{"jsonrpc":"2.0","id":1,"method":"nope"}"#),
        -32601
    );
    assert_eq!(
        h.rpc("tools/call", json!({ "name": "nope" }))["error"]["code"],
        -32602
    );

    let (_, t) = h.post(
        r#"[{"jsonrpc":"2.0","id":1,"method":"ping"},{"jsonrpc":"2.0","method":"x"},{"jsonrpc":"2.0","id":"b","method":"ping"}]"#,
        &[],
    );
    assert_eq!(
        serde_json::from_str::<Value>(&t)
            .unwrap()
            .as_array()
            .unwrap()
            .len(),
        2
    );

    let r = h.agent.get(h.url()).call().unwrap();
    assert_eq!(r.status().as_u16(), 405);
}

#[test]
fn rejects_foreign_origins_and_bad_tokens() {
    let h = start("s3creto");
    let ping = r#"{"jsonrpc":"2.0","id":1,"method":"ping"}"#;
    assert_eq!(h.post(ping, &[]).0, 401);
    assert_eq!(h.post(ping, &[("Authorization", "Bearer otro")]).0, 401);
    let ok = ("Authorization", "Bearer s3creto");
    assert_eq!(h.post(ping, &[ok]).0, 200);
    assert_eq!(
        h.post(ping, &[ok, ("Origin", "http://localhost:3000")]).0,
        200
    );
    assert_eq!(
        h.post(ping, &[ok, ("Origin", "https://evil.example")]).0,
        403
    );
    assert_eq!(
        h.post(ping, &[ok, ("Origin", "http://localhost.evil.example")])
            .0,
        403
    );
    assert_eq!(h.post(ping, &[ok, ("Origin", "null")]).0, 403);
    assert_eq!(h.post(ping, &[ok, ("Host", "evil.example")]).0, 403);
    assert_eq!(
        h.post(ping, &[ok, ("MCP-Protocol-Version", "1999-01-01")])
            .0,
        400
    );
}

#[test]
fn catalogue_exposes_valid_schemas() {
    let h = start("");
    let v = h.rpc("tools/list", json!({}));
    let tools = v["result"]["tools"].as_array().unwrap();
    let names: Vec<&str> = tools.iter().map(|t| t["name"].as_str().unwrap()).collect();
    assert_eq!(
        names,
        [
            "get_graph_summary",
            "load_demo_graph",
            "import_graph",
            "search_nodes",
            "get_node_details",
            "get_ego_network",
            "run_centrality",
            "detect_communities",
            "find_shortest_path",
            "compute_max_flow",
            "find_critical_points",
            "detect_cycles",
            "detect_anomalies",
            "simulate_node_removal",
            "run_resilience_curve",
            "focus_subgraph",
            "isolate_subgraph",
            "style_and_filter",
            "reset_view",
            "run_structure_analysis",
            "compare_graphs",
            "create_project",
            "add_nodes",
            "add_edges",
            "update_elements",
            "delete_elements",
            "manage_columns",
            "generate_graph",
            "undo",
            "save_project",
        ]
    );
    for t in tools {
        let s = &t["inputSchema"];
        assert_eq!(s["type"], "object");
        assert_eq!(s["additionalProperties"], false);
        assert!(!t["description"].as_str().unwrap().is_empty());
        let props = s["properties"].as_object().unwrap();
        for r in s["required"].as_array().unwrap() {
            assert!(props.contains_key(r.as_str().unwrap()), "{r}");
        }
        for (k, p) in props {
            // Todo valor por defecto debe cumplir su propio esquema.
            if let Some(d) = p.get("default") {
                schema::validate(p, d, k).unwrap();
            }
        }
        let extra = h.rpc(
            "tools/call",
            json!({ "name": t["name"], "arguments": { "zz": 1 } }),
        );
        assert_eq!(extra["error"]["code"], -32602, "{extra}");
    }
    let bad = [
        ("load_demo_graph", json!({ "demo": "otro" })),
        ("load_demo_graph", json!({})),
        ("detect_cycles", json!({ "max_len": 1 })),
        ("search_nodes", json!({ "limit": 1000 })),
        ("get_ego_network", json!({ "node_id": "a", "depth": 3 })),
        ("style_and_filter", json!({ "degree_range": [1] })),
        ("style_and_filter", json!({ "edge_opacity": "x" })),
    ];
    for (name, args) in bad {
        let v = h.rpc("tools/call", json!({ "name": name, "arguments": args }));
        assert_eq!(v["error"]["code"], -32602, "{name}: {v}");
    }
}

#[test]
fn every_tool_works_on_a_real_graph() {
    let h = start("");
    assert!(h
        .fails("get_graph_summary", json!({}))
        .contains("No graph is open"));
    let s = h.call("load_demo_graph", json!({ "demo": "fraud" }));
    let n = s["nodes"].as_u64().unwrap();
    assert!(n > 500);
    assert!(h
        .commands()
        .iter()
        .any(|c| matches!(c, VisualCommand::GraphReplaced)));
    assert!(h.repaints.load(Ordering::Relaxed) > 0);
    assert_eq!(h.call("get_graph_summary", json!({}))["nodes"], n);

    let top = h.call("search_nodes", json!({ "sort_by": "degree", "limit": 3 }));
    assert_eq!((&top["returned"], &top["total"]), (&json!(3), &json!(n)));
    let rows = top["nodes"].as_array().unwrap();
    assert!(rows[0]["degree"].as_i64() >= rows[1]["degree"].as_i64());
    let page = h.call(
        "search_nodes",
        json!({ "sort_by": "degree", "offset": 1, "limit": 1 }),
    );
    assert_eq!(page["nodes"][0]["id"], rows[1]["id"]);
    let (a, b) = (rows[0]["id"].clone(), rows[1]["id"].clone());

    let d = h.call(
        "get_node_details",
        json!({ "node_id": a, "neighbor_limit": 2 }),
    );
    assert!(d["incoming"]["items"].as_array().unwrap().len() <= 2);
    assert!(h
        .fails("get_node_details", json!({ "node_id": "no-existe" }))
        .contains("not found"));
    let e = h.call(
        "get_ego_network",
        json!({ "node_id": a, "depth": 2, "max_nodes": 10 }),
    );
    assert!(e["node_count"].as_u64().unwrap() <= 10);

    for m in [
        "pagerank",
        "hits",
        "betweenness",
        "harmonic",
        "closeness",
        "degree",
        "kcore",
        "katz",
    ] {
        let c = h.call("run_centrality", json!({ "metric": m, "top_k": 4 }));
        let k = c
            .as_object()
            .unwrap()
            .values()
            .find(|v| v["top"].is_array())
            .unwrap();
        assert_eq!(k["top"].as_array().unwrap().len(), 4, "{m}");
    }
    let c = h.call(
        "detect_communities",
        json!({ "method": "louvain", "limit": 2 }),
    );
    assert!(c["modularity"].as_f64().unwrap() > 0.2);
    assert_eq!(
        h.hub.state.read().style.color_by.as_deref(),
        Some("community")
    );

    h.commands();
    let p = h.call(
        "find_shortest_path",
        json!({ "source": a, "target": b, "k": 2 }),
    );
    if p["reachable"] == json!(true) {
        assert!(!h.hub.state.read().focus.nodes.is_empty());
        assert!(h
            .commands()
            .iter()
            .any(|c| matches!(c, VisualCommand::FlyTo(_))));
    }
    let f = h.call("compute_max_flow", json!({ "source": a, "sink": b }));
    assert!(f["max_flow"].as_f64().unwrap() >= 0.0);
    assert!(h.call("find_critical_points", json!({}))["bridge_count"].is_u64());
    let c = h.call(
        "detect_cycles",
        json!({ "max_len": 5, "highlight": true, "limit": 3 }),
    );
    assert!(c["found"].as_u64().unwrap() > 0);
    let x = h.call("detect_anomalies", json!({ "limit": 3 }));
    assert!(x["pass_through"]["found"].as_u64().unwrap() > 0, "{x}");
    let r = h.call(
        "run_resilience_curve",
        json!({ "strategies": ["degree", "random"], "max_fraction": 0.1, "random_runs": 2 }),
    );
    assert_eq!(r["curves"].as_array().unwrap().len(), 2);

    let i = h.call("simulate_node_removal", json!({ "node_ids": [a] }));
    assert_eq!(i["dropped_nodes"], 1);
    assert!(i["giant_component"]["after"].as_u64() < i["giant_component"]["before"].as_u64());
    assert!(h.hub.state.read().has_drops());

    // Deshacer revierte la última acción visual y rehacer la repite.
    assert!(h.hub.state.write().undo().is_some());
    assert!(!h.hub.state.read().has_drops());
    assert!(h.hub.state.write().redo().is_some());
    assert!(h.hub.state.read().has_drops());

    h.call("focus_subgraph", json!({ "node_ids": [a, b] }));
    assert_eq!(h.hub.state.read().focus.nodes.len(), 2);
    assert!(h.fails("focus_subgraph", json!({})).contains("Provide"));
    let i = h.call("isolate_subgraph", json!({ "ego_of": a }));
    let kept = i["isolated_nodes"].as_u64().unwrap();
    assert_eq!(
        h.call("get_graph_summary", json!({}))["visual"]["isolated_nodes"],
        kept
    );
    h.call("isolate_subgraph", json!({ "community": 0 }));

    h.call("reset_view", json!({}));
    let v = h.call("get_graph_summary", json!({}));
    assert_eq!(v["active_nodes"], n);
    let s = h.call(
        "style_and_filter",
        json!({
            "color_by": "pagerank", "size_by": "degree", "palette": "ember", "layout": "circular",
            "degree_range": [5, 1000], "time_window": { "from": "2025-01-01", "to": "2030-01-01" },
            "attribute_filters": [{ "column": "pagerank", "op": "range", "min": 0, "max": 1 }]
        }),
    );
    assert!(s["active_nodes"].as_u64().unwrap() < n);
    assert!(h
        .commands()
        .iter()
        .any(|c| matches!(c, VisualCommand::ApplyLayout)));
    assert!(h
        .fails("style_and_filter", json!({ "color_by": "no" }))
        .contains("Unknown node column"));
    h.call("reset_view", json!({ "clear_filters": true }));
    assert_eq!(
        h.call("get_graph_summary", json!({}))["active_edges"],
        v["active_edges"]
    );

    let log = &h.hub.state.read().log;
    assert!(log
        .iter()
        .any(|l| l.tool == "focus_subgraph" && l.ok && l.visual));
    assert!(log.iter().any(|l| !l.ok));
}

#[test]
fn imports_a_local_file() {
    let h = start("");
    let dir = std::env::temp_dir().join(format!("graphaxis-mcp-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("pagos.csv");
    std::fs::write(&path, "origen,destino,importe\na,b,10\nb,c,5\na,b,2\n").unwrap();
    let s = h.call(
        "import_graph",
        json!({ "path": path, "parallel_edges": "sum" }),
    );
    assert_eq!((&s["nodes"], &s["edges"]), (&json!(3), &json!(2)));
    let f = h.call("compute_max_flow", json!({ "source": "a", "sink": "c" }));
    assert_eq!(f["max_flow"], 5);
    assert_eq!(f["min_cut_edges"][0]["source"], "b");
    h.fails("import_graph", json!({ "path": dir.join("nada.csv") }));
    std::fs::remove_dir_all(dir).unwrap();
}

fn bridge(port: u16, token: &str, input: &str) -> Vec<Value> {
    let mut p = Command::new(env!("CARGO_BIN_EXE_graphaxis-mcp"))
        .args(["--port", &port.to_string(), "--token", token])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    p.stdin.take().unwrap().write_all(input.as_bytes()).unwrap();
    let out = p.wait_with_output().unwrap();
    assert!(out.status.success());
    let text = String::from_utf8(out.stdout).unwrap();
    text.lines()
        .map(|l| serde_json::from_str(l).unwrap())
        .collect()
}

const SESSION: &str = r#"{"jsonrpc":"2.0","id":1,"method":"initialize","params":{"protocolVersion":"2025-06-18"}}
{"jsonrpc":"2.0","method":"notifications/initialized"}
{"jsonrpc":"2.0","id":2,"method":"tools/list"}
{"jsonrpc":"2.0","id":3,"method":"tools/call","params":{"name":"load_demo_graph","arguments":{"demo":"supply_chain"}}}
"#;

#[test]
fn stdio_bridge_forwards_to_the_open_window() {
    let h = start("abc");
    let out = bridge(h.server.addr().port(), "abc", SESSION);
    assert_eq!(out.len(), 3, "la notificación no se contesta");
    assert_eq!(out[1]["result"]["tools"].as_array().unwrap().len(), 30);
    assert_eq!(out[2]["result"]["isError"], false);
    // Actuó sobre el estado de esta «ventana», no sobre una nueva.
    assert!(h.hub.state.read().graph.is_some());
}

#[test]
fn stdio_bridge_explains_when_no_window_is_open() {
    let port = {
        let h = start("");
        h.server.addr().port()
    };
    let out = bridge(port, "", SESSION);
    assert_eq!(out.len(), 3);
    assert_eq!(out[0]["result"]["serverInfo"]["name"], "graphaxis");
    assert_eq!(out[1]["result"]["tools"].as_array().unwrap().len(), 30);
    assert!(out[2]["error"]["message"]
        .as_str()
        .unwrap()
        .contains("Open the GraphAxis window"));
}

const WRITERS: [(&str, &str); 9] = [
    ("create_project", r#"{"name":"x"}"#),
    ("add_nodes", r#"{"nodes":[{"id":"x"}]}"#),
    ("add_edges", r#"{"edges":[{"source":"a","target":"b"}]}"#),
    ("update_elements", r#"{"directed":false}"#),
    ("delete_elements", r#"{"node_ids":["a"]}"#),
    (
        "manage_columns",
        r#"{"operations":[{"action":"add","element":"nodes","name":"z","type":"text"}]}"#,
    ),
    ("generate_graph", r#"{"kind":"star","target":"current"}"#),
    ("undo", "{}"),
    ("save_project", r#"{"path":"/tmp/x.graphaxis"}"#),
];

#[test]
fn writing_needs_permission() {
    let h = start("");
    h.call("load_demo_graph", json!({ "demo": "software_deps" }));
    let before = h.hub.state.read().version;
    for (tool, args) in WRITERS {
        let e = h.fails(tool, serde_json::from_str(args).unwrap());
        assert!(e.contains("MCP connection dialog"), "{tool}: {e}");
    }
    assert_eq!(h.hub.state.read().version, before);
    // Las configuraciones anteriores a la 0.2.0 no conceden el permiso.
    let old: McpConfig = serde_json::from_str(r#"{"enabled":true,"port":5}"#).unwrap();
    assert!(!old.allow_write && !McpConfig::default().allow_write);
    // El catálogo anuncia lo que puede cambiar.
    let v = h.rpc("tools/list", json!({}));
    for t in v["result"]["tools"].as_array().unwrap() {
        if WRITERS.iter().any(|w| t["name"] == w.0) {
            assert_eq!(t["annotations"]["readOnlyHint"], false);
        }
    }
}

#[test]
fn builds_edits_and_undoes_a_project() {
    let h = writable();
    let s = h.call(
        "create_project",
        json!({ "name": "Prueba", "template": "money_flow" }),
    );
    assert_eq!((&s["name"], &s["nodes"]), (&json!("Prueba"), &json!(0)));
    let r = h.call(
        "add_nodes",
        json!({ "create_columns": true, "nodes": [
            { "id": "a", "label": "Ana", "category": "persona", "x": 10, "y": -5 },
            { "id": "b", "label": "Berto", "attributes": { "nivel": 3, "activo": true } },
            { "id": "c", "attributes": { "nivel": 2.5, "nota": null } }
        ] }),
    );
    assert_eq!((&r["added_nodes"], &r["nodes"]), (&json!(3), &json!(3)));
    assert_eq!(h.hub.state.read().positions()[0], [10.0, -5.0]);
    let d = h.call("get_node_details", json!({ "node_id": "Berto" }));
    assert_eq!(d["attributes"]["nivel"], 3);
    assert_eq!(d["attributes"]["activo"], true);

    let r = h.call(
        "add_edges",
        json!({ "create_missing_nodes": true, "edges": [
            { "source": "a", "target": "Berto", "weight": 4.5, "timestamp": "2026-01-31" },
            { "source": "a", "target": "b", "timestamp": "2026-02-28" },
            { "source": "b", "target": "b" },
            { "source": "b", "target": "nuevo" }
        ] }),
    );
    assert_eq!(r["edge_id_range"], json!([0, 3]));
    assert_eq!((&r["created_nodes"], &r["nodes"]), (&json!(1), &json!(4)));
    assert!(h.hub.state.read().timeline.is_some());

    // Un lote con un solo error no cambia nada.
    let before = h.hub.state.read().version;
    for (tool, args, why) in [
        (
            "add_nodes",
            json!({ "nodes": [{ "id": "z" }, { "id": "a" }] }),
            "nodes[1]",
        ),
        (
            "add_nodes",
            json!({ "nodes": [{ "id": "z", "x": 1 }] }),
            "x and y",
        ),
        (
            "add_nodes",
            json!({ "nodes": [{ "id": "z", "attributes": { "edad": 1 } }] }),
            "Unknown columns: edad",
        ),
        (
            "add_edges",
            json!({ "edges": [{ "source": "a", "target": "b" }, { "source": "a", "target": "zz" }] }),
            "edges[1]: node not found",
        ),
        (
            "update_elements",
            json!({ "nodes": [{ "node_id": "a", "new_id": "q" }, { "node_id": "c", "new_id": "b" }] }),
            "nodes[1]",
        ),
        (
            "update_elements",
            json!({ "edges": [{ "edge_id": 99, "weight": 1 }] }),
            "edge not found: 99",
        ),
        ("update_elements", json!({}), "Provide"),
        (
            "delete_elements",
            json!({ "node_ids": ["a", "zz"] }),
            "node_ids[1]",
        ),
        (
            "manage_columns",
            json!({ "operations": [
                { "action": "add", "element": "nodes", "name": "extra", "type": "int" },
                { "action": "delete", "element": "nodes", "name": "nada" }
            ] }),
            "operations[1]",
        ),
    ] {
        let e = h.fails(tool, args);
        assert!(e.contains(why), "{tool}: {e}");
    }
    assert_eq!(h.hub.state.read().version, before);

    h.call(
        "update_elements",
        json!({
            "nodes": [{ "node_id": "a", "new_id": "ana", "attributes": { "nivel": 9 } }],
            "edges": [{ "edge_id": 1, "source": "c", "target": "a", "weight": 7 }, { "edge_id": 3, "reverse": true }]
        }),
    );
    {
        let s = h.hub.state.read();
        let g = s.graph.as_ref().unwrap();
        let ends = |e: usize| {
            (
                g.id(g.topo.edge_sources[e]).to_owned(),
                g.id(g.topo.edge_targets[e]).to_owned(),
            )
        };
        assert_eq!(ends(1), ("c".into(), "ana".into()));
        assert_eq!(ends(3), ("nuevo".into(), "b".into()));
        assert_eq!(g.topo.edge_weights[1], 7.0);
    }
    let r = h.call(
        "manage_columns",
        json!({ "operations": [
            { "action": "rename", "element": "nodes", "name": "nivel", "new_name": "grado" },
            { "action": "change_type", "element": "nodes", "name": "grado", "type": "text" },
            { "action": "set_role", "element": "nodes", "role": "category", "name": "grado" }
        ] }),
    );
    assert_eq!(r["category"], "grado");
    let r = h.call(
        "update_elements",
        json!({ "merge": { "into": "ana", "node_ids": ["c"] }, "directed": false }),
    );
    assert_eq!(r["nodes"], 3);
    let r = h.call(
        "delete_elements",
        json!({ "node_ids": ["b", "b"], "edge_ids": [0] }),
    );
    assert_eq!((&r["deleted_nodes"], &r["nodes"]), (&json!(1), &json!(2)));
    assert!(r["deleted_edges"].as_u64().unwrap() >= 3);

    // Cada llamada es un paso y queda en el registro.
    let u = h.call("undo", json!({ "steps": 2 }));
    assert_eq!(u["undone"].as_array().unwrap().len(), 2);
    assert!(u["undone"][0].as_str().unwrap().starts_with("MCP: delete"));
    assert_eq!(h.call("get_graph_summary", json!({}))["nodes"], 4);
    let u = h.call("undo", json!({ "steps": 50 }));
    assert_eq!(u["steps_left"], 0);
    assert_eq!(h.call("get_graph_summary", json!({}))["nodes"], 0);
    h.fails("undo", json!({}));
    let s = h.hub.state.read();
    assert!(s.log.iter().any(|l| l.tool == "add_edges" && l.ok));
    assert!(s.log.iter().any(|l| l.tool == "add_edges" && !l.ok));
}

#[test]
fn unsaved_changes_are_not_replaced_silently() {
    let h = writable();
    h.call("create_project", json!({ "name": "Valioso" }));
    h.call("add_nodes", json!({ "nodes": [{ "id": "importante" }] }));
    let dir = tempfile::tempdir().unwrap();
    let csv = dir.path().join("d.csv");
    std::fs::write(&csv, "a,b\n1,2\n").unwrap();
    let attempts = [
        ("load_demo_graph", json!({ "demo": "fraud" })),
        ("import_graph", json!({ "path": csv })),
        ("create_project", json!({ "name": "Otro" })),
        (
            "generate_graph",
            json!({ "kind": "star", "target": "new_project" }),
        ),
    ];
    for (tool, args) in &attempts {
        let e = h.fails(tool, args.clone());
        assert!(e.contains("unsaved changes"), "{tool}: {e}");
    }
    assert_eq!(h.hub.state.read().name, "Valioso");
    // Un archivo ilegible no descarta nada ni deja copias.
    h.fails(
        "import_graph",
        json!({ "path": dir.path().join("no.csv"), "discard_changes": true }),
    );
    assert_eq!(h.hub.state.read().name, "Valioso");
    for (tool, args) in &attempts {
        let mut args = args.clone();
        args["discard_changes"] = json!(true);
        let s = h.call(tool, args);
        let copy = std::path::PathBuf::from(s["recovery_copy"].as_str().unwrap());
        assert!(copy.starts_with(config_dir()));
        let p = graphaxis_core::project::Project::load(&copy).unwrap();
        assert!(p.graph.resolve("importante").is_some(), "{tool}");
        let listed = graphaxis_mcp::recovery::list();
        assert!(listed.iter().any(|c| c.file == copy && c.info.discarded));
        // Vuelve a dejar cambios pendientes para el siguiente intento.
        h.call("add_nodes", json!({ "nodes": [{ "id": "importante" }] }));
    }
    // Sin cambios pendientes no hace falta pedir nada.
    h.call(
        "save_project",
        json!({ "path": dir.path().join("p.graphaxis") }),
    );
    let s = h.call("load_demo_graph", json!({ "demo": "fraud" }));
    assert!(s.get("recovery_copy").is_none());
}

#[test]
fn saves_and_compares_projects() {
    let h = writable();
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("base.graphaxis");
    h.fails("save_project", json!({ "path": path }));
    h.call(
        "generate_graph",
        json!({ "kind": "path", "target": "new_project", "parameters": { "nodes": 4 }, "directed": true }),
    );
    assert!(h
        .fails("save_project", json!({}))
        .contains("Provide the absolute"));
    assert!(h
        .fails("save_project", json!({ "path": "base.graphaxis" }))
        .contains("absolute"));
    assert!(h
        .fails("save_project", json!({ "path": dir.path().join("x.exe") }))
        .contains(".graphaxis"));
    assert!(h.call("save_project", json!({ "path": path }))["bytes"].as_u64() > Some(100));
    assert!(!h.hub.state.read().dirty);
    assert!(h
        .commands()
        .iter()
        .any(|c| matches!(c, VisualCommand::Saved(p) if *p == path)));

    assert!(h
        .fails("compare_graphs", json!({}))
        .contains("Provide path"));
    assert_eq!(
        h.call("compare_graphs", json!({ "path": path }))["identical"],
        true
    );
    h.call(
        "add_edges",
        json!({ "create_missing_nodes": true, "edges": [{ "source": "n4", "target": "n5" }] }),
    );
    h.call(
        "update_elements",
        json!({ "edges": [{ "edge_id": 1, "weight": 8 }] }),
    );
    h.call("delete_elements", json!({ "node_ids": ["n1"] }));
    // La comparación sigue al día sin repetirla.
    let c = h.call("compare_graphs", json!({}));
    assert_eq!(c["reference"], "base");
    assert_eq!(
        c["nodes"],
        json!({ "added": 1, "removed": 1, "modified": 0, "unchanged": 3 })
    );
    assert_eq!(
        c["edges"],
        json!({ "added": 1, "removed": 1, "modified": 1, "unchanged": 1 })
    );
    let c = h.call(
        "compare_graphs",
        json!({ "change": "modified", "element": "edges" }),
    );
    assert_eq!(c["total"], 1);
    assert_eq!(c["changes"][0]["fields"][0]["after"], 8);
    let csv = dir.path().join("cambios.csv");
    h.call(
        "save_project",
        json!({ "path": csv, "format": "comparison_csv" }),
    );
    let text = std::fs::read_to_string(&csv).unwrap();
    assert!(text.contains("added,node,n5"), "{text}");
    assert!(h
        .fails(
            "save_project",
            json!({ "path": csv, "format": "comparison_csv" })
        )
        .contains("already exists"));
    h.call("compare_graphs", json!({ "clear": true }));
    assert!(h.hub.state.read().compare.is_none());

    // Guardar donde ya estaba no pide permiso para sobrescribir.
    h.call("save_project", json!({}));
    let p = graphaxis_core::project::Project::load(&path).unwrap();
    assert!(p.graph.resolve("n5").is_some() && p.graph.resolve("n1").is_none());
}

#[test]
fn exports_svg_through_the_window() {
    let h = writable();
    h.call("load_demo_graph", json!({ "demo": "fraud" }));
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("lienzo.svg");
    let rx = h.rx.clone();
    let window = std::thread::spawn(move || loop {
        if let VisualCommand::ExportSvg(p, reply) = rx.recv().unwrap() {
            std::fs::write(p, "<svg/>").unwrap();
            reply.send(Ok(())).unwrap();
            return;
        }
    });
    let r = h.call("save_project", json!({ "path": path, "format": "svg" }));
    assert_eq!(r["bytes"], 6);
    window.join().unwrap();
}

#[test]
fn structure_and_iterative_centrality() {
    let h = writable();
    h.call(
        "create_project",
        json!({ "name": "obra", "directed": true }),
    );
    h.call(
        "add_edges",
        json!({ "create_missing_nodes": true, "edges": [
            { "source": "a", "target": "b", "weight": 3 }, { "source": "a", "target": "c", "weight": 2 },
            { "source": "b", "target": "d", "weight": 2 }, { "source": "c", "target": "d", "weight": 4 }
        ] }),
    );
    let run = |args: Value| h.call("run_structure_analysis", args);
    assert_eq!(
        run(json!({ "analysis": "topological_order" }))["order"],
        json!(["a", "b", "c", "d"])
    );
    let c = run(json!({ "analysis": "critical_path" }));
    assert_eq!(
        (&c["length"], &c["nodes"]),
        (&json!(6), &json!(["a", "c", "d"]))
    );
    assert_eq!(h.hub.state.read().focus.nodes.len(), 3);
    let f = run(json!({ "analysis": "spanning_forest" }));
    assert_eq!((&f["total_weight"], &f["trees"]), (&json!(7), &json!(1)));
    let f = run(json!({ "analysis": "spanning_forest", "objective": "maximum" }));
    assert_eq!(f["total_weight"], 9);

    let k = h.call("run_centrality", json!({ "metric": "katz" }));
    assert_eq!(k["converged"], true);
    assert!(k["alpha"].as_f64().unwrap() > 0.0);
    // Sin ciclos, el autovector dominante no existe y hay que avisar.
    let v = h.call("run_centrality", json!({ "metric": "eigenvector" }));
    assert_eq!(v["warning"].is_string(), v["converged"] == json!(false));

    h.call(
        "add_edges",
        json!({ "edges": [{ "source": "d", "target": "a" }] }),
    );
    // Con ciclos, una atenuación demasiado alta diverge.
    let e = h.fails("run_centrality", json!({ "metric": "katz", "alpha": 1.0 }));
    assert!(e.contains("below 0.41"), "{e}");
    for a in ["topological_order", "critical_path"] {
        let b = run(json!({ "analysis": a }));
        assert_eq!(
            (&b["acyclic"], &b["blocking_cycles"]),
            (&json!(false), &json!(1))
        );
        assert!(b["cycles"][0]["nodes"].as_array().unwrap().len() >= 3);
    }
}

#[test]
fn generators_validate_their_parameters() {
    let h = writable();
    assert!(h
        .fails(
            "generate_graph",
            json!({ "kind": "star", "target": "current" })
        )
        .contains("No graph is open"));
    for k in graphaxis_core::generate::Kind::ALL {
        let s = h.call(
            "generate_graph",
            json!({ "kind": k.key(), "target": "new_project" }),
        );
        assert!(s["nodes"].as_u64().unwrap() > 0, "{k:?}");
        let n = s["nodes"].as_u64().unwrap();
        let r = h.call(
            "generate_graph",
            json!({ "kind": k.key(), "target": "current", "seed": 9 }),
        );
        assert_eq!(r["nodes"], 2 * n, "{k:?}");
        h.call("undo", json!({}));
        assert_eq!(h.call("get_graph_summary", json!({}))["nodes"], n);
        h.hub.state.write().dirty = false;
    }
    let bad = |args: Value| h.fails("generate_graph", args);
    assert!(
        bad(json!({ "kind": "star", "target": "current", "parameters": { "rows": 3 } }))
            .contains("not a parameter of star")
    );
    assert!(bad(
        json!({ "kind": "complete", "target": "new_project", "parameters": { "nodes": 1e6 } })
    )
    .contains("must be between"));
    assert!(
        bad(json!({ "kind": "star", "target": "current", "directed": true }))
            .contains("only applies")
    );
}

/// Con 0 o 1 nodos toda herramienta responde o explica por qué no puede.
#[test]
fn every_tool_survives_tiny_graphs() {
    for size in 0..2 {
        for directed in [true, false] {
            let h = writable();
            h.call(
                "create_project",
                json!({ "name": "mini", "directed": directed }),
            );
            if size == 1 {
                h.call("add_nodes", json!({ "nodes": [{ "id": "a" }] }));
            }
            let id = json!("a");
            let mut calls = vec![
                ("get_graph_summary", json!({})),
                ("search_nodes", json!({ "text": "a" })),
                ("get_node_details", json!({ "node_id": id })),
                ("get_ego_network", json!({ "node_id": id })),
                ("detect_communities", json!({})),
                ("detect_communities", json!({ "method": "louvain" })),
                (
                    "find_shortest_path",
                    json!({ "source": id, "target": id, "k": 3 }),
                ),
                ("compute_max_flow", json!({ "source": id, "sink": id })),
                ("find_critical_points", json!({ "highlight": true })),
                ("detect_cycles", json!({ "highlight": true })),
                ("detect_anomalies", json!({})),
                ("simulate_node_removal", json!({ "node_ids": [id] })),
                ("simulate_node_removal", json!({})),
                ("run_resilience_curve", json!({})),
                ("focus_subgraph", json!({ "node_ids": [id] })),
                ("isolate_subgraph", json!({ "ego_of": id })),
                ("isolate_subgraph", json!({})),
                (
                    "style_and_filter",
                    json!({ "color_by": "degree", "size_by": "degree", "degree_range": [0, 5] }),
                ),
                ("reset_view", json!({ "clear_filters": true })),
                (
                    "generate_graph",
                    json!({ "kind": "path", "target": "current", "parameters": { "nodes": 1 } }),
                ),
                ("undo", json!({})),
            ];
            for m in [
                "pagerank",
                "hits",
                "betweenness",
                "harmonic",
                "degree",
                "kcore",
                "eigenvector",
                "katz",
            ] {
                calls.push(("run_centrality", json!({ "metric": m, "apply_size": true })));
            }
            for a in ["topological_order", "critical_path", "spanning_forest"] {
                calls.push(("run_structure_analysis", json!({ "analysis": a })));
            }
            for l in graphaxis_core::view::LayoutKind::ALL {
                calls.push(("style_and_filter", json!({ "layout": l.key() })));
            }
            for (tool, args) in calls {
                let v = h.rpc("tools/call", json!({ "name": tool, "arguments": args }));
                let text = v["result"]["content"][0]["text"].as_str();
                let text = text.unwrap_or_else(|| panic!("{tool}({size}): {v}"));
                assert!(!text.is_empty(), "{tool}");
                assert!(!text.contains("NaN"), "{tool}: {text}");
                if v["result"]["isError"] == json!(true) {
                    println!("{size} {directed} {tool}: {text}");
                }
            }
            assert_eq!(h.call("get_graph_summary", json!({}))["nodes"], size);
        }
    }
}
