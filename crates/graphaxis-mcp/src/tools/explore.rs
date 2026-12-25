//! Resumen, lectura de archivos, búsqueda y vecindades.

use super::*;
use graphaxis_core::view::ReviewStatus;

pub(super) fn summary(s: &SharedGraphState) -> ToolResult {
    let g = graph(s)?;
    let v = s.masks.view(&g.topo);
    let c = weak_components(&v);
    let (roles, geo) = (s.supply_roles(), s.geo_columns());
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
        "findings_by_status": ReviewStatus::ALL.iter().map(|k| {
            let n = s.findings.iter().filter(|f| f.status == *k).count();
            (k.key().to_owned(), json!(n))
        }).collect::<Map<_, _>>(),
        "link_suggestions": s.relations.links.len(),
        "possible_duplicates": s.relations.duplicates.len(),
        "saved_views": s.bookmarks.iter().map(|b| json!({
            "name": b.name, "mode": if b.state.as_ref().is_some_and(|v| v.map) { "map" } else { "graph" },
            "in_report": b.in_report,
        })).collect::<Vec<_>>(),
        "column_roles": {
            "cost": roles.cost, "time": roles.time, "distance": roles.distance, "capacity": roles.capacity,
            "supply": roles.supply, "demand": roles.demand,
            "latitude": geo.lat, "longitude": geo.lon, "city": geo.city, "country": geo.country,
        },
        "visual": {
            "mode": if s.map_mode { "map" } else { "graph" }, "width_by": s.style.width_by,
            "layout": s.layout.key(), "color_by": s.style.color_by, "size_by": s.style.size_by,
            "palette": s.style.palette.key(), "filters_active": !s.filters.is_empty(),
            "focused_nodes": s.focus.nodes.len(),
            "isolated_nodes": s.isolated.as_ref().map(|i| i.len()),
            "dropped_nodes": s.masks.dropped_nodes.count(), "dropped_edges": s.masks.dropped_edges.count(),
        }
    }))
}

pub(super) fn import(hub: &Hub, a: &Args<'_>, note: &mut String) -> ToolResult {
    write::check_unsaved(hub, a)?;
    let (g, source, mapping) = read_data(a, true)?;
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
pub(super) fn read_data(
    a: &Args<'_>,
    directed: bool,
) -> Result<(Graph, Source, Option<Mapping>), String> {
    let path = PathBuf::from(a.str("path").ok_or("Missing path")?);
    let nodes_path = a.str("nodes_path").map(PathBuf::from);
    let name = path
        .file_stem()
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_default();
    let e = |e: graphaxis_core::Error| e.to_string();
    // En un libro, la hoja de nodos se propone por su nombre.
    let (mut edge_sheet, mut node_sheet) =
        (a.str("edge_sheet"), a.str("node_sheet").map(str::to_owned));
    let guess;
    if io::is_workbook(&path) {
        guess = io::guess_sheets(&path, &io::workbook_sheets(&path).map_err(e)?);
        edge_sheet = edge_sheet.or(guess.0.as_deref());
        if nodes_path.is_none() && node_sheet.is_none() {
            node_sheet = guess.1.clone().filter(|n| Some(&**n) != edge_sheet);
        }
    }
    let source = Source::File {
        edges: path.clone(),
        nodes: nodes_path,
        query: a.str("query").or(edge_sheet).map(str::to_owned),
        node_sheet,
    };
    let (edges, nodes) = match read_file(&source).map_err(e)? {
        Imported::Tables { edges, nodes } => (edges, nodes),
        Imported::Graph(g) => return Ok((*g, source, None)),
        _ => return Err("Unsupported file".into()),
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

pub(super) fn column<'a>(g: &'a Graph, name: &str) -> Result<&'a ColumnData, String> {
    g.nodes.data(name).map(|c| &**c).ok_or_else(|| {
        let names: Vec<&str> = g.nodes.columns().iter().map(|c| &*c.name).collect();
        format!(
            "Unknown node column \"{name}\". Available: {}",
            names.join(", ")
        )
    })
}

pub(super) fn search(s: &SharedGraphState, a: &Args<'_>) -> ToolResult {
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

pub(super) fn details(s: &SharedGraphState, a: &Args<'_>) -> ToolResult {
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

pub(super) fn ego(s: &SharedGraphState, a: &Args<'_>) -> ToolResult {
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
