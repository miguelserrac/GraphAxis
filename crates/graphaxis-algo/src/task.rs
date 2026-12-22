//! Progreso y cancelación compartidos con la interfaz.

use graphaxis_core::{view::Lang, Msg};
use std::sync::{
    atomic::{AtomicBool, AtomicU32, Ordering},
    Arc,
};

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum AlgoError {
    Cancelled,
    Invalid(Msg),
}

impl std::fmt::Display for AlgoError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Cancelled => f.write_str("Calculation cancelled"),
            Self::Invalid(m) => m.fmt(f),
        }
    }
}

impl std::error::Error for AlgoError {}

impl AlgoError {
    /// Descripción en el idioma indicado.
    pub fn text(&self, l: Lang) -> String {
        match self {
            Self::Cancelled => l.t("Cálculo cancelado", "Calculation cancelled").into(),
            Self::Invalid(m) => m.get(l).into(),
        }
    }
}

pub type AlgoResult<T> = Result<T, AlgoError>;

pub(crate) fn invalid<T>(es: &str, en: &str) -> AlgoResult<T> {
    Err(AlgoError::Invalid(Msg::new(es, en)))
}

/// Seguimiento de un cálculo en segundo plano.
#[derive(Debug, Default)]
pub struct Task {
    cancel: Arc<AtomicBool>,
    /// Progreso en tantos por mil.
    progress: AtomicU32,
}

impl Task {
    pub fn cancel(&self) {
        self.cancel.store(true, Ordering::Relaxed);
    }

    pub fn is_cancelled(&self) -> bool {
        self.cancel.load(Ordering::Relaxed)
    }

    /// Subtarea que comparte la cancelación pero no el progreso.
    pub(crate) fn sub(&self) -> Self {
        Self {
            cancel: self.cancel.clone(),
            progress: AtomicU32::new(0),
        }
    }

    /// Fracción completada en `[0, 1]`.
    pub fn progress(&self) -> f32 {
        self.progress.load(Ordering::Relaxed) as f32 / 1000.0
    }

    pub(crate) fn set(&self, done: usize, total: usize) {
        let p = (done * 1000 / total.max(1)) as u32;
        self.progress.fetch_max(p.min(1000), Ordering::Relaxed);
    }

    /// Interrumpe el algoritmo si se ha pedido la cancelación.
    pub(crate) fn check(&self) -> AlgoResult<()> {
        if self.is_cancelled() {
            Err(AlgoError::Cancelled)
        } else {
            Ok(())
        }
    }
}
