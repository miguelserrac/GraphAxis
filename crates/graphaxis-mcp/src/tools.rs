//! Catálogo de herramientas MCP. Ninguna devuelve el grafo completo.

use crate::{
    jobs::{self, Job, JobInput, JobOutput},
    server::Hub,
    state::{Focus, SharedGraphState, VisualCommand},
};
use graphaxis_algo::{
    anomaly::{percentile, BrokerParams, CycleParams, CycleRank, PassThroughParams},
    centrality::{top_k, DEFAULT_PIVOTS},
    community::Method,
    connectivity::weak_components,
    paths::{ego_network, Direction},
    resilience::{CurveParams, Impact, Strategy},
    Task,
};
use graphaxis_core::{
    datetime,
    demos::Demo,
    io::{self, Imported, Mapping},
    project::Source,
    view::{metric, AttrFilter, FilterState, Finding, FindingKind, LayoutKind, Palette},
    ColumnData, ColumnType, Graph, ParallelPolicy,
};
use graphaxis_layout::TimeMode;
use serde_json::{json, Map, Value};
use std::{path::PathBuf, sync::Arc};

mod study;
mod write;

type ToolResult = Result<Value, String>;

/// Definición pública de una herramienta.
pub struct ToolDef {
    pub name: &'static str,
    pub description: &'static str,
    pub schema: Value,
    /// Solo consulta: no cambia datos ni pantalla.
    pub read_only: bool,
    /// Cambia datos o escribe archivos: necesita permiso del usuario.
    pub writes: bool,
    /// Puede sustituir o borrar algo existente.
    pub destructive: bool,
}

const MAX_ROWS: usize = 100;
/// Elementos que admite como máximo un lote de cambios.
const MAX_BATCH: usize = 5000;

fn object(required: &[&str], props: Value) -> Value {
    json!({ "type": "object", "properties": props, "required": required, "additionalProperties": false })
}

fn int(desc: &str, min: i64, max: i64, default: i64) -> Value {
    json!({ "type": "integer", "minimum": min, "maximum": max, "default": default, "description": desc })
}

fn num(desc: &str, min: f64, max: f64, default: f64) -> Value {
    json!({ "type": "number", "minimum": min, "maximum": max, "default": default, "description": desc })
}

fn text(desc: &str) -> Value {
    json!({ "type": "string", "description": desc })
}

fn flag(desc: &str, default: bool) -> Value {
    json!({ "type": "boolean", "default": default, "description": desc })
}

fn choice(desc: &str, values: &[&str], default: &str) -> Value {
    json!({ "type": "string", "enum": values, "default": default, "description": desc })
}

fn ids(desc: &str) -> Value {
    json!({ "type": "array", "items": { "type": "string" }, "maxItems": MAX_BATCH, "description": desc })
}

fn edge_ids(desc: &str) -> Value {
    json!({ "type": "array", "items": { "type": "integer", "minimum": 0 }, "maxItems": MAX_BATCH, "description": desc })
}

fn pair(desc: &str) -> Value {
    json!({ "type": "array", "items": { "type": "number" }, "minItems": 2, "maxItems": 2, "description": desc })
}

fn column_types() -> Vec<&'static str> {
    ColumnType::ALL.iter().map(|t| t.key()).collect()
}

/// Añade a `props` las opciones comunes para leer un archivo de datos.
fn with_file_roles(mut props: Value) -> Value {
    let roles = json!({
        "nodes_path": text("Optional absolute path of a node table."),
        "query": text("SQLite only: table name or read-only SELECT."),
        "source": text("Source column."),
        "target": text("Target column."),
        "weight": text("Weight column."),
        "timestamp": text("Edge timestamp column."),
        "node_id": text("Node table: identifier column."),
        "label": text("Node table: label column."),
        "category": text("Node table: category column."),
        "parallel_edges": choice("How to handle parallel edges.", &["keep", "sum", "mean", "max"], "keep")
    });
    if let (Some(p), Value::Object(r)) = (props.as_object_mut(), roles) {
        p.extend(r);
    }
    props
}

/// Todas las herramientas del servidor.
pub fn catalog() -> Vec<ToolDef> {
    let mut all = analysis_catalog();
    all.extend(study::catalog());
    all.extend(write::catalog());
    all
}

