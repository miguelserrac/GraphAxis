//! Configuración persistente del servidor, compartida con el puente stdio.

use serde::{Deserialize, Serialize};
use std::path::PathBuf;

pub const DEFAULT_PORT: u16 = 47841;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct McpConfig {
    pub enabled: bool,
    pub port: u16,
    /// Token Bearer; vacío equivale a no exigir autenticación.
    pub token: String,
    /// Los clientes pueden modificar datos y escribir archivos.
    pub allow_write: bool,
}

impl Default for McpConfig {
    fn default() -> Self {
        Self {
            enabled: true,
            port: DEFAULT_PORT,
            token: String::new(),
            allow_write: false,
        }
    }
}

/// Carpeta de configuración del usuario para GraphAxis.
pub fn config_dir() -> PathBuf {
    let var = |k: &str| {
        std::env::var_os(k)
            .filter(|v| !v.is_empty())
            .map(PathBuf::from)
    };
    var("GRAPHAXIS_CONFIG_DIR").unwrap_or_else(|| {
        var("APPDATA")
            .or_else(|| var("XDG_CONFIG_HOME"))
            .or_else(|| var("HOME").map(|h| h.join(".config")))
            .unwrap_or_else(std::env::temp_dir)
            .join("GraphAxis")
    })
}

impl McpConfig {
    fn path() -> PathBuf {
        config_dir().join("mcp.json")
    }

    /// Lee la configuración guardada; si falta o está dañada, usa los valores por defecto.
    pub fn load() -> Self {
        std::fs::read(Self::path())
            .ok()
            .and_then(|b| serde_json::from_slice(&b).ok())
            .unwrap_or_default()
    }

    pub fn save(&self) -> std::io::Result<()> {
        std::fs::create_dir_all(config_dir())?;
        std::fs::write(Self::path(), serde_json::to_vec_pretty(self)?)
    }

    pub fn url(&self) -> String {
        format!("http://127.0.0.1:{}/mcp", self.port)
    }

    /// Fragmento de configuración para clientes con transporte HTTP.
    pub fn http_snippet(&self) -> String {
        let mut server = serde_json::json!({ "type": "http", "url": self.url() });
        if !self.token.is_empty() {
            server["headers"] =
                serde_json::json!({ "Authorization": format!("Bearer {}", self.token) });
        }
        pretty(server)
    }

    /// Fragmento de configuración para clientes con transporte stdio.
    pub fn stdio_snippet(&self, bridge: &std::path::Path) -> String {
        pretty(serde_json::json!({ "command": bridge.to_string_lossy(), "args": [] }))
    }
}

fn pretty(server: serde_json::Value) -> String {
    let v = serde_json::json!({ "mcpServers": { "graphaxis": server } });
    serde_json::to_string_pretty(&v).unwrap_or_default()
}
