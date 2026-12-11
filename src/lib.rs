pub mod error;
pub mod parser;
pub mod types;

pub use types::chunk::{Chunk, ChunkDataList, ChunkPart};
pub use types::custom_fields::CustomFields;
pub use types::encrypted_data::{CipherHeader, EncryptedData};
pub use types::file::{EFileMetaFlags, FileManifest, FileManifestList};
pub use types::header::ManifestHeader;
pub use types::manifest::{Manifest, ManifestSummary};
pub use types::meta::ManifestMeta;
pub use types::options::{DEFAULT_MAX_DECOMPRESSED_SIZE, ParseOptions, ResolvedParseOptions};

use std::{
    borrow::Cow,
    collections::{BTreeSet, HashMap},
    fs,
    path::Path,
};

use error::ManifestError;
use log::{debug, info, warn};
use miniz_oxide::inflate::{TINFLStatus, decompress_to_vec_zlib_with_limit};
use napi::bindgen_prelude::Buffer;
use napi_derive::napi;
use parser::reader::SliceReader;
use sha1::{Digest, Sha1};
use tokio::fs as tokio_fs;
use types::json_manifest::{JsonManifest, is_json_manifest};

/// Reads and parses a manifest file synchronously with default options.
pub fn load(path: impl AsRef<Path>) -> Result<Manifest, ManifestError> {
    load_with_options(path, ResolvedParseOptions::default())
}

/// Reads and parses a manifest file synchronously with custom options.
pub fn load_with_options(
    path: impl AsRef<Path>,
    options: ResolvedParseOptions,
) -> Result<Manifest, ManifestError> {
    let buf = fs::read(&path)?;
    process_manifest_data(&buf, &options)
}

/// Reads and parses a manifest file asynchronously on a blocking worker thread.
pub async fn load_async(path: impl AsRef<Path>) -> Result<Manifest, ManifestError> {
    load_async_with_options(path, ResolvedParseOptions::default()).await
}

/// Reads and parses a manifest file asynchronously with custom options.
pub async fn load_async_with_options(
    path: impl AsRef<Path>,
    options: ResolvedParseOptions,
) -> Result<Manifest, ManifestError> {
    let buf = tokio_fs::read(&path).await?;
    tokio::task::spawn_blocking(move || process_manifest_data(&buf, &options))
        .await
        .map_err(|e| ManifestError::Invalid(format!("async worker task failed: {}", e)))?
}

/// Parses a manifest from an in-memory byte slice with default options.
pub fn parse_buffer(buf: &[u8]) -> Result<Manifest, ManifestError> {
    process_manifest_data(buf, &ResolvedParseOptions::default())
}

/// Parses a manifest from an in-memory byte slice with custom options.
pub fn parse_buffer_with_options(
    buf: &[u8],
    options: ResolvedParseOptions,
) -> Result<Manifest, ManifestError> {
    process_manifest_data(buf, &options)
}

/// Reads and summarizes a manifest file synchronously.
pub fn load_summary(
    path: impl AsRef<Path>,
    options: ResolvedParseOptions,
) -> Result<ManifestSummary, ManifestError> {
    let buf = fs::read(&path)?;
    process_manifest_summary(&buf, &options)
}

/// Reads and summarizes a manifest file asynchronously.
pub async fn load_summary_async(
    path: impl AsRef<Path>,
    options: ResolvedParseOptions,
) -> Result<ManifestSummary, ManifestError> {
    let buf = tokio_fs::read(&path).await?;
    tokio::task::spawn_blocking(move || process_manifest_summary(&buf, &options))
        .await
        .map_err(|e| ManifestError::Invalid(format!("async worker task failed: {}", e)))?
}

/// Summarizes a manifest from an in-memory byte slice.
pub fn parse_buffer_summary(
    buf: &[u8],
    options: ResolvedParseOptions,
) -> Result<ManifestSummary, ManifestError> {
    process_manifest_summary(buf, &options)
}