fn analysis_catalog() -> Vec<ToolDef> {
    let demos: Vec<&str> = Demo::ALL.iter().map(|d| d.key()).collect();
    let layouts: Vec<&str> = LayoutKind::ALL.iter().map(|d| d.key()).collect();
    let palettes: Vec<&str> = Palette::ALL.iter().map(|d| d.key()).collect();
    let strategies: Vec<&str> = Strategy::ALL.iter().map(|d| d.key()).collect();
    let highlight = || {
        flag(
            "Highlight the result on the canvas and move the camera to it.",
            true,
        )
    };
    let def = |name, description, read_only, schema| ToolDef {
        name,
        description,
        schema,
        read_only,
        writes: false,
        // Solo estas dos sustituyen el proyecto abierto.
        destructive: matches!(name, "load_demo_graph" | "import_graph"),
    };
    vec![
        def(
            "get_graph_summary",
            "Size, density, direction, components, available columns, computed metrics and current visual state of the open graph. Call this first.",
            true,
            object(&[], json!({})),
        ),
        def(
            "load_demo_graph",
            "Replace the open graph with a built-in deterministic dataset.",
            false,
            object(&["demo"], json!({
                "demo": { "type": "string", "enum": demos, "description": "Dataset to load." },
                "discard_changes": write::discard_flag()
            })),
        ),
        def(
            "import_graph",
            "Import a local CSV, TSV, Parquet, JSON, NDJSON, SQLite, GraphML or GEXF file, replacing the open graph. Unspecified column roles are guessed from column names.",
            false,
            object(&["path"], with_file_roles(json!({
                "path": text("Absolute path of the edge table or graph file."),
                "directed": flag("Treat edges as directed.", true),
                "discard_changes": write::discard_flag()
            }))),
        ),
        def(
            "search_nodes",
            "Paginated node search by text, attribute value, community or numeric range of any column or metric.",
            true,
            object(&[], json!({
                "text": text("Case-insensitive substring of id or label."),
                "column": text("Column to filter with equals, min or max."),
                "equals": text("Exact value of `column`."),
                "min": { "type": "number", "description": "Minimum of `column`." },
                "max": { "type": "number", "description": "Maximum of `column`." },
                "community": { "type": "integer", "description": "Community id." },
                "sort_by": text("Numeric column to sort by, descending by default."),
                "ascending": flag("Sort ascending.", false),
                "offset": int("Rows to skip.", 0, 1_000_000_000, 0),
                "limit": int("Rows to return.", 1, MAX_ROWS as i64, 20)
            })),
        ),
        def(
            "get_node_details",
            "All attributes and metrics of one node plus a bounded list of incoming and outgoing neighbours.",
            true,
            object(&["node_id"], json!({
                "node_id": text("Node id or exact label."),
                "neighbor_limit": int("Neighbours per direction, heaviest first.", 0, 50, 15)
            })),
        ),
        def(
            "get_ego_network",
            "Local subgraph around a node.",
            true,
            object(&["node_id"], json!({
                "node_id": text("Node id or exact label."),
                "depth": int("Radius in hops.", 1, 2, 1),
                "direction": choice("Edges to follow.", &["both", "upstream", "downstream"], "both"),
                "max_nodes": int("Maximum nodes returned.", 1, 200, 50)
            })),
        ),
        def(
            "run_centrality",
            "Compute a centrality metric, store it as a node column and return the top nodes and its distribution. Betweenness and harmonic are exact up to 5000 nodes and sampled above. Eigenvector and Katz report whether they converged.",
            false,
            object(&["metric"], json!({
                "metric": { "type": "string", "enum": ["pagerank", "hits", "betweenness", "harmonic", "closeness", "degree", "kcore", "eigenvector", "katz"], "description": "Metric to compute; closeness is an alias of harmonic." },
                "top_k": int("Nodes to return.", 1, MAX_ROWS as i64, 10),
                "damping": num("PageRank damping factor.", 0.0, 0.999, 0.85),
                "pivots": int("Sampling pivots for large graphs.", 1, 100_000, DEFAULT_PIVOTS as i64),
                "alpha": { "type": "number", "minimum": 1e-9, "maximum": 1.0, "description": "Katz attenuation. By default, a value that converges is chosen." },
                "apply_size": flag("Map node size to the metric.", false)
            })),
        ),
        def(
            "detect_communities",
            "Run Louvain or Leiden, store the community column and return modularity and the community table.",
            false,
            object(&[], json!({
                "method": choice("Algorithm.", &["leiden", "louvain"], "leiden"),
                "resolution": num("Resolution gamma; higher gives more communities.", 0.01, 100.0, 1.0),
                "limit": int("Communities to return, largest first.", 1, MAX_ROWS as i64, 20),
                "apply_color": flag("Colour nodes by community.", true)
            })),
        ),
        def(
            "find_shortest_path",
            "Shortest path, or the k shortest simple paths, between two nodes.",
            false,
            object(&["source", "target"], json!({
                "source": text("Origin node."),
                "target": text("Destination node."),
                "weighted": flag("Use edge weights as costs (Dijkstra) instead of hops (BFS).", false),
                "k": int("Number of alternative paths.", 1, 20, 1),
                "highlight": highlight()
            })),
        ),
        def(
            "compute_max_flow",
            "Maximum flow (Dinic) using edge weights as capacities, with the minimum-cut edges that limit it.",
            false,
            object(&["source", "sink"], json!({
                "source": text("Source node."),
                "sink": text("Sink node."),
                "limit": int("Minimum-cut edges to return.", 1, MAX_ROWS as i64, 50),
                "highlight": highlight()
            })),
        ),
        def(
            "find_critical_points",
            "Cut vertices and bridge edges whose removal disconnects the graph, ordered by damage.",
            false,
            object(&[], json!({
                "limit": int("Items of each kind to return.", 1, MAX_ROWS as i64, 20),
                "highlight": flag("Highlight the returned items on the canvas.", false)
            })),
        ),
        def(
            "detect_cycles",
            "Suspicious directed cycles such as circular invoicing or circular dependencies.",
            false,
            object(&[], json!({
                "max_len": int("Maximum cycle length.", 2, 12, 6),
                "min_weight": num("Ignore edges below this weight.", 0.0, 1e300, 0.0),
                "rank_by": choice("Ordering.", &["total_flow", "bottleneck"], "total_flow"),
                "limit": int("Cycles to return.", 1, MAX_ROWS as i64, 20),
                "highlight": flag("Highlight the returned cycles on the canvas.", false)
            })),
        ),
        def(
            "detect_anomalies",
            "Pass-through (smurfing) nodes, inter-community brokers and robust per-community outliers.",
            false,
            object(&[], json!({
                "types": { "type": "array", "items": { "type": "string", "enum": ["pass_through", "brokers", "outliers"] }, "maxItems": 3, "description": "Analyses to run; all by default." },
                "percentile": num("Pass-through: minimum in/out-degree percentile.", 0.0, 100.0, 75.0),
                "epsilon": num("Pass-through: maximum relative net retention.", 0.0, 1.0, 0.10),
                "z_threshold": num("Outliers: minimum absolute robust z-score.", 0.5, 100.0, 3.5),
                "limit": int("Findings of each kind to return.", 1, MAX_ROWS as i64, 15)
            })),
        ),
        def(
            "simulate_node_removal",
            "What-if removal of nodes or edges: drops them on screen and returns the exact change in connectivity, blast radius and, if source and sink are given, maximum flow.",
            false,
            object(&[], json!({
                "node_ids": ids("Nodes to drop."),
                "edge_ids": edge_ids("Edge indices to drop."),
                "add": flag("Add to the current removals instead of replacing them.", false),
                "source": text("Optional flow source."),
                "sink": text("Optional flow sink.")
            })),
        ),
        def(
            "run_resilience_curve",
            "Percolation curves of targeted attacks versus random failure, with Schneider's robustness index R.",
            false,
            object(&[], json!({
                "strategies": { "type": "array", "items": { "type": "string", "enum": strategies }, "minItems": 1, "maxItems": 5, "description": "Strategies to compare; all by default." },
                "max_fraction": num("Largest removed fraction in the curve.", 0.01, 1.0, 0.30),
                "random_runs": int("Repetitions averaged for random failure.", 1, 200, 10)
            })),
        ),
        def(
            "focus_subgraph",
            "Highlight nodes and edges, dim everything else and fly the camera to them.",
            false,
            object(&[], json!({
                "node_ids": ids("Nodes to highlight."),
                "edge_ids": edge_ids("Edge indices to highlight.")
            })),
        ),
        def(
            "isolate_subgraph",
            "Show only a subgraph: explicit nodes, one community or an ego-network. Without arguments, shows everything again.",
            false,
            object(&[], json!({
                "node_ids": ids("Nodes to keep visible."),
                "community": { "type": "integer", "description": "Community to keep visible." },
                "ego_of": text("Centre of the ego-network to keep visible."),
                "depth": int("Ego-network radius.", 1, 6, 1)
            })),
        ),
        def(
            "style_and_filter",
            "Change colour or size mapping, palette, layout, active filters or time window. Only the given properties change.",
            false,
            object(&[], json!({
                "color_by": text("Node column for colour; empty string for uniform."),
                "size_by": text("Numeric node column for size; empty string for uniform."),
                "palette": { "type": "string", "enum": palettes, "description": "Sequential palette." },
                "layout": { "type": "string", "enum": layouts, "description": "Layout to apply." },
                "edge_opacity": { "type": "number", "minimum": 0, "maximum": 1, "description": "Edge opacity." },
                "show_arrows": { "type": "boolean", "description": "Draw direction arrows." },
                "show_labels": { "type": "boolean", "description": "Draw automatic labels." },
                "clear_filters": flag("Remove every filter before applying the new ones.", false),
                "degree_range": pair("Visible degree range [min, max]."),
                "weight_range": pair("Visible edge weight range [min, max]."),
                "communities": { "type": "array", "items": { "type": "integer" }, "maxItems": 1000, "description": "Visible communities." },
                "attribute_filters": { "type": "array", "maxItems": 20, "description": "Column filters; replace the existing ones.", "items": object(&["column", "op"], json!({
                    "column": text("Column name."),
                    "op": { "type": "string", "enum": ["range", "one_of", "contains"], "description": "Operator." },
                    "min": { "type": "number" }, "max": { "type": "number" },
                    "values": { "type": "array", "items": { "type": "string" }, "maxItems": 500 },
                    "text": { "type": "string" },
                    "on_edges": { "type": "boolean" }
                })) },
                "time_window": object(&[], json!({
                    "from": text("Start date (ISO 8601); omit for cumulative growth."),
                    "to": text("End date (ISO 8601)."),
                    "clear": flag("Disable the time window.", false)
                }))
            })),
        ),
        def(
            "reset_view",
            "Clear highlights, isolation and simulated removals and frame the whole graph.",
            false,
            object(&[], json!({ "clear_filters": flag("Also remove filters and time window.", false) })),
        ),
    ]
}

