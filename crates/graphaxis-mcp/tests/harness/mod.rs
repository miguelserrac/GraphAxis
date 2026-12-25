//! Servidor de pruebas, con el estado y las órdenes a la vista.
#![allow(dead_code)]

use crossbeam_channel::Receiver;
use graphaxis_mcp::{Hub, McpConfig, McpServer, SharedGraphState, VisualCommand};
use serde_json::{json, Value};
use std::sync::{
    atomic::{AtomicUsize, Ordering},
    Arc,
};

pub struct Harness {
    pub server: McpServer,
    pub hub: Hub,
    pub rx: Receiver<VisualCommand>,
    pub repaints: Arc<AtomicUsize>,
    pub agent: ureq::Agent,
}

pub fn start(token: &str) -> Harness {
    start_with(token, false)
}

/// Servidor con permiso para modificar datos.
pub fn writable() -> Harness {
    start_with("", true)
}

/// Carpeta de configuración propia de las pruebas.
pub fn config_dir() -> &'static std::path::Path {
    static DIR: std::sync::OnceLock<tempfile::TempDir> = std::sync::OnceLock::new();
    DIR.get_or_init(|| {
        let d = tempfile::tempdir().unwrap();
        std::env::set_var("GRAPHAXIS_CONFIG_DIR", d.path());
        d
    })
    .path()
}

pub fn start_with(token: &str, allow_write: bool) -> Harness {
    config_dir();
    let (tx, rx) = crossbeam_channel::unbounded();
    let repaints = Arc::new(AtomicUsize::new(0));
    let r = repaints.clone();
    let hub = Hub {
        state: SharedGraphState::new_shared(),
        commands: tx,
        repaint: Arc::new(move || {
            r.fetch_add(1, Ordering::Relaxed);
        }),
        allow_write: false,
    };
    let cfg = McpConfig {
        port: 0,
        token: token.into(),
        allow_write,
        ..Default::default()
    };
    Harness {
        server: McpServer::start(&cfg, hub.clone()).unwrap(),
        hub,
        rx,
        repaints,
        agent: ureq::Agent::config_builder()
            .proxy(None)
            .http_status_as_error(false)
            .build()
            .into(),
    }
}

impl Harness {
    pub fn url(&self) -> String {
        format!("http://{}/mcp", self.server.addr())
    }

    pub fn post(&self, body: &str, headers: &[(&str, &str)]) -> (u16, String) {
        let mut r = self.agent.post(self.url());
        for (k, v) in headers {
            r = r.header(*k, *v);
        }
        let mut r = r.send(body).unwrap();
        (r.status().as_u16(), r.body_mut().read_to_string().unwrap())
    }

    pub fn rpc(&self, method: &str, params: Value) -> Value {
        let body = json!({ "jsonrpc": "2.0", "id": 7, "method": method, "params": params });
        let (code, text) = self.post(&body.to_string(), &[]);
        assert_eq!(code, 200, "{text}");
        let v: Value = serde_json::from_str(&text).unwrap();
        assert_eq!((&v["jsonrpc"], &v["id"]), (&json!("2.0"), &json!(7)));
        v
    }

    pub fn call(&self, name: &str, args: Value) -> Value {
        let v = self.rpc("tools/call", json!({ "name": name, "arguments": args }));
        let r = &v["result"];
        assert_eq!(r["isError"], json!(false), "{name}: {v}");
        let text = r["content"][0]["text"].as_str().unwrap();
        // Ninguna respuesta puede volcar el grafo entero.
        assert!(text.len() < 60_000, "{name}: {} bytes", text.len());
        assert_eq!(
            serde_json::from_str::<Value>(text).unwrap(),
            r["structuredContent"]
        );
        r["structuredContent"].clone()
    }

    pub fn fails(&self, name: &str, args: Value) -> String {
        let v = self.rpc("tools/call", json!({ "name": name, "arguments": args }));
        assert_eq!(v["result"]["isError"], json!(true), "{v}");
        v["result"]["content"][0]["text"]
            .as_str()
            .unwrap()
            .to_owned()
    }

    pub fn commands(&self) -> Vec<VisualCommand> {
        self.rx.try_iter().collect()
    }
}
