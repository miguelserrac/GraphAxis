//! Trabajo de auditoría: estado y nota de los hallazgos, notas en los datos y
//! vistas guardadas.

use crate::{history::Applied, state::SharedGraphState};
use graphaxis_core::{
    edit::On,
    view::{column, CameraBookmark, Finding, FindingKind, ReviewStatus, ViewState},
    ColumnType, Error, Graph, Result, Value,
};
use std::{collections::HashMap, sync::Arc};

/// Lo que identifica un hallazgo: su tipo y los elementos implicados.
fn identity(f: &Finding) -> (FindingKind, Vec<u32>, Vec<u32>) {
    let sorted = |v: &[u32]| {
        let mut v = v.to_vec();
        v.sort_unstable();
        v
    };
    (f.kind, sorted(&f.nodes), sorted(&f.edges))
}

/// Si son el mismo hallazgo, aunque hayan cambiado su puntuación o detalles.
pub fn same(a: &Finding, b: &Finding) -> bool {
    a.kind == b.kind && identity(a) == identity(b)
}

/// Identificador de un hallazgo mientras no cambien los datos.
pub fn finding_id(g: &Graph, f: &Finding) -> String {
    let (kind, nodes, edges) = identity(f);
    // FNV-1a: basta para distinguirlos y no depende de la plataforma.
    let mut h = 0xcbf2_9ce4_8422_2325_u64;
    let mut add = |b: &[u8]| {
        for x in b.iter().chain(&[0xff]) {
            h = (h ^ u64::from(*x)).wrapping_mul(0x0100_0000_01b3);
        }
    };
    add(kind.key().as_bytes());
    nodes.iter().for_each(|&u| add(g.id(u).as_bytes()));
    edges.iter().for_each(|&e| add(&e.to_le_bytes()));
    format!("{h:016x}")
}

impl SharedGraphState {
    /// Sustituye los hallazgos de los tipos indicados. Los que vuelven a salir
    /// conservan estado, nota y fijado; los fijados que ya no salen se quedan.
    pub fn replace_findings(&mut self, kinds: &[FindingKind], new: Vec<Finding>) {
        let mut old: HashMap<_, Finding> = HashMap::new();
        self.reviewed.retain(|f| {
            let taken = kinds.contains(&f.kind);
            if taken {
                old.insert(identity(f), f.clone());
            }
            !taken
        });
        self.findings.retain(|f| {
            let taken = kinds.contains(&f.kind);
            if taken {
                old.insert(identity(f), f.clone());
            }
            !taken
        });
        for mut f in new {
            if let Some(x) = old.remove(&identity(&f)) {
                (f.pinned, f.status, f.note) = (x.pinned, x.status, x.note);
            }
            self.findings.push(f);
        }
        let mut left: Vec<Finding> = old.into_values().collect();
        left.sort_by_cached_key(identity);
        for f in left {
            if f.pinned {
                self.findings.push(f);
            } else if f.is_reviewed() {
                self.reviewed.push(f);
            }
        }
    }

    /// Retira los hallazgos de esos tipos, sin perder lo que ya se revisó.
    pub(crate) fn retire_findings(&mut self, kinds: &[FindingKind]) {
        self.replace_findings(kinds, Vec::new());
    }

    pub fn review_finding(&mut self, i: usize, status: ReviewStatus) {
        if let Some(f) = self.findings.get_mut(i) {
            f.status = status;
            self.dirty = true;
            self.analysis_changed();
            self.version += 1;
        }
    }

    pub fn note_finding(&mut self, i: usize, note: &str) {
        if let Some(f) = self.findings.get_mut(i) {
            f.note = note.trim().to_owned();
            self.dirty = true;
            self.analysis_changed();
            self.version += 1;
        }
    }

    /// Escribe la nota de un nodo o arista; vacía, la borra. Pasa por el
    /// historial como cualquier otro cambio de datos.
    pub fn annotate(&mut self, on: On, rows: &[u32], text: &str) -> Result<Applied> {
        let notes: Vec<_> = rows.iter().map(|&r| (on, r, text.to_owned())).collect();
        self.annotate_all(&notes)
    }