/// Acceso tipado a argumentos ya validados.
struct Args<'a>(&'a Map<String, Value>);

impl<'a> Args<'a> {
    fn str(&self, k: &str) -> Option<&'a str> {
        self.0.get(k)?.as_str().filter(|s| !s.is_empty())
    }
    fn bool(&self, k: &str, default: bool) -> bool {
        self.0.get(k).and_then(Value::as_bool).unwrap_or(default)
    }
    fn num(&self, k: &str) -> Option<f64> {
        self.0.get(k)?.as_f64()
    }
    fn int(&self, k: &str, default: usize) -> usize {
        self.num(k).map_or(default, |x| x as usize)
    }
    fn has(&self, k: &str) -> bool {
        self.0.contains_key(k)
    }
    fn strings(&self, k: &str) -> Vec<&'a str> {
        let list = self.0.get(k).and_then(Value::as_array);
        list.into_iter()
            .flatten()
            .filter_map(Value::as_str)
            .collect()
    }
    fn range(&self, k: &str) -> Option<[f64; 2]> {
        let a = self.0.get(k)?.as_array()?;
        Some([a[0].as_f64()?, a[1].as_f64()?])
    }
}

/// Resultado de una herramienta junto con lo que se anota en el registro.
pub struct Outcome {
    pub value: Value,
    pub summary: String,
    pub visual: bool,
}

const NO_GRAPH: &str =
    "No graph is open. Use create_project, load_demo_graph or import_graph first.";

/// Texto del registro y del aviso en el idioma de la interfaz.
fn t<'a>(hub: &Hub, es: &'a str, en: &'a str) -> &'a str {
    hub.state.read().lang.t(es, en)
}

fn graph(s: &SharedGraphState) -> Result<&Graph, String> {
    s.graph.as_ref().ok_or_else(|| NO_GRAPH.to_owned())
}

fn node(g: &Graph, key: &str) -> Result<u32, String> {
    g.resolve(key)
        .ok_or_else(|| format!("Node not found: \"{key}\". Use search_nodes to look it up."))
}

fn nodes(g: &Graph, keys: &[&str]) -> Result<Vec<u32>, String> {
    keys.iter().map(|k| node(g, k)).collect()
}

fn edges_arg(g: &Graph, a: &Args<'_>) -> Result<Vec<u32>, String> {
    let list = a.0.get("edge_ids").and_then(Value::as_array);
    list.into_iter()
        .flatten()
        .map(|v| match v.as_u64() {
            Some(e) if (e as usize) < g.edge_count() => Ok(e as u32),
            _ => Err(format!("Edge not found: {v}")),
        })
        .collect()
}

/// Redondea para no gastar texto en decimales irrelevantes.
fn r(x: f64) -> Value {
    if !x.is_finite() {
        return Value::Null;
    }
    if x == x.trunc() && x.abs() < 1e15 {
        return json!(x as i64);
    }
    let digits = 5 - x.abs().log10().floor() as i32;
    let p = 10f64.powi(digits.clamp(0, 15));
    json!((x * p).round() / p)
}

fn cell(c: &ColumnData, row: u32) -> Value {
    if c.is_null(row) {
        return Value::Null;
    }
    match c {
        ColumnData::Int64(v) => json!(v[row as usize]),
        ColumnData::Float64(v) => r(v[row as usize]),
        ColumnData::Bool(b) => json!(b.get(row)),
        _ => json!(c.text(row)),
    }
}

fn brief(g: &Graph, u: u32) -> Value {
    let (id, label) = (g.id(u), g.label(u));
    if id == label {
        json!({ "id": id })
    } else {
        json!({ "id": id, "label": label })
    }
}

fn edge_json(g: &Graph, e: u32) -> Value {
    let i = e as usize;
    json!({
        "edge_id": e,
        "source": g.id(g.topo.edge_sources[i]),
        "target": g.id(g.topo.edge_targets[i]),
        "weight": r(f64::from(g.topo.edge_weights[i])),
    })
}

fn finding_json(g: &Graph, f: &Finding) -> Value {
    let mut o = json!({ "kind": f.kind.key() });
    for (k, v) in &f.details {
        o[k] = r(*v);
    }
    match f.kind {
        FindingKind::EdgeOutlier | FindingKind::Bridge => o["edge"] = edge_json(g, f.edges[0]),
        FindingKind::Cycle => {
            o["nodes"] = f.nodes.iter().map(|&u| g.id(u)).collect();
            o["edge_ids"] = json!(f.edges);
        }
        _ => o["node"] = brief(g, f.nodes[0]),
    }
    o
}

/// Ejecuta un trabajo sin retener el bloqueo y aplica su resultado.
fn run(hub: &Hub, job: Job) -> Result<JobOutput, String> {
    let input = {
        let s = hub.state.read();
        JobInput::capture(&s).ok_or(NO_GRAPH)?
    };
    let out = jobs::execute(&job, &input, &Task::default()).map_err(|e| e.to_string())?;
    if !jobs::apply(&mut hub.state.write(), &job, &out) {
        return Err("The graph changed while the algorithm was running; try again.".into());
    }
    hub.send(VisualCommand::Refresh);
    Ok(out)
}

fn distribution(c: &ColumnData) -> Value {
    let x: Vec<f64> = (0..c.len() as u32).filter_map(|i| c.num(i)).collect();
    let p = |q| r(percentile(x.iter().copied(), q));
    json!({
        "count": x.len(),
        "min": p(0.0), "median": p(50.0), "p90": p(90.0), "p99": p(99.0), "max": p(100.0),
        "mean": r(x.iter().sum::<f64>() / x.len().max(1) as f64),
    })
}

fn focus(hub: &Hub, nodes: Vec<u32>, edges: Vec<u32>) {
    {
        let mut s = hub.state.write();
        s.checkpoint("Resaltar subgrafo", "Highlight subgraph");
        s.focus = Focus {
            nodes: nodes.clone(),
            edges,
        };
        s.touch();
    }
    hub.send(VisualCommand::Refresh);
    hub.send(VisualCommand::FlyTo(nodes));
}

