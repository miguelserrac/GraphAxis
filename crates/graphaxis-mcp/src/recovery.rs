//! Copias de recuperación en la carpeta de configuración.
//!
//! Cada ventana mantiene bloqueado un archivo propio mientras vive. Si al
//! arrancar hay una copia cuyo archivo nadie bloquea, su sesión terminó mal.

use crate::config::config_dir;
use graphaxis_core::Result;
use serde::{Deserialize, Serialize};
use std::{
    fs::File,
    path::{Path, PathBuf},
};

/// Copias descartadas a propósito que se conservan como máximo.
const MAX_DISCARDED: usize = 10;

/// Datos que acompañan a una copia.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Info {
    pub name: String,
    /// Archivo de proyecto original, si lo había.
    pub path: Option<PathBuf>,
    /// Segundos epoch.
    pub saved_at: i64,
    pub nodes: usize,
    pub edges: usize,
    /// Sustituida a petición de un cliente MCP, no por un cierre inesperado.
    #[serde(default)]
    pub discarded: bool,
}

#[derive(Clone, Debug)]
pub struct Copy {
    pub file: PathBuf,
    pub info: Info,
}

impl Copy {
    pub fn remove(&self) {
        remove(&self.file);
    }
}

/// Borra una copia con todo lo que la acompaña.
pub fn remove(file: &Path) {
    // Si alguno ya no existe no queda nada que borrar.
    let _ = std::fs::remove_file(file);
    let _ = std::fs::remove_file(file.with_extension("json"));
    let _ = std::fs::remove_file(file.with_extension("lock"));
}

pub fn folder() -> PathBuf {
    config_dir().join("recovery")
}

/// Escribe la descripción junto a la copia, también de forma atómica.
pub fn describe(file: &Path, info: &Info) -> Result<()> {
    let tmp = file.with_extension("json.tmp");
    std::fs::write(&tmp, serde_json::to_vec(info)?)?;
    std::fs::rename(&tmp, file.with_extension("json"))?;
    Ok(())
}

/// Sesión de la ventana actual. Mantiene el bloqueo hasta que se suelta.
pub struct Session {
    file: PathBuf,
    _lock: File,
}

impl Session {
    pub fn start() -> Option<Self> {
        Self::start_in(&folder())
    }

    fn start_in(dir: &Path) -> Option<Self> {
        std::fs::create_dir_all(dir).ok()?;
        (0..1000u32).find_map(|i| {
            let file = dir.join(format!("session-{}-{i}.graphaxis", std::process::id()));
            // Un identificador de proceso reutilizado puede tener copia previa.
            if file.exists() {
                return None;
            }
            let lock = File::create_new(file.with_extension("lock")).ok()?;
            lock.try_lock().ok()?;
            Some(Self { file, _lock: lock })
        })
    }

    pub fn file(&self) -> &Path {
        &self.file
    }

    /// Borra la copia: el trabajo está guardado o se ha descartado.
    pub fn clear(&self) {
        let _ = std::fs::remove_file(&self.file);
        let _ = std::fs::remove_file(self.file.with_extension("json"));
    }

    /// Cierre normal de la ventana.
    pub fn finish(self) {
        let Self { file, _lock } = self;
        drop(_lock);
        remove(&file);
    }
}

/// Copias disponibles, de la más reciente a la más antigua.
pub fn list() -> Vec<Copy> {
    list_in(&folder())
}

fn list_in(dir: &Path) -> Vec<Copy> {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return Vec::new();
    };
    let mut v = Vec::new();
    for lock_or_copy in entries.flatten().map(|e| e.path()) {
        let ext = lock_or_copy.extension().and_then(|e| e.to_str());
        if ext == Some("lock") {
            let orphan = !lock_or_copy.with_extension("graphaxis").exists();
            if orphan && !in_use(&lock_or_copy) {
                let _ = std::fs::remove_file(&lock_or_copy);
            }
            continue;
        }
        if ext != Some("graphaxis") || in_use(&lock_or_copy.with_extension("lock")) {
            continue;
        }
        let info = std::fs::read(lock_or_copy.with_extension("json"))
            .ok()
            .and_then(|b| serde_json::from_slice(&b).ok());
        if let Some(info) = info {
            v.push(Copy {
                file: lock_or_copy,
                info,
            });
        }
    }
    v.sort_by_key(|c: &Copy| std::cmp::Reverse(c.info.saved_at));
    v
}

fn in_use(lock: &Path) -> bool {
    match File::open(lock) {
        // Se suelta al salir de la función.
        Ok(f) => f.try_lock().is_err(),
        Err(_) => false,
    }
}

/// Archivo para una copia descartada; elimina las más antiguas si sobran.
pub fn discarded(at: i64) -> Option<PathBuf> {
    let dir = folder();
    std::fs::create_dir_all(&dir).ok()?;
    let old = list_in(&dir).into_iter().filter(|c| c.info.discarded);
    old.skip(MAX_DISCARDED - 1).for_each(|c| c.remove());
    (0..1000u32)
        .map(|i| dir.join(format!("discarded-{at}-{i}.graphaxis")))
        .find(|p| !p.exists())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn info(name: &str, at: i64) -> Info {
        Info {
            name: name.into(),
            path: None,
            saved_at: at,
            nodes: 1,
            edges: 0,
            discarded: false,
        }
    }

    #[test]
    fn only_dead_sessions_are_offered() {
        let dir = tempfile::tempdir().unwrap();
        let live = Session::start_in(dir.path()).unwrap();
        std::fs::write(live.file(), "{}").unwrap();
        describe(live.file(), &info("viva", 5)).unwrap();
        // Una sesión muerta deja su archivo de bloqueo sin dueño.
        for (name, at) in [("vieja", 1), ("nueva", 9)] {
            let f = dir.path().join(format!("session-{name}.graphaxis"));
            std::fs::write(&f, "{}").unwrap();
            std::fs::write(f.with_extension("lock"), "").unwrap();
            describe(&f, &info(name, at)).unwrap();
        }
        std::fs::write(dir.path().join("session-huerfana.lock"), "").unwrap();
        let found = list_in(dir.path());
        let names: Vec<&str> = found.iter().map(|c| c.info.name.as_str()).collect();
        assert_eq!(names, ["nueva", "vieja"]);
        assert!(!dir.path().join("session-huerfana.lock").exists());
        found.iter().for_each(Copy::remove);
        live.finish();
        assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 0);
    }
}
