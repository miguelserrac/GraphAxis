//! Herramientas que cambian datos o escriben archivos. Cada lote se valida
//! entero antes de aplicarse y equivale a un solo paso del historial.

use super::{
    column_types, edges_arg, flag, graph, ids, int, object, r, summary, t, text, Args, Hub,
    ToolDef, ToolResult, MAX_BATCH,
};
use crate::{
    recovery::{self, Info},
    relations,
    state::{now, SharedGraphState, VisualCommand},
};
use graphaxis_core::{
    generate::{Kind, Spec},
    templates::{self, Template},
    view::{Lang, Suggestion},
    ColumnType, Edit, Graph, Msg, On, Value as Cell,
};
use serde_json::{json, Map, Value};
use std::{
    collections::HashMap,
    path::{Path, PathBuf},
    time::Duration,
};

pub const DENIED: &str = "This tool changes data or writes files, and GraphAxis does not allow it yet. Ask the user to turn on \"Let MCP clients modify data\" in the MCP connection dialog of the GraphAxis window.";
const DIRTY: &str = "The open project has unsaved changes. Save it first (save_project), or repeat the call with discard_changes = true to replace it; a recovery copy is kept in that case.";
const CHANGED: &str = "The project changed in the meantime; try again.";
/// Espera máxima a que la ventana dibuje una exportación.
const WINDOW_TIMEOUT: Duration = Duration::from_secs(20);

pub fn discard_flag() -> Value {
    flag(
        "Replace the open project even if it has unsaved changes. A recovery copy is written first.",
        false,
    )
}

fn values(desc: &str) -> Value {
    json!({
        "type": "object", "description": desc, "maxProperties": 200,
        "additionalProperties": { "type": ["string", "number", "boolean", "null"] }
    })
}

fn batch(desc: &str, item: Value) -> Value {
    json!({ "type": "array", "minItems": 1, "maxItems": MAX_BATCH, "description": desc, "items": item })
}