/// Ejecuta la herramienta `name`. Los argumentos ya cumplen su esquema.
pub fn call(hub: &Hub, name: &str, args: &Map<String, Value>) -> Result<Outcome, String> {
    let a = Args(args);
    let mut visual = true;
    let mut note = String::new();
    if !hub.allow_write && catalog().iter().any(|t| t.name == name && t.writes) {
        return Err(write::DENIED.into());
    }
    if let Some(value) = write::call(hub, name, &a, &mut note) {
        return Ok(Outcome {
            value: value?,
            summary: note,
            visual,
        });
    }
    let value = match name {
        "get_graph_summary" => {
            visual = false;
            summary(&hub.state.read())
        }
        "load_demo_graph" => {
            let demo = a
                .str("demo")
                .and_then(Demo::from_key)
                .ok_or("Unknown demo")?;
            write::check_unsaved(hub, &a)?;
            let g = demo.build();
            note = g.name.clone();
            let source = Source::Demo {
                demo: demo.key().into(),
            };
            write::replace(hub, &a, |s| s.load(g, source, Mapping::default()))
        }
        "import_graph" => import(hub, &a, &mut note),
        "search_nodes" => {
            visual = false;
            search(&hub.state.read(), &a)
        }
        "get_node_details" => {
            visual = false;
            details(&hub.state.read(), &a)
        }
        "get_ego_network" => {
            visual = false;
            ego(&hub.state.read(), &a)
        }
        "run_centrality" => centrality(hub, &a, &mut note),
        "detect_communities" => communities(hub, &a, &mut note),
        "find_shortest_path" => shortest(hub, &a, &mut note),
        "compute_max_flow" => max_flow(hub, &a, &mut note),
        "find_critical_points" => critical(hub, &a, &mut note),
        "detect_cycles" => cycles(hub, &a, &mut note),
        "detect_anomalies" => anomalies(hub, &a, &mut note),
        "simulate_node_removal" => removal(hub, &a, &mut note),
        "run_resilience_curve" => curve(hub, &a, &mut note),
        "focus_subgraph" => {
            let (n, e) = {
                let s = hub.state.read();
                let g = graph(&s)?;
                let mut n = nodes(g, &a.strings("node_ids"))?;
                let e = edges_arg(g, &a)?;
                for &e in &e {
                    n.push(g.topo.edge_sources[e as usize]);
                    n.push(g.topo.edge_targets[e as usize]);
                }
                n.sort_unstable();
                n.dedup();
                // Sin aristas explícitas se resaltan las internas al conjunto.
                let e = if a.has("edge_ids") {
                    e
                } else {
                    induced(&s, g, &n)
                };
                (n, e)
            };
            if n.is_empty() {
                return Err("Provide node_ids or edge_ids.".into());
            }
            note = format!(
                "{} {}, {} {}",
                n.len(),
                t(hub, "nodos", "nodes"),
                e.len(),
                t(hub, "aristas", "edges")
            );
            let v = json!({ "focused_nodes": n.len(), "focused_edges": e.len() });
            focus(hub, n, e);
            Ok(v)
        }
        "run_structure_analysis" => study::structure(hub, &a, &mut note),
        "compare_graphs" => study::compare(hub, &a, &mut note),
        "isolate_subgraph" => isolate(hub, &a, &mut note),
        "style_and_filter" => style(hub, &a, &mut note),
        "reset_view" => {
            {
                let mut s = hub.state.write();
                graph(&s)?;
                s.checkpoint("Restablecer la vista", "Reset view");
                s.reset_view();
                if a.bool("clear_filters", false) {
                    s.filters = FilterState::default();
                    s.apply_filters();
                    if let Some(t) = &mut s.timeline {
                        t.enabled = false;
                        t.playing = false;
                    }
                    s.apply_timeline();
                }
            }
            hub.send(VisualCommand::Refresh);
            hub.send(VisualCommand::FitAll);
            Ok(json!({ "ok": true }))
        }
        _ => return Err(format!("Unknown tool: {name}")),
    }?;
    Ok(Outcome {
        value,
        summary: note,
        visual,
    })
}

fn induced(s: &SharedGraphState, g: &Graph, n: &[u32]) -> Vec<u32> {
    let set = graphaxis_core::BitSet::from_indices(g.node_count(), n.iter().copied());
    graphaxis_algo::paths::induced_edges(&s.masks.view(&g.topo), &set)
}

fn summary(s: &SharedGraphState) -> ToolResult {
    let g = graph(s)?;
    let v = s.masks.view(&g.topo);
    let c = weak_components(&v);
    let columns = |t: &graphaxis_core::Table| -> Vec<Value> {
        t.attributes()
            .take(60)
            .map(|c| json!({ "name": &*c.name, "type": c.data.type_name() }))
            .collect()
    };
    let metrics = |t: &graphaxis_core::Table| -> Vec<Value> {
        t.metrics()
            .map(|c| match s.notes.get(&*c.name) {
                Some(n) if !n.exact => json!({ "name": &*c.name, "approximate_pivots": n.pivots }),
                _ => json!(&*c.name),
            })
            .collect()
    };
    Ok(json!({
        "name": s.name,
        "nodes": g.node_count(), "edges": g.edge_count(),
        "active_nodes": v.nodes.count(), "active_edges": v.edges.count(),
        "directed": g.topo.directed,
        "density": r(g.topo.density()),
        "components": c.count(), "giant_component": c.largest(),
        "seed": s.seed, "data_hash": g.hash(),
        "node_columns": columns(&g.nodes), "edge_columns": columns(&g.edges),
        "node_metrics": metrics(&g.nodes), "edge_metrics": metrics(&g.edges),
        "time_range": s.timeline.as_ref().map(|t| [datetime::format_iso(t.min), datetime::format_iso(t.max)]),
        "communities": s.communities.as_ref().map(|c| json!({ "count": c.info.len(), "modularity": r(c.modularity) })),
        "findings": s.findings.len(),
        "visual": {
            "layout": s.layout.key(), "color_by": s.style.color_by, "size_by": s.style.size_by,
            "palette": s.style.palette.key(), "filters_active": !s.filters.is_empty(),
            "focused_nodes": s.focus.nodes.len(),
            "isolated_nodes": s.isolated.as_ref().map(|i| i.len()),
            "dropped_nodes": s.masks.dropped_nodes.count(), "dropped_edges": s.masks.dropped_edges.count(),
        }
    }))
}

fn import(hub: &Hub, a: &Args<'_>, note: &mut String) -> ToolResult {
    write::check_unsaved(hub, a)?;
    let (g, source, mapping) = read_file(a, true)?;
    note.clone_from(&g.name);
    let roles = mapping
        .as_ref()
        .map(|m| serde_json::to_value(m).unwrap_or_default());
    let mut v = write::replace(hub, a, |s| s.load(g, source, mapping.unwrap_or_default()))?;
    if let Some(m) = roles {
        v["mapping"] = m;
    }
    Ok(v)
}

