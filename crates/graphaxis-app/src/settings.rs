//! Preferencias del usuario, independientes del proyecto.

use graphaxis_core::view::Lang;
use graphaxis_mcp::config::config_dir;
use serde::{Deserialize, Serialize};
use std::path::PathBuf;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    pub lang: Lang,
    pub dark: bool,
    /// Color de acento; `None` es el monocromo.
    pub accent: Option<[u8; 3]>,
    pub scale: f32,
    /// Semilla de los proyectos nuevos.
    pub seed: u64,
    /// Incluye los datos en el proyecto en lugar de solo la ruta de origen.
    pub embed_data: bool,
    pub inspector_open: bool,
    pub drawer_open: bool,
    pub recent: Vec<PathBuf>,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            lang: Lang::Es,
            dark: true,
            accent: None,
            scale: 1.0,
            seed: 42,
            embed_data: true,
            inspector_open: true,
            drawer_open: true,
            recent: Vec::new(),
        }
    }
}

impl Settings {
    fn path() -> PathBuf {
        config_dir().join("settings.json")
    }

    pub fn load() -> Self {
        let s: Self = std::fs::read(Self::path())
            .ok()
            .and_then(|b| serde_json::from_slice(&b).ok())
            .unwrap_or_default();
        Self {
            scale: s.scale.clamp(0.75, 2.0),
            ..s
        }
    }

    pub fn save(&self) -> std::io::Result<()> {
        std::fs::create_dir_all(config_dir())?;
        std::fs::write(Self::path(), serde_json::to_vec_pretty(self)?)
    }

    pub fn remember(&mut self, p: &std::path::Path) {
        self.recent.retain(|r| r != p);
        self.recent.insert(0, p.to_owned());
        self.recent.truncate(8);
    }
}