pub fn catalog() -> Vec<ToolDef> {
    let templates: Vec<&str> = std::iter::once("empty")
        .chain(Template::ALL.iter().map(|t| t.key()))
        .collect();
    let kinds: Vec<&str> = Kind::ALL.iter().map(|k| k.key()).collect();
    let create = || {
        flag(
            "Create the columns that do not exist, with a type inferred from the values. Otherwise unknown columns are an error.",
            false,
        )
    };
    let def = |name, description, destructive, schema| ToolDef {
        name,
        description,
        schema,
        read_only: false,
        writes: true,
        destructive,
    };
    vec![
        def(
            "create_project",
            "Create a new project, empty or from a template with typed columns, replacing the open one.",
            true,
            object(&["name"], json!({
                "name": text("Project name."),
                "directed": { "type": "boolean", "description": "Directed edges. Default: true, except for the contacts template." },
                "template": { "type": "string", "enum": templates, "default": "empty", "description": "Starting point." },
                "discard_changes": discard_flag()
            })),
        ),
        def(
            "add_nodes",
            "Add a batch of nodes. All or nothing: any invalid item rejects the whole batch.",
            false,
            object(&["nodes"], json!({
                "nodes": batch("Nodes to add.", object(&["id"], json!({
                    "id": text("Unique identifier."),
                    "label": text("Visible label."),
                    "category": text("Category."),
                    "x": { "type": "number", "minimum": -1e6, "maximum": 1e6, "description": "Position; needs y." },
                    "y": { "type": "number", "minimum": -1e6, "maximum": 1e6, "description": "Position; needs x." },
                    "attributes": values("Values by column name.")
                }))),
                "create_columns": create()
            })),
        ),
        def(
            "add_edges",
            "Add a batch of edges, or accept suggested links from predict_links, which stay marked as suggested. Self-loops and parallel edges are allowed. All or nothing. Returns the range of new edge ids.",
            false,
            object(&[], json!({
                "accept_suggestions": batch("Current link suggestions to turn into edges.", object(&["source", "target"], json!({
                    "source": text("One node: id or exact label."),
                    "target": text("The other node: id or exact label.")
                }))),
                "edges": batch("Edges to add.", object(&["source", "target"], json!({
                    "source": text("Origin node: id or exact label."),
                    "target": text("Destination node: id or exact label."),
                    "weight": { "type": "number", "default": 1, "description": "Weight." },
                    "timestamp": text("Date (ISO 8601)."),
                    "attributes": values("Values by column name.")
                }))),
                "create_missing_nodes": flag("Create the nodes that do not exist.", false),
                "create_columns": create()
            })),
        ),
        def(
            "update_elements",
            "Change existing nodes and edges: identifier, label, category, weight, date, endpoints, direction and any attribute; merge nodes or convert the graph between directed and undirected. Only the given properties change; null empties an attribute. All or nothing.",
            true,
            object(&[], json!({
                "nodes": batch("Node changes.", object(&["node_id"], json!({
                    "node_id": text("Node id or exact label."),
                    "new_id": text("New unique identifier."),
                    "label": text("New label."),
                    "category": text("New category."),
                    "attributes": values("New values by column name.")
                }))),
                "edges": batch("Edge changes.", object(&["edge_id"], json!({
                    "edge_id": { "type": "integer", "minimum": 0, "description": "Edge index." },
                    "source": text("New origin node."),
                    "target": text("New destination node."),
                    "reverse": flag("Swap origin and destination.", false),
                    "weight": { "type": "number", "description": "New weight." },
                    "timestamp": text("New date (ISO 8601)."),
                    "attributes": values("New values by column name.")
                }))),
                "merge": object(&["into", "node_ids"], json!({
                    "into": text("Node that remains."),
                    "node_ids": ids("Nodes merged into it; their edges are kept."),
                    "label": text("Label to keep."),
                    "category": text("Category to keep."),
                    "attributes": values("Value to keep in each column. By default the remaining node keeps its own, and only its empty fields are filled.")
                })),
                "directed": { "type": "boolean", "description": "Make the graph directed or undirected." },
                "create_columns": create()
            })),
        ),
        def(
            "delete_elements",
            "Permanently delete nodes, with their edges, and edges from the data. To test a failure without changing data use simulate_node_removal. Edge ids shift after deleting.",
            true,
            object(&[], json!({
                "node_ids": ids("Nodes to delete."),
                "edge_ids": super::edge_ids("Edge indices to delete.")
            })),
        ),
        def(
            "manage_columns",
            "Add, rename, delete or change the type of node and edge columns, or choose which one is the label, category or timestamp. Operations run in order, all or nothing.",
            true,
            object(&["operations"], json!({
                "operations": { "type": "array", "minItems": 1, "maxItems": 100, "description": "Operations in order.", "items": object(&["action", "element"], json!({
                    "action": { "type": "string", "enum": ["add", "rename", "delete", "change_type", "set_role"], "description": "Operation." },
                    "element": { "type": "string", "enum": ["nodes", "edges"], "description": "Table." },
                    "name": text("Column. Omit it in set_role to leave the role unassigned."),
                    "new_name": text("rename: new name."),
                    "type": { "type": "string", "enum": column_types(), "description": "add, change_type: column type." },
                    "role": { "type": "string", "enum": ["label", "category", "timestamp"], "description": "set_role: label and category belong to nodes, timestamp to edges." },
                    "allow_loss": flag("change_type: empty the values that cannot be converted instead of failing.", false)
                })) }
            })),
        ),
        def(
            "generate_graph",
            "Generate a synthetic graph from a seed, as a new project or added to the open one.",
            true,
            object(&["kind", "target"], json!({
                "kind": { "type": "string", "enum": kinds, "description": "Generator." },
                "target": { "type": "string", "enum": ["new_project", "current"], "description": "Replace the open project or add to it." },
                "parameters": object(&[], parameters()),
                "seed": int("Random seed; the same seed gives the same graph.", 0, 9_007_199_254_740_991, 42),
                "directed": { "type": "boolean", "description": "new_project only. Default: true for layered_dag." },
                "name": text("new_project only: project name."),
                "discard_changes": discard_flag()
            })),
        ),
        def(
            "undo",
            "Undo the latest steps of the shared history, whoever made them. Returns what was undone.",
            true,
            object(&[], json!({ "steps": int("Steps to undo.", 1, 50, 1) })),
        ),
        def(
            "save_project",
            "Save the project to a .graphaxis file, or export the canvas as SVG or PNG, the audit report as HTML or Markdown (with the saved views chosen for it), the data and results as an Excel workbook, or the active comparison as CSV.",
            true,
            object(&[], json!({
                "path": text("Absolute path. Omit it to save the project where it already is."),
                "format": super::choice("File format.", &["graphaxis", "svg", "png", "html", "md", "xlsx", "comparison_csv"], "graphaxis"),
                "overwrite": flag("Replace an existing file other than the open project.", false)
            })),
        ),
    ]
}

/// Parámetros de todos los generadores, con los tipos que admite cada uno.
fn parameters() -> Value {
    let mut out = Map::new();
    for k in Kind::ALL {
        for p in k.params() {
            let o = out.entry(p.key).or_insert_with(
                || json!({ "type": if p.ratio { "number" } else { "integer" }, "minimum": 0, "description": "" }),
            );
            let d = o["description"].as_str().unwrap_or_default();
            let sep = if d.is_empty() { "" } else { "; " };
            let d = format!(
                "{d}{sep}{}: {}..{}, default {}",
                k.key(),
                p.min,
                p.max,
                p.default
            );
            o["description"] = d.into();
        }
    }
    out.into()
}

pub fn call(hub: &Hub, name: &str, a: &Args<'_>, note: &mut String) -> Option<ToolResult> {
    Some(match name {
        "create_project" => create(hub, a, note),
        "add_nodes" => add_nodes(hub, a, note),
        "add_edges" => add_edges(hub, a, note),
        "update_elements" => update(hub, a, note),
        "delete_elements" => delete(hub, a, note),
        "manage_columns" => columns(hub, a, note),
        "generate_graph" => generate(hub, a, note),
        "undo" => undo(hub, a, note),
        "save_project" => save(hub, a, note),
        _ => return None,
    })
}