/// Lee un archivo de datos con las columnas que indiquen los argumentos. Los
/// formatos de grafo no necesitan asignar columnas.
fn read_file(a: &Args<'_>, directed: bool) -> Result<(Graph, Source, Option<Mapping>), String> {
    let path = PathBuf::from(a.str("path").ok_or("Missing path")?);
    let nodes_path = a.str("nodes_path").map(PathBuf::from);
    let name = path
        .file_stem()
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_default();
    let e = |e: graphaxis_core::Error| e.to_string();
    let source = Source::File {
        edges: path.clone(),
        nodes: nodes_path.clone(),
        query: a.str("query").map(str::to_owned),
    };
    let (edges, inner) = match io::open(&path).map_err(e)? {
        Imported::Graph(g) => return Ok((*g, source, None)),
        Imported::Tables { edges, nodes } => (edges, nodes),
        Imported::Database { tables } => {
            let q = match a.str("query") {
                Some(q) => q.to_owned(),
                None if tables.len() == 1 => tables[0].clone(),
                None => {
                    return Err(format!(
                        "Set `query` to a table or SELECT. Tables: {}",
                        tables.join(", ")
                    ))
                }
            };
            (io::sqlite_query(&path, &q).map_err(e)?, None)
        }
    };
    let nodes = match &nodes_path {
        Some(p) => Some(io::read_table(p).map_err(e)?),
        None => inner,
    };
    let mut m = io::guess_mapping(&edges, nodes.as_ref());
    let set = |k: &str, slot: &mut Option<String>| {
        if let Some(v) = a.str(k) {
            *slot = Some(v.to_owned());
        }
    };
    set("weight", &mut m.weight);
    set("timestamp", &mut m.timestamp);
    set("node_id", &mut m.node_id);
    set("label", &mut m.label);
    set("category", &mut m.category);
    if let Some(v) = a.str("source") {
        m.source = v.into();
    }
    if let Some(v) = a.str("target") {
        m.target = v.into();
    }
    m.directed = a.bool("directed", directed);
    m.parallel = match a.str("parallel_edges") {
        Some("sum") => ParallelPolicy::Sum,
        Some("mean") => ParallelPolicy::Mean,
        Some("max") => ParallelPolicy::Max,
        _ => ParallelPolicy::Keep,
    };
    let g = io::build_graph(&name, &edges, nodes.as_ref(), &m).map_err(e)?;
    Ok((g, source, Some(m)))
}

fn column<'a>(g: &'a Graph, name: &str) -> Result<&'a ColumnData, String> {
    g.nodes.data(name).map(|c| &**c).ok_or_else(|| {
        let names: Vec<&str> = g.nodes.columns().iter().map(|c| &*c.name).collect();
        format!(
            "Unknown node column \"{name}\". Available: {}",
            names.join(", ")
        )
    })
}

fn search(s: &SharedGraphState, a: &Args<'_>) -> ToolResult {
    let g = graph(s)?;
    let needle = a.str("text").map(str::to_lowercase);
    let filter = a.str("column").map(|c| column(g, c)).transpose()?;
    if filter.is_none() && (a.has("equals") || a.has("min") || a.has("max")) {
        return Err("`equals`, `min` and `max` need `column`.".into());
    }
    let community = a.num("community");
    let labels = match community {
        Some(_) => Some(column(g, metric::COMMUNITY)?),
        None => None,
    };
    let sort = a.str("sort_by").map(|c| column(g, c)).transpose()?;
    let mut hits: Vec<u32> = (0..g.node_count() as u32)
        .filter(|&u| {
            s.masks.is_node_active(u)
                && needle.as_ref().is_none_or(|n| {
                    g.id(u).to_lowercase().contains(n) || g.label(u).to_lowercase().contains(n)
                })
                && labels.is_none_or(|l| l.num(u) == community)
                && filter.is_none_or(|c| {
                    a.str("equals").is_none_or(|v| c.text(u) == v)
                        && a.num("min")
                            .is_none_or(|m| c.num(u).is_some_and(|x| x >= m))
                        && a.num("max")
                            .is_none_or(|m| c.num(u).is_some_and(|x| x <= m))
                })
        })
        .collect();
    if let Some(c) = sort {
        let asc = a.bool("ascending", false);
        hits.sort_by(|&x, &y| {
            // Los valores ausentes quedan siempre al final.
            let k = |u| {
                c.num(u)
                    .map_or(f64::NEG_INFINITY, |v| if asc { -v } else { v })
            };
            k(y).total_cmp(&k(x)).then(x.cmp(&y))
        });
    }
    let (offset, limit) = (a.int("offset", 0), a.int("limit", 20));
    let extra: Vec<(&str, &ColumnData)> = [a.str("column"), a.str("sort_by")]
        .into_iter()
        .flatten()
        .zip([filter, sort].into_iter().flatten())
        .collect();
    let rows: Vec<Value> = hits
        .iter()
        .skip(offset)
        .take(limit)
        .map(|&u| {
            let mut o = brief(g, u);
            for (k, c) in &extra {
                o[*k] = cell(c, u);
            }
            if let Some(c) = &g.category_col {
                o[c.as_str()] = g.nodes.data(c).map_or(Value::Null, |d| cell(d, u));
            }
            o
        })
        .collect();
    Ok(json!({
        "total": hits.len(), "offset": offset, "returned": rows.len(),
        "has_more": offset + rows.len() < hits.len(), "nodes": rows,
    }))
}

fn details(s: &SharedGraphState, a: &Args<'_>) -> ToolResult {
    let g = graph(s)?;
    let u = node(g, a.str("node_id").unwrap_or_default())?;
    let v = s.masks.view(&g.topo);
    let limit = a.int("neighbor_limit", 15);
    let list = |it: &mut dyn Iterator<Item = (u32, u32)>| {
        let mut x: Vec<(u32, u32)> = it.collect();
        x.sort_by(|p, q| v.weight(q.1).total_cmp(&v.weight(p.1)).then(p.cmp(q)));
        let rows: Vec<Value> = x
            .iter()
            .take(limit)
            .map(|&(w, e)| {
                let mut o = brief(g, w);
                o["edge_id"] = json!(e);
                o["weight"] = r(v.weight(e));
                o
            })
            .collect();
        json!({ "total": x.len(), "items": rows })
    };
    let columns = |metric: bool| -> Map<String, Value> {
        let it = g.nodes.columns().iter();
        it.filter(|c| (c.kind == graphaxis_core::ColumnKind::Metric) == metric)
            .take(80)
            .map(|c| (c.name.to_string(), cell(&c.data, u)))
            .collect()
    };
    let mut o = json!({
        "id": g.id(u), "label": g.label(u),
        "active": s.masks.is_node_active(u), "dropped": s.masks.dropped_nodes.get(u),
        "attributes": columns(false), "metrics": columns(true),
    });
    if g.topo.directed {
        o["incoming"] = list(&mut v.pred(u));
        o["outgoing"] = list(&mut v.succ(u));
    } else {
        o["neighbors"] = list(&mut v.neighbors(u));
    }
    Ok(o)
}

fn direction(k: Option<&str>) -> Direction {
    match k {
        Some("upstream") => Direction::Upstream,
        Some("downstream") => Direction::Downstream,
        _ => Direction::Both,
    }
}

fn ego(s: &SharedGraphState, a: &Args<'_>) -> ToolResult {
    let g = graph(s)?;
    let u = node(g, a.str("node_id").unwrap_or_default())?;
    let v = s.masks.view(&g.topo);
    let e = ego_network(
        &v,
        u,
        a.int("depth", 1) as u32,
        direction(a.str("direction")),
        a.int("max_nodes", 50),
    );
    let nodes: Vec<Value> = e
        .nodes
        .iter()
        .zip(&e.depth)
        .map(|(&u, d)| {
            let mut o = brief(g, u);
            o["depth"] = json!(d);
            o
        })
        .collect();
    let edges: Vec<Value> = e.edges.iter().take(300).map(|&e| edge_json(g, e)).collect();
    Ok(json!({
        "center": g.id(u), "node_count": nodes.len(), "edge_count": e.edges.len(),
        "truncated": e.truncated || edges.len() < e.edges.len(),
        "nodes": nodes, "edges": edges,
    }))
}