    /// Varias notas en un solo paso del historial.
    pub fn annotate_all(&mut self, notes: &[(On, u32, String)]) -> Result<Applied> {
        let (_, a) = self.apply_edit("Editar nota", "Edit note", |e| {
            for (on, row, text) in notes {
                let v = match text.trim() {
                    "" => Value::Null,
                    t => Value::Text(t.to_owned()),
                };
                match e.column_type(*on, column::NOTE) {
                    Some(ColumnType::Text) => {}
                    None => e.add_column(*on, column::NOTE, ColumnType::Text)?,
                    Some(_) => {
                        return Err(Error::invalid(
                            "Los datos ya tienen una columna «note» que no es de texto",
                            "The data already has a \"note\" column that is not text",
                        ))
                    }
                }
                e.set(*on, *row, column::NOTE, &v)?;
            }
            Ok(())
        })?;
        Ok(a)
    }

    /// Guarda la vista actual. Una con el mismo nombre se sustituye.
    pub fn save_view(&mut self, name: &str, center: [f32; 2], zoom: f32) {
        let ids = |g: &Graph, v: &[u32]| v.iter().map(|&u| g.id(u).to_owned()).collect();
        let isolated = match (&self.graph, &self.isolated) {
            (Some(g), Some(v)) => Some(ids(g, v)),
            _ => None,
        };
        let state = ViewState {
            filters: self.filters.clone(),
            style: self.style.clone(),
            isolated,
            map: self.map_mode,
        };
        let old = self.bookmarks.iter().position(|b| b.name == name);
        let b = CameraBookmark {
            name: name.to_owned(),
            center,
            zoom,
            state: Some(Box::new(state)),
            in_report: old.is_some_and(|i| self.bookmarks[i].in_report),
        };
        match old {
            Some(i) => self.bookmarks[i] = b,
            None => self.bookmarks.push(b),
        }
        self.dirty = true;
        self.version += 1;
    }

    /// Recupera una vista y devuelve su encuadre. Un marcador antiguo solo
    /// guarda la cámara del grafo.
    pub fn apply_view(&mut self, i: usize) -> Option<([f32; 2], f32)> {
        let b = self.bookmarks.get(i)?.clone();
        self.checkpoint("Aplicar vista guardada", "Apply saved view");
        self.switch_mode(b.state.as_ref().is_some_and(|v| v.map));
        self.show_view(&b);
        Some((b.center, b.zoom))
    }

    /// Como [`Self::apply_view`], sin dejar rastro en el historial.
    pub fn show_view(&mut self, b: &CameraBookmark) {
        self.map_mode = b.state.as_ref().is_some_and(|v| v.map);
        if let Some(v) = &b.state {
            self.filters = v.filters.clone();
            self.style = v.style.clone();
            self.apply_filters();
            let g = self.graph.as_ref();
            let isolated: Option<Vec<u32>> = v
                .isolated
                .as_ref()
                .zip(g)
                .map(|(v, g)| v.iter().filter_map(|id| g.ids.find(id)).collect());
            self.set_isolated(isolated.filter(|v| !v.is_empty()).map(Arc::new));
        }
        self.version += 1;
    }

    /// Las vistas aíslan nodos por identificador: sigue a los que cambian.
    pub(crate) fn follow_views(&mut self, new: &Graph, forward: &[u32]) {
        let Some(old) = &self.graph else { return };
        let lists = self.bookmarks.iter_mut().filter_map(|b| b.state.as_mut());
        for id in lists.filter_map(|v| v.isolated.as_mut()).flatten() {
            let Some(u) = old.ids.find(id) else { continue };
            if let Some(&w) = forward.get(u as usize).filter(|&&w| w != u32::MAX) {
                if new.id(w) != id {
                    *id = new.id(w).to_owned();
                }
            }
        }
    }
}