/// Rechaza la sustitución de un proyecto con cambios si no se pidió.
pub fn check_unsaved(hub: &Hub, a: &Args<'_>) -> Result<(), String> {
    let s = hub.state.read();
    if s.dirty && s.graph.is_some() && !a.bool("discard_changes", false) {
        return Err(DIRTY.into());
    }
    Ok(())
}

/// Copia de recuperación de lo que se va a sustituir, si tiene cambios.
fn backup(hub: &Hub) -> Result<Option<PathBuf>, String> {
    let (job, info) = {
        let s = hub.state.read();
        if !s.dirty {
            return Ok(None);
        }
        let (Some(job), Some(g)) = (s.save_job(true), &s.graph) else {
            return Ok(None);
        };
        let info = Info {
            name: s.name.clone(),
            path: s.path.clone(),
            saved_at: now(),
            nodes: g.node_count(),
            edges: g.edge_count(),
            discarded: true,
        };
        (job, info)
    };
    let failed = |e: String| format!("Nothing was replaced: the recovery copy failed ({e}).");
    let file = recovery::discarded(info.saved_at).ok_or_else(|| failed("no folder".into()))?;
    let done = job.write(&file);
    done.and_then(|()| recovery::describe(&file, &info))
        .map_err(|e| failed(e.to_string()))?;
    Ok(Some(file))
}

/// Sustituye el proyecto con `load`, tras copiar lo que se pierde.
pub fn replace(hub: &Hub, a: &Args<'_>, load: impl FnOnce(&mut SharedGraphState)) -> ToolResult {
    check_unsaved(hub, a)?;
    let key = |s: &SharedGraphState| (s.load_revision, s.graph_revision);
    let before = key(&hub.state.read());
    let copy = backup(hub)?;
    let mut v = {
        let mut s = hub.state.write();
        if key(&s) != before || (s.dirty && s.graph.is_some() && copy.is_none()) {
            if let Some(f) = &copy {
                recovery::remove(f);
            }
            return Err(CHANGED.into());
        }
        load(&mut s);
        summary(&s)?
    };
    if copy.is_some() {
        v["recovery_copy"] = json!(copy);
    }
    hub.send(VisualCommand::GraphReplaced);
    Ok(v)
}

fn english(e: graphaxis_core::Error) -> String {
    e.to_string()
}

fn create(hub: &Hub, a: &Args<'_>, note: &mut String) -> ToolResult {
    check_unsaved(hub, a)?;
    let name = a.str("name").map_or("", str::trim);
    if name.is_empty() {
        return Err("The name is empty.".into());
    }
    let template = a.str("template").and_then(Template::from_key);
    let directed = a.bool("directed", template.is_none_or(Template::directed));
    let l = hub.state.read().lang;
    let g = match template {
        Some(t) => t.graph(name, directed, l),
        None => templates::empty(name, directed),
    }
    .map_err(english)?;
    name.clone_into(note);
    replace(hub, a, |s| s.create(g))
}

/// Cierra un lote de cambios como un solo paso del historial.
struct Batch<'a> {
    hub: &'a Hub,
    s: parking_lot::RwLockWriteGuard<'a, SharedGraphState>,
    g: Graph,
    e: Edit,
    /// Etiquetas, solo si algún nodo no se encuentra por su identificador.
    labels: Option<HashMap<String, u32>>,
}

impl<'a> Batch<'a> {
    fn start(hub: &'a Hub) -> Result<Self, String> {
        let s = hub.state.write();
        let g = graph(&s)?.clone();
        let e = Edit::new(&g);
        Ok(Self {
            hub,
            s,
            g,
            e,
            labels: None,
        })
    }

    fn find(&mut self, key: &str) -> Option<u32> {
        if let Some(u) = self.e.find(key) {
            return Some(u);
        }
        let g = &self.g;
        let map = self.labels.get_or_insert_with(|| {
            let mut m = HashMap::new();
            if g.label_col.is_some() {
                for u in 0..g.node_count() as u32 {
                    m.entry(g.label(u).to_owned()).or_insert(u);
                }
            }
            m
        });
        map.get(key)
            .copied()
            .filter(|&u| self.e.exists(On::Nodes, u))
    }

    fn node(&mut self, key: &str) -> Result<u32, String> {
        self.find(key)
            .ok_or_else(|| format!("node not found: \"{key}\""))
    }

    /// Columna con un papel; se crea y se asigna si el grafo no la tiene.
    fn role(&mut self, role: &str) -> Result<String, String> {
        let e = &mut self.e;
        let (on, now, ty) = match role {
            "label" => (On::Nodes, e.label_col(), ColumnType::Text),
            "category" => (On::Nodes, e.category_col(), ColumnType::Text),
            _ => (On::Edges, e.timestamp_col(), ColumnType::Timestamp),
        };
        if let Some(c) = now {
            return Ok(c.to_owned());
        }
        if e.column_type(on, role).is_none() {
            e.add_column(on, role, ty).map_err(english)?;
        }
        set_role(e, role, Some(role))?;
        Ok(role.to_owned())
    }