fn process_manifest_summary(
    buf: &[u8],
    options: &ResolvedParseOptions,
) -> Result<ManifestSummary, ManifestError> {
    let summary_opts = ResolvedParseOptions {
        include_chunk_in_parts: false,
        include_chunk_lookup: false,
        ..*options
    };
    let manifest = process_manifest_data(buf, &summary_opts)?;

    let mut tag_set = BTreeSet::new();
    let file_count = if let Some(file_list) = &manifest.file_list {
        for file in &file_list.file_manifest_list {
            for tag in &file.install_tags {
                if !tag.is_empty() {
                    tag_set.insert(tag.clone());
                }
            }
        }
        file_list.count
    } else {
        0
    };

    let chunk_count = manifest.chunk_list.as_ref().map(|c| c.count).unwrap_or(0);
    let is_compressed = manifest.header.is_compressed;
    let is_encrypted = manifest.header.is_encrypted;

    Ok(ManifestSummary {
        format: manifest.format,
        header: manifest.header,
        meta: manifest.meta,
        custom_fields: manifest.custom_fields,
        chunk_count,
        file_count,
        download_size: manifest.download_size,
        install_size: manifest.install_size,
        install_tags: tag_set.into_iter().collect(),
        is_compressed,
        is_encrypted,
        is_manifest_encrypted: manifest.is_manifest_encrypted,
        sha1_verified: manifest.sha1_verified,
    })
}

fn process_manifest_data(
    buf: &[u8],
    options: &ResolvedParseOptions,
) -> Result<Manifest, ManifestError> {
    if is_json_manifest(buf) {
        info!("Detected JSON manifest format");
        let mut json_bytes = buf;
        if json_bytes.starts_with(&[0xEF, 0xBB, 0xBF]) {
            json_bytes = &json_bytes[3..];
        }
        let json_str = std::str::from_utf8(json_bytes).map_err(|e| {
            ManifestError::Invalid(format!("invalid UTF-8 in JSON manifest: {}", e))
        })?;
        let json_manifest = JsonManifest::parse(json_str)?;
        return json_manifest.to_manifest(buf, options);
    }

    info!("Processing as binary manifest format");
    let mut rdr = SliceReader::new(buf);
    let header = ManifestHeader::read(&mut rdr)?;

    let payload_size = if header.is_compressed {
        header.data_size_compressed as usize
    } else {
        header.data_size_uncompressed as usize
    };
    let payload_raw = rdr.read_slice(payload_size)?;

    let payload: Cow<'_, [u8]> = if header.is_compressed {
        let declared_uncompressed = header.data_size_uncompressed as usize;
        if declared_uncompressed > options.max_decompressed_size {
            return Err(ManifestError::SizeLimitExceeded {
                limit: options.max_decompressed_size,
                actual: declared_uncompressed,
            });
        }

        let decompressed =
            decompress_to_vec_zlib_with_limit(payload_raw, options.max_decompressed_size).map_err(
                |e| match e.status {
                    TINFLStatus::HasMoreOutput => ManifestError::SizeLimitExceeded {
                        limit: options.max_decompressed_size,
                        actual: declared_uncompressed.max(options.max_decompressed_size + 1),
                    },
                    _ => ManifestError::Inflate(e.to_string()),
                },
            )?;

        debug!("Decompressed payload: {} bytes", decompressed.len());
        Cow::Owned(decompressed)
    } else {
        Cow::Borrowed(payload_raw)
    };

    let actual_sha = hex::encode(Sha1::digest(payload.as_ref()));
    let sha1_verified = actual_sha == header.sha1_hash;
    if !sha1_verified {
        if options.verify_sha1 {
            return Err(ManifestError::Sha1Mismatch {
                expected: header.sha1_hash.clone(),
                actual: actual_sha,
            });
        }
        warn!(
            "Payload SHA-1 mismatch (expected {}, got {})",
            header.sha1_hash, actual_sha
        );
    }

    let mut cur = SliceReader::new(payload.as_ref());

    let meta = ManifestMeta::read(&mut cur)?;
    let (chunk_list, guid_map) = ChunkDataList::read(&mut cur, options.include_chunk_lookup)?;
    let file_list = FileManifestList::read(
        &mut cur,
        &guid_map,
        &chunk_list.elements,
        options.include_chunk_in_parts,
    )?;

    let custom_fields = if cur.remaining() >= 4 {
        CustomFields::read(&mut cur)?
    } else {
        HashMap::new()
    };

    let encrypted_data =
        if header.version >= 24 && header.encryption_secret_id.is_some() && cur.remaining() >= 5 {
            Some(EncryptedData::read(&mut cur)?)
        } else {
            None
        };
    let is_manifest_encrypted = encrypted_data.as_ref().is_some_and(|e| e.payload_size > 0);

    let mut download_size: i64 = 0;
    for chunk in &chunk_list.elements {
        download_size = download_size
            .checked_add(chunk.file_size)
            .ok_or_else(|| ManifestError::Invalid("download_size overflow".to_string()))?;
    }

    let mut install_size: i64 = 0;
    for file in &file_list.file_manifest_list {
        install_size = install_size
            .checked_add(file.file_size)
            .ok_or_else(|| ManifestError::Invalid("install_size overflow".to_string()))?;
    }

    Ok(Manifest {
        format: "binary".to_string(),
        header,
        meta: Some(meta),
        chunk_list: Some(chunk_list),
        file_list: Some(file_list),
        custom_fields,
        encrypted_data,
        download_size,
        install_size,
        is_manifest_encrypted,
        sha1_verified,
    })
}

