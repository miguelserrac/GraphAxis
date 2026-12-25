//! Aislamiento, estilo y filtros.

use super::*;

pub(super) fn isolate(hub: &Hub, a: &Args<'_>, note: &mut String) -> ToolResult {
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

pub(super) fn style(hub: &Hub, a: &Args<'_>, note: &mut String) -> ToolResult {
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