fn top(g: &Graph, name: &str, k: usize) -> Vec<Value> {
    let Some(c) = g.nodes.data(name) else {
        return Vec::new();
    };
    let x: Vec<f64> = (0..c.len() as u32)
        .map(|i| c.num(i).unwrap_or(f64::NAN))
        .collect();
    top_k(&x, k)
        .into_iter()
        .map(|(u, x)| {
            let mut o = brief(g, u);
            o["value"] = r(x);
            o
        })
        .collect()
}

fn centrality(hub: &Hub, a: &Args<'_>, note: &mut String) -> ToolResult {
    let name = a.str("metric").unwrap_or_default();
    *note = name.to_owned();
    let pivots = a.int("pivots", DEFAULT_PIVOTS);
    let (job, columns): (Job, &[&str]) = match name {
        "pagerank" => (
            Job::PageRank {
                damping: a.num("damping").unwrap_or(0.85),
                tolerance: 1e-10,
            },
            &[metric::PAGERANK],
        ),
        "hits" => (Job::Hits, &[metric::AUTHORITY, metric::HUB]),
        "betweenness" => (Job::Betweenness { pivots }, &[metric::BETWEENNESS]),
        "harmonic" | "closeness" => (Job::Harmonic { pivots }, &[metric::HARMONIC]),
        "kcore" => (Job::KCore, &[metric::KCORE]),
        "eigenvector" => (Job::Eigenvector, &[metric::EIGENVECTOR]),
        "katz" => (
            Job::Katz {
                alpha: a.num("alpha"),
            },
            &[metric::KATZ],
        ),
        _ => (Job::Degree, &[metric::DEGREE]),
    };
    let out = run(hub, job)?;
    let mut s = hub.state.write();
    if a.bool("apply_size", false) {
        s.checkpoint("Tamaño por métrica", "Size by metric");
        s.style.size_by = Some(columns[0].to_owned());
        s.touch();
        hub.send(VisualCommand::Refresh);
    }
    let g = graph(&s)?;
    let k = a.int("top_k", 10);
    let mut o = json!({ "metric": name, "elapsed_ms": r(out.millis) });
    if let Some((_, n)) = out.notes.first() {
        o["exact"] = json!(n.exact);
        o["pivots"] = json!(n.pivots);
        if matches!(name, "eigenvector" | "katz") {
            o["converged"] = json!(n.converged);
        }
        if !n.converged {
            o["warning"] = json!("The method did not converge; the values are approximate.");
        }
    }
    if let Some(x) = out.alpha {
        o["alpha"] = json!(x);
    }
    for c in columns {
        let dist = g.nodes.data(c).map(|d| distribution(d));
        o[*c] = json!({ "top": top(g, c, k), "distribution": dist });
    }
    Ok(o)
}

fn communities(hub: &Hub, a: &Args<'_>, note: &mut String) -> ToolResult {
    let method = match a.str("method") {
        Some("louvain") => Method::Louvain,
        _ => Method::Leiden,
    };
    let resolution = a.num("resolution").unwrap_or(1.0);
    let out = run(hub, Job::Communities { method, resolution })?;
    let mut s = hub.state.write();
    if a.bool("apply_color", true) {
        s.checkpoint("Color por comunidad", "Color by community");
        s.style.color_by = Some(metric::COMMUNITY.into());
        s.touch();
        hub.send(VisualCommand::Refresh);
    }
    let g = graph(&s)?;
    let c = out.communities.ok_or("No result")?;
    *note = format!(
        "{} {}, Q = {:.3}",
        c.info.len(),
        s.lang.t("comunidades", "communities"),
        c.modularity
    );
    let rows: Vec<Value> = c
        .info
        .iter()
        .take(a.int("limit", 20))
        .map(|i| {
            json!({
                "id": i.id, "size": i.size, "internal_edges": i.internal_edges,
                "density": r(i.density), "representative": brief(g, i.representative),
            })
        })
        .collect();
    Ok(json!({
        "method": if method == Method::Leiden { "leiden" } else { "louvain" },
        "resolution": resolution, "modularity": r(c.modularity), "count": c.info.len(),
        "communities": rows, "elapsed_ms": r(out.millis),
    }))
}

fn shortest(hub: &Hub, a: &Args<'_>, note: &mut String) -> ToolResult {
    let (source, target) = {
        let s = hub.state.read();
        let g = graph(&s)?;
        (
            node(g, a.str("source").unwrap_or_default())?,
            node(g, a.str("target").unwrap_or_default())?,
        )
    };
    let job = Job::Path {
        source,
        target,
        weighted: a.bool("weighted", false),
        k: a.int("k", 1),
    };
    let paths = run(hub, job)?.paths.unwrap_or_default();
    let s = hub.state.read();
    let g = graph(&s)?;
    *note = format!("{} → {}", g.label(source), g.label(target));
    let rows: Vec<Value> = paths
        .iter()
        .map(|p| {
            let shown = p.nodes.len().min(200);
            json!({
                "cost": r(p.cost), "hops": p.edges.len(),
                "nodes": p.nodes[..shown].iter().map(|&u| g.id(u)).collect::<Vec<_>>(),
                "edge_ids": &p.edges[..p.edges.len().min(200)],
            })
        })
        .collect();
    drop(s);
    if a.bool("highlight", true) && !paths.is_empty() {
        let mut n: Vec<u32> = paths.iter().flat_map(|p| p.nodes.clone()).collect();
        let mut e: Vec<u32> = paths.iter().flat_map(|p| p.edges.clone()).collect();
        for v in [&mut n, &mut e] {
            v.sort_unstable();
            v.dedup();
        }
        focus(hub, n, e);
    }
    Ok(json!({ "reachable": !rows.is_empty(), "paths": rows }))
}

fn max_flow(hub: &Hub, a: &Args<'_>, note: &mut String) -> ToolResult {
    let (source, sink) = {
        let mut s = hub.state.write();
        let g = graph(&s)?;
        let x = node(g, a.str("source").unwrap_or_default())?;
        let y = node(g, a.str("sink").unwrap_or_default())?;
        s.terminals = (Some(x), Some(y));
        (x, y)
    };
    let out = run(hub, Job::MaxFlow { source, sink })?;
    let f = out.flow.ok_or("No result")?;
    *note = format!("{:.2}", f.value);
    let (cut, used) = {
        let s = hub.state.read();
        let g = graph(&s)?;
        let cut: Vec<Value> = f
            .min_cut
            .iter()
            .take(a.int("limit", 50))
            .map(|&e| edge_json(g, e))
            .collect();
        let used: Vec<u32> = (0..g.edge_count() as u32)
            .filter(|&e| f.edge_flow[e as usize] != 0.0)
            .collect();
        (cut, used)
    };
    let edges_used = used.len();
    if a.bool("highlight", true) && !used.is_empty() {
        let mut n: Vec<u32> = {
            let s = hub.state.read();
            let g = graph(&s)?;
            used.iter()
                .flat_map(|&e| {
                    [
                        g.topo.edge_sources[e as usize],
                        g.topo.edge_targets[e as usize],
                    ]
                })
                .collect()
        };
        n.sort_unstable();
        n.dedup();
        focus(hub, n, used);
    }
    Ok(json!({
        "max_flow": r(f.value), "min_cut_edges": cut, "min_cut_count": f.min_cut.len(),
        "edges_with_flow": edges_used, "elapsed_ms": r(out.millis),
    }))
}