fn to_napi_err(err: ManifestError) -> napi::Error {
    napi::Error::from_reason(err.to_string())
}

/// Parse an Epic Games manifest file synchronously.
#[napi]
pub fn parse_manifest_sync(path: String, options: Option<ParseOptions>) -> napi::Result<Manifest> {
    let resolved = ParseOptions::resolve(options);
    load_with_options(path, resolved).map_err(to_napi_err)
}

/// Parse an Epic Games manifest file asynchronously.
#[napi]
pub async fn parse_manifest_async(
    path: String,
    options: Option<ParseOptions>,
) -> napi::Result<Manifest> {
    let resolved = ParseOptions::resolve(options);
    load_async_with_options(path, resolved)
        .await
        .map_err(to_napi_err)
}

/// Parse manifest data synchronously from an in-memory Buffer.
#[napi]
pub fn parse_manifest_buffer(
    buffer: Buffer,
    options: Option<ParseOptions>,
) -> napi::Result<Manifest> {
    let resolved = ParseOptions::resolve(options);
    parse_buffer_with_options(buffer.as_ref(), resolved).map_err(to_napi_err)
}

/// Parse manifest data asynchronously from an in-memory Buffer without blocking the event loop.
#[napi]
pub async fn parse_manifest_buffer_async(
    buffer: Buffer,
    options: Option<ParseOptions>,
) -> napi::Result<Manifest> {
    let data = buffer.to_vec();
    let resolved = ParseOptions::resolve(options);
    tokio::task::spawn_blocking(move || process_manifest_data(&data, &resolved))
        .await
        .map_err(|e| napi::Error::from_reason(format!("async worker task failed: {}", e)))?
        .map_err(to_napi_err)
}

/// Parse a lightweight manifest summary from a file path synchronously.
#[napi]
pub fn parse_manifest_summary_sync(
    path: String,
    options: Option<ParseOptions>,
) -> napi::Result<ManifestSummary> {
    let resolved = ParseOptions::resolve(options);
    load_summary(path, resolved).map_err(to_napi_err)
}

/// Parse a lightweight manifest summary from a file path asynchronously.
#[napi]
pub async fn parse_manifest_summary_async(
    path: String,
    options: Option<ParseOptions>,
) -> napi::Result<ManifestSummary> {
    let resolved = ParseOptions::resolve(options);
    load_summary_async(path, resolved)
        .await
        .map_err(to_napi_err)
}

/// Parse a lightweight manifest summary synchronously from an in-memory Buffer.
#[napi]
pub fn parse_manifest_buffer_summary(
    buffer: Buffer,
    options: Option<ParseOptions>,
) -> napi::Result<ManifestSummary> {
    let resolved = ParseOptions::resolve(options);
    parse_buffer_summary(buffer.as_ref(), resolved).map_err(to_napi_err)
}

