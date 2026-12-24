use std::fmt;

#[derive(Debug)]
pub enum TranslationError {
    DownloadError(String),
    InitError(String),
    TranslationFailed(String),
    TokenizationError(String),
    IoError(std::io::Error),
}

impl fmt::Display for TranslationError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::DownloadError(e) => write!(f, "download failed: {e}"),
            Self::InitError(e) => write!(f, "initialization failed: {e}"),
            Self::TranslationFailed(e) => write!(f, "translation failed: {e}"),
            Self::TokenizationError(e) => write!(f, "tokenization failed: {e}"),
            Self::IoError(e) => write!(f, "IO error: {e}"),
        }
    }
}

impl std::error::Error for TranslationError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::IoError(e) => Some(e),
            _ => None,
        }
    }
}

impl From<std::io::Error> for TranslationError {
    fn from(error: std::io::Error) -> Self {
        Self::IoError(error)
    }
}