    fn set_role_value(&mut self, on: On, row: u32, role: &str, v: &str) -> Result<(), String> {
        let c = self.role(role)?;
        self.e.set(on, row, &c, &v.into()).map_err(english)
    }

    fn set_all(&mut self, on: On, row: u32, item: &Value) -> Result<(), String> {
        for (k, v) in item["attributes"].as_object().into_iter().flatten() {
            self.e.set(on, row, k, &cell(v)).map_err(english)?;
        }
        Ok(())
    }

    /// Crea las columnas que falten con el tipo que admite todos sus valores.
    fn infer_columns(&mut self, on: On, items: &[Value], create: bool) -> Result<(), String> {
        let mut found: Vec<(&str, Option<ColumnType>)> = Vec::new();
        for (k, v) in items
            .iter()
            .filter_map(|i| i["attributes"].as_object())
            .flatten()
        {
            if self.e.column_type(on, k).is_some() {
                continue;
            }
            let i = match found.iter().position(|c| c.0 == k) {
                Some(i) => i,
                None => {
                    found.push((k, None));
                    found.len() - 1
                }
            };
            let ty = match v {
                Value::Null => continue,
                Value::Bool(_) => ColumnType::Bool,
                Value::Number(n) if n.is_i64() => ColumnType::Int,
                Value::Number(_) => ColumnType::Float,
                _ => ColumnType::Text,
            };
            use ColumnType as T;
            let old = &mut found[i].1;
            *old = Some(match (*old, ty) {
                (None, t) => t,
                (Some(o), t) if o == t => o,
                (Some(T::Int | T::Float), T::Int | T::Float) => T::Float,
                _ => T::Text,
            });
        }
        if found.is_empty() {
            return Ok(());
        }
        if !create {
            let names = |c: &mut dyn Iterator<Item = &str>| c.collect::<Vec<_>>().join(", ");
            let known = self.e.attributes(on);
            return Err(format!(
                "Unknown columns: {}. Existing ones: {}. Add them with manage_columns or set create_columns.",
                names(&mut found.iter().map(|c| c.0)),
                names(&mut known.iter().map(|c| c.0.as_str())),
            ));
        }
        for (name, ty) in found {
            self.e
                .add_column(on, name, ty.unwrap_or_default())
                .map_err(english)?;
        }
        Ok(())
    }

    fn commit(self, es: String, en: String, note: &mut String) -> Result<Done, String> {
        let Self {
            hub, mut s, g, e, ..
        } = self;
        let placed = e.places_nodes();
        note.clone_from(if s.lang == Lang::Es { &es } else { &en });
        let label = Msg::new(
            format!("MCP: {}", lower(&es)),
            format!("MCP: {}", lower(&en)),
        );
        let x = s.commit(label, e).map_err(english)?;
        let (n, m) = s
            .graph
            .as_ref()
            .map_or((0, 0), |g| (g.node_count(), g.edge_count()));
        let (nodes, edges) = x.created();
        drop(s);
        hub.send(VisualCommand::Refresh);
        if g.node_count() == 0 && n > 0 {
            // Sin posiciones pedidas, se reparten como en una importación.
            hub.send(if placed {
                VisualCommand::FitAll
            } else {
                VisualCommand::ApplyLayout
            });
        }
        Ok(Done {
            was: (g.node_count(), g.edge_count()),
            now: (n, m),
            nodes,
            edges,
        })
    }
}

struct Done {
    was: (usize, usize),
    now: (usize, usize),
    nodes: Vec<u32>,
    edges: Vec<u32>,
}

fn lower(s: &str) -> String {
    let mut c = s.chars();
    c.next()
        .map_or(String::new(), |f| f.to_lowercase().chain(c).collect())
}

/// Cantidad con su nombre en singular o plural.
fn count(n: usize, one: &str, many: &str) -> String {
    format!("{n} {}", if n == 1 { one } else { many })
}

fn cell(v: &Value) -> Cell {
    match v {
        Value::Bool(b) => Cell::Bool(*b),
        Value::Number(n) => match n.as_i64() {
            Some(i) => Cell::Int(i),
            None => Cell::Float(n.as_f64().unwrap_or(f64::NAN)),
        },
        Value::String(s) => Cell::Text(s.clone()),
        _ => Cell::Null,
    }
}

fn set_role(e: &mut Edit, role: &str, name: Option<&str>) -> Result<(), String> {
    match role {
        "label" => e.set_label_column(name),
        "category" => e.set_category_column(name),
        _ => e.set_timestamp_column(name),
    }
    .map_err(english)
}

fn items<'a>(a: &Args<'a>, k: &str) -> &'a [Value] {
    let list = a.0.get(k).and_then(Value::as_array);
    list.map_or(&[], Vec::as_slice)
}

/// Señala qué elemento del lote ha fallado.
fn at<T>(list: &str, i: usize, r: Result<T, String>) -> Result<T, String> {
    r.map_err(|e| format!("{list}[{i}]: {e}. Nothing was changed."))
}

