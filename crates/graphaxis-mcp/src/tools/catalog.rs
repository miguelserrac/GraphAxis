//! Esquemas de las herramientas de consulta y análisis.

use super::*;

pub(super) fn object(required: &[&str], props: Value) -> Value {
    json!({ "type": "object", "properties": props, "required": required, "additionalProperties": false })
}

pub(super) fn int(desc: &str, min: i64, max: i64, default: i64) -> Value {
    json!({ "type": "integer", "minimum": min, "maximum": max, "default": default, "description": desc })
}

pub(super) fn num(desc: &str, min: f64, max: f64, default: f64) -> Value {
    json!({ "type": "number", "minimum": min, "maximum": max, "default": default, "description": desc })
}

pub(super) fn text(desc: &str) -> Value {
    json!({ "type": "string", "description": desc })
}

pub(super) fn flag(desc: &str, default: bool) -> Value {
    json!({ "type": "boolean", "default": default, "description": desc })
}

pub(super) fn choice(desc: &str, values: &[&str], default: &str) -> Value {
    json!({ "type": "string", "enum": values, "default": default, "description": desc })
}

pub(super) fn ids(desc: &str) -> Value {
    json!({ "type": "array", "items": { "type": "string" }, "maxItems": MAX_BATCH, "description": desc })
}

pub(super) fn edge_ids(desc: &str) -> Value {
    json!({ "type": "array", "items": { "type": "integer", "minimum": 0 }, "maxItems": MAX_BATCH, "description": desc })
}

pub(super) fn pair(desc: &str) -> Value {
    json!({ "type": "array", "items": { "type": "number" }, "minItems": 2, "maxItems": 2, "description": desc })
}

pub(super) fn column_types() -> Vec<&'static str> {
    ColumnType::ALL.iter().map(|t| t.key()).collect()
}

/// Añade a `props` las opciones comunes para leer un archivo de datos.
pub(super) fn with_file_roles(mut props: Value) -> Value {
    let roles = json!({
        "nodes_path": text("Optional absolute path of a node table."),
        "query": text("SQLite only: table name or read-only SELECT."),
        "edge_sheet": text("Excel only: sheet with the edges. Guessed from the sheet names if omitted."),
        "node_sheet": text("Excel only: sheet with the nodes, in `nodes_path` or in the same workbook."),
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
    all.extend(relations::catalog());
    all.extend(supply::catalog());
    all.push(places::catalog());
    all.push(annotate::catalog());
    all.extend(write::catalog());
    all
}

pub(super) fn analysis_catalog() -> Vec<ToolDef> {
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
            "Import a local CSV, TSV, Parquet, JSON, NDJSON, SQLite, Excel (.xlsx, .xls), GraphML or GEXF file, replacing the open graph. Unspecified column roles are guessed from column names.",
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
            object(&["source", "target"], supply::with_measure(json!({
                "source": text("Origin node."),
                "target": text("Destination node."),
                "weighted": flag("Use edge weights as costs (Dijkstra) instead of hops (BFS). Same as minimize = weight.", false),
                "k": int("Number of alternative paths.", 1, 20, 1),
                "highlight": highlight()
            }), None)),
        ),
        def(
            "compute_max_flow",
            "Maximum flow (Dinic) between one or several sources and targets, with the minimum-cut edges that limit it. Without them, every node with supply feeds every node with demand. Capacities come from the capacity column or, if there is none, from the edge weights.",
            false,
            object(&[], supply::with_ends(json!({
                "source": text("Source node, if there is only one."),
                "sink": text("Target node, if there is only one."),
                "offset": int("Rows to skip.", 0, 1_000_000_000, 0),
                "limit": int("Minimum-cut and saturated edges to return.", 1, MAX_ROWS as i64, 50),
                "highlight": highlight()
            }))),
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
            object(&[], supply::with_capacity(json!({
                "node_ids": ids("Nodes to drop."),
                "edge_ids": edge_ids("Edge indices to drop."),
                "add": flag("Add to the current removals instead of replacing them.", false),
                "source": text("Optional flow source."),
                "sink": text("Optional flow sink.")
            }))),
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
            "Switch between graph and map, apply a saved view, or change colour, size or width mapping, palette, layout, active filters or time window. Only the given properties change; a saved view is applied first.",
            false,
            object(&[], json!({
                "mode": { "type": "string", "enum": ["graph", "map"], "description": "Draw the network as a graph or over the world map, using node coordinates (see resolve_locations)." },
                "saved_view": text("Name of a saved view to apply; get_graph_summary lists them."),
                "color_by": text("Node column for colour; empty string for uniform."),
                "size_by": text("Numeric node column for size; empty string for uniform."),
                "width_by": text("Numeric edge column for width; empty string for uniform."),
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