fn findings_of(out: &JobOutput) -> &[Finding] {
    out.findings.as_ref().map_or(&[], |f| &f.1)
}

fn highlight(hub: &Hub, list: &[&Finding]) {
    let mut n: Vec<u32> = list.iter().flat_map(|f| f.nodes.clone()).collect();
    let mut e: Vec<u32> = list.iter().flat_map(|f| f.edges.clone()).collect();
    for v in [&mut n, &mut e] {
        v.sort_unstable();
        v.dedup();
    }
    if !n.is_empty() {
        focus(hub, n, e);
    }
}

fn critical(hub: &Hub, a: &Args<'_>, note: &mut String) -> ToolResult {
    let out = run(hub, Job::Critical)?;
    let limit = a.int("limit", 20);
    let pick = |k| -> Vec<&Finding> {
        let f = findings_of(&out).iter();
        f.filter(|f| f.kind == k).take(limit).collect()
    };
    let (p, b) = (pick(FindingKind::Articulation), pick(FindingKind::Bridge));
    let v = {
        let s = hub.state.read();
        let g = graph(&s)?;
        let count = |c: Option<&Arc<ColumnData>>| match c.map(|c| &**c) {
            Some(ColumnData::Bool(b)) => b.count(),
            _ => 0,
        };
        let (np, nb) = (
            count(g.nodes.data(metric::ARTICULATION)),
            count(g.edges.data(metric::BRIDGE)),
        );
        *note = format!(
            "{np} {}, {nb} {}",
            s.lang.t("puntos", "points"),
            s.lang.t("puentes", "bridges")
        );
        json!({
            "articulation_count": np, "bridge_count": nb,
            "articulation_points": p.iter().map(|f| finding_json(g, f)).collect::<Vec<_>>(),
            "bridges": b.iter().map(|f| finding_json(g, f)).collect::<Vec<_>>(),
        })
    };
    if a.bool("highlight", false) {
        highlight(hub, &[p, b].concat());
    }
    Ok(v)
}

fn cycles(hub: &Hub, a: &Args<'_>, note: &mut String) -> ToolResult {
    let limit = a.int("limit", 20);
    let p = CycleParams {
        max_len: a.int("max_len", 6),
        min_weight: a.num("min_weight").unwrap_or(0.0),
        rank: if a.str("rank_by") == Some("bottleneck") {
            CycleRank::Bottleneck
        } else {
            CycleRank::TotalFlow
        },
        limit: limit.max(CycleParams::default().limit),
    };
    let out = run(hub, Job::Cycles(p))?;
    *note = format!("{} {}", out.total, t(hub, "ciclos", "cycles"));
    let list: Vec<&Finding> = findings_of(&out).iter().take(limit).collect();
    let rows: Vec<Value> = {
        let s = hub.state.read();
        let g = graph(&s)?;
        list.iter().map(|f| finding_json(g, f)).collect()
    };
    if a.bool("highlight", false) {
        highlight(hub, &list);
    }
    Ok(json!({ "found": out.total, "search_truncated": out.truncated, "cycles": rows }))
}

fn anomalies(hub: &Hub, a: &Args<'_>, note: &mut String) -> ToolResult {
    let mut types = a.strings("types");
    if types.is_empty() {
        types = vec!["pass_through", "brokers", "outliers"];
    }
    let limit = a.int("limit", 15);
    let mut o = json!({});
    let mut total = 0;
    for t in types {
        let job = match t {
            "pass_through" => Job::PassThrough(PassThroughParams {
                percentile: a.num("percentile").unwrap_or(75.0),
                epsilon: a.num("epsilon").unwrap_or(0.10),
            }),
            "brokers" => Job::Brokers(BrokerParams::default()),
            _ => Job::Outliers {
                threshold: a.num("z_threshold").unwrap_or(3.5),
            },
        };
        o[t] = match run(hub, job) {
            Ok(out) => {
                total += out.total;
                let s = hub.state.read();
                let g = graph(&s)?;
                let mut shown = std::collections::HashMap::new();
                let rows: Vec<Value> = findings_of(&out)
                    .iter()
                    .filter(|f| {
                        let n = shown.entry(f.kind.key()).or_insert(0);
                        *n += 1;
                        *n <= limit
                    })
                    .map(|f| finding_json(g, f))
                    .collect();
                json!({ "found": out.total, "items": rows })
            }
            // Un análisis no aplicable no invalida los demás.
            Err(e) => json!({ "error": e }),
        };
    }
    *note = format!("{total} {}", t(hub, "hallazgos", "findings"));
    Ok(o)
}

pub fn impact_json(g: &Graph, i: &Impact) -> Value {
    json!({
        "dropped_nodes": i.dropped_nodes, "dropped_edges": i.dropped_edges,
        "giant_component": { "before": i.lcc_before, "after": i.lcc_after,
            "before_pct": r(i.lcc_pct_before), "after_pct": r(i.lcc_pct_after),
            "delta_pct": r(i.lcc_pct_after - i.lcc_pct_before) },
        "components": { "before": i.components_before, "after": i.components_after, "new": i.new_components },
        "blast_radius": i.blast_radius.len(),
        "blast_radius_sample": i.blast_radius.iter().take(25).map(|&u| g.id(u)).collect::<Vec<_>>(),
        "max_flow": i.flow_before.zip(i.flow_after).map(|(b, a)| json!({ "before": r(b), "after": r(a), "delta": r(a - b) })),
    })
}

fn removal(hub: &Hub, a: &Args<'_>, note: &mut String) -> ToolResult {
    let affected = {
        let mut s = hub.state.write();
        let g = graph(&s)?;
        let mut n = nodes(g, &a.strings("node_ids"))?;
        let mut e = edges_arg(g, a)?;
        if n.is_empty() && e.is_empty() {
            return Err("Provide node_ids or edge_ids.".into());
        }
        let terminals = match (a.str("source"), a.str("sink")) {
            (Some(x), Some(y)) => Some((Some(node(g, x)?), Some(node(g, y)?))),
            (None, None) => None,
            _ => return Err("`source` and `sink` must be given together.".into()),
        };
        let mut shown = n.clone();
        for &e in &e {
            shown.push(g.topo.edge_sources[e as usize]);
            shown.push(g.topo.edge_targets[e as usize]);
        }
        s.checkpoint("Simular caída", "Simulate removal");
        if let Some(t) = terminals {
            s.terminals = t;
        }
        if a.bool("add", false) {
            n.extend(s.masks.dropped_nodes.iter());
            e.extend(s.masks.dropped_edges.iter());
        }
        s.set_dropped(&n, &e);
        shown
    };
    let out = run(hub, Job::Impact)?;
    hub.send(VisualCommand::FlyTo(affected));
    let i = out.impact.ok_or("No result")?;
    *note = format!("LCC {:.1} % → {:.1} %", i.lcc_pct_before, i.lcc_pct_after);
    let s = hub.state.read();
    Ok(impact_json(graph(&s)?, &i))
}