fn add_nodes(hub: &Hub, a: &Args<'_>, note: &mut String) -> ToolResult {
    let list = items(a, "nodes");
    let mut b = Batch::start(hub)?;
    b.infer_columns(On::Nodes, list, a.bool("create_columns", false))?;
    for (i, x) in list.iter().enumerate() {
        let mut add = || -> Result<(), String> {
            let place = match (x["x"].as_f64(), x["y"].as_f64()) {
                (Some(x), Some(y)) => Some([x as f32, y as f32]),
                (None, None) => None,
                _ => return Err("x and y go together".into()),
            };
            let id = x["id"].as_str().unwrap_or_default();
            let u = b.e.add_node(id, place).map_err(english)?;
            for role in ["label", "category"] {
                if let Some(v) = x[role].as_str() {
                    b.set_role_value(On::Nodes, u, role, v)?;
                }
            }
            b.set_all(On::Nodes, u, x)
        };
        at("nodes", i, add())?;
    }
    let n = list.len();
    let d = b.commit(
        format!("Añadir {}", count(n, "nodo", "nodos")),
        format!("Add {}", count(n, "node", "nodes")),
        note,
    )?;
    Ok(json!({ "added_nodes": n, "nodes": d.now.0, "edges": d.now.1 }))
}

fn add_edges(hub: &Hub, a: &Args<'_>, note: &mut String) -> ToolResult {
    let list = items(a, "edges");
    let accepted = items(a, "accept_suggestions");
    if list.is_empty() && accepted.is_empty() {
        return Err("Provide edges or accept_suggestions.".into());
    }
    let missing = a.bool("create_missing_nodes", false);
    let mut b = Batch::start(hub)?;
    let mut links: Vec<Suggestion> = Vec::with_capacity(accepted.len());
    for (i, x) in accepted.iter().enumerate() {
        let mut find = || -> Result<Suggestion, String> {
            let u = b.node(x["source"].as_str().unwrap_or_default())?;
            let v = b.node(x["target"].as_str().unwrap_or_default())?;
            let k = relations::key(u, v);
            let same = |x: &&Suggestion| relations::key(x.source, x.target) == k;
            if links.iter().any(|x| same(&x)) {
                return Err("repeated suggestion".into());
            }
            let found = b.s.relations.links.iter().find(same).cloned();
            found.ok_or_else(|| "there is no such suggestion; run predict_links".into())
        };
        let x = at("accept_suggestions", i, find())?;
        links.push(x);
    }
    relations::add_suggested(&mut b.e, &links).map_err(english)?;
    b.infer_columns(On::Edges, list, a.bool("create_columns", false))?;
    for (i, x) in list.iter().enumerate() {
        let mut add = || -> Result<(), String> {
            let mut ends = [0; 2];
            for (u, k) in ends.iter_mut().zip(["source", "target"]) {
                let key = x[k].as_str().unwrap_or_default();
                *u = match b.find(key) {
                    Some(u) => u,
                    None if missing => b.e.add_node(key, None).map_err(english)?,
                    None => {
                        return Err(format!(
                            "node not found: \"{key}\" (set create_missing_nodes to create it)"
                        ))
                    }
                };
            }
            let w = x["weight"].as_f64().unwrap_or(1.0);
            let e = b.e.add_edge(ends[0], ends[1], w).map_err(english)?;
            if let Some(v) = x["timestamp"].as_str() {
                b.set_role_value(On::Edges, e, "timestamp", v)?;
            }
            b.set_all(On::Edges, e, x)
        };
        at("edges", i, add())?;
    }
    let n = list.len() + links.len();
    let d = b.commit(
        format!("Añadir {}", count(n, "arista", "aristas")),
        format!("Add {}", count(n, "edge", "edges")),
        note,
    )?;
    Ok(json!({
        "added_edges": n, "accepted_suggestions": links.len(), "created_nodes": d.nodes.len(),
        "edge_id_range": [d.edges.first(), d.edges.last()],
        "nodes": d.now.0, "edges": d.now.1,
    }))
}

