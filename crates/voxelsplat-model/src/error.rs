//! Errors of loading and rendering a model.

use std::fmt;

#[derive(Debug, Clone, PartialEq)]
pub enum ModelError {
    /// The bytes are not a readable glTF 2.0 file.
    Format(String),
    /// A buffer or image the file refers to could not be supplied.
    Missing(String),
    /// The file uses a feature this loader does not read.
    Unsupported(String),
    /// The settings name something the model does not have, or hold a bad value.
    Settings(String),
    /// The renderer refused the scene.
    Render(String),
}

impl fmt::Display for ModelError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Format(m) => write!(f, "invalid glTF: {m}"),
            Self::Missing(m) => write!(f, "missing data: {m}"),
            Self::Unsupported(m) => write!(f, "unsupported: {m}"),
            Self::Settings(m) => write!(f, "settings: {m}"),
            Self::Render(m) => write!(f, "render: {m}"),
        }
    }
}

impl std::error::Error for ModelError {}

pub(crate) fn format_err(message: impl Into<String>) -> ModelError {
    ModelError::Format(message.into())
}
