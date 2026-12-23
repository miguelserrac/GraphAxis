//! Análisis de estructura y comparación con otro grafo.

use super::{
    edge_json, flag, focus, graph, int, object, r, read_file, run, t, text, write::cell_json, Args,
    Hub, ToolDef, ToolResult, MAX_ROWS,
};
use crate::{
    jobs::{Job, Structure},
    state::VisualCommand,
};
use graphaxis_algo::anomaly::Cycle;
use graphaxis_core::{
    compare::{Change, Item},
    project::Project,
    view::Lang,
    Graph, On,
};
use serde_json::{json, Value};
use std::{path::Path, sync::Arc};

pub fn catalog() -> Vec<ToolDef> {
    let changes: Vec<&str> = Change::ALL.iter().map(|c| c.key()).collect();
    let def = |name, description, schema| ToolDef {
        name,
        description,
        schema,
        read_only: false,
        writes: false,
        destructive: false,
    };
    vec![
        def(
            "run_structure_analysis",
            "Topological order, critical path (heaviest directed path) or spanning forest of the visible graph. If cycles prevent the first two, returns the cycles instead.",
            object(&["analysis"], json!({
                "analysis": { "type": "string", "enum": ["topological_order", "critical_path", "spanning_forest"], "description": "Analysis to run. The first two need a directed graph; the forest ignores direction." },
                "objective": super::choice("spanning_forest: total weight to look for.", &["minimum", "maximum"], "minimum"),
                "limit": int("Items to return.", 1, 500, 100),
                "highlight": flag("Highlight the result on the canvas and move the camera to it.", true)
            })),
        ),
        def(
            "compare_graphs",
            "Compare the open graph with a project or data file: nodes are matched by id, and the added, removed and modified elements are marked on the canvas. Added means present only in the open graph. Without path, pages through the active comparison.",
            object(&[], super::with_file_roles(json!({
                "path": text("Absolute path of a .graphaxis project or of any importable file."),
                "directed": { "type": "boolean", "description": "Treat the file's edges as directed. Default: as in the open graph." },
                "change": { "type": "string", "enum": changes, "description": "Return only this kind of change." },
                "element": { "type": "string", "enum": ["nodes", "edges"], "description": "Return only this kind of element." },
                "offset": int("Changes to skip.", 0, 1_000_000_000, 0),
                "limit": int("Changes to return.", 1, MAX_ROWS as i64, 30),
                "clear": flag("Close the active comparison.", false)
            }))),
        ),
    ]
}

fn ids(g: &Graph, n: &[u32], limit: usize) -> Vec<String> {
    n.iter().take(limit).map(|&u| g.id(u).to_owned()).collect()
}

fn cycle_json(g: &Graph, c: &Cycle) -> Value {
    json!({
        "nodes": ids(g, &c.nodes, 200), "edge_ids": &c.edges[..c.edges.len().min(200)],
        "length": c.nodes.len(), "total_weight": r(c.total),
    })
}

pub fn structure(hub: &Hub, a: &Args<'_>, note: &mut String) -> ToolResult {
    let kind = a.str("analysis").unwrap_or_default();
    let maximum = a.str("objective") == Some("maximum");
    let job = match kind {
        "critical_path" => Job::CriticalPath,
        "spanning_forest" => Job::Forest { maximum },
        _ => Job::Topological,
    };
    let out = run(hub, job)?;
    let limit = a.int("limit", 100);
    let (mut v, lit) = {
        let s = hub.state.read();
        let g = graph(&s)?;
        let l = s.lang;
        match out.structure.ok_or("No result")? {
            Structure::Sorted(order) => {
                *note = l.t("Orden topológico", "Topological order").to_owned();
                let v = json!({
                    "acyclic": true, "count": order.len(),
                    "order": ids(g, &order, limit), "truncated": order.len() > limit,
                });
                (v, None)
            }
            Structure::Critical(p) => {
                *note = format!("{} {:.2}", l.t("Ruta crítica:", "Critical path:"), p.length);
                let v = json!({
                    "acyclic": true, "length": r(p.length), "node_count": p.nodes.len(),
                    "nodes": ids(g, &p.nodes, limit),
                    "edge_ids": &p.edges[..p.edges.len().min(limit)],
                    "truncated": p.nodes.len() > limit,
                });
                (v, Some((p.nodes, p.edges)))
            }
            Structure::Forest(f) => {
                *note = format!("{} {:.2}", l.t("Árbol:", "Tree:"), f.total);
                let v = json!({
                    "objective": if maximum { "maximum" } else { "minimum" },
                    "total_weight": r(f.total), "trees": f.trees, "edge_count": f.edges.len(),
                    "edges": f.edges.iter().take(limit).map(|&e| edge_json(g, e)).collect::<Vec<_>>(),
                    "truncated": f.edges.len() > limit,
                });
                let ends = |&e: &u32| {
                    let e = e as usize;
                    [g.topo.edge_sources[e], g.topo.edge_targets[e]]
                };
                let mut n: Vec<u32> = f.edges.iter().flat_map(ends).collect();
                n.sort_unstable();
                n.dedup();
                (v, Some((n, f.edges)))
            }
            Structure::Blocked(c) => {
                *note = format!(
                    "{}: {}",
                    l.t("Ciclos que lo impiden", "Blocking cycles"),
                    c.len()
                );
                let shown = limit.min(50);
                let v = json!({
                    "acyclic": false, "blocking_cycles": c.len(),
                    "cycles": c.iter().take(shown).map(|c| cycle_json(g, c)).collect::<Vec<_>>(),
                    "truncated": c.len() > shown,
                });
                (v, c.into_iter().next().map(|c| (c.nodes, c.edges)))
            }
        }
    };
    v["analysis"] = json!(kind);
    v["elapsed_ms"] = r(out.millis);
    if let Some((n, e)) = lit.filter(|x| a.bool("highlight", true) && !x.0.is_empty()) {
        focus(hub, n, e);
    }
    Ok(v)
}