fn update(hub: &Hub, a: &Args<'_>, note: &mut String) -> ToolResult {
    let (nodes, edges) = (items(a, "nodes"), items(a, "edges"));
    let merge = a.0.get("merge");
    let directed = a.0.get("directed").and_then(Value::as_bool);
    if nodes.is_empty() && edges.is_empty() && merge.is_none() && directed.is_none() {
        return Err("Provide nodes, edges, merge or directed.".into());
    }
    let create = a.bool("create_columns", false);
    let mut b = Batch::start(hub)?;
    b.infer_columns(On::Nodes, nodes, create)?;
    b.infer_columns(On::Edges, edges, create)?;
    b.infer_columns(On::Nodes, merge.map_or(&[], std::slice::from_ref), create)?;
    // Se resuelven antes de renombrar para que valgan los nombres actuales.
    let mut rows = Vec::with_capacity(nodes.len());
    for (i, x) in nodes.iter().enumerate() {
        rows.push(at(
            "nodes",
            i,
            b.node(x["node_id"].as_str().unwrap_or_default()),
        )?);
    }
    let mut ends = Vec::with_capacity(edges.len());
    for (i, x) in edges.iter().enumerate() {
        let mut one = |k: &str| x[k].as_str().map(|k| b.node(k)).transpose();
        ends.push(at(
            "edges",
            i,
            one("source").and_then(|s| Ok((s, one("target")?))),
        )?);
    }
    let merged = match merge {
        Some(m) => {
            let into = b.node(m["into"].as_str().unwrap_or_default())?;
            let list = m["node_ids"].as_array().into_iter().flatten();
            let others = list
                .map(|k| b.node(k.as_str().unwrap_or_default()))
                .collect::<Result<Vec<_>, _>>()?;
            Some((into, others))
        }
        None => None,
    };
    for (i, (x, &u)) in nodes.iter().zip(&rows).enumerate() {
        let mut set = || -> Result<(), String> {
            if let Some(id) = x["new_id"].as_str() {
                b.e.rename_node(u, id).map_err(english)?;
            }
            for role in ["label", "category"] {
                if let Some(v) = x[role].as_str() {
                    b.set_role_value(On::Nodes, u, role, v)?;
                }
            }
            b.set_all(On::Nodes, u, x)
        };
        at("nodes", i, set())?;
    }
    for (i, (x, &(s, t))) in edges.iter().zip(&ends).enumerate() {
        let mut set = || -> Result<(), String> {
            let e = x["edge_id"].as_f64().unwrap_or(f64::MAX);
            if e >= b.g.edge_count() as f64 {
                return Err(format!("edge not found: {}", x["edge_id"]));
            }
            let e = e as u32;
            if s.is_some() || t.is_some() {
                let now = b.e.ends(e);
                b.e.set_ends(e, s.unwrap_or(now.0), t.unwrap_or(now.1))
                    .map_err(english)?;
            }
            if x["reverse"] == true {
                b.e.reverse_edge(e).map_err(english)?;
            }
            if let Some(w) = x["weight"].as_f64() {
                b.e.set_weight(e, w).map_err(english)?;
            }
            if let Some(v) = x["timestamp"].as_str() {
                b.set_role_value(On::Edges, e, "timestamp", v)?;
            }
            b.set_all(On::Edges, e, x)
        };
        at("edges", i, set())?;
    }
    let mut es = Vec::new();
    let mut en = Vec::new();
    if !nodes.is_empty() {
        es.push(format!("modificar {}", count(nodes.len(), "nodo", "nodos")));
        en.push(format!("change {}", count(nodes.len(), "node", "nodes")));
    }
    if !edges.is_empty() {
        es.push(format!(
            "modificar {}",
            count(edges.len(), "arista", "aristas")
        ));
        en.push(format!("change {}", count(edges.len(), "edge", "edges")));
    }
    if let Some((into, others)) = merged {
        b.e.merge_nodes(into, &others).map_err(english)?;
        if let Some(m) = merge {
            for role in ["label", "category"] {
                if let Some(v) = m[role].as_str() {
                    b.set_role_value(On::Nodes, into, role, v)?;
                }
            }
            b.set_all(On::Nodes, into, m)?;
        }
        es.push("fusionar nodos".into());
        en.push("merge nodes".into());
    }
    if let Some(on) = directed {
        b.e.set_directed(on);
        es.push(
            if on {
                "hacer dirigido"
            } else {
                "hacer no dirigido"
            }
            .into(),
        );
        en.push(
            if on {
                "make directed"
            } else {
                "make undirected"
            }
            .into(),
        );
    }
    let d = b.commit(upper(&es.join(", ")), upper(&en.join(", ")), note)?;
    Ok(json!({
        "updated_nodes": nodes.len(), "updated_edges": edges.len(),
        "nodes": d.now.0, "edges": d.now.1,
    }))
}

fn upper(s: &str) -> String {
    let mut c = s.chars();
    c.next()
        .map_or(String::new(), |f| f.to_uppercase().chain(c).collect())
}

fn delete(hub: &Hub, a: &Args<'_>, note: &mut String) -> ToolResult {
    let mut b = Batch::start(hub)?;
    let mut nodes = Vec::new();
    for (i, k) in a.strings("node_ids").into_iter().enumerate() {
        nodes.push(at("node_ids", i, b.node(k))?);
    }
    let mut edges = edges_arg(&b.g, a)?;
    for v in [&mut nodes, &mut edges] {
        v.sort_unstable();
        v.dedup();
    }
    if nodes.is_empty() && edges.is_empty() {
        return Err("Provide node_ids or edge_ids.".into());
    }
    for &e in &edges {
        b.e.remove_edge(e).map_err(english)?;
    }
    for &u in &nodes {
        b.e.remove_node(u).map_err(english)?;
    }
    let (n, m) = (nodes.len(), edges.len());
    let (es, en) = match (n, m) {
        (_, 0) => (count(n, "nodo", "nodos"), count(n, "node", "nodes")),
        (0, _) => (count(m, "arista", "aristas"), count(m, "edge", "edges")),
        _ => (
            format!(
                "{} y {}",
                count(n, "nodo", "nodos"),
                count(m, "arista", "aristas")
            ),
            format!(
                "{} and {}",
                count(n, "node", "nodes"),
                count(m, "edge", "edges")
            ),
        ),
    };
    let d = b.commit(format!("Borrar {es}"), format!("Delete {en}"), note)?;
    Ok(json!({
        "deleted_nodes": d.was.0 - d.now.0, "deleted_edges": d.was.1 - d.now.1,
        "nodes": d.now.0, "edges": d.now.1,
    }))
}