fn curve(hub: &Hub, a: &Args<'_>, note: &mut String) -> ToolResult {
    let mut strategies: Vec<Strategy> = a
        .strings("strategies")
        .into_iter()
        .filter_map(Strategy::from_key)
        .collect();
    strategies.dedup();
    if strategies.is_empty() {
        strategies = Strategy::ALL.to_vec();
    }
    let p = CurveParams {
        strategies,
        max_fraction: a.num("max_fraction").unwrap_or(0.30),
        random_runs: a.int("random_runs", 10),
        seed: 0,
    };
    let out = run(hub, Job::Percolation(p))?;
    let curves = out.curves.unwrap_or_default();
    *note = curves
        .iter()
        .map(|c| format!("{} R={:.3}", c.strategy.key(), c.robustness))
        .collect::<Vec<_>>()
        .join(", ");
    // Como máximo unos 16 puntos por curva.
    let rows: Vec<Value> = curves
        .iter()
        .map(|c| {
            let step = c.points.len().div_ceil(16).max(1);
            let pts: Vec<Value> = c
                .points
                .iter()
                .step_by(step)
                .map(|p| json!([r(p.0), r(p.1)]))
                .collect();
            json!({ "strategy": c.strategy.key(), "robustness_r": r(c.robustness), "points": pts })
        })
        .collect();
    Ok(json!({ "point_format": ["removed_fraction", "giant_component_fraction"], "curves": rows }))
}

fn isolate(hub: &Hub, a: &Args<'_>, note: &mut String) -> ToolResult {
    let keep: Option<Vec<u32>> = {
        let s = hub.state.read();
        let g = graph(&s)?;
        if let Some(c) = a.num("community") {
            let col = column(g, metric::COMMUNITY)
                .map_err(|_| "Run detect_communities first.".to_owned())?;
            Some(
                (0..g.node_count() as u32)
                    .filter(|&u| col.num(u) == Some(c))
                    .collect(),
            )
        } else if let Some(k) = a.str("ego_of") {
            // El aislamiento previo no limita la nueva red.
            let mut m = s.masks.clone();
            m.isolated_nodes.fill();
            let u = node(g, k)?;
            let depth = a.int("depth", 1) as u32;
            Some(ego_network(&m.view(&g.topo), u, depth, Direction::Both, usize::MAX).nodes)
        } else {
            let n = nodes(g, &a.strings("node_ids"))?;
            (!n.is_empty()).then_some(n)
        }
    };
    if keep.as_ref().is_some_and(Vec::is_empty) {
        return Err("The requested subgraph is empty.".into());
    }
    let count = keep.as_ref().map(Vec::len);
    {
        let mut s = hub.state.write();
        s.checkpoint("Aislar nodos", "Isolate nodes");
        s.set_isolated(keep.clone().map(Arc::new));
    }
    hub.send(VisualCommand::Refresh);
    match keep {
        Some(n) => {
            *note = format!("{} {}", n.len(), t(hub, "nodos", "nodes"));
            hub.send(VisualCommand::FlyTo(n));
        }
        None => hub.send(VisualCommand::FitAll),
    }
    Ok(json!({ "isolated_nodes": count }))
}

fn style(hub: &Hub, a: &Args<'_>, note: &mut String) -> ToolResult {
    let mut s = hub.state.write();
    let g = graph(&s)?;
    // Se valida todo antes de tocar el estado: o se aplica completo o nada.
    for k in ["color_by", "size_by"] {
        if let Some(c) = a.str(k) {
            let col = column(g, c)?;
            if k == "size_by" && !col.is_numeric() {
                return Err(format!("Column \"{c}\" is not numeric."));
            }
        }
    }
    let mut filters = if a.bool("clear_filters", false) {
        FilterState::default()
    } else {
        s.filters.clone()
    };
    if let Some(x) = a.range("degree_range") {
        filters.degree = Some(x);
    }
    if let Some(x) = a.range("weight_range") {
        filters.weight = Some(x);
    }
    if let Some(c) = a.0.get("communities").and_then(Value::as_array) {
        column(g, metric::COMMUNITY).map_err(|_| "Run detect_communities first.".to_owned())?;
        filters.communities = c.iter().filter_map(Value::as_i64).collect();
    }
    if let Some(list) = a.0.get("attribute_filters").and_then(Value::as_array) {
        filters.attributes.clear();
        for f in list {
            let f: AttrFilter = serde_json::from_value(f.clone())
                .map_err(|e| format!("Invalid attribute filter: {e}"))?;
            let table = if f.on_edges { &g.edges } else { &g.nodes };
            if table.column(&f.column).is_none() {
                return Err(format!("Unknown column \"{}\".", f.column));
            }
            filters.attributes.push(f);
        }
    }
    let time = match a.0.get("time_window").and_then(Value::as_object) {
        None => None,
        Some(t) => {
            let t = Args(t);
            if s.timeline.is_none() {
                return Err("This graph has no edge timestamps.".into());
            }
            let date = |k: &str| match t.str(k) {
                None => Ok(None),
                Some(d) => datetime::parse_timestamp(d)
                    .map(Some)
                    .ok_or_else(|| format!("Invalid date: \"{d}\"")),
            };
            Some((t.bool("clear", false), date("from")?, date("to")?))
        }
    };
    let layout = a.str("layout").and_then(LayoutKind::from_key);

    s.checkpoint("Estilo y filtros", "Style and filters");
    let mut done: Vec<&str> = a.0.keys().map(String::as_str).collect();
    done.sort_unstable();
    *note = done.join(", ");
    for (k, slot) in [("color_by", 0), ("size_by", 1)] {
        if a.has(k) {
            let v = a.str(k).map(str::to_owned);
            if slot == 0 {
                s.style.color_by = v;
            } else {
                s.style.size_by = v;
            }
        }
    }
    if let Some(p) = a.str("palette").and_then(Palette::from_key) {
        s.style.palette = p;
    }
    if let Some(o) = a.num("edge_opacity") {
        s.style.edge_opacity = o as f32;
    }
    s.style.show_arrows = a.bool("show_arrows", s.style.show_arrows);
    s.style.show_labels = a.bool("show_labels", s.style.show_labels);
    s.filters = filters;
    s.apply_filters();
    if let (Some((clear, from, to)), Some(t)) = (time, s.timeline.as_mut()) {
        t.playing = false;
        t.enabled = !clear;
        t.cursor = to.unwrap_or(t.max) as f64;
        t.mode = TimeMode::Cumulative;
        if let Some(f) = from {
            t.mode = TimeMode::Window;
            t.window = (t.cursor - f as f64).max(0.0);
        }
        s.apply_timeline();
    }
    if let Some(l) = layout {
        s.layout = l;
        s.touch();
        hub.send(VisualCommand::ApplyLayout);
    }
    hub.send(VisualCommand::Refresh);
    let v = s.masks.view(&graph(&s)?.topo);
    Ok(json!({
        "applied": done, "active_nodes": v.nodes.count(), "active_edges": v.edges.count(),
    }))
}
