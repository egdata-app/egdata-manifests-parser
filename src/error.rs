pub use thiserror::Error;

#[derive(Debug, Error)]
pub enum ManifestError {
    #[error("I/O: {0}")]
    Io(#[from] std::io::Error),

    #[error("zlib inflate error: {0}")]
    Inflate(String),

    #[error("invalid data: {0}")]
    Invalid(String),

    #[error("unexpected EOF: {0}")]
    UnexpectedEof(String),

    #[error("decompressed size ({actual} bytes) exceeds limit ({limit} bytes)")]
    SizeLimitExceeded { limit: usize, actual: usize },

    #[error("encrypted manifests are not supported")]
    EncryptedManifest,

    #[error("SHA-1 mismatch: expected {expected}, got {actual}")]
    Sha1Mismatch { expected: String, actual: String },

    #[error("JSON: {0}")]
    Json(#[from] serde_json::Error),

    #[error("hex: {0}")]
    Hex(#[from] hex::FromHexError),
}

impl AsRef<str> for ManifestError {
    fn as_ref(&self) -> &str {
        match self {
            ManifestError::Io(_) => "I/O error",
            ManifestError::Inflate(_) => "zlib inflate error",
            ManifestError::Invalid(_) => "invalid data",
            ManifestError::UnexpectedEof(_) => "unexpected EOF",
            ManifestError::SizeLimitExceeded { .. } => "decompressed size limit exceeded",
            ManifestError::EncryptedManifest => "encrypted manifests are not supported",
            ManifestError::Sha1Mismatch { .. } => "SHA-1 mismatch",
            ManifestError::Json(_) => "JSON error",
            ManifestError::Hex(_) => "hex error",
        }
    }
}
