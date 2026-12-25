//! Nodos parecidos, enlaces probables y posibles duplicados.

use super::*;
use graphaxis_algo::{
    duplicates::DuplicateParams,
    similarity::{self, Metric, Vicinity},
};
use graphaxis_core::view::{Duplicate, Suggestion};

const NOT_A_FACT: &str =
    "A suggested link is not a verified fact: it only means that the pair resembles others that are connected.";

fn metrics(all: bool) -> Vec<&'static str> {
    let list = Metric::ALL.into_iter();
    list.filter(|&m| all || m != Metric::PreferentialAttachment)
        .map(Metric::key)
        .collect()
}

fn neighbors() -> Value {
    let keys = Vicinity::ALL.map(Vicinity::key);
    choice(
        "Neighbours that count in a directed graph. Ignored in undirected ones.",
        &keys,
        Vicinity::default().key(),
    )
}

pub(super) fn catalog() -> Vec<ToolDef> {
    let def = |name, description, read_only, schema| ToolDef {
        name,
        description,
        schema,
        read_only,
        writes: false,
        destructive: false,
    };
    let metric = |all, desc| choice(desc, &metrics(all), Metric::default().key());
    let page = |what: &str, n| int(what, 1, MAX_ROWS as i64, n);
    let skip = || int("Rows to skip.", 0, 1_000_000, 0);
    vec![
        def(
            "find_similar_nodes",
            "Nodes that share the most neighbours with a given one, best first, with the shared neighbours that explain each result.",
            true,
            object(&["node_id"], json!({
                "node_id": text("Node id or exact label."),
                "metric": metric(false, "Similarity measure."),
                "neighbors": neighbors(),
                "offset": skip(),
                "limit": page("Nodes to return.", 20)
            })),
        ),
        def(
            "predict_links",
            "Rank unconnected pairs that are likely to be linked, with their shared neighbours. They are drawn as provisional dashed edges and count in no calculation. They are hints, not facts: check evaluate_link_prediction first. Accept them with add_edges (accept_suggestions) and discard them with annotate.",
            false,
            object(&[], json!({
                "metric": metric(true, "Similarity measure."),
                "neighbors": neighbors(),
                "count": int("Suggestions to keep in the project.", 1, 5000, 100),
                "offset": int("Rows to skip. Above 0, pages through the current suggestions without computing them again.", 0, 1_000_000, 0),
                "limit": page("Suggestions to return.", 20)
            })),
        ),
        def(
            "evaluate_link_prediction",
            "Hide some existing edges using the project seed, try to recover them with every measure and report AUC (0.5 is chance) and precision of the first k. Recommends the best measure, or none if no measure beats chance.",
            false,
            object(&[], json!({
                "neighbors": neighbors(),
                "hidden_percent": num("Percentage of edges to hide.", 1.0, 50.0, 10.0)
            })),
        ),
        def(
            "find_duplicates",
            "Pairs of nodes that may be the same entity, by name (ignoring case, accents, punctuation and legal form) and shared neighbours, with their differing fields side by side. Never merges: use update_elements (merge) to do it, or annotate (distinct_pairs) to rule a pair out.",
            false,
            object(&[], json!({
                "min_name_similarity": num("Minimum name similarity.", 0.5, 1.0, 0.85),
                "offset": int("Rows to skip. Above 0, pages through the current pairs without computing them again.", 0, 1_000_000, 0),
                "limit": page("Pairs to return.", 20)
            })),
        ),
    ]
}

fn options(a: &Args<'_>) -> (Metric, Vicinity) {
    (
        a.str("metric")
            .and_then(Metric::from_key)
            .unwrap_or_default(),
        a.str("neighbors")
            .and_then(Vicinity::from_key)
            .unwrap_or_default(),
    )
}

fn shared(g: &Graph, common: &[u32]) -> Value {
    common.iter().take(10).map(|&u| g.id(u)).collect()
}

/// Añade a `o` los datos comunes de una respuesta por páginas.
pub(super) fn paged(o: &mut Value, total: usize, offset: usize, returned: usize) {
    o["total"] = json!(total);
    o["offset"] = json!(offset);
    o["returned"] = json!(returned);
    o["has_more"] = json!(offset + returned < total);
}

pub(super) fn similar(hub: &Hub, a: &Args<'_>, note: &mut String) -> ToolResult {
    let (metric, dir) = options(a);
    let (offset, limit) = (a.int("offset", 0), a.int("limit", 20));
    let (g, masks) = {
        let s = hub.state.read();
        (graph(&s)?.clone(), s.masks.clone())
    };
    let u = node(&g, a.str("node_id").unwrap_or_default())?;
    let list = similarity::similar(&masks.view(&g.topo), u, metric, dir, g.node_count())
        .map_err(|e| e.to_string())?;
    let rows: Vec<Value> = list
        .iter()
        .skip(offset)
        .take(limit)
        .map(|x| {
            let mut o = brief(&g, x.node);
            o["score"] = r(x.score);
            o["common_count"] = json!(x.common.len());
            o["common_neighbors"] = shared(&g, &x.common);
            o["already_linked"] = json!(x.linked);
            o
        })
        .collect();
    g.label(u).clone_into(note);
    let mut o = json!({
        "node": brief(&g, u), "metric": metric.key(), "neighbors": dir.key(),
    });
    paged(&mut o, list.len(), offset, rows.len());
    o["nodes"] = json!(rows);
    Ok(o)
}

