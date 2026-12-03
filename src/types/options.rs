use napi_derive::napi;

/// Default maximum decompressed binary manifest payload size (256 MiB).
pub const DEFAULT_MAX_DECOMPRESSED_SIZE: usize = 256 * 1024 * 1024;

/// Configuration options for manifest parsing.
#[derive(Debug, Clone, Default)]
#[napi(object)]
pub struct ParseOptions {
    /// Verify the decompressed payload SHA-1 against the header hash (default: `true`).
    pub verify_sha1: Option<bool>,
    /// Maximum allowed decompressed payload size in bytes (default: 256 MiB).
    pub max_decompressed_size: Option<u32>,
    /// Embed the full `Chunk` object inside every `ChunkPart` (default: `false`).
    pub include_chunk_in_parts: Option<bool>,
    /// Build and return the `chunkLookup` GUID-to-index map on `ChunkDataList` (default: `false`).
    pub include_chunk_lookup: Option<bool>,
}

/// Concrete resolved parsing options.
#[derive(Debug, Clone, Copy)]
pub struct ResolvedParseOptions {
    pub verify_sha1: bool,
    pub max_decompressed_size: usize,
    pub include_chunk_in_parts: bool,
    pub include_chunk_lookup: bool,
}

impl Default for ResolvedParseOptions {
    fn default() -> Self {
        Self {
            verify_sha1: true,
            max_decompressed_size: DEFAULT_MAX_DECOMPRESSED_SIZE,
            include_chunk_in_parts: false,
            include_chunk_lookup: false,
        }
    }
}

impl ParseOptions {
    /// Resolves optional JS/Rust fields into concrete defaults.
    pub fn resolve(opt: Option<ParseOptions>) -> ResolvedParseOptions {
        let opt = opt.unwrap_or_default();
        ResolvedParseOptions {
            verify_sha1: opt.verify_sha1.unwrap_or(true),
            max_decompressed_size: opt
                .max_decompressed_size
                .map(|v| v as usize)
                .unwrap_or(DEFAULT_MAX_DECOMPRESSED_SIZE),
            include_chunk_in_parts: opt.include_chunk_in_parts.unwrap_or(false),
            include_chunk_lookup: opt.include_chunk_lookup.unwrap_or(false),
        }
    }
}
