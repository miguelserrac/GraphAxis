//! Decisiones de la revisión: estados, notas y propuestas rechazadas.

use super::*;
use crate::{relations, review};
use graphaxis_core::{edit::On, view::ReviewStatus};

pub(super) fn catalog() -> ToolDef {
    let status = ReviewStatus::ALL.map(ReviewStatus::key);
    let list = |desc: &str, item: Value| json!({ "type": "array", "minItems": 1, "maxItems": MAX_BATCH, "description": desc, "items": item });
    let note = || text("Note. Empty string removes it.");
    ToolDef {
        name: "annotate",
        description: "Record review work: status and note of audit findings, notes on nodes and edges, discarded link suggestions and pairs of nodes that are not duplicates. Notes and states are saved in the project and appear in the report. All or nothing.",
        schema: object(&[], json!({
            "findings": list("Findings to review, by the finding_id returned by the detection tools.", object(&["finding_id"], json!({
                "finding_id": text("Identifier of the finding."),
                "status": { "type": "string", "enum": status, "description": "New status." },
                "note": note()
            }))),
            "nodes": list("Notes on nodes.", object(&["node_id", "note"], json!({
                "node_id": text("Node id or exact label."), "note": note()
            }))),
            "edges": list("Notes on edges.", object(&["edge_id", "note"], json!({
                "edge_id": { "type": "integer", "minimum": 0, "description": "Edge index." }, "note": note()
            }))),
            "discard_suggestions": list("Suggested links to discard. They will not be proposed again.", object(&["source", "target"], json!({
                "source": text("One node."), "target": text("The other node.")
            }))),
            "distinct_pairs": list("Possible duplicates that are different entities. They will not be proposed again.", object(&["a", "b"], json!({
                "a": text("One node."), "b": text("The other node.")
            })))
        })),
        read_only: false,
        writes: true,
        destructive: false,
    }
}

pub(super) fn annotate(hub: &Hub, a: &Args<'_>, note: &mut String) -> ToolResult {
    let items = |k: &str| -> &[Value] {
        a.0.get(k)
            .and_then(Value::as_array)
            .map_or(&[], Vec::as_slice)
    };
    if a.0.is_empty() {
        return Err(
            "Provide findings, nodes, edges, discard_suggestions or distinct_pairs.".into(),
        );
    }
    let str = |x: &Value, k: &str| x[k].as_str().unwrap_or_default().to_owned();
    let mut s = hub.state.write();
    let g = graph(&s)?.clone();
    // Se comprueba todo antes de cambiar nada.
    let mut findings = Vec::new();
    for x in items("findings") {
        let id = str(x, "finding_id");
        let i = s
            .findings
            .iter()
            .position(|f| review::finding_id(&g, f) == id);
        let i = i.ok_or_else(|| {
            format!("Finding not found: \"{id}\". Run the detection again to get current ids.")
        })?;
        let status = x["status"].as_str().and_then(ReviewStatus::from_key);
        findings.push((i, status, x["note"].as_str()));
    }
    let mut notes = Vec::new();
    for x in items("nodes") {
        notes.push((On::Nodes, node(&g, &str(x, "node_id"))?, str(x, "note")));
    }
    for x in items("edges") {
        let e = x["edge_id"].as_u64().unwrap_or(u64::MAX);
        if e >= g.edge_count() as u64 {
            return Err(format!("Edge not found: {e}"));
        }
        notes.push((On::Edges, e as u32, str(x, "note")));
    }
    let pairs = |k: &str, x: &str, y: &str| -> Result<Vec<(u32, u32)>, String> {
        items(k)
            .iter()
            .map(|v| Ok(relations::key(node(&g, &str(v, x))?, node(&g, &str(v, y))?)))
            .collect()
    };
    let distinct = pairs("distinct_pairs", "a", "b")?;
    let mut discard = Vec::new();
    for k in pairs("discard_suggestions", "source", "target")? {
        let mut all = s.relations.links.iter();
        let i = all.position(|x| relations::key(x.source, x.target) == k);
        discard.push(i.ok_or_else(|| {
            format!(
                "There is no suggestion between \"{}\" and \"{}\".",
                g.id(k.0),
                g.id(k.1)
            )
        })?);
    }

    if !notes.is_empty() {
        s.annotate_all(&notes).map_err(|e| e.to_string())?;
    }
    for &(i, status, text) in &findings {
        if let Some(k) = status {
            s.review_finding(i, k);
        }
        if let Some(t) = text {
            s.note_finding(i, t);
        }
    }
    if !discard.is_empty() {
        s.discard_links(&discard);
        s.dirty = true;
    }
    for &(x, y) in &distinct {
        s.keep_distinct(x, y);
        s.dirty = true;
    }
    let total = findings.len() + notes.len() + discard.len() + distinct.len();
    *note = format!("{total} {}", s.lang.t("anotaciones", "annotations"));
    drop(s);
    hub.send(VisualCommand::Refresh);
    Ok(json!({
        "findings": findings.len(), "notes": notes.len(),
        "discarded_suggestions": discard.len(), "distinct_pairs": distinct.len(),
    }))
}