fn columns(hub: &Hub, a: &Args<'_>, note: &mut String) -> ToolResult {
    let list = items(a, "operations");
    let mut b = Batch::start(hub)?;
    let mut emptied = 0;
    for (i, x) in list.iter().enumerate() {
        let mut run = || -> Result<(), String> {
            let on = On::edges(x["element"] == "edges");
            let arg = |k: &str| {
                let v = x[k].as_str().filter(|v| !v.is_empty());
                v.ok_or_else(|| format!("missing \"{k}\""))
            };
            let ty = || arg("type").map(|k| ColumnType::from_key(k).unwrap_or_default());
            let done = match x["action"].as_str().unwrap_or_default() {
                "add" => b.e.add_column(on, arg("name")?, ty()?),
                "rename" => b.e.rename_column(on, arg("name")?, arg("new_name")?),
                "delete" => b.e.remove_column(on, arg("name")?),
                "change_type" => {
                    let lossy = x["allow_loss"] == true;
                    let r = b.e.retype_column(on, arg("name")?, ty()?, lossy);
                    r.map(|n| emptied += n)
                }
                _ => {
                    let role = arg("role")?;
                    if (role == "timestamp") != (on == On::Edges) {
                        return Err(format!("the {role} role does not belong to this table"));
                    }
                    return set_role(&mut b.e, role, x["name"].as_str().filter(|n| !n.is_empty()));
                }
            };
            done.map_err(english)
        };
        at("operations", i, run())?;
    }
    let names = |on| -> Vec<Value> {
        let it = b.e.attributes(on).into_iter();
        it.map(|(n, t)| json!({ "name": n, "type": t.key() }))
            .collect()
    };
    let v = json!({
        "node_columns": names(On::Nodes), "edge_columns": names(On::Edges),
        "label": b.e.label_col(), "category": b.e.category_col(), "timestamp": b.e.timestamp_col(),
        "emptied_values": emptied,
    });
    b.commit("Cambiar campos".into(), "Change fields".into(), note)?;
    Ok(v)
}

fn generate(hub: &Hub, a: &Args<'_>, note: &mut String) -> ToolResult {
    let kind = a
        .str("kind")
        .and_then(Kind::from_key)
        .ok_or("Unknown generator")?;
    let mut spec = Spec::new(kind, a.num("seed").map_or(42, |x| x as u64));
    let given = a.0.get("parameters").and_then(Value::as_object);
    for (k, v) in given.into_iter().flatten() {
        let i = kind.params().iter().position(|p| p.key == k);
        let i = i.ok_or_else(|| {
            let known: Vec<&str> = kind.params().iter().map(|p| p.key).collect();
            format!(
                "\"{k}\" is not a parameter of {}. Parameters: {}",
                kind.key(),
                known.join(", ")
            )
        })?;
        spec.values[i] = v.as_f64().unwrap_or_default();
    }
    let l = hub.state.read().lang;
    kind.name(l).clone_into(note);
    if a.str("target") == Some("new_project") {
        check_unsaved(hub, a)?;
        let directed = a.bool("directed", kind == Kind::LayeredDag);
        let shape = spec.build(directed).map_err(english)?;
        let name = a.str("name").unwrap_or(kind.name(l));
        let g = shape.graph(name, directed).map_err(english)?;
        return replace(hub, a, |s| s.create(g));
    }
    if a.has("directed") {
        return Err(
            "`directed` only applies to a new project; the open graph keeps its own.".into(),
        );
    }
    let directed = graph(&hub.state.read())?.topo.directed;
    let shape = spec.build(directed).map_err(english)?;
    let mut b = Batch::start(hub)?;
    if b.g.topo.directed != directed {
        return Err(CHANGED.into());
    }
    let spot = free_spot(&b.s.positions(), shape.radius());
    let nodes = shape.add_to(&mut b.e, spot).map_err(english)?;
    let ends = [nodes.first(), nodes.last()].map(|u| u.map(|&u| b.e.id(u).to_owned()));
    let title = |l| kind.name(l);
    let d = b.commit(
        format!("Generar grafo ({})", title(Lang::Es)),
        format!("Generate graph ({})", title(Lang::En)),
        note,
    )?;
    hub.send(VisualCommand::FlyTo(d.nodes.clone()));
    Ok(json!({
        "added_nodes": d.nodes.len(), "added_edges": d.edges.len(),
        "first_id": ends[0], "last_id": ends[1],
        "nodes": d.now.0, "edges": d.now.1,
    }))
}

