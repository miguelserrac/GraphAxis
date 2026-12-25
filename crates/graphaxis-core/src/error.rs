use crate::view::Lang;
use thiserror::Error;

/// Mensaje en los dos idiomas de la aplicación.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Msg {
    pub es: String,
    pub en: String,
}

impl Msg {
    pub fn new(es: impl Into<String>, en: impl Into<String>) -> Self {
        Self {
            es: es.into(),
            en: en.into(),
        }
    }

    pub fn get(&self, l: Lang) -> &str {
        l.t(&self.es, &self.en)
    }
}

impl std::fmt::Display for Msg {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.en)
    }
}

pub type Result<T> = std::result::Result<T, Error>;

/// Error de cualquier operación de datos o de entrada/salida.
#[derive(Debug, Error)]
pub enum Error {
    #[error("I/O: {0}")]
    Io(#[from] std::io::Error),
    #[error("CSV: {0}")]
    Csv(#[from] csv::Error),
    #[error("JSON: {0}")]
    Json(#[from] serde_json::Error),
    #[error("Parquet: {0}")]
    Parquet(#[from] parquet::errors::ParquetError),
    #[error("Arrow: {0}")]
    Arrow(#[from] arrow_schema::ArrowError),
    #[error("SQLite: {0}")]
    Sqlite(#[from] rusqlite::Error),
    #[error("XML: {0}")]
    Xml(String),
    #[error("{0}")]
    Invalid(Msg),
}

impl Error {
    pub fn invalid(es: impl Into<String>, en: impl Into<String>) -> Self {
        Self::Invalid(Msg::new(es, en))
    }

    /// Descripción en el idioma indicado.
    pub fn text(&self, l: Lang) -> String {
        match self {
            Self::Invalid(m) => m.get(l).to_owned(),
            Self::Io(e) => format!("{}: {e}", l.t("E/S", "I/O")),
            e => e.to_string(),
        }
    }
}

macro_rules! xml_error {
    ($($t:ty),*) => {$(
        impl From<$t> for Error {
            fn from(e: $t) -> Self {
                Self::Xml(e.to_string())
            }
        }
    )*};
}
xml_error!(
    quick_xml::Error,
    quick_xml::events::attributes::AttrError,
    quick_xml::encoding::EncodingError,
    quick_xml::escape::EscapeError
);
