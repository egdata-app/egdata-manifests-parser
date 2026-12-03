use std::collections::HashMap;

use napi_derive::napi;
use serde::{Deserialize, Serialize};

use crate::error::ManifestError;
use crate::parser::reader::SliceReader;
use crate::types::chunk::{Chunk, ChunkPart, MIN_CHUNK_PART_BYTES};

/// Minimum fixed bytes per file in `FileManifestList`:
/// filename len (4) + symlink len (4) + sha1 (20) + flags (1) + tag count (4) + chunk part count (4) = 37.
const MIN_FILE_ENTRY_BYTES: usize = 37;

/// File meta flag bits defined by BuildPatchServices.
#[repr(u8)]
pub enum EFileMetaFlags {
    None = 0,
    ReadOnly = 1 << 0,
    Compressed = 1 << 1,
    UnixExecutable = 1 << 2,
}

/// Metadata and chunk assembly recipe for a single file.
#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[napi(object)]
pub struct FileManifest {
    pub filename: String,
    pub symlink_target: String,
    pub sha_hash: String,
    pub file_meta_flags: u8,
    pub is_read_only: bool,
    pub is_compressed: bool,
    pub is_unix_executable: bool,
    pub install_tags: Vec<String>,
    pub chunk_parts: Vec<ChunkPart>,
    pub file_size: i64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub md5_hash: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub mime_type: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub sha256_hash: Option<String>,
}

/// List of files in the manifest.
#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[napi(object)]
pub struct FileManifestList {
    pub data_size: u32,
    pub data_version: u8,
    pub count: u32,
    pub file_manifest_list: Vec<FileManifest>,
}

impl FileManifest {
    pub fn is_readonly(&self) -> bool {
        self.file_meta_flags & (EFileMetaFlags::ReadOnly as u8) != 0
    }

    pub fn is_compressed(&self) -> bool {
        self.file_meta_flags & (EFileMetaFlags::Compressed as u8) != 0
    }

    pub fn is_unix_executable(&self) -> bool {
        self.file_meta_flags & (EFileMetaFlags::UnixExecutable as u8) != 0
    }
}

impl FileManifestList {
    /// Reads `FileManifestList`, accurately framing `data_size` (which includes the 9-byte header).
    pub fn read(
        rdr: &mut SliceReader<'_>,
        guid_map: &HashMap<[u8; 16], u32>,
        chunks: &[Chunk],
        include_chunk_in_parts: bool,
    ) -> Result<Self, ManifestError> {
        let data_size = rdr.u32()?;
        if data_size < 9 {
            return Err(ManifestError::Invalid(format!(
                "invalid FileManifestList data_size: {}",
                data_size
            )));
        }

        let mut sub = rdr.sub_reader((data_size - 4) as usize)?;
        let data_version = sub.u8()?;
        let count = sub.u32()?;
        let count_usize = count as usize;

        let min_bytes = count_usize
            .checked_mul(MIN_FILE_ENTRY_BYTES)
            .ok_or_else(|| ManifestError::Invalid("file count overflow".to_string()))?;
        if min_bytes > sub.remaining() {
            return Err(ManifestError::Invalid(format!(
                "file count ({}) requires at least {} bytes, only {} remaining",
                count,
                min_bytes,
                sub.remaining()
            )));
        }

        let mut files = Vec::with_capacity(count_usize);
        for _ in 0..count_usize {
            files.push(FileManifest {
                filename: sub.fstring()?,
                ..Default::default()
            });
        }

        for file in &mut files {
            file.symlink_target = sub.fstring()?;
        }

        for file in &mut files {
            file.sha_hash = sub.sha1_hex()?;
        }

        for file in &mut files {
            let flags = sub.u8()?;
            file.file_meta_flags = flags;
            file.is_read_only = (flags & (EFileMetaFlags::ReadOnly as u8)) != 0;
            file.is_compressed = (flags & (EFileMetaFlags::Compressed as u8)) != 0;
            file.is_unix_executable = (flags & (EFileMetaFlags::UnixExecutable as u8)) != 0;
        }

        for file in &mut files {
            file.install_tags = sub.fstring_array()?;
        }

        for file in &mut files {
            let chunk_count = sub.u32()? as usize;
            let min_part_bytes = chunk_count
                .checked_mul(MIN_CHUNK_PART_BYTES)
                .ok_or_else(|| ManifestError::Invalid("chunk_count overflow".to_string()))?;
            if min_part_bytes > sub.remaining() {
                return Err(ManifestError::Invalid(format!(
                    "file '{}' chunk_count ({}) requires at least {} bytes, only {} remaining",
                    file.filename,
                    chunk_count,
                    min_part_bytes,
                    sub.remaining()
                )));
            }

            let mut parts = Vec::with_capacity(chunk_count);
            let mut total_size: i64 = 0;
            for _ in 0..chunk_count {
                let part = ChunkPart::read(&mut sub, guid_map, chunks, include_chunk_in_parts)?;
                total_size = total_size
                    .checked_add(part.size as i64)
                    .ok_or_else(|| ManifestError::Invalid("file size overflow".to_string()))?;
                parts.push(part);
            }
            file.chunk_parts = parts;
            file.file_size = total_size;
        }

        if data_version >= 1 && !sub.is_empty() {
            for file in &mut files {
                let md5_count = sub.u32()? as usize;
                if md5_count == 1 {
                    file.md5_hash = Some(sub.md5_hex()?);
                } else if md5_count > 1 {
                    let skip_bytes = md5_count
                        .checked_mul(16)
                        .ok_or_else(|| ManifestError::Invalid("MD5 array count overflow".into()))?;
                    sub.skip(skip_bytes)?;
                }
            }

            if !sub.is_empty() {
                for file in &mut files {
                    let mime = sub.fstring()?;
                    if !mime.is_empty() {
                        file.mime_type = Some(mime);
                    }
                }
            }
        }

        if data_version >= 2 && !sub.is_empty() {
            let needed = count_usize
                .checked_mul(32)
                .ok_or_else(|| ManifestError::Invalid("SHA-256 table overflow".into()))?;
            if needed <= sub.remaining() {
                for file in &mut files {
                    file.sha256_hash = Some(sub.sha256_hex()?);
                }
            }
        }

        Ok(Self {
            data_size,
            data_version,
            count,
            file_manifest_list: files,
        })
    }
}