fn suggestion_json(g: &Graph, x: &Suggestion) -> Value {
    json!({
        "source": brief(g, x.source), "target": brief(g, x.target), "score": r(x.score),
        "common_count": x.common.len(), "common_neighbors": shared(g, &x.common),
    })
}

pub(super) fn predict(hub: &Hub, a: &Args<'_>, note: &mut String) -> ToolResult {
    let (metric, dir) = options(a);
    let (offset, limit) = (a.int("offset", 0), a.int("limit", 20));
    let ready = {
        let s = hub.state.read();
        let first = s.relations.links.first();
        offset > 0 && !s.stale.links && first.is_some_and(|x| x.metric == metric.key())
    };
    let mut o = json!({ "metric": metric.key(), "neighbors": dir.key(), "warning": NOT_A_FACT });
    if !ready {
        let limit = a.int("count", 100);
        let out = run(hub, Job::Links { metric, dir, limit })?;
        o["elapsed_ms"] = r(out.millis);
        o["skipped_hubs"] = json!(out.links.map_or(0, |p| p.hubs));
    }
    let s = hub.state.read();
    let g = graph(&s)?;
    let list = &s.relations.links;
    let rows: Vec<Value> = list
        .iter()
        .skip(offset)
        .take(limit)
        .map(|x| suggestion_json(g, x))
        .collect();
    *note = format!("{} {}", list.len(), s.lang.t("sugerencias", "suggestions"));
    paged(&mut o, list.len(), offset, rows.len());
    o["suggestions"] = json!(rows);
    Ok(o)
}

pub(super) fn evaluate(hub: &Hub, a: &Args<'_>, note: &mut String) -> ToolResult {
    let (_, dir) = options(a);
    let fraction = a.num("hidden_percent").unwrap_or(10.0) / 100.0;
    let out = run(hub, Job::Evaluate { dir, fraction })?;
    let e = out.evaluation.ok_or("No result")?;
    let rows: Vec<Value> = e
        .scores
        .iter()
        .map(|x| {
            let p = x.precision.iter();
            json!({
                "metric": x.metric.key(), "auc": r(x.auc), "auc_error": r(x.error),
                "beats_chance": x.beats_chance,
                "precision": p.map(|(k, v)| json!({ "k": k, "value": r(*v) })).collect::<Vec<_>>(),
            })
        })
        .collect();
    let mut o = json!({
        "seed": e.seed, "hidden_edges": e.hidden, "kept_edges": e.kept, "neighbors": dir.key(),
        "chance_precision": r(e.chance), "recommended": e.best.map(Metric::key),
        "scores": rows, "elapsed_ms": r(out.millis),
    });
    match e.best {
        Some(m) => *note = m.key().to_owned(),
        None => {
            o["warning"] =
                json!("No measure beats chance on this network: do not trust its suggestions.");
            t(hub, "Ninguna supera al azar", "None beats chance").clone_into(note);
        }
    }
    Ok(o)
}

/// Campos con valores distintos, uno al lado del otro.
fn differences(g: &Graph, d: &Duplicate) -> Value {
    let mut o = Map::new();
    for c in g.nodes.attributes() {
        let (x, y) = (cell(&c.data, d.a), cell(&c.data, d.b));
        if x != y && o.len() < 30 {
            o.insert(c.name.to_string(), json!([x, y]));
        }
    }
    Value::Object(o)
}

pub(super) fn duplicates(hub: &Hub, a: &Args<'_>, note: &mut String) -> ToolResult {
    let (offset, limit) = (a.int("offset", 0), a.int("limit", 20));
    let ready = {
        let s = hub.state.read();
        offset > 0 && !s.stale.duplicates && !s.relations.duplicates.is_empty()
    };
    let mut o = json!({});
    if !ready {
        let p = DuplicateParams {
            min_name: a.num("min_name_similarity").unwrap_or(0.85),
            ..Default::default()
        };
        let out = run(hub, Job::Duplicates(p))?;
        o["found"] = json!(out.total);
        o["compared_pairs"] = json!(out.duplicates.map_or(0, |d| d.compared));
        o["elapsed_ms"] = r(out.millis);
    }
    let s = hub.state.read();
    let g = graph(&s)?;
    let list = &s.relations.duplicates;
    let rows: Vec<Value> = list
        .iter()
        .skip(offset)
        .take(limit)
        .map(|d| {
            json!({
                "a": brief(g, d.a), "b": brief(g, d.b), "score": r(d.score),
                "name_similarity": r(d.name), "neighbor_similarity": r(d.neighbors),
                "common_neighbors": d.common, "differences": differences(g, d),
            })
        })
        .collect();
    *note = format!("{} {}", list.len(), s.lang.t("parejas", "pairs"));
    paged(&mut o, list.len(), offset, rows.len());
    o["pairs"] = json!(rows);
    Ok(o)
}
