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
    project::{read_file, Source},
    view::{metric, AttrFilter, FilterState, Finding, FindingKind, LayoutKind, Palette},
    ColumnData, ColumnType, Graph, ParallelPolicy,
};
use graphaxis_layout::TimeMode;
use serde_json::{json, Map, Value};
use std::{path::PathBuf, sync::Arc};

mod analysis;
mod annotate;
mod catalog;
mod explore;
mod places;
mod relations;
mod study;
mod supply;
mod visual;
mod write;

use analysis::*;
pub use catalog::catalog;
use catalog::*;
use explore::*;
use visual::*;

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

fn finding_json(s: &SharedGraphState, g: &Graph, f: &Finding) -> Value {
    let mut o = json!({
        "finding_id": crate::review::finding_id(g, f), "kind": f.kind.key(),
    });
    // El recién calculado no trae lo que ya se revisó.
    let saved = s.findings.iter().find(|x| crate::review::same(x, f));
    if let Some(x) = saved.filter(|x| x.is_reviewed()) {
        o["status"] = json!(x.status.key());
        o["note"] = json!(x.note);
    }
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
        "compute_max_flow" => supply::max_flow(hub, &a, &mut note),
        "compute_min_cost_flow" => supply::min_cost(hub, &a, &mut note),
        "simulate_regional_failure" => supply::regional(hub, &a, &mut note),
        "find_similar_nodes" => {
            visual = false;
            relations::similar(hub, &a, &mut note)
        }
        "predict_links" => relations::predict(hub, &a, &mut note),
        "evaluate_link_prediction" => {
            visual = false;
            relations::evaluate(hub, &a, &mut note)
        }
        "find_duplicates" => {
            visual = false;
            relations::duplicates(hub, &a, &mut note)
        }
        "resolve_locations" => places::resolve(hub, &a, &mut note),
        "annotate" => annotate::annotate(hub, &a, &mut note),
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

fn direction(k: Option<&str>) -> Direction {
    match k {
        Some("upstream") => Direction::Upstream,
        Some("downstream") => Direction::Downstream,
        _ => Direction::Both,
    }
}