/// Parse a lightweight manifest summary asynchronously from an in-memory Buffer.
#[napi]
pub async fn parse_manifest_buffer_summary_async(
    buffer: Buffer,
    options: Option<ParseOptions>,
) -> napi::Result<ManifestSummary> {
    let data = buffer.to_vec();
    let resolved = ParseOptions::resolve(options);
    tokio::task::spawn_blocking(move || process_manifest_summary(&data, &resolved))
        .await
        .map_err(|e| napi::Error::from_reason(format!("async worker task failed: {}", e)))?
        .map_err(to_napi_err)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    #[test]
    fn test_parse_small_manifest() {
        let manifest_path = PathBuf::from("test-manifests/valid-small.manifest");
        let manifest = load(&manifest_path).expect("Failed to load small manifest");

        assert_eq!(manifest.format, "binary");
        assert!(manifest.sha1_verified);
        assert_eq!(manifest.header.version, 17);
        assert!(manifest.header.is_compressed);
        assert!(!manifest.header.is_encrypted);

        let meta = manifest.meta.expect("Meta should be present");
        assert_eq!(meta.app_name, "525aa0efd70f4399b9f64bcd2a5b38c7");
        assert_eq!(meta.build_version, "1.5.1");

        let chunks = manifest.chunk_list.expect("Chunk list should be present");
        assert_eq!(chunks.count, 350);
        assert_eq!(chunks.elements.len(), 350);
        assert!(chunks.chunk_lookup.is_none());

        let files = manifest.file_list.expect("File list should be present");
        assert_eq!(files.count, 126);
        assert_eq!(files.file_manifest_list.len(), 126);
        assert!(manifest.download_size > 0);
        assert!(manifest.install_size >= manifest.download_size);
    }

    #[test]
    fn test_parse_json_manifest() {
        let manifest = load("test-manifests/valid-json-format.manifest")
            .expect("JSON manifest parsing should succeed");

        assert_eq!(manifest.format, "json");
        assert!(manifest.sha1_verified);
        assert_eq!(manifest.header.version, 13);

        let meta = manifest.meta.expect("Metadata should be parsed");
        assert!(!meta.is_file_data);
        assert_eq!(meta.app_name, "32dbb6444ce14e9198129b746c0d056f");
        assert_eq!(meta.build_version, "1.4.30.0");
        assert_eq!(meta.launch_exe, "TheFalconeer.exe");

        let chunks = manifest.chunk_list.expect("Chunk list should be parsed");
        assert_eq!(chunks.count, 1172);

        let files = manifest.file_list.expect("File list should be parsed");
        assert_eq!(files.count, 92);
        assert_eq!(
            files.file_manifest_list[0].filename,
            "MonoBleedingEdge/EmbedRuntime/mono-2.0-bdwgc.dll"
        );
        // 3 * 1 MiB (1048576) + 773632 ("000206011000") = 3,919,360 bytes
        assert_eq!(files.file_manifest_list[0].file_size, 3_919_360);
        assert!(manifest.download_size > 0);
        assert!(manifest.install_size > manifest.download_size);
    }

    #[test]
    fn test_parse_missing_install_size_json_manifest() {
        let manifest = load("test-manifests/missing-install-size.manifest")
            .expect("missing-install-size JSON manifest should parse");

        assert_eq!(manifest.format, "json");
        assert!(manifest.header.version > 0);
        assert!(manifest.download_size > 0);
        assert!(manifest.install_size > 0);
        assert!(manifest.download_size <= manifest.install_size);
    }

    #[test]
    fn test_corrupted_large_no_10k_desync() {
        let manifest = load("test-manifests/corrupted-large.manifest")
            .expect("corrupted-large.manifest should parse cleanly without desync");

        assert!(manifest.sha1_verified);
        let chunks = manifest.chunk_list.expect("chunks");
        assert_eq!(chunks.count, 110_731);

        let files = manifest.file_list.expect("files");
        assert_eq!(files.count, 84);
        assert_eq!(files.file_manifest_list.len(), 84);

        // Previously 79 of 84 files were dropped with file_size == 0 due to the 10k chunk limit.
        let empty_files = files
            .file_manifest_list
            .iter()
            .filter(|f| f.file_size == 0)
            .count();
        assert_eq!(empty_files, 0, "no files should be dropped");
        assert!(
            manifest.install_size > 100_000_000_000,
            "install_size should exceed 100 GB, got {}",
            manifest.install_size
        );
        assert!(files.file_manifest_list[0].md5_hash.is_some());
        assert!(files.file_manifest_list[0].sha256_hash.is_some());
    }

    #[test]
    fn test_truncated_recoverable_no_10k_desync() {
        let manifest = load("test-manifests/truncated-recoverable.manifest")
            .expect("truncated-recoverable.manifest should parse cleanly without desync");

        assert!(manifest.sha1_verified);
        let chunks = manifest.chunk_list.expect("chunks");
        assert_eq!(chunks.count, 24_094);

        let files = manifest.file_list.expect("files");
        assert_eq!(files.count, 90);
        let empty_files = files
            .file_manifest_list
            .iter()
            .filter(|f| f.file_size == 0)
            .count();
        assert_eq!(empty_files, 0, "no files should be dropped");
        assert!(
            manifest.install_size > 20_000_000_000,
            "install_size should exceed 20 GB, got {}",
            manifest.install_size
        );
    }

    #[test]
    fn test_ds2_v24_manifest() {
        let raw_bytes = fs::read("test-manifests/ds2.manifest").expect("read ds2.manifest");
        let manifest = parse_buffer(&raw_bytes).expect("ds2.manifest should parse");

        assert_eq!(manifest.header.header_size, 73);
        assert_eq!(manifest.header.version, 24);
        assert!(manifest.header.is_encrypted);
        assert!(manifest.header.encryption_secret_id.is_some());
        assert_eq!(
            manifest.header.encryption_auth_tag.as_deref(),
            Some(hex::encode(&raw_bytes[57..73]).as_str())
        );
        assert!(manifest.sha1_verified);

        assert!(manifest.is_manifest_encrypted);
        let ed = manifest
            .encrypted_data
            .as_ref()
            .expect("encrypted_data should be present");
        assert!(ed.payload_size > 0);
        assert!(ed.ciphertext_size > 0);
        let ch = ed
            .cipher_header
            .as_ref()
            .expect("cipher_header should be present");
        assert!(ch.is_encrypted);
        assert!(ch.data_size_uncompressed > 0);
        assert!(!ch.initialization_vector.is_empty());

        let chunks = manifest.chunk_list.expect("chunks");
        assert_eq!(chunks.data_version, 3);
        assert_eq!(chunks.count, 125_764);
        assert!(chunks.elements[0].encryption_secret_id.is_some());
        assert!(chunks.elements[0].data_size_compressed.is_some());
        assert_eq!(
            chunks.elements[0].aes_auth_tag.as_deref().map(str::len),
            Some(32)
        );
        assert!(
            chunks
                .elements
                .iter()
                .all(|c| c.data_size_compressed.is_some() && c.aes_auth_tag.is_some())
        );

        let files = manifest.file_list.expect("files");
        assert_eq!(files.count, 274);
        assert!(files.file_manifest_list[0].md5_hash.is_some());
        assert!(files.file_manifest_list[0].sha256_hash.is_some());
        assert!(
            files
                .file_manifest_list
                .iter()
                .any(|f| f.mime_type.is_some())
        );

        let summary = load_summary(
            "test-manifests/ds2.manifest",
            ResolvedParseOptions::default(),
        )
        .expect("ds2 summary");
        assert!(summary.is_manifest_encrypted);
    }

    #[test]
    fn test_v22_header_auth_tag_raw_bytes() {
        let mut buf = Vec::new();
        buf.extend_from_slice(&0x44BEC00Cu32.to_le_bytes()); // magic
        buf.extend_from_slice(&73u32.to_le_bytes()); // header_size
        buf.extend_from_slice(&0u32.to_le_bytes()); // uncompressed
        buf.extend_from_slice(&0u32.to_le_bytes()); // compressed
        buf.extend_from_slice(&[0u8; 20]); // sha1
        buf.push(0x02); // stored_as = encrypted
        buf.extend_from_slice(&22u32.to_le_bytes()); // version = 22
        // SecretId FGuid (LE words: 0x11223344, 0x55667788, 0x99AABBCC, 0xDDEEFF00)
        buf.extend_from_slice(&[
            0x44, 0x33, 0x22, 0x11, 0x88, 0x77, 0x66, 0x55, 0xCC, 0xBB, 0xAA, 0x99, 0x00, 0xFF,
            0xEE, 0xDD,
        ]);
        // Raw 16-byte AES-GCM AuthTag (must NOT be endian-swapped)
        let raw_tag = [
            0x00, 0x11, 0x22, 0x33, 0x44, 0x55, 0x66, 0x77, 0x88, 0x99, 0xAA, 0xBB, 0xCC, 0xDD,
            0xEE, 0xFF,
        ];
        buf.extend_from_slice(&raw_tag);

        let mut rdr = SliceReader::new(&buf);
        let header = ManifestHeader::read(&mut rdr).expect("v22 header");
        assert_eq!(header.version, 22);
        assert_eq!(
            header.encryption_secret_id.as_deref(),
            Some("11223344-5566-7788-99aa-bbccddeeff00")
        );
        assert_eq!(
            header.encryption_auth_tag.as_deref(),
            Some("00112233445566778899aabbccddeeff")
        );
    }

    #[test]
    fn test_chunk_data_list_versions_1_and_2() {
        let build_chunk_list =
            |data_version: u8, secret_bytes: [u8; 16], compressed_size: Option<u32>| {
                let mut body = Vec::new();
                body.push(data_version);
                body.extend_from_slice(&1u32.to_le_bytes()); // count = 1
                // Guid
                body.extend_from_slice(&[1u8; 16]);
                // Hash (u64)
                body.extend_from_slice(&0x0102030405060708u64.to_le_bytes());
                // ShaHash (20B)
                body.extend_from_slice(&[2u8; 20]);
                // Group (1B)
                body.push(7);
                // WindowSize (4B)
                body.extend_from_slice(&(1024u32 * 1024).to_le_bytes());
                // FileSize (8B)
                body.extend_from_slice(&512u64.to_le_bytes());
                if data_version >= 1 {
                    body.extend_from_slice(&secret_bytes);
                }
                if let Some(cs) = compressed_size {
                    body.extend_from_slice(&cs.to_le_bytes());
                }

                let mut full = Vec::new();
                let data_size = (body.len() + 4) as u32;
                full.extend_from_slice(&data_size.to_le_bytes());
                full.extend_from_slice(&body);
                full
            };

        // DataVersion = 1 with zero SecretId -> encryption_secret_id = None
        let v1 = build_chunk_list(1, [0u8; 16], None);
        let mut r1 = SliceReader::new(&v1);
        let (list1, _) = ChunkDataList::read(&mut r1, false).expect("v1 chunk list");
        assert_eq!(list1.data_version, 1);
        assert!(list1.elements[0].encryption_secret_id.is_none());
        assert!(list1.elements[0].data_size_compressed.is_none());
        assert!(list1.elements[0].aes_auth_tag.is_none());

        // DataVersion = 2 with non-zero SecretId + compressed size, no aes_auth_tag
        let secret = [
            0x44, 0x33, 0x22, 0x11, 0x88, 0x77, 0x66, 0x55, 0xCC, 0xBB, 0xAA, 0x99, 0x00, 0xFF,
            0xEE, 0xDD,
        ];
        let v2 = build_chunk_list(2, secret, Some(4096));
        let mut r2 = SliceReader::new(&v2);
        let (list2, _) = ChunkDataList::read(&mut r2, false).expect("v2 chunk list");
        assert_eq!(list2.data_version, 2);
        assert_eq!(
            list2.elements[0].encryption_secret_id.as_deref(),
            Some("11223344-5566-7788-99aa-bbccddeeff00")
        );
        assert_eq!(list2.elements[0].data_size_compressed, Some(4096));
        assert!(list2.elements[0].aes_auth_tag.is_none());
    }

    #[test]
    fn test_padding_chunk_detection() {
        let padding = Chunk {
            guid: "00000001-0000-0000-0000-0000000000ff".to_string(),
            ..Default::default()
        };
        assert!(padding.is_padding_chunk());

        let normal = Chunk {
            guid: "b6e4c4a7-ff29-7845-9a13-5a0c8cf0a6fe".to_string(),
            ..Default::default()
        };
        assert!(!normal.is_padding_chunk());
    }

    #[test]
    fn test_zoeti_utf16_and_v2_fields() {
        let manifest = load("test-manifests/zoeti.manifest").expect("zoeti.manifest should parse");

        let meta = manifest.meta.expect("meta");
        assert_eq!(meta.app_name, "71d86610f6d4447086528778da3c384e");
        assert_eq!(meta.build_version, "1.2.4_PC");

        let files = manifest.file_list.expect("files");
        assert_eq!(files.count, 114);
        assert!(files.file_manifest_list[0].md5_hash.is_some());
        assert!(files.file_manifest_list[0].sha256_hash.is_some());
        assert!(
            files
                .file_manifest_list
                .iter()
                .any(|f| f.mime_type.is_some())
        );
    }

    #[tokio::test]
    async fn test_sync_vs_async_and_summary() {
        let path = PathBuf::from("test-manifests/3C235607C6AE5B1F2B3F3F78393D0EF1.manifest");
        let sync_manifest = load(&path).expect("sync load");
        let async_manifest = load_async(&path).await.expect("async load");
        let summary = load_summary(&path, ResolvedParseOptions::default()).expect("summary");

        assert_eq!(
            sync_manifest.header.sha1_hash,
            async_manifest.header.sha1_hash
        );
        assert_eq!(sync_manifest.download_size, async_manifest.download_size);
        assert_eq!(sync_manifest.install_size, async_manifest.install_size);
        assert_eq!(summary.download_size, sync_manifest.download_size);
        assert_eq!(summary.install_size, sync_manifest.install_size);
        assert_eq!(summary.chunk_count, 42_574);
        assert_eq!(summary.file_count, 23_717);
    }

    #[test]
    fn test_all_local_manifest_files() {
        let entries = fs::read_dir("test-manifests").expect("test-manifests dir");
        let mut count = 0;
        for entry in entries.flatten() {
            let path = entry.path();
            if path.extension().and_then(|s| s.to_str()) == Some("manifest") {
                let manifest = load(&path).unwrap_or_else(|e| {
                    panic!("Failed to parse {:?}: {}", path, e);
                });
                assert!(manifest.sha1_verified);
                assert!(manifest.download_size > 0);
                assert!(manifest.install_size > 0);
                count += 1;
            }
        }
        assert_eq!(count, 8);
    }

    #[test]
    fn test_fguid_endianness() {
        // LE words: 0x11223344, 0x55667788, 0x99AABBCC, 0xDDEEFF00
        let raw = [
            0x44, 0x33, 0x22, 0x11, 0x88, 0x77, 0x66, 0x55, 0xCC, 0xBB, 0xAA, 0x99, 0x00, 0xFF,
            0xEE, 0xDD,
        ];
        let mut rdr = SliceReader::new(&raw);
        let guid = rdr.fguid_string().expect("fguid");
        assert_eq!(guid, "11223344-5566-7788-99aa-bbccddeeff00");
    }

    #[test]
    fn test_safety_malformed_fstring_i32_min() {
        let bytes = i32::MIN.to_le_bytes();
        let mut rdr = SliceReader::new(&bytes);
        let err = rdr.fstring().expect_err("i32::MIN must fail cleanly");
        assert!(matches!(err, ManifestError::Invalid(_)));
    }

    #[test]
    fn test_safety_malformed_fstring_array_oom() {
        let bytes = u32::MAX.to_le_bytes();
        let mut rdr = SliceReader::new(&bytes);
        let err = rdr
            .fstring_array()
            .expect_err("0xFFFFFFFF array count must fail without OOM");
        assert!(matches!(err, ManifestError::Invalid(_)));
    }

    #[test]
    fn test_safety_short_compressed_payload_no_underflow() {
        let mut buf = Vec::new();
        buf.extend_from_slice(&0x44BEC00Cu32.to_le_bytes()); // magic
        buf.extend_from_slice(&41u32.to_le_bytes()); // header_size
        buf.extend_from_slice(&100u32.to_le_bytes()); // uncompressed
        buf.extend_from_slice(&1u32.to_le_bytes()); // compressed = 1 byte
        buf.extend_from_slice(&[0u8; 20]); // sha1
        buf.push(1); // stored_as = compressed
        buf.extend_from_slice(&21u32.to_le_bytes()); // version
        buf.push(0x78); // 1-byte truncated payload

        let err = parse_buffer(&buf).expect_err("1-byte compressed payload must fail");
        assert!(matches!(err, ManifestError::Inflate(_)));
    }

    #[test]
    fn test_safety_max_decompressed_size_limit() {
        let bytes = fs::read("test-manifests/valid-small.manifest").expect("read fixture");
        let opts = ResolvedParseOptions {
            max_decompressed_size: 1024,
            ..Default::default()
        };
        let err = parse_buffer_with_options(&bytes, opts).expect_err("should exceed size limit");
        assert!(matches!(err, ManifestError::SizeLimitExceeded { .. }));
    }

    #[test]
    fn test_sha1_mismatch_enforcement_and_opt_out() {
        let mut bytes = fs::read("test-manifests/valid-small.manifest").expect("read fixture");
        // Corrupt one byte of the stored SHA-1 hash in the header (offset 16..36).
        bytes[16] ^= 0xFF;

        let err = parse_buffer(&bytes).expect_err("SHA-1 mismatch should fail by default");
        assert!(matches!(err, ManifestError::Sha1Mismatch { .. }));

        let opts = ResolvedParseOptions {
            verify_sha1: false,
            ..Default::default()
        };
        let manifest = parse_buffer_with_options(&bytes, opts)
            .expect("verify_sha1: false should allow parsing");
        assert!(!manifest.sha1_verified);
    }

    #[test]
    fn test_json_blob_appid_and_missing_optional_fields() {
        let json = br#"
        {
            "ManifestFileVersion": "012000000000",
            "AppID": "195050153000",
            "AppNameString": "UE_4.10",
            "BuildVersionString": "4.10.4",
            "FileManifestList": [
                {
                    "Filename": "Engine/Binaries/app.exe",
                    "FileHash": "001002003004005006007008009010011012013014015016017018019020",
                    "FileChunkParts": [
                        {
                            "Guid": "D9A2CDB5914901CFA4143A8E964ADD97",
                            "Offset": "000000000000",
                            "Size": "119118000000"
                        }
                    ]
                }
            ],
            "ChunkHashList": {
                "D9A2CDB5914901CFA4143A8E964ADD97": "001002003004005006007008"
            },
            "ChunkShaList": {
                "D9A2CDB5914901CFA4143A8E964ADD97": "AABBCCDDEEFF00112233445566778899AABBCCDD"
            },
            "DataGroupList": {
                "D9A2CDB5914901CFA4143A8E964ADD97": "012"
            },
            "ChunkFilesizeList": {
                "D9A2CDB5914901CFA4143A8E964ADD97": "010020000000000000000000"
            },
            "CustomFields": {
                "BuildLabel": "Live"
            }
        }"#;

        let manifest =
            parse_buffer(json).expect("JSON with blob AppID & omitted PrereqIds should parse");
        assert_eq!(manifest.header.version, 12);
        let meta = manifest.meta.expect("meta");
        assert_eq!(meta.app_id, 10_040_003);
        assert_eq!(
            manifest.custom_fields.get("BuildLabel").map(String::as_str),
            Some("Live")
        );

        let files = manifest.file_list.expect("files");
        // [119, 118, 0, 0] LE = 119 + 118 * 256 = 30,327
        assert_eq!(files.file_manifest_list[0].file_size, 30_327);
        let chunks = manifest.chunk_list.expect("chunks");
        assert_eq!(chunks.elements[0].group, 12);
        // [10, 20, 0, ...] LE = 10 + 20 * 256 = 5,130
        assert_eq!(chunks.elements[0].file_size, 5_130);
    }

    #[test]
    fn test_json_multibyte_utf8_blob_no_panic() {
        let json = r#"{
            "ManifestFileVersion": "éééééééééééé",
            "FileManifestList": []
        }"#;
        let err = parse_buffer(json.as_bytes()).expect_err("non-ASCII blob must fail cleanly");
        assert!(matches!(err, ManifestError::Invalid(_)));
    }
}