fn item_json(now: &Graph, old: &Graph, i: &Item) -> Value {
    let g = if i.change == Change::Removed {
        old
    } else {
        now
    };
    let mut o = json!({ "change": i.change.key() });
    match i.on {
        On::Nodes => o["node"] = super::brief(g, i.row),
        On::Edges => {
            o["edge"] = edge_json(g, i.row);
            if i.change == Change::Removed {
                // Su índice pertenece al otro archivo.
                if let Some(e) = o["edge"].as_object_mut() {
                    e.remove("edge_id");
                }
            }
        }
    }
    if i.change == Change::Modified {
        let f = i.fields.iter().take(30).map(|f| {
            json!({ "field": &*f.name, "before": cell_json(&f.before), "after": cell_json(&f.after) })
        });
        o["fields"] = f.collect();
    }
    o
}

pub fn compare(hub: &Hub, a: &Args<'_>, note: &mut String) -> ToolResult {
    if a.bool("clear", false) {
        hub.state.write().clear_compare();
        hub.send(VisualCommand::Refresh);
        t(hub, "Comparación cerrada", "Comparison closed").clone_into(note);
        return Ok(json!({ "ok": true }));
    }
    let (directed, revision) = {
        let s = hub.state.read();
        (graph(&s)?.topo.directed, s.load_revision)
    };
    if let Some(p) = a.str("path") {
        let path = Path::new(p);
        let project = path
            .extension()
            .is_some_and(|e| e.eq_ignore_ascii_case("graphaxis"));
        let (name, other) = if project {
            let p = Project::load(path).map_err(|e| e.to_string())?;
            (p.project.name, p.graph)
        } else {
            let g = read_file(a, directed)?.0;
            let name = path.file_name().unwrap_or_default();
            (name.to_string_lossy().into_owned(), g)
        };
        let mut s = hub.state.write();
        if s.load_revision != revision {
            return Err("The project changed in the meantime; try again.".into());
        }
        s.set_compare(name, Arc::new(other));
        drop(s);
        hub.send(VisualCommand::Refresh);
    }
    let s = hub.state.read();
    let g = graph(&s)?;
    let c = s
        .compare
        .as_ref()
        .ok_or("There is no active comparison. Provide path.")?;
    let r = &c.result;
    let counts = |on, same: usize| {
        json!({
            "added": r.count(on, Change::Added), "removed": r.count(on, Change::Removed),
            "modified": r.count(on, Change::Modified), "unchanged": same,
        })
    };
    let own = |mine: bool| -> Vec<Value> {
        let it = r.columns.iter().filter(|c| c.2 == mine).take(60);
        it.map(
            |c| json!({ "element": if c.0 == On::Nodes { "nodes" } else { "edges" }, "name": c.1 }),
        )
        .collect()
    };
    let on = a.str("element").map(|e| On::edges(e == "edges"));
    let kind = a.str("change");
    let (offset, limit) = (a.int("offset", 0), a.int("limit", 30));
    let hits: Vec<&Item> = r
        .items
        .iter()
        .filter(|i| on.is_none_or(|o| o == i.on) && kind.is_none_or(|k| k == i.change.key()))
        .collect();
    let rows: Vec<Value> = hits
        .iter()
        .skip(offset)
        .take(limit)
        .map(|i| item_json(g, &c.other, i))
        .collect();
    *note = match s.lang {
        Lang::Es => format!("{}: {} cambios", c.name, r.items.len()),
        Lang::En => format!("{}: {} changes", c.name, r.items.len()),
    };
    Ok(json!({
        "reference": c.name, "identical": r.is_empty(),
        "nodes": counts(On::Nodes, r.same_nodes), "edges": counts(On::Edges, r.same_edges),
        "columns_only_in_open_graph": own(true), "columns_only_in_reference": own(false),
        "total": hits.len(), "offset": offset, "returned": rows.len(),
        "has_more": offset + rows.len() < hits.len(), "changes": rows,
    }))
}
