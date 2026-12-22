//! Puente stdio: reenvía JSON-RPC a la ventana abierta de GraphAxis.

use graphaxis_mcp::{protocol, McpConfig};
use serde_json::Value;
use std::io::{BufRead, Write};

const HELP: &str = "graphaxis-mcp — puente stdio para el servidor MCP de GraphAxis

Uso: graphaxis-mcp [--port PUERTO] [--token TOKEN]

Sin opciones usa el puerto y el token configurados en GraphAxis. También admite
las variables GRAPHAXIS_MCP_PORT y GRAPHAXIS_MCP_TOKEN.";

fn configure() -> Result<Option<McpConfig>, String> {
    let mut cfg = McpConfig::load();
    let port = |v: String| v.parse().map_err(|_| format!("Invalid port: {v}"));
    if let Ok(p) = std::env::var("GRAPHAXIS_MCP_PORT") {
        cfg.port = port(p)?;
    }
    if let Ok(t) = std::env::var("GRAPHAXIS_MCP_TOKEN") {
        cfg.token = t;
    }
    let mut args = std::env::args().skip(1);
    while let Some(a) = args.next() {
        let mut value = || args.next().ok_or_else(|| format!("Missing value for {a}"));
        match a.as_str() {
            "--port" => cfg.port = port(value()?)?,
            "--token" => cfg.token = value()?,
            "--version" => {
                println!("graphaxis-mcp {}", env!("CARGO_PKG_VERSION"));
                return Ok(None);
            }
            "--help" | "-h" => {
                println!("{HELP}");
                return Ok(None);
            }
            _ => return Err(format!("Unknown option: {a}")),
        }
    }
    Ok(Some(cfg))
}

/// Envía el mensaje a la ventana; `None` cuando no hay cuerpo que devolver.
fn forward(agent: &ureq::Agent, cfg: &McpConfig, line: &str) -> Result<Option<String>, String> {
    let mut req = agent
        .post(cfg.url())
        .header("Content-Type", "application/json")
        .header("Accept", "application/json, text/event-stream");
    if !cfg.token.is_empty() {
        req = req.header("Authorization", format!("Bearer {}", cfg.token));
    }
    let mut res = req.send(line).map_err(|e| match e {
        ureq::Error::Io(_) | ureq::Error::ConnectionFailed => format!(
            "GraphAxis is not reachable at {}. Open the GraphAxis window and check that its MCP server is enabled.",
            cfg.url()
        ),
        e => e.to_string(),
    })?;
    match res.status().as_u16() {
        202 => Ok(None),
        200 => res
            .body_mut()
            .with_config()
            .limit(64 << 20)
            .read_to_string()
            .map(Some)
            .map_err(|e| e.to_string()),
        401 => Err("GraphAxis rejected the token. Check the token in the MCP settings.".into()),
        s => Err(format!("GraphAxis answered HTTP {s}")),
    }
}

/// Respuesta local cuando la ventana no está disponible.
fn fallback(line: &str, reason: &str) -> Option<String> {
    let msg: Value = match serde_json::from_str(line) {
        Ok(v) => v,
        Err(e) => {
            let e = protocol::error(Value::Null, protocol::PARSE_ERROR, e.to_string());
            return Some(e.to_string());
        }
    };
    let answer = |m: &Value| {
        let id = m.get("id")?.clone();
        let method = m.get("method")?.as_str()?;
        Some(match protocol::offline(method, &m["params"]) {
            Some(r) => serde_json::json!({ "jsonrpc": "2.0", "id": id, "result": r }),
            None => protocol::error(id, protocol::INTERNAL, reason),
        })
    };
    match &msg {
        Value::Array(list) => {
            let out: Vec<Value> = list.iter().filter_map(answer).collect();
            (!out.is_empty()).then(|| Value::Array(out).to_string())
        }
        m => answer(m).map(|v| v.to_string()),
    }
}

fn main() {
    let cfg = match configure() {
        Ok(Some(c)) => c,
        Ok(None) => return,
        Err(e) => {
            eprintln!("{e}\n\n{HELP}");
            std::process::exit(2);
        }
    };
    // Conexión directa: un proxy del sistema no debe ver tráfico local.
    let agent: ureq::Agent = ureq::Agent::config_builder()
        .proxy(None)
        .http_status_as_error(false)
        .build()
        .into();
    let mut out = std::io::stdout().lock();
    for line in std::io::stdin().lock().lines() {
        let Ok(line) = line else { break };
        if line.trim().is_empty() {
            continue;
        }
        let reply = match forward(&agent, &cfg, &line) {
            Ok(r) => r,
            Err(e) => fallback(&line, &e),
        };
        if let Some(r) = reply {
            if writeln!(out, "{}", r.trim_end())
                .and_then(|()| out.flush())
                .is_err()
            {
                break;
            }
        }
    }
}