/// Centro de un hueco a la derecha de lo que ya hay.
fn free_spot(p: &[[f32; 2]], radius: f32) -> [f32; 2] {
    let edge = |i: usize, f: fn(f32, f32) -> f32| p.iter().map(|p| p[i]).reduce(f);
    match (edge(0, f32::max), edge(1, f32::min), edge(1, f32::max)) {
        (Some(x), Some(lo), Some(hi)) => [x + radius + 80.0, (lo + hi) / 2.0],
        _ => [0.0, 0.0],
    }
}

fn undo(hub: &Hub, a: &Args<'_>, note: &mut String) -> ToolResult {
    let (done, left) = {
        let mut s = hub.state.write();
        graph(&s)?;
        let done: Vec<Msg> = (0..a.int("steps", 1)).map_while(|_| s.undo()).collect();
        (done, s.history.undo_labels().count())
    };
    if done.is_empty() {
        return Err("There is nothing to undo.".into());
    }
    let l = hub.state.read().lang;
    *note = match &done[..] {
        [one] => one.get(l).to_owned(),
        more => format!("{} {}", more.len(), l.t("pasos", "steps")),
    };
    hub.send(VisualCommand::Refresh);
    Ok(json!({
        "undone": done.iter().map(|m| &m.en).collect::<Vec<_>>(), "steps_left": left,
    }))
}

fn save(hub: &Hub, a: &Args<'_>, note: &mut String) -> ToolResult {
    let format = a.str("format").unwrap_or("graphaxis");
    let current = {
        let s = hub.state.read();
        graph(&s)?;
        s.path.clone()
    };
    let project = format == "graphaxis";
    let path = match (a.str("path"), &current) {
        (Some(p), _) => PathBuf::from(p),
        (None, Some(p)) if project => p.clone(),
        _ => return Err("Provide the absolute `path` of the file to write.".into()),
    };
    if !path.is_absolute() {
        return Err("`path` must be absolute.".into());
    }
    let ext = if format == "comparison_csv" {
        "csv"
    } else {
        format
    };
    if !path
        .extension()
        .is_some_and(|e| e.eq_ignore_ascii_case(ext))
    {
        return Err(format!("The file name must end in .{ext}"));
    }
    let own = project && current.as_deref() == Some(&*path);
    if !own && !a.bool("overwrite", false) && path.exists() {
        return Err("The file already exists. Set overwrite to replace it.".into());
    }
    match format {
        "svg" | "png" | "html" | "md" => from_window(hub, format, &path)?,
        "comparison_csv" => export_changes(hub, &path)?,
        "xlsx" => {
            let job = {
                let s = hub.state.read();
                s.workbook_job(s.lang).ok_or(super::NO_GRAPH)?
            };
            job.write(&path).map_err(english)?;
        }
        _ => save_as(hub, &path)?,
    }
    *note = format!("{} {}", t(hub, "Guardado en", "Saved to"), path.display());
    let bytes = std::fs::metadata(&path).map_or(0, |m| m.len());
    Ok(json!({ "path": path, "bytes": bytes }))
}

fn save_as(hub: &Hub, path: &Path) -> Result<(), String> {
    let (job, version) = {
        let mut s = hub.state.write();
        if let Some(n) = path.file_stem() {
            s.name = n.to_string_lossy().into_owned();
        }
        (s.save_job(s.embed_data).ok_or(super::NO_GRAPH)?, s.version)
    };
    let load = hub.state.read().load_revision;
    job.write(path).map_err(english)?;
    let mut s = hub.state.write();
    if s.load_revision == load {
        // Lo modificado mientras se guardaba sigue pendiente.
        s.dirty &= s.version != version;
        s.path = Some(path.to_owned());
    }
    drop(s);
    hub.send(VisualCommand::Saved(path.to_owned()));
    Ok(())
}

fn export_changes(hub: &Hub, path: &Path) -> Result<(), String> {
    let (g, c) = {
        let s = hub.state.read();
        let c = s.compare.clone();
        let c = c.ok_or("There is no active comparison. Run compare_graphs first.")?;
        (graph(&s)?.clone(), c)
    };
    let e = |e: std::io::Error| e.to_string();
    let f = std::io::BufWriter::new(std::fs::File::create(path).map_err(e)?);
    graphaxis_core::io::write_changes_csv(f, &g, &c.other, &c.result).map_err(english)
}

/// La ventana compone el dibujo, con la misma vista que en pantalla.
fn from_window(hub: &Hub, format: &str, path: &Path) -> Result<(), String> {
    let (tx, rx) = crossbeam_channel::bounded(1);
    hub.send(VisualCommand::Export(
        format.to_owned(),
        path.to_owned(),
        tx,
    ));
    rx.recv_timeout(WINDOW_TIMEOUT).map_err(|_| {
        "The GraphAxis window did not answer. Make sure it is open and not minimised.".to_owned()
    })?
}

/// Celda para una respuesta, con los textos largos recortados.
pub fn cell_json(c: &Cell) -> Value {
    match c {
        Cell::Null => Value::Null,
        Cell::Int(x) => json!(x),
        Cell::Float(x) => r(*x),
        Cell::Bool(x) => json!(x),
        Cell::Time(_) | Cell::Text(_) => {
            let s = c.text();
            let short: String = s.chars().take(200).collect();
            json!(short)
        }
    }
}
